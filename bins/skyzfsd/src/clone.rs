//! The clone in object storage (M3.2; design §5.4): what `skyzfsd clone`
//! does in the bucket before it makes the volume on this node.
//!
//! A clone is made from a published snapshot, `snap/<t>` of a source
//! volume in the same bucket, and never from the source's head. In order:
//!
//! 1. The snapshot is looked up as the agent looks one up
//!    ([`skyzfs_upload::look`]): its ref and the row that names the ref's
//!    commit. A snapshot with no ref, or whose row cannot be read as its
//!    own, is refused.
//! 2. Its ZFS manifest is read and checked against the length and the
//!    BLAKE3 hash its row records (design D8's note for M3.2): a manifest
//!    that does not match is refused, and the restore that follows never
//!    reads one the publish did not write. A snapshot published with no
//!    manifest (an empty one) is refused unless the clone is asked for
//!    `--without-manifest` (best effort: M3.5's restore refuses such a
//!    clone).
//! 3. A volume under the clone's name is looked at (below): one that is
//!    another volume's is refused before anything is pinned. Where the
//!    name has no head, what a clone cut off before its head leaves is
//!    looked at too: a superblock of another size or shards, or a clone
//!    base of another volume or snapshot, is refused with nothing pinned
//!    (`vacant`). Then the
//!    snapshot's ref is pinned for the clone, holder `clone:<name>`
//!    (the engine's `clone_volume` asks its caller for the pin, M3 notes
//!    N1), so that the source's collection keeps what the clone reads.
//!    The pin is one transaction with a compare of the snapshot's row
//!    against the row read in step 1, and with the pin's own row
//!    (`skyzfs_upload::publish::pin_row_key`), which records the commit
//!    pinned: where the snapshot was withdrawn or published again in
//!    between, nothing is pinned and the clone is refused. A retire of
//!    the snapshot is refused while a pin holds its commit, and a pin
//!    taken on the name as published before does not hold a publish of
//!    it again (`skyzfs_upload::Remote::retire`; D1 of #210's review).
//!    The retire looks for pins before its transaction, so after the pin
//!    lands the snapshot's ref is read again: where it no longer names
//!    the commit, the clone is refused, and the pin let go where the
//!    clone was to be made by this command. It is kept where a clone was
//!    found under the name (the pin may be that clone's) and where the
//!    ref could not be read again (nothing is known of it); the lead
//!    confirmed this reading. A pin and its read both inside a retire's
//!    look and its transaction stay unseen: that window is bounded by
//!    the two reads, and recorded so. The pin is also released where the
//!    clone is refused past it and the name is shown not to be a clone
//!    of this snapshot: the engine refuses a superblock or clone base
//!    written since the look (`VolumeExists`), or the head another
//!    command swapped in is of another size, not a clone, or of another
//!    snapshot (D2 of #210's review). Where the name may be a clone of
//!    this snapshot (it was served, or written since it was made) the pin
//!    may be that clone's too, and is kept: a stray pin keeps blocks, and
//!    a released one could lose them. A pin kept so, a stray one
//!    included, is released by a later run of the same command that is
//!    refused past its pin (the holder is the name's, not the run's), or
//!    by `skyzfsd delete --clone` ([`delete`]); nothing else in this
//!    version takes a pin away (S8 of #210's review). Such a release is
//!    safe: in each of those refusals no clone of that commit is under
//!    the name. The delete releases every `clone:<name>` pin on the
//!    source, not only the one on the snapshot it records, and deletes
//!    each pin's row (S5 of #210's review).
//! 4. Where there is no volume under the name, it is made with
//!    [`Engine::clone_volume_new`], whose
//!    superblock and clone base are conditional writes: its first commit
//!    is the snapshot's shard index, of no group and with no row, and is
//!    the base of the volume made on this node (M3 notes, the amendments'
//!    B4: not the source's commit, or the first upload would find head
//!    moved). Its size is the source's, which is refused before the pin
//!    where it is not a whole number of MiB (a volume on this node is).
//!
//! A name whose volume is there already is taken only where it is as a
//! clone of this snapshot leaves it ([`Placed::Found`]): never served
//! (no lease row; a name with no head and a lease that is released or
//! run out is one whose clone was deleted, and is taken as a name with
//! nothing under it, [`delete`]), a superblock of the source's size, a clone base that
//! names the source and the snapshot's commit, and head the first commit
//! a clone makes, with the snapshot's shard index. So a clone cut off
//! after its head and before the volume on this node was made is made
//! again with the same command; anything else under the name is another
//! volume's, and is refused with nothing written and no pin left, but
//! for the pin kept as step 3 says.
//!
//! Whether the snapshot's cut opened as itself (M3 notes N5(d)) needs no
//! check here: a publish is carried only by a cut that opened as itself
//! (`skyzfs_upload::publish::Request::carried_by`), so every snapshot a
//! clone can find did.
//!
//! **An encrypted source** (M4.5f step f7; the daemon plan's §1.8): the
//! command unlocks the source's `sb/0` before [`place_keyed`] runs, and
//! outside its limit (`crate::keyed::source_key`); the clone is of the
//! source's lineage and key. Before its first request the place compares
//! what its refs store expects with the refs `remote` names
//! (`crate::keyed::agree`), as the lease's keeper does. The source's
//! superblock is verified under the key, a superblock and a clone base
//! under the name are opened with it (`vacant`, `found`), the clone is
//! made with the key, and the ZFS manifest is the sealed `SZMN`, opened
//! for the source and held to its row's length and hash
//! (`checked_manifest`). Past the labels, the clone's `sb/0` and the mark
//! of its refs version are read ([`SealedClone`]): the command writes
//! them as `sb.copy` and `refs.mark` beside `remote` version 2.

use std::sync::Arc;

use skynbd_engine::{keys, Engine, EngineError};
use skynbd_format::{
    CloneBase, Codec as _, Commit, CommitKind, Superblock, UnverifiedSuperblock, FRAME_LEN,
};
use skynbd_refs::{ObjectRefStore, RefOp, RefStore, RefValue, TxnOutcome};
use skynbd_store::ObjectStore;
use skynbd_types::{CommitHash, VolumeId};
use skyzfs_upload::look::{look, Seen};
use skyzfs_upload::publish::{
    decode_pin_row, encode_pin_row, manifest_key, pin_row_key, snap_ref, snap_row_key, SnapRow,
};

use skyzfs_crypt::LineageKey;
use skyzfs_upload::mark::MarkFile;

use crate::remote::Remote;
use crate::upload::{encryption_of, engine_config, unserved, Placed};

pub mod delete;
#[cfg(all(target_os = "linux", feature = "test-hooks"))]
pub mod kill;
pub mod record;

/// `clone --kill-at STEP` (test hooks only): a step of a clone, right
/// after which the daemon kills itself, as `kill -9` would. The first
/// five are in object storage ([`place`], in the order it takes them;
/// `kill`), the last three in the directory (`clone`'s,
/// [`crate::commands::clone_placed`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The snapshot's pin for the clone landed.
    Pin,
    /// The clone's superblock was written.
    Superblock,
    /// Its clone base was written.
    CloneBase,
    /// Its first commit was written.
    Commit,
    /// Its head was swapped in.
    Head,
    /// The snapshot's manifest was written to `--manifest-out`.
    Manifest,
    /// The record of what it was cloned from was written in the
    /// directory, first of all there, before the volume.
    Record,
    /// The volume was made in the directory, beside its record and
    /// before the file `remote`.
    Volume,
}

impl Step {
    /// Every step, in the order a clone takes them.
    pub const ALL: [Step; 8] = [
        Step::Pin,
        Step::Superblock,
        Step::CloneBase,
        Step::Commit,
        Step::Head,
        Step::Manifest,
        Step::Record,
        Step::Volume,
    ];

    /// Its name, as `--kill-at` takes it and the kill's line says it.
    pub fn name(self) -> &'static str {
        match self {
            Step::Pin => "pin",
            Step::Superblock => "superblock",
            Step::CloneBase => "clone-base",
            Step::Commit => "commit",
            Step::Head => "head",
            Step::Manifest => "manifest",
            Step::Volume => "volume",
            Step::Record => "record",
        }
    }

    /// The step named `name`.
    pub fn named(name: &str) -> Option<Step> {
        Step::ALL.into_iter().find(|step| step.name() == name)
    }
}

/// Where `kill_at` names `step`, kill the daemon now (test hooks only;
/// in a build without them `--kill-at` is refused, and this does
/// nothing).
pub fn reached(kill_at: Option<Step>, step: Step) {
    if kill_at == Some(step) {
        #[cfg(all(target_os = "linux", feature = "test-hooks"))]
        kill::sigkill()(step.name());
    }
}

/// The snapshot a clone is made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// The source volume's name in the bucket.
    pub name: String,
    /// Its id ([`crate::remote::volume_id`] of the name).
    pub id: VolumeId,
    /// The snapshot's name: `snap/<snapshot>`.
    pub snapshot: String,
    /// `--without-manifest`: a snapshot published with no ZFS manifest
    /// (an empty one) is cloned all the same, as best effort. Without it
    /// such a snapshot is refused (the lead's Q3 on M3.2's plan): M3.5's
    /// restore cannot import the pool of a clone with no manifest.
    pub without_manifest: bool,
    /// The bound asked for the clone's `cache` volume, with the node's
    /// `zfs_dirty_data_max` as `skyzfsd clone` read it (M3.8, step 1):
    /// [`place`] refuses one under the least for the snapshot's size
    /// ([`fit`]) before anything is pinned or made. `None`: unbounded,
    /// and nothing is checked. The parser leaves it `None`; the command
    /// sets it from `--bound` once it has read the parameter.
    pub bound: Option<skyzfs_local::volume::Bound>,
}

/// Whether `source`'s bound fits a clone of `size` bytes
/// ([`crate::bound::fit`]); else the refusal in the design note's words.
/// A source with no bound fits.
pub fn fit(source: &Source, size: u64) -> Result<(), String> {
    match source.bound {
        None => Ok(()),
        Some(bound) => crate::bound::fit("clone", size, bound),
    }
}

/// Why [`place_checked`] placed nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unplaced {
    /// Refused, or failed, as the words say.
    Refused(String),
    /// The source's bound is under the least for the snapshot's size
    /// ([`fit`]): refused before anything was pinned or made, in the
    /// design note's words. `skyzfsd clone` exits 2 on it.
    Bound(String),
}

impl Unplaced {
    /// The words, whichever it is.
    pub fn said(self) -> String {
        match self {
            Unplaced::Refused(why) | Unplaced::Bound(why) => why,
        }
    }
}

impl From<String> for Unplaced {
    fn from(why: String) -> Self {
        Unplaced::Refused(why)
    }
}

/// What [`place`] made or found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cloned {
    /// Made, or found as a clone of this snapshot leaves it.
    pub placed: Placed,
    /// The clone's first commit: the base of the volume on this node.
    pub base: CommitHash,
    /// The volume's size in bytes: the source's.
    pub size: u64,
    /// The snapshot's commit, in the source.
    pub commit: CommitHash,
    /// The snapshot's row.
    pub row: SnapRow,
    /// The ZFS manifest, checked against the row.
    pub manifest: Vec<u8>,
}

/// The holder of the pin a clone named `name` takes on its snapshot's
/// ref (M3 notes N1).
pub fn pin_holder(name: &str) -> String {
    format!("clone:{name}")
}

/// How [`place_as`] may take the clone's volume in object storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placing {
    /// Make it and pin the snapshot, or find it as a clone of the
    /// snapshot left it and pin the snapshot again.
    MakeOrFind,
    /// Only find it, with its pin on the snapshot there already: what
    /// `skyzfsd clone` asks where the directory holds this clone's
    /// record, which a run writes only once the clone is in object
    /// storage, pinned (#221's review, F2, and the lead's ruling). With
    /// no volume under the name, or no pin of the clone's on the
    /// snapshot that holds the commit it is published at (`pinned`), it
    /// is refused with nothing pinned or made, so that a run whose
    /// record names a clone that is not where it is asked (another
    /// endpoint or bucket, or a clone removed) adds neither.
    FindOnly,
}

/// Make the volume of `remote` as a clone of `source` in `store` and
/// `refs`, or take it where a clone of it left it: see the module's
/// documentation. The error says why it is refused. [`place_as`] with
/// [`Placing::MakeOrFind`].
pub async fn place<S, R>(
    store: S,
    refs: R,
    remote: &Remote,
    source: &Source,
) -> Result<Cloned, String>
where
    S: ObjectStore + Clone,
    R: RefStore + Clone,
{
    place_as(store, refs, remote, source, Placing::MakeOrFind).await
}

/// [`place`], as `placing` allows.
pub async fn place_as<S, R>(
    store: S,
    refs: R,
    remote: &Remote,
    source: &Source,
    placing: Placing,
) -> Result<Cloned, String>
where
    S: ObjectStore + Clone,
    R: RefStore + Clone,
{
    place_checked(store, refs, remote, source, placing)
        .await
        .map_err(Unplaced::said)
}

/// [`place_as`], with a bound under the least told apart from the other
/// refusals ([`Unplaced::Bound`]).
pub async fn place_checked<S, R>(
    store: S,
    refs: R,
    remote: &Remote,
    source: &Source,
    placing: Placing,
) -> Result<Cloned, Unplaced>
where
    S: ObjectStore + Clone,
    R: RefStore + Clone,
{
    place_keyed(store, refs, remote, source, placing, None).await
}

/// [`place_checked`] with `key`, the source's (and the clone's) where
/// the source is encrypted, `None` where it is plain ([module
/// docs](self)). `remote` is the clone's place as its file `remote` will
/// name it: version 2, pinning `key`, where one is given.
pub async fn place_keyed<S, R>(
    store: S,
    refs: R,
    remote: &Remote,
    source: &Source,
    placing: Placing,
    key: Option<&Arc<LineageKey>>,
) -> Result<Cloned, Unplaced>
where
    S: ObjectStore + Clone,
    R: RefStore + Clone,
{
    // Before the first request: the refs store expects what the volume's
    // refs are (D-T16).
    crate::keyed::agree(&refs, remote)
        .map_err(|why| format!("the volume {} in object storage: {why}", remote.name))?;
    let named = format!("the volume {} in object storage", remote.name);
    let of = format!("the snapshot {} of {}", source.snapshot, source.name);
    if source.id == remote.id {
        return Err(format!(
            "{named} is the snapshot's own volume: a clone needs a name of its own"
        )
        .into());
    }
    unserved_or_deleted(&refs, remote.id, &named, delete::now_ms()).await?;
    let (commit, row) = match look(&refs, source.id, &source.snapshot).await {
        // Plain refs that cannot read the source's: where its `sb/0` is
        // an encrypted superblock, the clone was given no passphrase, and
        // says so (the review of #361, ruling (a)).
        Err(e) if key.is_none() && encrypted_source(&store, source.id).await => {
            return Err(format!(
                "{of}: the source is encrypted: give its passphrase (--passphrase-file, \
                 --passphrase-env, --passphrase-stdin or --recovery-key-file). Nothing was \
                 pinned or made ({e})"
            )
            .into())
        }
        Err(e) => return Err(format!("looking up {of}: {e}").into()),
        Ok(Seen::Absent) => return Err(format!("{of} is not published: there is no ref").into()),
        Ok(Seen::Unreadable { why, .. }) => {
            return Err(format!("{of} has a ref and no row of its own: {why:?}").into())
        }
        Ok(Seen::Snap { commit, row }) => (commit, row),
    };
    let manifest = checked_manifest(&store, source.id, &row, &of, key.map(|k| &**k)).await?;
    if manifest.is_empty() && !source.without_manifest {
        return Err(format!(
            "{of} was published with no ZFS manifest, from which no restore can be made; \
             --without-manifest clones it all the same, as best effort"
        )
        .into());
    }
    let read = |what: &str, e: &dyn std::fmt::Display| format!("reading the {what} of {of}: {e}");
    let block = store
        .get(&keys::superblock(source.id, 0), None)
        .await
        .map_err(|e| read("source's superblock", &e))?;
    let superblock = decoded_superblock(&block, source.id, key.map(|k| &**k))
        .map_err(|e| read("source's superblock", &e))?;
    let size = superblock.size;
    // A volume on this node is a whole number of MiB: a source of another
    // size is refused here, before anything is pinned or made (S1 of
    // #210's review), and not after the clone is in object storage.
    if size == 0 || size % (1 << 20) != 0 {
        return Err(format!(
            "{of} is of a volume of {size} bytes, not a whole number of MiB, and a volume on \
             this node is: nothing was pinned or made"
        )
        .into());
    }
    // The bound, where one is asked for, against the least for this size
    // (M3.8, step 1): here too, before anything is pinned or made.
    fit(source, size).map_err(Unplaced::Bound)?;
    let cloned = |placed, base| Cloned {
        placed,
        base,
        size,
        commit,
        row,
        manifest: manifest.clone(),
    };
    // A volume under the name is looked at before anything is pinned, so
    // that a name refused as another volume's leaves no pin behind.
    let head = refs
        .get(remote.id, "head")
        .await
        .map_err(|e| format!("reading the head of {named}: {e}"))?;
    if let Some(head) = head {
        found(
            &store, remote.id, &named, &head, size, source.id, commit, key,
        )
        .await
        .map_err(NotFound::said)?;
        match placing {
            Placing::MakeOrFind => pin(&refs, source, &row, (&remote.name, false), &of).await?,
            Placing::FindOnly => pinned(&refs, source, &remote.name, commit, &of).await?,
        }
        return Ok(cloned(Placed::Found, head.commit));
    }
    if placing == Placing::FindOnly {
        return Err(format!(
            "{named} is not there, where the record of this clone in the directory says it \
             was placed: it is in another endpoint or bucket, or was removed. Nothing was \
             pinned or made. Run the command with the endpoint and bucket of the run that wrote \
             the record, or clone into another directory"
        )
        .into());
    }
    // With no head, what a clone cut off before its head leaves under the
    // name (a superblock, a clone base) is looked at before the pin too:
    // one of another volume or snapshot is refused with nothing pinned
    // (D2 of #210's review). The engine's conditional writes stay the
    // guard against one written after this look; the refusals past the
    // pin below release it.
    vacant(
        &store,
        remote.id,
        &named,
        &superblock,
        (source.id, commit),
        key,
    )
    .await?;
    pin(&refs, source, &row, (&remote.name, true), &of).await?;
    let made = Engine::clone_volume_new(
        store.clone(),
        refs.clone(),
        remote.id,
        size,
        source.id,
        commit,
        engine_config(0, encryption_of(key)),
    )
    .await;
    // A refusal past the pin of a name that is not a clone of this
    // snapshot (of another size, not a clone, a clone of another volume
    // or snapshot): the pin is this attempt's alone and is released (D2
    // of #210's review). Where the name may be a clone of this snapshot
    // (served, or written since), the pin may be that clone's too, and is
    // kept: a stray pin keeps blocks, a released one could lose them.
    let another = |why: String| unpin_refused(&refs, source, &remote.name, &of, why);
    let head = match made {
        Ok(engine) => return Ok(cloned(Placed::Made, engine.head_commit_hash())),
        Err(EngineError::VolumeExists(why)) => {
            return Err(
                another(format!("{named}: {why}. The name is another volume's"))
                    .await
                    .into(),
            )
        }
        // Another clone of the name swapped its head in first: what it
        // made is looked at as any volume found under the name, its lease
        // row first.
        // A served one may be a clone of this snapshot, whose pin this is
        // too: its pin is kept.
        Err(EngineError::Conflict) => {
            unserved_or_deleted(&refs, remote.id, &named, delete::now_ms()).await?;
            refs.get(remote.id, "head")
                .await
                .map_err(|e| format!("reading the head of {named}: {e}"))?
                .ok_or_else(|| format!("making {named}: {}", EngineError::Conflict))?
        }
        Err(e) => return Err(format!("making {named}: {e}").into()),
    };
    match found(
        &store, remote.id, &named, &head, size, source.id, commit, key,
    )
    .await
    {
        Ok(()) => Ok(cloned(Placed::Found, head.commit)),
        Err(NotFound::Another(why)) => Err(another(why).await.into()),
        Err(NotFound::Written(why) | NotFound::Unread(why)) => Err(why.into()),
    }
}

/// Where the name `vol` (`named` in words) has no head: refuse it where
/// what is there is not what a clone of `source`'s commit `commit` writes
/// (`theirs`, the source's superblock, gives the size and shards), with
/// nothing written. A superblock of the clone's size and shards with no
/// clone base (a `create` cut off before its head) is taken, as the
/// engine takes it.
async fn vacant<S: ObjectStore>(
    store: &S,
    vol: VolumeId,
    named: &str,
    theirs: &Superblock,
    (source, commit): (VolumeId, CommitHash),
    lineage_key: Option<&Arc<LineageKey>>,
) -> Result<(), String> {
    let opened_with = lineage_key.map(|k| &**k);
    let read = |what: &'static str, e: &dyn std::fmt::Display| {
        format!("reading the {what} of {named}: {e}")
    };
    let other = |why: String| format!("{named} {why}. The name is another volume's");
    let key = keys::superblock(vol, 0);
    if store
        .exists(&key)
        .await
        .map_err(|e| read("superblock", &e))?
    {
        let block = store
            .get(&key, None)
            .await
            .map_err(|e| read("superblock", &e))?;
        let there =
            decoded_superblock(&block, vol, opened_with).map_err(|e| read("superblock", &e))?;
        if (there.vol_id, there.size, there.shard_bytes) != (vol, theirs.size, theirs.shard_bytes) {
            return Err(other(format!(
                "has no head and a superblock of {} bytes in shards of {}, not the \
                 snapshot's {} in shards of {}",
                there.size, there.shard_bytes, theirs.size, theirs.shard_bytes
            )));
        }
    }
    let key = keys::clone_base(vol);
    if store
        .exists(&key)
        .await
        .map_err(|e| read("clone base", &e))?
    {
        let base = store
            .get(&key, None)
            .await
            .map_err(|e| read("clone base", &e))?;
        let base = decoded_base(&base, vol, opened_with).map_err(|e| read("clone base", &e))?;
        if (base.base_vol, base.base_commit) != (source, commit) {
            return Err(other(
                "has no head and is begun as a clone of another volume or snapshot".into(),
            ));
        }
    }
    Ok(())
}

/// Refuse the name `vol` (`named` in words) where a daemon has served
/// it ([`unserved`]), unless what is under it was deleted. A deleted
/// clone leaves its lease row, let go by the delete under its own holder
/// ([`delete::HOLDER`]) at a newer epoch, so that the name's epochs only
/// grow and the daemon that served it is fenced:
///
/// - a lease of the delete is read by [`unserved`]: one it let go is no
///   serve, with a head or without (the name was cloned again since, and
///   is taken again: D1 of #233's review, a clone cut off after its head,
///   run again), and one not let go (a delete under way or cut off) is
///   refused, so that the delete is run to its end first;
/// - with no head, another holder's lease is refused only while it is
///   live (expires after `now_ms`): a daemon serves the name, or one
///   that served it was killed less than a lease's time ago;
/// - with a head, another holder's lease is refused: the volume under
///   the name has been served.
async fn unserved_or_deleted<R: RefStore>(
    refs: &R,
    vol: VolumeId,
    named: &str,
    now_ms: u64,
) -> Result<(), String> {
    let lease = refs
        .lease_get(vol)
        .await
        .map_err(|e| format!("reading the lease of {named}: {e}"))?;
    let Some(lease) = lease else {
        return Ok(());
    };
    if lease.holder == delete::HOLDER {
        return unserved(refs, vol, named).await;
    }
    let head = refs
        .get(vol, "head")
        .await
        .map_err(|e| format!("reading the head of {named}: {e}"))?;
    if head.is_some() {
        return unserved(refs, vol, named).await;
    }
    if lease.expires_at_ms > now_ms {
        return Err(format!(
            "{named} has no head and a live lease: it names {} at epoch {}, for {} ms more. \
             A daemon serves the name; nothing was pinned or made",
            lease.holder,
            lease.epoch,
            lease.expires_at_ms - now_ms
        ));
    }
    Ok(())
}

/// `why` the clone `name` of `source` is refused past its pin, the pin
/// released first; where the release fails, `why` says so too.
async fn unpin_refused<R: RefStore>(
    refs: &R,
    source: &Source,
    name: &str,
    of: &str,
    why: String,
) -> String {
    let ops = vec![
        RefOp::Unpin {
            name: snap_ref(&source.snapshot),
            holder: pin_holder(name),
        },
        RefOp::MetaDelete {
            key: pin_row_key(&source.snapshot, &pin_holder(name)),
        },
    ];
    match refs.transact(source.id, ops).await {
        Ok(TxnOutcome::Committed) => why,
        Ok(TxnOutcome::Conflict { .. }) => format!(
            "{why}. The pin {} on {of} could not be released (a conflict)",
            pin_holder(name)
        ),
        Err(e) => format!(
            "{why}. The pin {} on {of} could not be released: {e}",
            pin_holder(name)
        ),
    }
}

/// The manifest of `row`'s snapshot of `vol`, `of` in words, where its
/// length and BLAKE3 hash are the row's. With `key` (an encrypted
/// source) the object is the sealed `SZMN`, opened for `vol` and held to
/// the row ([`skynbd_format::open_zfs_manifest`]): its stored length
/// first, then the open, then the plaintext's hash; the plaintext is the
/// manifest.
async fn checked_manifest<S: ObjectStore>(
    store: &S,
    vol: VolumeId,
    row: &SnapRow,
    of: &str,
    key: Option<&LineageKey>,
) -> Result<Vec<u8>, String> {
    let manifest = store
        .get(&manifest_key(vol, row.snap), None)
        .await
        .map_err(|e| format!("reading the manifest of {of}: {e}"))?;
    if let Some(key) = key {
        return opened_manifest(&manifest, key, vol, row, of);
    }
    if manifest.len() != row.manifest_len as usize {
        return Err(format!(
            "the manifest of {of} holds {} bytes, and its row says {}: it is not the one the \
             publish wrote",
            manifest.len(),
            row.manifest_len
        ));
    }
    if *blake3::hash(&manifest).as_bytes() != row.manifest_hash {
        return Err(format!(
            "the manifest of {of} does not have the hash its row records: it is not the one the \
             publish wrote"
        ));
    }
    Ok(manifest.to_vec())
}

/// [`checked_manifest`] of an encrypted source: the `SZMN` `bytes`
/// opened under `key` for `vol` against `row` (plant P-D9: opened with no
/// look at the row).
fn opened_manifest(
    bytes: &[u8],
    key: &LineageKey,
    vol: VolumeId,
    row: &SnapRow,
    of: &str,
) -> Result<Vec<u8>, String> {
    use skynbd_format::FormatError;
    if plant::planted(plant::Plant::ManifestUnchecked) {
        let (header, sealed) = bytes.split_at(FRAME_LEN.min(bytes.len()));
        return key
            .open_object(
                skyzfs_crypt::ObjectKind::ZfsManifest,
                &skynbd_format::crypt_id(vol),
                header,
                sealed,
            )
            .map_err(|e| format!("the manifest of {of} does not open: {e}"));
    }
    match skynbd_format::open_zfs_manifest(bytes, key, vol, row.manifest_len, &row.manifest_hash) {
        Ok(manifest) => Ok(manifest),
        Err(FormatError::Length { got, .. }) => Err(format!(
            "the manifest of {of} holds {got} bytes sealed, and its row says {} bytes of \
             manifest ({} sealed): it is not the one the publish wrote",
            row.manifest_len,
            u64::from(row.manifest_len) + skynbd_format::SEALED_OVERHEAD as u64
        )),
        Err(FormatError::Mismatch { .. }) => Err(format!(
            "the manifest of {of} does not have the hash its row records: it is not the one the \
             publish wrote"
        )),
        Err(e) => Err(format!("the manifest of {of} does not open: {e}")),
    }
}

/// Whether the volume `vol`'s `sb/0` is an encrypted superblock: one
/// that parses as such, read without a key. `false` where storage gives
/// none or does not answer.
async fn encrypted_source<S: ObjectStore>(store: &S, vol: VolumeId) -> bool {
    match store.get(&keys::superblock(vol, 0), None).await {
        Ok(bytes) => UnverifiedSuperblock::parse(&bytes).is_ok(),
        Err(_) => false,
    }
}

/// The plain fields of the superblock `bytes` of `vol`: decoded, or with
/// `key` verified under it (no expectation: the key opened the source's
/// own `sb/0`).
fn decoded_superblock(
    bytes: &[u8],
    vol: VolumeId,
    key: Option<&LineageKey>,
) -> Result<Superblock, skynbd_format::FormatError> {
    match key {
        None => Superblock::decode(bytes),
        Some(key) => Ok(UnverifiedSuperblock::parse(bytes)?
            .verify(key, vol, None)?
            .plain()
            .clone()),
    }
}

/// The clone base `bytes` of the clone `vol`: decoded, or with `key`
/// opened for `vol`.
fn decoded_base(
    bytes: &[u8],
    vol: VolumeId,
    key: Option<&LineageKey>,
) -> Result<CloneBase, skynbd_format::FormatError> {
    match key {
        None => CloneBase::decode(bytes),
        Some(key) => CloneBase::open_sealed(bytes, key, vol),
    }
}

/// Pin `source`'s snapshot for the clone `name`, in one transaction with
/// a compare of its row against `row` and the pin's own row, which
/// records the commit pinned ([module docs](self), step 3). Then the
/// snapshot's ref is read again: where it no longer names the commit (a
/// retire, or a publish again, landed after the retire looked for pins)
/// the clone is refused, and the pin let go where `made` says that the
/// clone is to be made by this call (D1 of #210's review, the lead's
/// ruling). Where the volume was found as a clone of this snapshot
/// (`made` false) the pin may be that clone's, from the run that made
/// it, and is kept, as is the pin where the ref could not be read again
/// (a stray pin keeps blocks, a released one could lose them; the lead
/// confirmed this reading). Such a pin is released by a later run of
/// the same command that is refused past its pin, or by M3.7's delete
/// (the module's documentation, step 3).
async fn pin<R: RefStore>(
    refs: &R,
    source: &Source,
    row: &SnapRow,
    (name, made): (&str, bool),
    of: &str,
) -> Result<(), String> {
    let bytes = row.encode();
    let ops = vec![
        RefOp::MetaCas {
            key: snap_row_key(&source.snapshot),
            expected: Some(bytes.clone()),
            value: bytes,
        },
        RefOp::Pin {
            name: snap_ref(&source.snapshot),
            holder: pin_holder(name),
        },
        RefOp::MetaPut {
            key: pin_row_key(&source.snapshot, &pin_holder(name)),
            value: encode_pin_row(&row.commit),
        },
    ];
    match refs.transact(source.id, ops).await {
        Ok(TxnOutcome::Committed) => {}
        Ok(TxnOutcome::Conflict { .. }) => {
            return Err(format!(
                "{of} was withdrawn or published again while it was being cloned: nothing was \
                 pinned or made"
            ))
        }
        Err(e) => return Err(format!("pinning {of}: {e}")),
    }
    let moved = match refs.get(source.id, &snap_ref(&source.snapshot)).await {
        Err(e) => {
            return Err(format!(
                "reading {of} again after its pin: {e}. Nothing was made; the pin {} is kept",
                pin_holder(name)
            ))
        }
        Ok(Some(value)) if value.commit == row.commit => return Ok(()),
        Ok(Some(_)) => format!("{of} was published again at another commit as it was pinned"),
        Ok(None) => format!("{of} was retired as it was pinned"),
    };
    if made {
        Err(unpin_refused(refs, source, name, of, format!("{moved}: nothing was made")).await)
    } else {
        Err(format!(
            "{moved}. The pin {} is kept: the clone found under the name may hold it",
            pin_holder(name)
        ))
    }
}

/// Refused unless the snapshot `of` (`source`'s) holds the pin of the
/// clone `name` for `commit`, the commit it is published at: what
/// [`Placing::FindOnly`] asks of a clone found, in place of taking the
/// pin. The pin holds `commit` by the retire's own rule
/// (`skyzfs_upload::Remote::retire`): unless its row records another
/// commit, a row that cannot be decoded included. A pin whose row
/// records another commit was taken on the name as published before,
/// and a retire of `commit` does not count it, so the clone is refused
/// and the pin left as it is (#221's review at 48d06c9). Nothing here
/// changes a pin.
async fn pinned<R: RefStore>(
    refs: &R,
    source: &Source,
    name: &str,
    commit: CommitHash,
    of: &str,
) -> Result<(), String> {
    let holder = pin_holder(name);
    let pins = refs
        .pins(source.id, &snap_ref(&source.snapshot))
        .await
        .map_err(|e| format!("reading the pins of {of}: {e}"))?;
    if !pins.contains(&holder) {
        return Err(format!(
            "{of} holds no pin {holder}, which the run that wrote the record of this clone in \
             the directory took, and this run takes none. Nothing was pinned or made. {AGAIN}"
        ));
    }
    let row = refs
        .meta_get(source.id, &pin_row_key(&source.snapshot, &holder))
        .await
        .map_err(|e| format!("reading the row of the pin {holder} of {of}: {e}"))?;
    match row.as_deref().and_then(decode_pin_row) {
        Some(pinned) if pinned != commit => Err(format!(
            "the pin {holder} of {of} was taken on the commit {}, and {of} is published at \
             {} now: the pin does not hold it, and this run takes none. Nothing was pinned or \
             made; the pin is kept. {AGAIN}",
            hex(&pinned),
            hex(&commit)
        )),
        _ => Ok(()),
    }
}

/// What a [`Placing::FindOnly`] refused for its pin says to do (#221's
/// review at 48d06c9, S3): the same clone into another directory finds
/// the clone and pins the snapshot for it again ([`Placing::MakeOrFind`])
/// and takes it there. It does not say to come back to this directory
/// after that, which would leave two volumes on this node of one clone
/// in object storage.
const AGAIN: &str = "The same clone into another directory pins it again and takes it there";

/// `bytes` in lowercase hex digits.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Why [`found`] does not take a volume, in words.
#[derive(Debug)]
enum NotFound {
    /// It is another volume's, and not a clone of the snapshot: of
    /// another size, not a clone, or a clone of another volume or
    /// snapshot.
    Another(String),
    /// It is another volume's, but may be a clone of the snapshot written
    /// since it was made.
    Written(String),
    /// What it is could not be read.
    Unread(String),
}

impl NotFound {
    fn said(self) -> String {
        match self {
            NotFound::Another(why) | NotFound::Written(why) | NotFound::Unread(why) => why,
        }
    }
}

/// Whether `vol` (`named` in words), whose head is `head`, is as a clone
/// of `size` bytes of `source`'s commit `commit` leaves it; else why it
/// is another volume's, or could not be read.
#[allow(clippy::too_many_arguments)]
async fn found<S: ObjectStore>(
    store: &S,
    vol: VolumeId,
    named: &str,
    head: &RefValue,
    size: u64,
    source: VolumeId,
    commit: CommitHash,
    key: Option<&Arc<LineageKey>>,
) -> Result<(), NotFound> {
    let key = key.map(|k| &**k);
    let read = |what: &'static str, e: &dyn std::fmt::Display| {
        NotFound::Unread(format!("reading the {what} of {named}: {e}"))
    };
    let other =
        |why: String| NotFound::Another(format!("{named} {why}. The name is another volume's"));
    let block = store
        .get(&keys::superblock(vol, 0), None)
        .await
        .map_err(|e| read("superblock", &e))?;
    let superblock = decoded_superblock(&block, vol, key).map_err(|e| read("superblock", &e))?;
    if superblock.size != size {
        return Err(other(format!(
            "holds {} bytes, not the snapshot's {size}",
            superblock.size
        )));
    }
    if !store
        .exists(&keys::clone_base(vol))
        .await
        .map_err(|e| read("clone base", &e))?
    {
        return Err(other("is not a clone".into()));
    }
    let base = store
        .get(&keys::clone_base(vol), None)
        .await
        .map_err(|e| read("clone base", &e))?;
    let base = decoded_base(&base, vol, key).map_err(|e| read("clone base", &e))?;
    if (base.base_vol, base.base_commit) != (source, commit) {
        return Err(other("is a clone of another volume or snapshot".into()));
    }
    let object = store
        .get(&keys::commit(vol, &head.commit), None)
        .await
        .map_err(|e| read("head commit", &e))?;
    let head_commit = Commit::decode(&object).map_err(|e| read("head commit", &e))?;
    let object = store
        .get(&keys::commit(source, &commit), None)
        .await
        .map_err(|e| NotFound::Unread(format!("reading the snapshot's commit: {e}")))?;
    let snapshot = Commit::decode(&object)
        .map_err(|e| NotFound::Unread(format!("reading the snapshot's commit: {e}")))?;
    if !as_cloned(&head_commit, vol, &snapshot) {
        return Err(NotFound::Written(format!(
            "{named} holds data: its head is not the first commit a clone makes. The name is \
             another volume's"
        )));
    }
    Ok(())
}

/// Whether `commit` is the first commit a clone of `snapshot` makes for
/// `vol`, the time it was made aside: no parent, segment or group, no
/// flush, written under no lease, an import, and the snapshot's shard
/// index.
fn as_cloned(commit: &Commit, vol: VolumeId, snapshot: &Commit) -> bool {
    commit.vol_id == vol
        && commit.parent.is_none()
        && commit.segments.is_empty()
        && commit.group.is_none()
        && commit.flush_seq == 0
        && commit.epoch == 0
        && commit.kind == CommitKind::Import
        && commit.shard_index == snapshot.shard_index
}

/// The pool's labels as read at a clone's base: each label's offset
/// on the volume and its bytes.
pub type Labels = Vec<(u64, Vec<u8>)>;

/// The pool's four labels (`skyzfs_uberblock::Labels`) in the clone
/// `id` at its first commit `cloned.base`: what `skyzfsd clone` gives
/// the volume on this node as present before its first serve (M3 notes
/// N2 row 2), read through the engine's read path, which checks every
/// commit and tree node against its hash. None for a volume too small to
/// hold four labels.
pub async fn labels<S, R>(
    store: S,
    refs: R,
    id: VolumeId,
    cloned: &Cloned,
) -> Result<Labels, String>
where
    S: ObjectStore + Clone,
    R: RefStore + Clone,
{
    labels_keyed(store, refs, id, cloned, None).await
}

/// [`labels`] of a clone of an encrypted source, read with `key`.
pub async fn labels_keyed<S, R>(
    store: S,
    refs: R,
    id: VolumeId,
    cloned: &Cloned,
    key: Option<&Arc<LineageKey>>,
) -> Result<Labels, String>
where
    S: ObjectStore + Clone,
    R: RefStore + Clone,
{
    use skyzfs_uberblock::{Labels, LABELS, LABEL_SIZE};
    let engine = Engine::open_at_commit(
        store,
        refs,
        id,
        cloned.base,
        engine_config(0, encryption_of(key)),
    )
    .await
    .map_err(|e| format!("opening the clone at its first commit: {e}"))?;
    let labels = Labels::for_size(cloned.size);
    let mut read = Vec::with_capacity(LABELS);
    for label in 0..LABELS {
        if let Some(at) = labels.label_offset(label) {
            let data = engine
                .read(at, LABEL_SIZE)
                .await
                .map_err(|e| format!("reading the pool's label {label} at {at}: {e}"))?;
            read.push((at, data));
        }
    }
    Ok(read)
}

/// Why [`place_within`] gave no clone, in words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotCloned {
    /// Before the clone was in object storage, or with its place
    /// refused: nothing of it is there that the same command needs.
    Refused(String),
    /// After [`place`] made or found the clone in object storage, pinned
    /// (its labels could not be read, or the limit ran out): the same
    /// command takes it again (S2 of #210's review).
    Placed(String),
    /// The bound asked for is under the least for the snapshot's size
    /// ([`Unplaced::Bound`]): refused before anything was pinned or made,
    /// in the design note's words. `skyzfsd clone` exits 2.
    Bound(String),
}

/// [`place`] and then [`labels`] in the bucket `remote` names, within
/// [`PLACE_LIMIT`](crate::upload::PLACE_LIMIT): what `skyzfsd clone`
/// calls. The labels are 1 MiB at most, read in the same limit. Where
/// the limit runs out once the place is done, the error is
/// [`NotCloned::Placed`] (`not_cloned`). `kill_at` is `--kill-at`
/// (test hooks only): a step of the place is killed at as it lands
/// (`kill`).
pub fn place_within(
    remote: &Remote,
    source: &Source,
    placing: Placing,
    key: Option<Arc<LineageKey>>,
    kill_at: Option<Step>,
) -> Result<PlacedClone, NotCloned> {
    let holder = pin_holder(&remote.name);
    within_placing(crate::upload::PLACE_LIMIT, &holder, |placed| async move {
        let (objects, refs) = crate::upload::connect(remote, key.clone()).await;
        let (read_objects, read_refs) = (Arc::clone(&objects), Arc::clone(&refs));
        let key = key.as_ref();
        let placing = (remote, source, placing);
        #[cfg(all(target_os = "linux", feature = "test-hooks"))]
        let done = match kill_at {
            Some(step) => {
                let die = kill::sigkill();
                let objects = std::sync::Arc::new(kill::StepStore::new(
                    objects,
                    remote.id,
                    step,
                    die.clone(),
                ));
                let refs = std::sync::Arc::new(kill::StepRefs::new(
                    refs,
                    remote.id,
                    &remote.name,
                    step,
                    die,
                ));
                place_and_label_keyed(objects, refs, placing, key, &placed).await
            }
            None => place_and_label_keyed(objects, refs, placing, key, &placed).await,
        };
        #[cfg(not(all(target_os = "linux", feature = "test-hooks")))]
        let done = {
            let _ = kill_at;
            place_and_label_keyed(objects, refs, placing, key, &placed).await
        };
        with_sealed(done, &read_objects, &read_refs, remote, key).await
    })
    // A bound under the least is refused before the pin, and told apart
    // from the other refusals: the command exits 2 on it.
    .and_then(|done| done.map_err(NotCloned::Bound))
}

/// `work` within `limit`, told where to mark that the place is done, and
/// its failure in words for the pin `holder` ([`not_cloned`]): how far
/// [`place_within`]'s work went is kept here, apart from the work, so
/// that its tests can give the work (S13 of #210's review).
fn within_placing<T, F, Fut>(
    limit: std::time::Duration,
    holder: &str,
    work: F,
) -> Result<T, NotCloned>
where
    F: FnOnce(std::sync::Arc<std::sync::atomic::AtomicBool>) -> Fut,
    Fut: std::future::Future<Output = Result<T, String>>,
{
    use std::sync::atomic::Ordering::Relaxed;
    let reached = Reached::default();
    let done = crate::upload::within(limit, async {
        reached.begun.store(true, Relaxed);
        let done = work(std::sync::Arc::clone(&reached.placed)).await;
        reached.ended.store(true, Relaxed);
        done
    });
    done.map_err(|why| not_cloned(why, &reached, holder))
}

/// How far [`place_within`]'s work went: begun, the place done
/// ([`place`] made or found the clone), and run to its end rather than
/// cut off by the limit.
#[derive(Debug, Default)]
struct Reached {
    begun: std::sync::atomic::AtomicBool,
    placed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ended: std::sync::atomic::AtomicBool,
}

/// Why [`place_within`] gave no clone, from its failure `why` and how far
/// it had `reached` (S2 and N4 of #210's review). Past the place, the
/// clone is in object storage, pinned: [`NotCloned::Placed`]. Cut off by
/// the limit before that, the pin `holder` may have landed, and perhaps
/// the clone's first objects with it: the refusal says so (S6), since
/// the same command takes them up again. Otherwise the place refused, or
/// the work never began, and what is there is as the refusal says.
fn not_cloned(why: String, reached: &Reached, holder: &str) -> NotCloned {
    use std::sync::atomic::Ordering::Relaxed;
    if reached.placed.load(Relaxed) {
        NotCloned::Placed(why)
    } else if reached.begun.load(Relaxed) && !reached.ended.load(Relaxed) {
        NotCloned::Refused(format!(
            "{why}, before the clone was made or found there: the pin {holder} on the snapshot \
             may be kept in object storage, and the same command takes it up again"
        ))
    } else {
        NotCloned::Refused(why)
    }
}

/// [`place_checked`], then [`labels`]; `placed` is set once the place is
/// done. A bound under the least is the inner error, in the design
/// note's words ([`Unplaced::Bound`]).
#[cfg(test)]
async fn place_and_label<S, R>(
    objects: S,
    refs: R,
    placing: (&Remote, &Source, Placing),
    placed: &std::sync::atomic::AtomicBool,
) -> Result<Result<(Cloned, Labels), String>, String>
where
    S: ObjectStore + Clone,
    R: RefStore + Clone,
{
    place_and_label_keyed(objects, refs, placing, None, placed).await
}

/// [`place_and_label`] with `key` ([`place_keyed`]).
async fn place_and_label_keyed<S, R>(
    objects: S,
    refs: R,
    (remote, source, placing): (&Remote, &Source, Placing),
    key: Option<&Arc<LineageKey>>,
    placed: &std::sync::atomic::AtomicBool,
) -> Result<Result<(Cloned, Labels), String>, String>
where
    S: ObjectStore + Clone,
    R: RefStore + Clone,
{
    let made = place_keyed(objects.clone(), refs.clone(), remote, source, placing, key).await;
    let cloned = match made {
        Ok(cloned) => cloned,
        Err(Unplaced::Bound(words)) => return Ok(Err(words)),
        Err(Unplaced::Refused(why)) => return Err(why),
    };
    placed.store(true, std::sync::atomic::Ordering::Relaxed);
    let labels = labels_keyed(objects, refs, remote.id, &cloned, key).await?;
    Ok(Ok((cloned, labels)))
}

/// What [`place_within`] gives: the clone, its labels, and for a clone
/// of an encrypted source what the command writes beside `remote`.
pub type PlacedClone = (Cloned, Labels, Option<SealedClone>);

/// What a clone of an encrypted source writes beside `remote` version 2
/// in its directory (the daemon plan's §1.8): its own `sb/0`, read back
/// and verified, as `sb.copy`; and the mark of its refs version as read
/// after the place, as `refs.mark`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedClone {
    /// The clone's `sb/0`, verified under the key for the clone.
    pub superblock: Vec<u8>,
    /// The mark of the clone's refs version.
    pub mark: MarkFile,
}

/// [`SealedClone`] of the clone `remote`, read through `objects` and
/// `refs` under `key`, the clone's expectation that of `remote`.
pub async fn sealed_clone<S: ObjectStore>(
    objects: &S,
    refs: &ObjectRefStore<S>,
    remote: &Remote,
    key: &LineageKey,
) -> Result<SealedClone, String> {
    let named = format!("the clone {} in object storage", remote.name);
    let bytes = objects
        .get(&keys::superblock(remote.id, 0), None)
        .await
        .map_err(|e| format!("reading the superblock of {named}: {e}"))?;
    let expect = remote.encryption.as_ref().map(|e| &e.expect);
    let verified = UnverifiedSuperblock::parse(&bytes)
        .and_then(|parsed| parsed.verify(key, remote.id, expect))
        .map_err(|e| format!("the superblock of {named}: {e}"))?;
    let mark = crate::upload::marked(refs, remote, key).await?;
    Ok(SealedClone {
        superblock: verified.bytes().to_vec(),
        mark,
    })
}

/// `done`, a place and its labels, with [`SealedClone`] where `key` is
/// given; a failure to read it is one past the place
/// ([`NotCloned::Placed`]: the same command takes the clone again).
async fn with_sealed<S: ObjectStore>(
    done: Result<Result<(Cloned, Labels), String>, String>,
    objects: &S,
    refs: &ObjectRefStore<S>,
    remote: &Remote,
    key: Option<&Arc<LineageKey>>,
) -> Result<Result<PlacedClone, String>, String> {
    let (cloned, labels) = match done? {
        Ok(done) => done,
        Err(bound) => return Ok(Err(bound)),
    };
    let sealed = match key {
        None => None,
        Some(key) => Some(sealed_clone(objects, refs, remote, key).await?),
    };
    Ok(Ok((cloned, labels, sealed)))
}

/// The plants of this module (the daemon plan's §5.2): `false` outside
/// the tests.
pub(crate) mod plant {
    /// A defect a test plants.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Plant {
        /// P-D9 `manifest-unchecked`: `clone` takes an opened `SZMN`
        /// without its row's length and hash. Caught by D-T18.
        ManifestUnchecked,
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

#[cfg(test)]
mod delete_tests;
#[cfg(test)]
mod sealed_tests;
#[cfg(test)]
mod tests;
