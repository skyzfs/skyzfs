//! The key of the commands that read or change an encrypted volume's
//! objects in their own process besides `serve`, `accept-refs` and the
//! key commands (M4.5f step f7; the daemon plan's §1.8): `clone`,
//! `delete --clone`, `demote` and `rebase`.
//!
//! Each takes the passphrase's source, `--slot` and the KDF lock as the
//! other commands do (`crate::cli::KeyOptions`). The process is made not
//! dumpable first, before anything else is read; the KDF runs under the
//! node's lock and **outside** the place's limit (a ceiling KDF of eight
//! slots takes about a minute), and a passphrase that opens nothing is
//! exit 19, in the same words for every cause.
//!
//! - `clone` has no `sb.copy` (node B's case): the source's `sb/0` is
//!   read within the place's limit ([`source_key`]), and the key it
//!   opens is the clone's too (one lineage).
//! - `delete --clone` reads `--dir`'s `sb.copy` where there is one, else
//!   the clone's `sb/0`, else the source's ([`clone_key`]).
//! - `demote` and `rebase` unlock from the volume's `sb.copy`
//!   ([`volume_key`], `serve`'s steps 3 to 5) and check the refs version
//!   they act on against `refs.mark` ([`judged_head`]), read only: a
//!   replayed head is refused (exit 20), and an authenticated failure of a
//!   rule is recorded as a refusal, as at a start.
//!
//! Before its first request, each compares what its refs store expects
//! with the refs its volume's `remote` names ([`agree`]), as the lease's
//! keeper does: a store of the other kind is refused with no request
//! made.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use skynbd_refs::{ObjectRefStore, RefStore};
use skynbd_store::ObjectStore;
use skynbd_types::{CommitHash, VolumeId};
use skyzfs_crypt::{Expectation, Kdf, LineageKey};
use skyzfs_keys::{Holder, Opening};
use skyzfs_upload::mark::{walk, Judged, Mark, Walked, WALK_LIMIT};

use crate::cli::{Exit, KeyOptions};
use crate::remote::{Encryption, Remote};
use crate::start::{Key, Refused, Steps, Unlocker};

/// What a command unlocks with besides its command line: the steps of
/// this node (`crate::start::OwnSteps`: the process made not dumpable,
/// `sb/0` read within the place's limit, lines on standard error) or a
/// test's, and the KDF (`skyzfs_crypt::Argon2id`, or a test's stub).
pub struct KeyRun<'a> {
    /// The steps.
    pub steps: &'a mut dyn Steps,
    /// The KDF.
    pub kdf: &'a dyn Kdf,
}

/// The node's own steps and the real KDF, for a test that gives no
/// passphrase source (nothing of either is used).
#[cfg(test)]
pub(crate) fn own_keys<'a>() -> KeyRun<'a> {
    KeyRun {
        steps: Box::leak(Box::new(crate::start::OwnSteps)),
        kdf: &skyzfs_crypt::Argon2id,
    }
}

/// An encrypted volume's key as `demote` and `rebase` hold it: the key,
/// and the volume's refs mark (none read from the file is a mark with
/// no file, which takes the first version it is shown).
#[derive(Clone)]
pub struct Sealed {
    /// The volume key with its context.
    pub key: Arc<LineageKey>,
    /// The refs mark, read only.
    pub mark: Arc<Mark>,
}

impl std::fmt::Debug for Sealed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sealed")
            .field("key_id", &self.key.key_id())
            .finish_non_exhaustive()
    }
}

/// A refused command's exit and words, from a refusal of `crate::start`.
fn refused(exit: Exit, why: impl Into<String>) -> Refused {
    Refused {
        exit,
        why: why.into(),
    }
}

/// The refs `refs` expects against those `remote` names (version 2's
/// line `encryption`, or plain): the lease keeper's comparison, made
/// before a command's first request. A store of the other kind is
/// refused in the keeper's words, with no request made.
pub fn agree<R: RefStore + ?Sized>(refs: &R, remote: &Remote) -> Result<(), String> {
    let expect = crate::encrypted::ref_expectation(remote);
    let have = refs.expectation();
    if have != expect {
        return Err(format!(
            "the refs store expects {have:?} and the volume's refs are {expect:?}: no request \
             made"
        ));
    }
    Ok(())
}

/// What `remote` pins of `key`: version 2's line `encryption`.
pub fn pinned(key: &LineageKey) -> Result<Encryption, String> {
    let kcv = key
        .kcv()
        .map_err(|e| format!("the key's check value: {e}"))?;
    Ok(Encryption {
        suite: key.suite(),
        frame: key.frame(),
        expect: Expectation {
            lineage: *key.lineage(),
            key_id: key.key_id(),
            kcv,
        },
    })
}

/// The process made not dumpable where a passphrase source is given:
/// the first thing a command that reads one does. A command given none
/// does as before.
pub fn not_dumpable_if(keys: &mut KeyRun<'_>, options: &KeyOptions) -> Result<(), Refused> {
    if options.source.is_none() {
        return Ok(());
    }
    keys.steps.not_dumpable().map_err(|e| {
        refused(
            Exit::Error,
            format!("the process could not be made not dumpable (PR_SET_DUMPABLE): {e}"),
        )
    })
}

/// Whether `bytes` are a plain superblock (SSUP v2): a plain volume's,
/// which a passphrase does not open.
fn plain_superblock(bytes: &[u8]) -> bool {
    bytes.get(4..6) == Some(&2u16.to_le_bytes()[..])
}

/// The key `options`' passphrase opens in `bytes`, the superblock of
/// the volume `vol` (`name` in words), as `command`: the KDF under the
/// node's lock, outside any limit. `expect`, where the caller has one
/// (`remote` version 2's), is checked against the key.
fn opened(
    keys: &mut KeyRun<'_>,
    options: &KeyOptions,
    (command, name, vol): (&'static str, &str, VolumeId),
    bytes: &[u8],
    expect: Option<&Expectation>,
) -> Result<LineageKey, Refused> {
    let Some(source) = &options.source else {
        return Err(refused(Exit::Usage, "no passphrase source is given"));
    };
    if plain_superblock(bytes) {
        return Err(refused(
            Exit::Usage,
            format!(
                "the volume {name} is plain (its superblock is not encrypted): it takes no \
                 passphrase"
            ),
        ));
    }
    let unlocking = skyzfs_keys::read(source)
        .map_err(|e| refused(crate::start::exit_of(e.exit_status()), e.to_string()))?;
    let steps = &mut *keys.steps;
    let opening = Opening {
        kdf: keys.kdf,
        lock: &options.lock,
        holder: Holder {
            command,
            volume: name,
        },
        volume: vol,
        slot: options.slot,
        expect,
    };
    let unlocked = opening
        .unlock(unlocking, bytes, &mut |line| steps.say(line))
        .map_err(|e| refused(crate::start::exit_of(e.exit_status()), e.to_string()))?;
    Ok(unlocked.key)
}

/// `sb/0` of `remote`, read within the place's limit: refused where
/// there is none, or object storage does not answer.
fn superblock_of(keys: &mut KeyRun<'_>, remote: &Remote) -> Result<Option<Vec<u8>>, Refused> {
    keys.steps.superblock(remote).map_err(|e| {
        refused(
            Exit::Error,
            format!(
                "object storage did not give the superblock of {} ({e}): nothing was done",
                remote.name
            ),
        )
    })
}

/// `clone`'s key (node B's case, no `sb.copy`): `source`'s `sb/0` read
/// within the place's limit, then unlocked outside it. `None` where no
/// passphrase source is given: a plain clone, as before.
pub fn source_key(
    keys: &mut KeyRun<'_>,
    options: &KeyOptions,
    source: &Remote,
) -> Result<Option<Arc<LineageKey>>, Refused> {
    if options.source.is_none() {
        return Ok(None);
    }
    let bytes = superblock_of(keys, source)?.ok_or_else(|| {
        refused(
            Exit::Error,
            format!(
                "object storage holds no superblock (sb/0) of the source {}: nothing was done",
                source.name
            ),
        )
    })?;
    let key = opened(
        keys,
        options,
        ("clone", &source.name, source.id),
        &bytes,
        None,
    )?;
    Ok(Some(Arc::new(key)))
}

/// `delete --clone`'s key: from `dir`'s `sb.copy` where `dir` is given
/// and holds one (checked against its `remote`'s expectation), else from
/// the clone's `sb/0`, else, where a clone cut off before its superblock
/// left none, from the source's (one lineage, one key). `None` where no
/// passphrase source is given.
pub fn clone_key(
    keys: &mut KeyRun<'_>,
    options: &KeyOptions,
    dir: Option<&Path>,
    clone: &Remote,
    source: &Remote,
) -> Result<Option<Arc<LineageKey>>, Refused> {
    if options.source.is_none() {
        return Ok(None);
    }
    let named = ("delete --clone", clone.name.as_str(), clone.id);
    if let Some(dir) = dir {
        if let Some(bytes) = crate::start::read_sb_copy(dir)? {
            let there = crate::remote::read(dir)
                .map_err(|why| refused(Exit::Error, why))?
                .and_then(|remote| remote.encryption);
            let expect = there.as_ref().map(|e| &e.expect);
            return opened(keys, options, named, &bytes, expect).map(|key| Some(Arc::new(key)));
        }
    }
    if let Some(bytes) = superblock_of(keys, clone)? {
        return opened(keys, options, named, &bytes, None).map(|key| Some(Arc::new(key)));
    }
    let bytes = superblock_of(keys, source)?.ok_or_else(|| {
        refused(
            Exit::Error,
            format!(
                "object storage holds no superblock (sb/0) of the clone {} or of its source {}: \
                 there is no key to open. Nothing was deleted",
                clone.name, source.name
            ),
        )
    })?;
    let key = opened(
        keys,
        options,
        ("delete --clone", &source.name, source.id),
        &bytes,
        None,
    )?;
    Ok(Some(Arc::new(key)))
}

/// `demote`'s and `rebase`'s key, as `command`: for a volume whose
/// `remote` names encryption, `serve`'s steps 3 to 5 in `dir`
/// (`crate::start::unlock_by`: `sb.copy`, or `sb/0` where there is
/// none; a mark of another volume refused with exit 2), with the mark
/// read. `None` for a plain volume, which takes no passphrase (exit 2
/// where one is given).
pub fn volume_key(
    keys: &mut KeyRun<'_>,
    dir: &Path,
    options: &KeyOptions,
    command: &'static str,
    remote: &Remote,
) -> Result<Option<Sealed>, Refused> {
    let Some(encryption) = remote.encryption else {
        if options.source.is_some() {
            return Err(refused(
                Exit::Usage,
                format!(
                    "{}: a passphrase source is given, and the volume's file remote names no \
                     encryption: a plain volume takes none. Nothing was done",
                    dir.display()
                ),
            ));
        }
        return Ok(None);
    };
    let by = Unlocker {
        dir,
        key: options,
        serve_without_upload: false,
        command,
    };
    let (key, file) = match crate::start::unlock_by(&by, keys.steps, keys.kdf, remote, &encryption)?
    {
        Key::Unlocked { key, mark, .. } => (key, mark.map(|m| *m)),
        Key::Plain | Key::Unavailable => {
            return Err(refused(
                Exit::Error,
                format!("{}: the volume's key could not be had", dir.display()),
            ))
        }
    };
    let identity = crate::encrypted::identity_of(remote.id, &key)
        .map_err(|e| refused(Exit::Error, format!("the key's check value: {e}")))?;
    let mark = Mark::new(
        identity,
        file,
        Box::new(crate::encrypted::DirFiles(dir.to_path_buf())),
        Duration::from_secs(1),
    )
    .map_err(|e| refused(Exit::Usage, format!("{}: {e}", dir.display())))?;
    Ok(Some(Sealed { key, mark }))
}

/// The head of the refs version `refs` holds now for `vol`, judged by
/// `mark` as a start judges it (§1.11.2 rules 1 to 4), read only: a
/// version the mark refuses, or a refusal recorded already, is exit 20,
/// the refusal recorded in `refs.mark` where a rule failed on an
/// authenticated verdict; a walk with no verdict (a commit not found,
/// the store) is exit 1, nothing recorded. `None`: the version names no
/// head and the mark has none either.
pub async fn judged_head<S: ObjectStore>(
    objects: &S,
    refs: &ObjectRefStore<S>,
    vol: VolumeId,
    mark: &Mark,
) -> Result<Option<CommitHash>, Refused> {
    let replayed = |said: String| {
        refused(
            Exit::RefusedByMark,
            format!(
                "{said}: the bucket's refs are not newer than the volume's refs.mark, and are not \
                 acted on. Nothing was done"
            ),
        )
    };
    if let Some(refusal) = mark.refused() {
        return Err(replayed(refusal.said()));
    }
    let view = refs
        .version_view(vol)
        .await
        .map_err(|e| refused(Exit::Error, format!("reading the refs: {e}")))?
        .ok_or_else(|| refused(Exit::Error, "the bucket holds no refs object of the volume"))?;
    match mark.judge_start(&view) {
        Judged::Refused(refusal) => return Err(replayed(refusal.said())),
        Judged::First => {}
        Judged::Walk { to } => {
            let Some(head) = view.rows.head() else {
                return Err(replayed(mark.refuse_head(&view).said()));
            };
            match walk(objects, vol, head, to, WALK_LIMIT).await {
                Walked::Met(_) => {}
                Walked::NoParent(_) | Walked::Limit => {
                    return Err(replayed(mark.refuse_head(&view).said()))
                }
                Walked::Missing { commit, depth } => {
                    return Err(refused(
                        Exit::Error,
                        format!(
                            "commit {} of the refs walk was not found (depth {depth} from \
                             head): no verdict on the bucket's refs; run it again. Nothing was \
                             done",
                            skyzfs_upload::mark::hex(&commit[..8])
                        ),
                    ))
                }
                Walked::Store(why) | Walked::Hash(why) => {
                    return Err(refused(
                        Exit::Error,
                        format!(
                            "the refs walk: {why}: no verdict on the bucket's refs; run it \
                             again. Nothing was done"
                        ),
                    ))
                }
            }
        }
    }
    Ok(view.rows.head())
}

#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;
