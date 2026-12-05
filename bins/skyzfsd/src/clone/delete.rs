//! `skyzfsd delete --clone`: the delete of a clone in object storage
//! (M3.5b, before M3.7; the lead's ruling on M3.5b's plan, Q1, and M3
//! notes L4).
//!
//! A clone in the bucket is its head, the row of its last upload
//! (`skyzfs/cut`, [`skyzfs_upload::ROW_KEY`]), its superblock and its
//! clone base, its commits and segments, its lease row where it was
//! served, and the pin `clone:<name>` on a snapshot of its source with
//! that pin's row ([`super::pin_holder`], `skyzfs_upload::publish::pin_row_key`).
//! The delete takes away the head with the row, the clone base, the
//! superblock and every pin `clone:<name>` on the source with its row,
//! in that order ([`delete`]). Its commits and segments are left in the
//! bucket: nothing in this version removes them (left to retention, M3
//! notes L4). The lease row is kept, released or run out as it was, so
//! that the epochs of the name only grow: a daemon that serves the name
//! again takes the lease at a newer epoch, and one that served the
//! deleted clone is fenced. `skyzfsd clone` takes a name that has no
//! head and a lease that is not live (`super::unserved_or_deleted`), so
//! the name can be cloned again.
//!
//! # The order, and a delete cut off
//!
//! The head goes first, in one transaction with the row: once it lands,
//! no engine opens the clone, and an upload of the clone's daemon is
//! refused (its swap compares the head). The clone base and the
//! superblock go next, then the pins. So until the clone's last object
//! is gone, its pin on the source is kept, and the source keeps the
//! blocks the clone reads: a delete cut off at any point leaves at
//! worst a pin without a clone, which keeps blocks and loses none (M3
//! notes L4: a name under which only a stray pin remains is accepted).
//! The same command run again finds what is left and takes it away, and
//! run on a name with nothing left it says so and exits 0: it is safe
//! to run twice (the lead's addition to M3.5b's plan). The test hook
//! `--kill-at` ([`DeleteStep`]) kills the daemon right after each step
//! lands.
//!
//! # What is refused, with nothing deleted
//!
//! - A clone whose lease is live: a daemon serves it now, or did until
//!   it was killed less than a lease's time ago ([`NotDeleted::InUse`]).
//!   A released lease, or one run out, is not in the way.
//! - A volume under the name that is not a clone of the source named:
//!   a head with no clone base (a volume `create` made), a clone base
//!   that names another volume, or, with no head, a superblock with no
//!   clone base and no pin of the name's on the source (a `create` cut
//!   off; a clone writes its pin before its superblock, and this delete
//!   lets its pins go after its superblock).
//! - A clone with refs other than its head or meta rows other than the
//!   row of its last upload: snapshots of the clone published (whose
//!   own clones would read through them), or rows this version does not
//!   know. The conservative reading where the design is silent: the
//!   delete takes away only what it knows a clone has.
//!
//! The pins are found two ways, so that a pin and its row, written in
//! one transaction and so always together, are both found where either
//! is: by the source's pin rows (`skyzfs/pin/<snapshot>/clone:<name>`)
//! and by the pins on each of the source's refs `snap/*`. A pin on a ref
//! the source no longer has and with no row is not found: no command of
//! this version leaves one (a retire is refused while a pin holds the
//! snapshot, and a pin's row goes with it).
//!
//! A delete and another command on the same name at the same time
//! (a `clone`, a `serve`) are not guarded against beyond the head's
//! compare: the operator runs one command on a name at a time.

use std::collections::BTreeSet;

use skynbd_engine::keys;
use skynbd_format::{CloneBase, Codec as _};
use skynbd_refs::{RefOp, RefStore, TxnOutcome};
use skynbd_store::ObjectStore;
use skynbd_types::VolumeId;
use skyzfs_upload::publish::{pin_row_key, snap_ref, PIN_ROW_PREFIX};

use super::pin_holder;
use crate::remote::Remote;

/// A step of the delete, as `--kill-at` takes it (test hooks only):
/// right after it lands, the daemon kills itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteStep {
    /// The head and the row of the last upload are gone.
    Head,
    /// The clone base is gone.
    CloneBase,
    /// The superblock is gone.
    Superblock,
    /// The pins on the source and their rows are gone.
    Pins,
}

impl DeleteStep {
    /// Every step, in the order the delete takes them.
    pub const ALL: [DeleteStep; 4] = [
        DeleteStep::Head,
        DeleteStep::CloneBase,
        DeleteStep::Superblock,
        DeleteStep::Pins,
    ];

    /// Its name, as `--kill-at` takes it and the kill's line says it.
    pub fn name(self) -> &'static str {
        match self {
            DeleteStep::Head => "head",
            DeleteStep::CloneBase => "clone-base",
            DeleteStep::Superblock => "superblock",
            DeleteStep::Pins => "pins",
        }
    }

    /// The step named `name`.
    pub fn named(name: &str) -> Option<DeleteStep> {
        DeleteStep::ALL.into_iter().find(|step| step.name() == name)
    }
}

/// What [`delete`] took away.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Deleted {
    /// The head, with the row of the last upload where there was one.
    pub head: bool,
    /// The row of the last upload.
    pub row: bool,
    /// The clone base.
    pub clone_base: bool,
    /// The superblock.
    pub superblock: bool,
    /// The snapshots of the source whose pin `clone:<name>` was let go,
    /// with its row, in the order of their names.
    pub pins: Vec<String>,
}

impl Deleted {
    /// Nothing was there to take away.
    pub fn nothing(&self) -> bool {
        *self == Deleted::default()
    }

    /// What was taken away, in words: "its head, ..., and its pins on
    /// the snapshots a, b of SOURCE".
    pub fn said(&self, source: &str) -> String {
        let mut parts = Vec::new();
        if self.head {
            parts.push("its head".to_owned());
        }
        if self.row {
            parts.push("the row of its last upload".to_owned());
        }
        if self.clone_base {
            parts.push("its clone base".to_owned());
        }
        if self.superblock {
            parts.push("its superblock".to_owned());
        }
        match self.pins.as_slice() {
            [] => {}
            [one] => parts.push(format!("its pin on the snapshot {one} of {source}")),
            more => parts.push(format!(
                "its pins on the snapshots {} of {source}",
                more.join(", ")
            )),
        }
        match parts.as_slice() {
            [] => "nothing".to_owned(),
            [one] => one.clone(),
            [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
        }
    }
}

/// Why [`delete`] did not delete the clone, or not all of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotDeleted {
    /// Its lease is live: a daemon serves it. Nothing was deleted.
    InUse(String),
    /// The name is not a clone of the source, or holds what this
    /// version does not delete. Nothing was deleted.
    Refused(String),
    /// Object storage failed or did not answer. The words say what was
    /// deleted before; the same command takes up the rest.
    Failed(String),
}

/// Delete the clone `remote` of the volume `source` (its name in the
/// bucket) in `store` and `refs`, `now_ms` the time (Unix milliseconds)
/// that a lease is judged against: see the module's documentation.
/// `reached` is told of each step once it lands (`--kill-at`).
pub async fn delete<S, R>(
    store: &S,
    refs: &R,
    remote: &Remote,
    source: &str,
    now_ms: u64,
    reached: &dyn Fn(DeleteStep),
) -> Result<Deleted, NotDeleted>
where
    S: ObjectStore,
    R: RefStore,
{
    let named = format!("the clone {} of {source}", remote.name);
    let source_id = crate::remote::volume_id(source);
    let vol = remote.id;
    if source_id == vol {
        return Err(NotDeleted::Refused(format!(
            "{named}: a volume is not a clone of itself. Nothing was deleted"
        )));
    }
    let failed = |what: &str, e: &dyn std::fmt::Display| {
        NotDeleted::Failed(format!("{named}: reading {what}: {e}. Nothing was deleted"))
    };
    let refused = |why: String| NotDeleted::Refused(format!("{named}: {why}. Nothing was deleted"));

    if let Some(lease) = refs
        .lease_get(vol)
        .await
        .map_err(|e| failed("its lease", &e))?
    {
        if lease.expires_at_ms > now_ms {
            return Err(NotDeleted::InUse(format!(
                "{named} is served: its lease names {} at epoch {}, live for {} ms more. \
                 Stop its daemon first (a daemon killed lets the lease run out). Nothing was \
                 deleted",
                lease.holder,
                lease.epoch,
                lease.expires_at_ms - now_ms
            )));
        }
    }
    let others: Vec<String> = refs
        .list(vol)
        .await
        .map_err(|e| failed("its refs", &e))?
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| name != "head")
        .collect();
    if !others.is_empty() {
        return Err(refused(format!(
            "it has refs other than its head ({}): snapshots of the clone were published, and \
             this version deletes no clone of which they were",
            others.join(", ")
        )));
    }
    let rows = refs
        .meta_list(vol, "")
        .await
        .map_err(|e| failed("its rows", &e))?;
    let unknown: Vec<&str> = rows
        .iter()
        .map(|(key, _)| key.as_str())
        .filter(|key| *key != skyzfs_upload::ROW_KEY)
        .collect();
    if !unknown.is_empty() {
        return Err(refused(format!(
            "it has rows this version does not delete ({})",
            unknown.join(", ")
        )));
    }
    let row = rows.len() != unknown.len();
    let head = refs
        .get(vol, "head")
        .await
        .map_err(|e| failed("its head", &e))?;
    let base_key = keys::clone_base(vol);
    let base = match store.exists(&base_key).await {
        Err(e) => return Err(failed("its clone base", &e)),
        Ok(false) => None,
        Ok(true) => {
            let bytes = store
                .get(&base_key, None)
                .await
                .map_err(|e| failed("its clone base", &e))?;
            Some(CloneBase::decode(&bytes).map_err(|e| failed("its clone base", &e))?)
        }
    };
    let superblock_key = keys::superblock(vol, 0);
    let superblock = store
        .exists(&superblock_key)
        .await
        .map_err(|e| failed("its superblock", &e))?;
    let pins = pins_of(refs, source_id, &remote.name)
        .await
        .map_err(|e| failed(&format!("the pins on {source}"), &e))?;

    match &base {
        Some(base) if base.base_vol != source_id => {
            return Err(refused(format!(
                "its clone base names the volume {}, not {source} ({}): it is a clone of \
                 another volume",
                base.base_vol.0, source_id.0
            )))
        }
        Some(_) => {}
        None if head.is_some() => {
            return Err(refused(
                "it has a head and no clone base: it is not a clone (a volume create made)"
                    .to_owned(),
            ))
        }
        None if superblock && pins.is_empty() => {
            return Err(refused(
                "it has a superblock, no head, no clone base and no pin on the source: what is \
                 there was begun by another command (a create cut off), not by a clone"
                    .to_owned(),
            ))
        }
        None => {}
    }

    let mut deleted = Deleted::default();
    let cut = |deleted: &Deleted, what: &str, e: &dyn std::fmt::Display| {
        NotDeleted::Failed(format!(
            "{named}: deleting {what}: {e}. Deleted before: {}. The same command deletes the \
             rest",
            deleted.said(source)
        ))
    };
    if head.is_some() || row {
        let mut ops = Vec::new();
        if let Some(head) = head {
            ops.push(RefOp::CasRef {
                name: "head".into(),
                expected: Some(head),
                new_commit: None,
            });
        }
        if row {
            ops.push(RefOp::MetaDelete {
                key: skyzfs_upload::ROW_KEY.into(),
            });
        }
        match refs.transact(vol, ops).await {
            Ok(TxnOutcome::Committed) => {}
            Ok(TxnOutcome::Conflict { .. }) => {
                return Err(NotDeleted::InUse(format!(
                    "{named}: its head moved while it was being deleted: a daemon uploads to \
                     it. Nothing was deleted"
                )))
            }
            Err(e) => return Err(cut(&deleted, "its head", &e)),
        }
        deleted.head = head.is_some();
        deleted.row = row;
        reached(DeleteStep::Head);
    }
    if base.is_some() {
        store
            .delete(&base_key)
            .await
            .map_err(|e| cut(&deleted, "its clone base", &e))?;
        deleted.clone_base = true;
        reached(DeleteStep::CloneBase);
    }
    if superblock {
        store
            .delete(&superblock_key)
            .await
            .map_err(|e| cut(&deleted, "its superblock", &e))?;
        deleted.superblock = true;
        reached(DeleteStep::Superblock);
    }
    if !pins.is_empty() {
        let holder = pin_holder(&remote.name);
        let ops = pins
            .iter()
            .flat_map(|snapshot| {
                [
                    RefOp::Unpin {
                        name: snap_ref(snapshot),
                        holder: holder.clone(),
                    },
                    RefOp::MetaDelete {
                        key: pin_row_key(snapshot, &holder),
                    },
                ]
            })
            .collect();
        match refs.transact(source_id, ops).await {
            Ok(TxnOutcome::Committed) => {}
            Ok(TxnOutcome::Conflict { .. }) => {
                return Err(cut(&deleted, "its pins", &"a conflict"));
            }
            Err(e) => return Err(cut(&deleted, "its pins", &e)),
        }
        deleted.pins = pins.into_iter().collect();
        reached(DeleteStep::Pins);
    }
    Ok(deleted)
}

/// The snapshots of the volume `source` on which the clone `name` holds
/// a pin or the row of one: by the pin rows and by the pins on each ref
/// `snap/*` (the module's documentation).
async fn pins_of<R: RefStore>(
    refs: &R,
    source: VolumeId,
    name: &str,
) -> skynbd_refs::Result<BTreeSet<String>> {
    let holder = pin_holder(name);
    let mut snapshots = BTreeSet::new();
    for (key, _) in refs.meta_list(source, PIN_ROW_PREFIX).await? {
        let Some((snapshot, of)) = key
            .strip_prefix(PIN_ROW_PREFIX)
            .and_then(|rest| rest.split_once('/'))
        else {
            continue;
        };
        if of == holder {
            snapshots.insert(snapshot.to_owned());
        }
    }
    for (ref_name, _) in refs.list(source).await? {
        let Some(snapshot) = ref_name.strip_prefix("snap/") else {
            continue;
        };
        if refs.pins(source, &ref_name).await?.contains(&holder) {
            snapshots.insert(snapshot.to_owned());
        }
    }
    Ok(snapshots)
}

/// The time now in Unix milliseconds; 0 where the clock is before 1970,
/// which counts every lease that has not run out as live.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// [`delete`] in the bucket `remote` names, within
/// [`PLACE_LIMIT`](crate::upload::PLACE_LIMIT): what `skyzfsd delete
/// --clone` calls. `kill_at` is `--kill-at` (test hooks only).
pub fn delete_within(
    remote: &Remote,
    source: &str,
    kill_at: Option<DeleteStep>,
) -> Result<Deleted, NotDeleted> {
    let reached = move |step: DeleteStep| {
        if kill_at == Some(step) {
            #[cfg(all(target_os = "linux", feature = "test-hooks"))]
            super::kill::sigkill()(step.name());
        }
    };
    crate::upload::within(crate::upload::PLACE_LIMIT, async {
        let (objects, refs) = crate::upload::connect(remote).await;
        Ok(delete(&objects, &refs, remote, source, now_ms(), &reached).await)
    })
    .unwrap_or_else(|why| {
        Err(NotDeleted::Failed(format!(
            "the clone {} of {source}: {why}. What was deleted before is not known: the same \
             command deletes the rest",
            remote.name
        )))
    })
}
