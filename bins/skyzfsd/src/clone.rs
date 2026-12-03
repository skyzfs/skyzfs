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
//!    another volume's is refused before anything is pinned. Then the
//!    snapshot's ref is pinned for the clone, holder `clone:<name>`
//!    (the engine's `clone_volume` asks its caller for the pin, M3 notes
//!    N1), so that the source's collection keeps what the clone reads.
//!    The pin is one transaction with a compare of the snapshot's row
//!    against the row read in step 1: where the snapshot was withdrawn or
//!    published again in between, nothing is pinned and the clone is
//!    refused. The pin is not taken away by anything in this version
//!    (deleting a clone is later).
//! 4. Where there is no volume under the name, it is made with [`Engine::clone_volume_new`], whose
//!    superblock and clone base are conditional writes: its first commit
//!    is the snapshot's shard index, of no group and with no row, and is
//!    the base of the volume made on this node (M3 notes, the amendments'
//!    B4: not the source's commit, or the first upload would find head
//!    moved). Its size is the source's.
//!
//! A name whose volume is there already is taken only where it is as a
//! clone of this snapshot leaves it ([`Placed::Found`]): never served
//! (no lease row), a superblock of the source's size, a clone base that
//! names the source and the snapshot's commit, and head the first commit
//! a clone makes, with the snapshot's shard index. So a clone cut off
//! after its head and before the volume on this node was made is made
//! again with the same command; anything else under the name is another
//! volume's, and is refused with nothing written.
//!
//! Whether the snapshot's cut opened as itself (M3 notes N5(d)) needs no
//! check here: a publish is carried only by a cut that opened as itself
//! (`skyzfs_upload::publish::Request::carried_by`), so every snapshot a
//! clone can find did.

use skynbd_engine::{keys, Engine, EngineError};
use skynbd_format::{CloneBase, Codec as _, Commit, CommitKind, Superblock};
use skynbd_refs::{RefOp, RefStore, RefValue, TxnOutcome};
use skynbd_store::ObjectStore;
use skynbd_types::{CommitHash, VolumeId};
use skyzfs_upload::look::{look, Seen};
use skyzfs_upload::publish::{manifest_key, snap_ref, snap_row_key, SnapRow};

use crate::remote::Remote;
use crate::upload::{engine_config, unserved, Placed};

pub mod record;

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

/// Make the volume of `remote` as a clone of `source` in `store` and
/// `refs`, or take it where a clone of it left it: see the module's
/// documentation. The error says why it is refused.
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
    let named = format!("the volume {} in object storage", remote.name);
    let of = format!("the snapshot {} of {}", source.snapshot, source.name);
    if source.id == remote.id {
        return Err(format!(
            "{named} is the snapshot's own volume: a clone needs a name of its own"
        ));
    }
    unserved(&refs, remote.id, &named).await?;
    let (commit, row) = match look(&refs, source.id, &source.snapshot).await {
        Err(e) => return Err(format!("looking up {of}: {e}")),
        Ok(Seen::Absent) => return Err(format!("{of} is not published: there is no ref")),
        Ok(Seen::Unreadable { why, .. }) => {
            return Err(format!("{of} has a ref and no row of its own: {why:?}"))
        }
        Ok(Seen::Snap { commit, row }) => (commit, row),
    };
    let manifest = checked_manifest(&store, source.id, &row, &of).await?;
    if manifest.is_empty() && !source.without_manifest {
        return Err(format!(
            "{of} was published with no ZFS manifest, from which no restore can be made; \
             --without-manifest clones it all the same, as best effort"
        ));
    }
    let read = |what: &str, e: &dyn std::fmt::Display| format!("reading the {what} of {of}: {e}");
    let block = store
        .get(&keys::superblock(source.id, 0), None)
        .await
        .map_err(|e| read("source's superblock", &e))?;
    let size = Superblock::decode(&block)
        .map_err(|e| read("source's superblock", &e))?
        .size;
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
        found(&store, remote.id, &named, &head, size, source.id, commit).await?;
        pin(&refs, source, &row, &remote.name, &of).await?;
        return Ok(cloned(Placed::Found, head.commit));
    }
    pin(&refs, source, &row, &remote.name, &of).await?;
    let made = Engine::clone_volume_new(
        store.clone(),
        refs.clone(),
        remote.id,
        size,
        source.id,
        commit,
        engine_config(0),
    )
    .await;
    let head = match made {
        Ok(engine) => return Ok(cloned(Placed::Made, engine.head_commit_hash())),
        Err(EngineError::VolumeExists(why)) => {
            return Err(format!("{named}: {why}. The name is another volume's"))
        }
        // Another clone of the name swapped its head in first: what it
        // made is looked at as any volume found under the name, its lease
        // row first.
        Err(EngineError::Conflict) => {
            unserved(&refs, remote.id, &named).await?;
            refs.get(remote.id, "head")
                .await
                .map_err(|e| format!("reading the head of {named}: {e}"))?
                .ok_or_else(|| format!("making {named}: {}", EngineError::Conflict))?
        }
        Err(e) => return Err(format!("making {named}: {e}")),
    };
    found(&store, remote.id, &named, &head, size, source.id, commit).await?;
    Ok(cloned(Placed::Found, head.commit))
}

/// The manifest of `row`'s snapshot of `vol`, `of` in words, where its
/// length and BLAKE3 hash are the row's.
async fn checked_manifest<S: ObjectStore>(
    store: &S,
    vol: VolumeId,
    row: &SnapRow,
    of: &str,
) -> Result<Vec<u8>, String> {
    let manifest = store
        .get(&manifest_key(vol, row.snap), None)
        .await
        .map_err(|e| format!("reading the manifest of {of}: {e}"))?;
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

/// Pin `source`'s snapshot for the clone `name`, in one transaction with
/// a compare of its row against `row` ([module docs](self), step 3).
async fn pin<R: RefStore>(
    refs: &R,
    source: &Source,
    row: &SnapRow,
    name: &str,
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
    ];
    match refs.transact(source.id, ops).await {
        Ok(TxnOutcome::Committed) => Ok(()),
        Ok(TxnOutcome::Conflict { .. }) => Err(format!(
            "{of} was withdrawn or published again while it was being cloned: nothing was \
             pinned or made"
        )),
        Err(e) => Err(format!("pinning {of}: {e}")),
    }
}

/// Whether `vol` (`named` in words), whose head is `head`, is as a clone
/// of `size` bytes of `source`'s commit `commit` leaves it; else why it
/// is another volume's.
async fn found<S: ObjectStore>(
    store: &S,
    vol: VolumeId,
    named: &str,
    head: &RefValue,
    size: u64,
    source: VolumeId,
    commit: CommitHash,
) -> Result<(), String> {
    let read = |what: &'static str, e: &dyn std::fmt::Display| {
        format!("reading the {what} of {named}: {e}")
    };
    let other = |why: String| format!("{named} {why}. The name is another volume's");
    let block = store
        .get(&keys::superblock(vol, 0), None)
        .await
        .map_err(|e| read("superblock", &e))?;
    let superblock = Superblock::decode(&block).map_err(|e| read("superblock", &e))?;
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
    let base = CloneBase::decode(&base).map_err(|e| read("clone base", &e))?;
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
        .map_err(|e| format!("reading the snapshot's commit: {e}"))?;
    let snapshot =
        Commit::decode(&object).map_err(|e| format!("reading the snapshot's commit: {e}"))?;
    if !as_cloned(&head_commit, vol, &snapshot) {
        return Err(other(
            "holds data: its head is not the first commit a clone makes".into(),
        ));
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
    use skyzfs_uberblock::{Labels, LABELS, LABEL_SIZE};
    let engine = Engine::open_at_commit(store, refs, id, cloned.base, engine_config(0))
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

/// [`place`] and then [`labels`] in the bucket `remote` names, within
/// [`PLACE_LIMIT`](crate::upload::PLACE_LIMIT): what `skyzfsd clone`
/// calls. The labels are 1 MiB at most, read in the same limit.
pub fn place_within(remote: &Remote, source: &Source) -> Result<(Cloned, Labels), String> {
    crate::upload::within(crate::upload::PLACE_LIMIT, async {
        let (objects, refs) = crate::upload::connect(remote).await;
        let cloned = place(objects.clone(), refs.clone(), remote, source).await?;
        let labels = labels(objects, refs, remote.id, &cloned).await?;
        Ok((cloned, labels))
    })
}

#[cfg(test)]
mod tests;
