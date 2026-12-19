//! `skyzfsd delete --clone`: the delete of a clone in object storage
//! (M3.5b, before M3.7; the lead's ruling on M3.5b's plan, Q1, and M3
//! notes L4).
//!
//! A clone in the bucket is its head, the row of its last upload
//! (`skyzfs/cut`, [`skyzfs_upload::ROW_KEY`]), its superblock and its
//! clone base, its commits and segments, its lease row where it was
//! served, and the pin `clone:<name>` on a snapshot of its source with
//! that pin's row ([`super::pin_holder`], `skyzfs_upload::publish::pin_row_key`).
//! The delete takes away the head with the row and the clone's own base
//! pin row where it is a `cache` volume's (`skyzfs/basepin/<holder>`,
//! M4.4: the row of the instance that last held the clone's lease; other
//! instances' rows are left and said as stray, B2 of the review of #313), the
//! superblock, the clone base, every other object under the clone's
//! prefix but its refs object, top-down (`snap/` and
//! `skyzfs/manifest/`, `commit/`, `node/`, `seg/`, then the rest: M4.4,
//! the design note's Q6), and every pin `clone:<name>` on the source
//! with its row, in that order ([`delete`]): the source's pin goes last,
//! so that the source keeps what the clone reads until nothing of the
//! clone is left. The lease row is kept, so that the epochs of the name only
//! grow (the lead's ruling on #233's question 1). Kept as it was, it
//! would not fence the daemon that served the deleted clone: a lease
//! released or run out is renewed by its holder at its epoch
//! (`skynbd_refs::RefStore::lease_renew`), until another holder takes
//! it. So the delete takes the lease itself, under the holder
//! [`HOLDER`], which moves it to a newer epoch, and lets it go at its
//! end: from then on the daemon that served the clone can neither renew
//! the lease nor commit under it, and a daemon that serves the name
//! again takes it at a newer epoch still. Held by the delete, the lease
//! also keeps a `serve` of the name from starting while the delete runs,
//! and the head goes in a transaction fenced by it
//! (`skynbd_refs::RefStore::transact_as`): it lands only while no other
//! holder has taken the lease from the delete. The delete's holder has
//! spaces in it, which no `--holder` may have (`crate::cli::check_holder`).
//! `skyzfsd clone` and `create` take a name whose lease the delete let
//! go, with a head (the name cloned again since) or without, and refuse
//! one whose lease the delete holds or did not let go
//! (`crate::upload::unserved`); `clone` also takes a name with no head
//! whose lease of another holder is not live
//! (`super::unserved_or_deleted`).
//!
//! # The order, and a delete cut off
//!
//! The lease is taken first, whenever there is anything to delete: at a
//! newer epoch where another holder had it, and at epoch 1 where the
//! name had no lease row (a clone never served, with nothing to fence).
//! A delete cut off at any step after it so leaves the name with a
//! lease of the delete not let go, which `create` and `clone` refuse,
//! saying to run the delete to its end: a name half deleted is not taken
//! for another volume, and the pins left on the source are let go by
//! that run (D3 of #233's review, the lead's ruling). The head goes next, in
//! one transaction with the row: once it lands,
//! no engine opens the clone, and an upload of the clone's daemon is
//! refused (its swap compares the head, and its lease is the delete's).
//! The superblock and the clone base go next, in that order, so that a
//! name left with a clone base and nothing else is one `create` refuses
//! (a clone begun under it); then the pins, and the lease is let go
//! last. So until the clone's last object
//! is gone, its pin on the source is kept, and the source keeps the
//! blocks the clone reads: a delete cut off at any point leaves at
//! worst a pin without a clone, which keeps blocks and loses none (M3
//! notes L4: a name under which only a stray pin remains is accepted).
//! The same command run again finds what is left and takes it away, and
//! run on a name with nothing left it says so and exits 0: it is safe
//! to run twice (the lead's addition to M3.5b's plan). The test hook
//! `--kill-at` ([`DeleteStep`]) kills the daemon right after each step
//! lands. A delete cut off while it holds the lease leaves it live for
//! [`LEASE_MS`]: the same command takes it up again (it is its own
//! holder's), and `serve` is refused meanwhile; `clone` and `create` are
//! refused until a delete lets it go. A name left with nothing but that
//! lease is finished by the same command, which lets the lease go and
//! says there is nothing to delete.
//!
//! # What is refused, with nothing deleted
//!
//! - A clone whose lease is live: a daemon serves it now, or did until
//!   it was killed less than a lease's time ago ([`NotDeleted::InUse`]).
//!   A released lease, or one run out, is not in the way, nor a live one
//!   of [`HOLDER`]: a delete cut off, or two at once, which are each
//!   safe to run again.
//! - A volume under the name that is not a clone of the source named:
//!   a head with no clone base (a volume `create` made), a clone base
//!   that names another volume, or, with no head, a superblock with no
//!   clone base and no pin of the name's on the source (a `create` cut
//!   off; a clone writes its pin before its superblock, and this delete
//!   lets its pins go after its superblock).
//! - A clone with refs other than its head or meta rows other than the
//!   row of its last upload, base pin rows and reader pin rows:
//!   snapshots of the clone published (whose
//!   own clones would read through them), or rows this version does not
//!   know. The conservative reading where the design is silent: the
//!   delete takes away only what it knows a clone has.
//! - A clone a reader still pins: a reader pin row
//!   (`skyzfs/reader/<id>`, M4.4) not yet past its expiry and
//!   `skyzfs_upload::gc::READER_MARGIN_MS` at the refs object's last
//!   write (the store's clock), or one that cannot be read. Where a pin
//!   is not past them at that write, the delete first puts every reader
//!   row back onto itself (a compare of each as read) and judges again
//!   at the write that makes, so that on a quiet clone, whose last write
//!   may be the dead reader's, a retry sees the store's clock move
//!   (finding 4 of Codex's review of #313); a renewal meanwhile
//!   conflicts and refuses. A reader pin
//!   past them is its reader's, killed mid-read (the reader reads no
//!   more once it cannot renew): the delete sets it aside before the
//!   lease, by a compare of the row as read and its delete, all such rows
//!   in one transaction, so that a reader that renewed meanwhile keeps its
//!   row and the delete is refused with nothing deleted (non-blocking 2
//!   of the delta review of #313: with sweeps off by default, no sweep
//!   removes such a row).
//! - A clone a reader pinned after the delete read its rows: the
//!   transaction that deletes the head also requires that no reader pin
//!   row exist (`RefOp::MetaNoneUnder`), so a reader that pinned head
//!   meanwhile, under an id the delete has not seen, keeps its commit:
//!   the delete is refused with nothing deleted past its lease, which it
//!   lets go (Codex's P1 on #313). A conflict on that condition is so
//!   refused also where the reader let its pin go before the delete read
//!   the rows again (Codex's P2 on #313). A reader that comes once the head is
//!   gone finds the clone gone, never half deleted.
//!
//! Other instances' base pin rows are not refused: the clone is deleted
//! for every instance. They are left, and said as stray with the age of
//! the commit each names (the refs object's last write less the commit's
//! listed time), or as gone (the design note's §6).
//!
//! The pins are found two ways, so that a pin and its row, written in
//! one transaction and so always together, are both found where either
//! is: by the source's pin rows (`skyzfs/pin/<snapshot>/clone:<name>`)
//! and by the pins on each of the source's refs `snap/*`. A pin on a ref
//! the source no longer has and with no row is not found: no command of
//! this version leaves one (a retire is refused while a pin holds the
//! snapshot, and a pin's row goes with it).
//!
//! A delete and a `serve` of the same name at the same time are kept
//! apart by the lease, where the name has a lease row. A delete and a
//! `clone` of the same name at the same time are not guarded against
//! beyond the head's compare: the operator runs one command on a name at
//! a time.

use std::collections::BTreeSet;

use skynbd_engine::keys;
use skynbd_format::{CloneBase, Codec as _};
use skynbd_refs::{LeaseOutcome, RefOp, RefStore, TxnOutcome};
use skynbd_store::ObjectStore;
use skynbd_types::VolumeId;
use skyzfs_upload::publish::{pin_row_key, snap_ref, PIN_ROW_PREFIX};

use super::pin_holder;
use crate::remote::Remote;

/// The holder under which a delete takes the clone's lease, to move it
/// to a newer epoch (the module's documentation). No daemon takes this
/// name: a daemon's holder is its host's name and machine id, or what
/// `--holder` says.
pub const HOLDER: &str = "skyzfsd delete --clone";

/// How long the delete's lease lasts: how long a delete killed while it
/// holds the lease keeps a `serve` or a `clone` of the name away.
pub const LEASE_MS: u64 = 60_000;

/// A step of the delete, as `--kill-at` takes it (test hooks only):
/// right after it lands, the daemon kills itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteStep {
    /// The lease is taken, at a newer epoch.
    Lease,
    /// The head and the row of the last upload are gone.
    Head,
    /// The superblock is gone.
    Superblock,
    /// The clone base is gone.
    CloneBase,
    /// Every other object under the clone's prefix is gone, top-down.
    Objects,
    /// The pins on the source and their rows are gone.
    Pins,
}

impl DeleteStep {
    /// Every step, in the order the delete takes them.
    pub const ALL: [DeleteStep; 6] = [
        DeleteStep::Lease,
        DeleteStep::Head,
        DeleteStep::Superblock,
        DeleteStep::CloneBase,
        DeleteStep::Objects,
        DeleteStep::Pins,
    ];

    /// Its name, as `--kill-at` takes it and the kill's line says it.
    pub fn name(self) -> &'static str {
        match self {
            DeleteStep::Lease => "lease",
            DeleteStep::Head => "head",
            DeleteStep::CloneBase => "clone-base",
            DeleteStep::Superblock => "superblock",
            DeleteStep::Objects => "objects",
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
    /// The epoch the lease was moved to, where the delete took it from
    /// another holder; `None` where there was no lease row or the delete
    /// held it already (a delete cut off).
    pub fenced: Option<u64>,
    /// The head, with the row of the last upload where there was one.
    pub head: bool,
    /// The row of the last upload.
    pub row: bool,
    /// The base pin row of a `cache` clone (M4.4).
    pub base_pin: bool,
    /// The clone base.
    pub clone_base: bool,
    /// The superblock.
    pub superblock: bool,
    /// The other objects under the clone's prefix, deleted top-down: its
    /// commits, nodes and segments (M4.4, Q6).
    pub objects: u64,
    /// The snapshots of the source whose pin `clone:<name>` was let go,
    /// with its row, in the order of their names.
    pub pins: Vec<String>,
    /// The instances whose base pin rows are left on the clone: not the
    /// delete's own (the instance that last held the clone's lease), and
    /// so not taken (B2 of the review of #313); stray, said (Q7).
    pub stray: Vec<String>,
    /// For each of `stray`, the age of the commit its row names, ms: the
    /// refs object's `LastModified` less the commit's listed time, both
    /// of the store's clock; `None` where the commit is gone or listed
    /// with no time (the design note's §6: "reported by name and age").
    /// A name not here is said with no age.
    pub ages: std::collections::BTreeMap<String, Option<u64>>,
    /// The reader pins (`skyzfs/reader/<id>`, by id) set aside: past
    /// their expiry and [`skyzfs_upload::gc::READER_MARGIN_MS`] on the
    /// store's clock, so their readers read no more (non-blocking 2 of
    /// the delta review of #313).
    pub readers: Vec<String>,
}

impl Deleted {
    /// Nothing was there to take away (other instances' base pin rows
    /// left aside: the delete does not take them).
    pub fn nothing(&self) -> bool {
        Deleted {
            stray: Vec::new(),
            ages: Default::default(),
            ..self.clone()
        } == Deleted::default()
    }

    /// The other instances' base pin rows left, in words, where there are
    /// any: "the base pin row of another instance, b, is left: stray".
    ///
    /// Each holder is said with the age of its row's commit where
    /// [`Deleted::ages`] has it: "b (its commit 1200 ms old)", or "b (its
    /// commit gone)".
    pub fn stray_said(&self) -> Option<String> {
        let named: Vec<String> = self
            .stray
            .iter()
            .map(|holder| match self.ages.get(holder) {
                None => holder.clone(),
                Some(Some(age)) => format!("{holder} (its commit {age} ms old)"),
                Some(None) => format!("{holder} (its commit gone)"),
            })
            .collect();
        match named.as_slice() {
            [] => None,
            [one] => Some(format!(
                "the base pin row of another instance, {one}, is left: stray"
            )),
            more => Some(format!(
                "the base pin rows of other instances, {}, are left: stray",
                more.join(", ")
            )),
        }
    }

    /// What was taken away, in words: "its head, ..., and its pins on
    /// the snapshots a, b of SOURCE".
    pub fn said(&self, source: &str) -> String {
        let mut parts = Vec::new();
        match self.readers.as_slice() {
            [] => {}
            [one] => parts.push(format!("its expired reader pin {one}")),
            more => parts.push(format!("its expired reader pins {}", more.join(", "))),
        }
        if let Some(epoch) = self.fenced {
            parts.push(format!("its lease, taken over at epoch {epoch}"));
        }
        if self.head {
            parts.push("its head".to_owned());
        }
        if self.row {
            parts.push("the row of its last upload".to_owned());
        }
        if self.base_pin {
            parts.push("its base pin".to_owned());
        }
        if self.superblock {
            parts.push("its superblock".to_owned());
        }
        if self.clone_base {
            parts.push("its clone base".to_owned());
        }
        match self.objects {
            0 => {}
            1 => parts.push("1 more object".to_owned()),
            n => parts.push(format!("{n} more objects")),
        }
        match self.pins.as_slice() {
            [] => {}
            [one] => parts.push(format!("its pin on the snapshot {one} of {source}")),
            more => parts.push(format!(
                "its pins on the snapshots {} of {source}",
                more.join(", ")
            )),
        }
        let said = match parts.as_slice() {
            [] => "nothing".to_owned(),
            [one] => one.clone(),
            [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
        };
        match self.stray_said() {
            Some(stray) => format!("{said}; {stray}"),
            None => said,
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
    delete_keyed(store, refs, remote, source, now_ms, reached, None).await
}

/// [`delete`] of a clone of an encrypted source, with `key` (M4.5f step
/// f7): `remote` is the clone's place pinning `key` (version 2), and
/// `refs` a store sealed under it. Before its first request the delete
/// compares what `refs` expects with the refs `remote` names
/// (`crate::keyed::agree`), as the lease's keeper does; the clone base is
/// opened with the key. What is deleted is named by keys, and needs no
/// key to delete.
pub async fn delete_keyed<S, R>(
    store: &S,
    refs: &R,
    remote: &Remote,
    source: &str,
    now_ms: u64,
    reached: &dyn Fn(DeleteStep),
    key: Option<&skyzfs_crypt::LineageKey>,
) -> Result<Deleted, NotDeleted>
where
    S: ObjectStore,
    R: RefStore,
{
    let named = format!("the clone {} of {source}", remote.name);
    crate::keyed::agree(refs, remote)
        .map_err(|why| NotDeleted::Refused(format!("{named}: {why}. Nothing was deleted")))?;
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

    let lease = refs
        .lease_get(vol)
        .await
        .map_err(|e| failed("its lease", &e))?;
    if let Some(lease) = &lease {
        if lease.expires_at_ms > now_ms && lease.holder != HOLDER {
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
    // The clone's own base pin row is the instance's that last held its
    // lease (B2 of the review of #313): a lease the delete holds already
    // (a delete cut off) names no instance, and every row is another's.
    let own = lease
        .as_ref()
        .filter(|lease| lease.holder != HOLDER)
        .map(|lease| skyzfs_upload::gc::basepin_key(&lease.holder));
    let base_pin_key = own.unwrap_or_default();
    let unknown: Vec<&str> = rows
        .iter()
        .map(|(key, _)| key.as_str())
        .filter(|key| {
            *key != skyzfs_upload::ROW_KEY
                && !key.starts_with(skyzfs_upload::gc::BASEPIN_PREFIX)
                && !key.starts_with(skyzfs_upload::gc::READER_PREFIX)
        })
        .collect();
    if !unknown.is_empty() {
        return Err(refused(format!(
            "it has rows this version does not delete ({})",
            unknown.join(", ")
        )));
    }
    let row = rows.iter().any(|(key, _)| key == skyzfs_upload::ROW_KEY);
    let base_pin = rows.iter().any(|(key, _)| *key == base_pin_key);
    // Other instances' rows are left and said: stray (Q7), by holder and
    // the age of the commit each names (the design note's §6).
    let stray: Vec<(String, Option<skynbd_types::CommitHash>)> = rows
        .iter()
        .filter(|(key, _)| *key != base_pin_key)
        .filter_map(|(key, value)| {
            let holder = key.strip_prefix(skyzfs_upload::gc::BASEPIN_PREFIX)?;
            Some((holder.to_owned(), skyzfs_upload::gc::decode_basepin(value)))
        })
        .collect();
    let readers: Vec<(&str, &Vec<u8>)> = rows
        .iter()
        .filter_map(|(key, value)| {
            key.strip_prefix(skyzfs_upload::gc::READER_PREFIX)
                .map(|id| (id, value))
        })
        .collect();
    // The store's clock, against which a reader's expiry and a stray
    // row's age are judged: the refs object's last write, as a sweep's
    // reference.
    let mut reference = if readers.is_empty() && stray.is_empty() {
        None
    } else {
        Some(
            skyzfs_upload::gc::refs_time(store, vol)
                .await
                .map_err(|e| failed("the time of its refs object", &e))?,
        )
    };
    let mut pins = Vec::with_capacity(readers.len());
    for (id, value) in &readers {
        let key = skyzfs_upload::gc::reader_key(id);
        let Some(pin) = skyzfs_upload::gc::ReaderRow::decode(value) else {
            return Err(refused(format!("its reader pin row {key} cannot be read")));
        };
        pins.push((key, pin, *id, *value));
    }
    // On a quiet clone the refs object's last write may be the dead
    // reader's own, and nothing else moves it: a pin not past at that
    // time would refuse every retry for ever (finding 4 of Codex's review
    // of #313). A fresh time of the store's clock is taken by putting
    // every reader row back onto itself, each compared with the row as
    // read, and the pins are judged again at the write that makes: a
    // renewal meanwhile conflicts and refuses, with nothing deleted.
    let now = reference.unwrap_or(0);
    if pins
        .iter()
        .any(|(_, pin, _, _)| !pin.expired(now, skyzfs_upload::gc::READER_MARGIN_MS))
    {
        let ops = pins
            .iter()
            .map(|(key, _, _, value)| RefOp::MetaCas {
                key: key.clone(),
                expected: Some((*value).clone()),
                value: (*value).clone(),
            })
            .collect();
        match refs.transact(vol, ops).await {
            Ok(TxnOutcome::Committed) => {}
            Ok(TxnOutcome::Conflict { .. }) => {
                return Err(refused(
                    "a reader renewed its pin while the delete read the store's clock".to_owned(),
                ))
            }
            Err(e) => return Err(failed("the store's clock, by its reader pin rows", &e)),
        }
        reference = Some(
            skyzfs_upload::gc::refs_time(store, vol)
                .await
                .map_err(|e| failed("the time of its refs object", &e))?,
        );
    }
    // A reader pin past its expiry and the margin is set aside (its
    // reader reads no more: non-blocking 2 of the delta review of #313);
    // any other is a reader still reading, and refuses.
    let mut expired = Vec::new();
    for (key, pin, id, value) in pins {
        let now = reference.unwrap_or(0);
        if !pin.expired(now, skyzfs_upload::gc::READER_MARGIN_MS) {
            return Err(refused(format!(
                "a reader pins it: the reader pin {key} expires at {} ms of the store's clock, \
                 {} ms after its refs object's last write, and is set aside only {} ms after \
                 its expiry (run the delete again then)",
                pin.expires_ms,
                pin.expires_ms.saturating_sub(now),
                skyzfs_upload::gc::READER_MARGIN_MS
            )));
        }
        expired.push((key, (*value).clone(), (*id).to_owned()));
    }
    let mut ages = std::collections::BTreeMap::new();
    for (holder, commit) in &stray {
        let age = match (commit, reference) {
            (Some(commit), Some(reference)) => commit_time(store, &[vol, source_id], commit)
                .await
                .map_err(|e| failed("the time of a stray base pin's commit", &e))?
                .map(|put| reference.saturating_sub(put)),
            _ => None,
        };
        ages.insert(holder.clone(), age);
    }
    let stray: Vec<String> = stray.into_iter().map(|(holder, _)| holder).collect();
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
            let base = match key {
                None => CloneBase::decode(&bytes),
                Some(key) => CloneBase::open_sealed(&bytes, key, vol),
            };
            Some(base.map_err(|e| failed("its clone base", &e))?)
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

    let mut deleted = Deleted {
        stray,
        ages,
        ..Deleted::default()
    };
    // The expired reader pins go first, each only where it is still as
    // read (a compare of the row onto itself, then its delete), all in
    // one transaction: a reader that renewed meanwhile keeps its row, and
    // nothing is deleted.
    if !expired.is_empty() {
        let mut ops = Vec::new();
        for (key, value, _) in &expired {
            ops.push(RefOp::MetaCas {
                key: key.clone(),
                expected: Some(value.clone()),
                value: value.clone(),
            });
            ops.push(RefOp::MetaDelete { key: key.clone() });
        }
        match refs.transact(vol, ops).await {
            Ok(TxnOutcome::Committed) => {}
            Ok(TxnOutcome::Conflict { .. }) => {
                return Err(refused(
                    "a reader renewed its pin while the delete set the expired ones aside"
                        .to_owned(),
                ))
            }
            Err(e) => {
                return Err(NotDeleted::Failed(format!(
                    "{named}: setting aside its expired reader pins: {e}. Nothing was deleted"
                )))
            }
        }
        deleted.readers = expired.into_iter().map(|(_, _, id)| id).collect();
    }
    let cut = |deleted: &Deleted, what: &str, e: &dyn std::fmt::Display| {
        NotDeleted::Failed(format!(
            "{named}: deleting {what}: {e}. Deleted before: {}. The same command deletes the \
             rest",
            deleted.said(source)
        ))
    };
    // The lease, taken whenever there is anything to delete, at a newer
    // epoch where another holder had it: the daemon that served the clone
    // is fenced, and a delete cut off leaves the lease to the delete, not
    // let go, which `create` and `clone` refuse until the delete is run
    // to its end (D3 of #233's review). A row the delete let go already
    // is left as it is, so a second delete changes nothing; a name with
    // nothing under it gets no lease row.
    let let_go =
        matches!(&lease, Some(lease) if lease.holder == HOLDER && lease.expires_at_ms == 0);
    let anything =
        head.is_some() || row || base_pin || superblock || base.is_some() || !pins.is_empty();
    let held = if !anything && (lease.is_none() || let_go) {
        None
    } else {
        {
            let taken = match refs.lease_acquire(vol, HOLDER, LEASE_MS).await {
                Ok(LeaseOutcome::Acquired(taken)) => taken,
                Ok(LeaseOutcome::Held(now)) => {
                    return Err(NotDeleted::InUse(format!(
                        "{named}: its lease was taken while it was being deleted: it names {} \
                         at epoch {}. Nothing was deleted",
                        now.holder, now.epoch
                    )))
                }
                Err(e) => return Err(cut(&deleted, "its lease", &e)),
            };
            if lease
                .as_ref()
                .is_some_and(|lease| taken.epoch != lease.epoch)
            {
                deleted.fenced = Some(taken.epoch);
            }
            reached(DeleteStep::Lease);
            Some(taken.epoch)
        }
    };
    if head.is_some() || row || base_pin {
        let gone = head_and_row(
            refs,
            vol,
            head,
            (row, base_pin),
            &base_pin_key,
            held,
            &named,
        )
        .await;
        let (row_gone, pin_gone) = match gone {
            Ok(gone) => gone,
            Err(HeadNotDeleted::Moved(why)) => return Err(NotDeleted::InUse(why)),
            Err(HeadNotDeleted::Failed(e)) => return Err(cut(&deleted, "its head", &e)),
            // A reader pinned head after the rows were read: nothing was
            // deleted past the lease, which is let go (a serve may take
            // it again at once).
            Err(HeadNotDeleted::Read(why)) => {
                return Err(match refs.lease_release(vol, HOLDER).await {
                    Ok(()) => refused(why),
                    Err(e) => NotDeleted::Failed(format!(
                        "{named}: {why}, and letting its lease go failed: {e}. Nothing was \
                         deleted; the same command lets it go"
                    )),
                })
            }
        };
        deleted.head = head.is_some();
        deleted.row = row_gone;
        deleted.base_pin = pin_gone;
        reached(DeleteStep::Head);
    }
    // The superblock before the clone base: a name left with a clone base
    // and no head is one `create` refuses (a clone was begun under it),
    // where one left with a superblock alone, of the clone's size, is one
    // `create` would take (D3 of #233's review).
    if superblock {
        store
            .delete(&superblock_key)
            .await
            .map_err(|e| cut(&deleted, "its superblock", &e))?;
        deleted.superblock = true;
        reached(DeleteStep::Superblock);
    }
    if base.is_some() {
        store
            .delete(&base_key)
            .await
            .map_err(|e| cut(&deleted, "its clone base", &e))?;
        deleted.clone_base = true;
        reached(DeleteStep::CloneBase);
    }
    // What is left under the clone's prefix, top-down (Q6): a delete cut
    // off here leaves only objects a commit left in the store still
    // reaches whole, and its pins on the source, which keep what the
    // clone reads; the same command takes up the rest.
    if held.is_some() {
        let gone = skynbd_engine::sweep::delete_volume_top_down(
            store,
            vol,
            &skynbd_engine::sweep::SweepParams::default(),
            &skynbd_engine::sweep::Open,
        )
        .await
        .map_err(|e| cut(&deleted, "its objects", &e))?;
        deleted.objects = gone;
        if gone > 0 {
            reached(DeleteStep::Objects);
        }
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
    if held.is_some() {
        refs.lease_release(vol, HOLDER).await.map_err(|e| {
            NotDeleted::Failed(format!(
                "{named}: deleted {}, but letting its lease go failed: {e}. The same command \
                     lets it go",
                deleted.said(source)
            ))
        })?;
    }
    Ok(deleted)
}

/// The listed time (the store's clock) of the commit `commit`, under the
/// first of `vols` that has it; `None` where none has it, or it is listed
/// with no time.
async fn commit_time<S: ObjectStore>(
    store: &S,
    vols: &[VolumeId],
    commit: &skynbd_types::CommitHash,
) -> Result<Option<u64>, skynbd_store::StoreError> {
    for vol in vols {
        let key = keys::commit(*vol, commit);
        let listed = store.list_with_mtime(&key).await?;
        if let Some((_, time)) = listed.into_iter().find(|(k, _)| *k == key) {
            return Ok(time);
        }
    }
    Ok(None)
}

/// Why [`head_and_row`] did not delete the head.
enum HeadNotDeleted {
    /// The head moved, or the lease was taken: nothing was deleted.
    Moved(String),
    /// A reader pin row was there, taken after the delete read the rows:
    /// nothing was deleted.
    Read(String),
    /// Object storage failed or did not answer.
    Failed(skynbd_refs::RefError),
}

/// Delete the head `head` of `vol` (`named` in words) and, where
/// `rows.0`, the row of its last upload, and where `rows.1` its own base
/// pin row (`pin_key`), in one transaction: fenced by the lease
/// where the delete holds it (`held`, its epoch), so that it lands only
/// while no daemon has taken the lease from the delete. A conflict is
/// read again: where the head is gone already (the transaction landed,
/// and a retry of it met its own result), what is left of the row is
/// deleted and the step counts as landed; where it moved, a daemon
/// uploads to the clone (D5 of #233's review).
///
/// While the head is still to be deleted, the transaction also requires
/// that no reader pin row exist (`MetaNoneUnder`, checked again on each
/// version a store retries on): the delete set the expired ones aside
/// and refused on any other, so a row there now is a reader's that
/// pinned head after the rows were read (Codex's P1 on #313), and the
/// head is kept ([`HeadNotDeleted::Read`]). Such a conflict is told by
/// its op index (the condition's), not by a listing after it: a reader
/// that pinned and let go before the listing is a reader still (Codex's
/// P2 on #313), and a conflict on the head itself is a daemon's. Once the head is gone a
/// reader finds the clone gone: one that looks up sees no head, and one
/// that looked up before compares a cut row gone with the head, or, on
/// a clone with no cut row, finds head no longer naming its commit once
/// its pin lands, and lets the pin go.
async fn head_and_row<R: RefStore>(
    refs: &R,
    vol: VolumeId,
    head: Option<skynbd_refs::RefValue>,
    rows: (bool, bool),
    pin_key: &str,
    held: Option<u64>,
    named: &str,
) -> Result<(bool, bool), HeadNotDeleted> {
    let (mut head, (mut row, mut pin)) = (head, rows);
    let mut gone = (false, false);
    for _ in 0..2 {
        let mut ops = Vec::new();
        // The index of the condition on the reader pin rows, where the
        // head is still to be deleted (it is the first op then; with the
        // head gone there is none, and no conflict is a reader's).
        let readers_op = head.is_some().then_some(ops.len());
        if head.is_some() {
            ops.push(RefOp::MetaNoneUnder {
                prefix: skyzfs_upload::gc::READER_PREFIX.into(),
            });
        }
        if let Some(head) = &head {
            ops.push(RefOp::CasRef {
                name: "head".into(),
                expected: Some(*head),
                new_commit: None,
            });
        }
        if row {
            ops.push(RefOp::MetaDelete {
                key: skyzfs_upload::ROW_KEY.into(),
            });
        }
        if pin {
            ops.push(RefOp::MetaDelete {
                key: pin_key.to_owned(),
            });
        }
        if ops.is_empty() {
            return Ok(gone);
        }
        let landed = match held {
            Some(epoch) => refs.transact_as(vol, ops, HOLDER, epoch).await,
            None => refs.transact(vol, ops).await,
        };
        let reader = match landed {
            Ok(TxnOutcome::Committed) => return Ok((gone.0 || row, gone.1 || pin)),
            Ok(TxnOutcome::Conflict { op_index, .. }) => Some(op_index) == readers_op,
            Err(skynbd_refs::RefError::LeaseLost { holder, epoch, .. }) => {
                return Err(HeadNotDeleted::Moved(format!(
                    "{named}: its lease was taken while it was being deleted: it names \
                     {holder} at epoch {epoch}. Nothing was deleted"
                )))
            }
            Err(e) => return Err(HeadNotDeleted::Failed(e)),
        };
        let now = refs
            .get(vol, "head")
            .await
            .map_err(HeadNotDeleted::Failed)?;
        if reader && now.is_some() && now == head {
            // The head as read, and the conflict met on the condition on
            // the reader pin rows: a reader pinned head after the rows
            // were read. It may have let its pin go since (Codex's P2 on
            // #313), so the listing only names those still there; a
            // conflict on the head itself is a daemon's, even where its
            // head came back to the one read.
            let readers = refs
                .meta_list(vol, skyzfs_upload::gc::READER_PREFIX)
                .await
                .map_err(HeadNotDeleted::Failed)?;
            let keys: Vec<&str> = readers.iter().map(|(key, _)| key.as_str()).collect();
            return Err(HeadNotDeleted::Read(if keys.is_empty() {
                "a reader pinned it while it was being deleted, and has let its pin go since: \
                 run the delete again"
                    .to_owned()
            } else {
                format!(
                    "a reader pinned it while it was being deleted ({}): run the delete again \
                     once the reader is done",
                    keys.join(", ")
                )
            }));
        }
        if now.is_some() {
            return Err(HeadNotDeleted::Moved(format!(
                "{named}: its head moved while it was being deleted: a daemon uploads to it. \
                 Nothing was deleted"
            )));
        }
        head = None;
        let rows = refs
            .meta_list(vol, "")
            .await
            .map_err(HeadNotDeleted::Failed)?;
        let now_row = rows.iter().any(|(key, _)| key == skyzfs_upload::ROW_KEY);
        let now_pin = rows.iter().any(|(key, _)| *key == pin_key);
        // What was there and is gone now went with the head's delete.
        gone = (gone.0 || (row && !now_row), gone.1 || (pin && !now_pin));
        (row, pin) = (now_row, now_pin);
    }
    Err(HeadNotDeleted::Moved(format!(
        "{named}: its row changed while it was being deleted: a daemon uploads to it. \
         Nothing was deleted"
    )))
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
    key: Option<std::sync::Arc<skyzfs_crypt::LineageKey>>,
    kill_at: Option<DeleteStep>,
) -> Result<Deleted, NotDeleted> {
    let reached = move |step: DeleteStep| {
        if kill_at == Some(step) {
            #[cfg(all(target_os = "linux", feature = "test-hooks"))]
            super::kill::sigkill()(step.name());
        }
    };
    let sealed = key.clone();
    connected_keyed(
        (remote, source),
        crate::upload::PLACE_LIMIT,
        || crate::upload::connect(remote, sealed),
        &reached,
        key.as_deref(),
    )
}

/// [`delete`] on what `connect` connects to, within `limit`: the body of
/// [`delete_within`], which the tests run on a store in memory.
#[cfg(test)]
pub(super) fn connected_within<S, R, Fut>(
    remote: &Remote,
    source: &str,
    limit: std::time::Duration,
    connect: impl FnOnce() -> Fut,
    reached: &dyn Fn(DeleteStep),
) -> Result<Deleted, NotDeleted>
where
    S: ObjectStore,
    R: RefStore,
    Fut: std::future::Future<Output = (S, R)>,
{
    connected_keyed((remote, source), limit, connect, reached, None)
}

/// [`connected_within`] with `key` ([`delete_keyed`]).
pub(super) fn connected_keyed<S, R, Fut>(
    (remote, source): (&Remote, &str),
    limit: std::time::Duration,
    connect: impl FnOnce() -> Fut,
    reached: &dyn Fn(DeleteStep),
    key: Option<&skyzfs_crypt::LineageKey>,
) -> Result<Deleted, NotDeleted>
where
    S: ObjectStore,
    R: RefStore,
    Fut: std::future::Future<Output = (S, R)>,
{
    crate::upload::within(limit, async {
        let (objects, refs) = connect().await;
        Ok(delete_keyed(&objects, &refs, remote, source, now_ms(), reached, key).await)
    })
    .unwrap_or_else(|why| {
        Err(NotDeleted::Failed(format!(
            "the clone {} of {source}: {why}. What was deleted before is not known: the same \
             command deletes the rest",
            remote.name
        )))
    })
}
