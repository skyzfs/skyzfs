//! The daemon's side of the uploader (M2.4c): the volume in object
//! storage at `create`, the lease at the start of `serve`, the uploader's
//! thread while it serves, and what the status shows of it. The loop the
//! thread turns, the lease's rules, the backoff and the desk are the
//! crate `skyzfs-upload`'s.
//!
//! # At `create` ([`place`])
//!
//! A volume created with `--endpoint --bucket --volume` is made in object
//! storage before the local volume is: its superblock, the empty commit
//! and head, with shards of [`SHARD_BYTES`] (decided for M2.4). Where the
//! name's volume is there already, `create` takes it only if a create
//! left it so: of the size asked, with shards of [`SHARD_BYTES`], not a
//! clone, head the empty commit a create makes (every shard a hole, a
//! checkpoint under no lease), and no lease row (no daemon has served
//! it). Anything else is refused (exit 1, the lead's decision 1): the
//! name is another volume's. A create that made the volume in object
//! storage and then failed leaves it, empty, for the next create of the
//! name.
//!
//! Where there is no head, the create first writes the superblock with
//! the condition that there is none (`reserve`), and goes on to make
//! the volume only where it wrote it or the one there is of its size
//! and shards. Of two creates of the name at once, of two sizes, one is
//! refused before it writes anything, and the superblock is the
//! volume's whose head was made (Codex on #118). Of one size, the one
//! that loses the head's swap looks at the name again and takes the
//! volume the other made, as any create that finds it (#118's review,
//! 2.2). A create that stopped
//! between its superblock and its head leaves the superblock: the next
//! create of that size goes on, and one of another size is refused, as
//! for a volume of that size, with the object to delete to free the name
//! in its message (`refused_over`). This module's reading, which the
//! lead accepted: the design does not say how two creates of a name
//! meet. A `create --replace` that would delete it is for later.
//!
//! A name with no head and a clone base is a clone begun and cut off
//! before its head (`skyzfsd clone`, [`crate::clone`]): `create` refuses
//! it before it writes anything, and the clone's own command takes it
//! again (D3 of #210's review). A clone whose clone base lands after
//! this look, at once with a create of the name, can still leave a plain
//! volume with a stray clone base, which neither command then takes: two
//! commands of one name at once is the operator's to avoid.
//!
//! # At the start of `serve` ([`Start`], [`Leased`])
//!
//! The lease is taken under the volume's lock, after the store's open and
//! before a device is looked for (the lead's decision 3), within
//! [`LEASE_LIMIT`]:
//!
//! - **Taken** (made where there was no row, or this holder's): the
//!   uploader's thread starts once the device serves.
//! - **Another holder's**: the start is refused, exit 10: no device is
//!   added or taken over (an acknowledging start has deleted the failed
//!   volume's waiting device before the open, as every acknowledging
//!   start does). What the open wrote stays: its start token, the region
//!   of the held cuts' state (`OpenOptions::hold_cuts`), and, where it
//!   acknowledged a failure the store's marker alone knew, the marker's
//!   removal. With
//!   `--serve-without-upload` the volume is served with no uploader, and
//!   the status says "no lease: held by H at epoch E".
//! - **Object storage out of reach, or no answer within the limit**: the
//!   volume is served, and the uploader's thread takes the lease when it
//!   can (its backoff).
//!
//! The lease's time goes into no figure of the start's line: it is said
//! on a line of its own.
//!
//! # While it serves ([`Uploading`])
//!
//! A thread of its own, with a runtime of one thread, turns the
//! uploader. The store stays on the queue's thread: the uploader's calls
//! go through a desk (`skyzfs_upload::Desk`) that the queue's thread
//! answers after each turn. After each turn the uploader posts what the
//! status shows (`shown`).
//!
//! Between its turns it answers the daemon's channel ([`crate::control`],
//! M2.5-2) through an inbox ([`Publishes`]): the count of cuts, and the
//! publishes of cuts as snapshots, whose rule is
//! `skyzfs_upload::publish`'s. It is told the attachment the daemon
//! serves and the store's cut state before its first turn; a request of
//! another is refused. Each publish that ends is said on a line of the
//! daemon's log ([`publish_ended_said`]).
//!
//! At the end the desk is closed and the thread stopped; an upload under
//! way is dropped, and the next start's check takes it up.
//!
//! # The bytes PUT ([`connect_views`], M4.1)
//!
//! A serve's client is built once and given to three views of one meter
//! (`skynbd_store::Meter`), each a store with its refs object over it,
//! the meter beneath the refs: the cut view for the uploader's engine,
//! the lease view for the [`Keeper`], the publish view for the
//! publishes and retires (`EngineRemote::publishing_through`). Each
//! view's client counts the SDK's resends of its PUTs in its own bucket.
//! The uploader's driver charges each cut's attempt on the meter, and
//! each post of the uploader carries the meter's figures into the
//! status (version 29). At exit 0 the
//! lease is let go, within [`RELEASE_LIMIT`], so that another holder need
//! not wait out its time; at every other exit it is kept (decision 4).

use std::io;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use skynbd_engine::{keys, Encryption, Engine, EngineConfig, EngineError};
use skynbd_format::{Codec as _, Commit, CommitKind, Node, Superblock};
use skynbd_refs::{ActingRefStore, ObjectRefStore, RefStore, RefsGuard};
use skynbd_store::{Meter, MeteredStore, ObjectStore, Precondition, S3Store, StoreError, View};
use skyzfs_ublk::lifecycle::{LockError, OpenError, Volume};
use skyzfs_ublk::status::{
    CheckedShown, EvictionShown, LeaseShown, PublishShown, PutBytesShown, RetiresShown, RuleShown,
    SweepEndShown, SweepWhyShown, SweepsShown, Text, UploadFigures, UploadShown, UploadStateShown,
};
use skyzfs_upload::{
    Checked, Control, Desk, Doing, EngineRemote, Figures, Keeper, LeaseState, Mismatch, Progress,
    Queued, Rule, Shown, State, Uploader,
};

use crate::encrypted::{Crypto, SbCheck};
use crate::remote::Remote;
use skyzfs_crypt::LineageKey;
use skyzfs_ublk::status::EncryptionShown;
use skyzfs_upload::mark::{Mark, MarkCheck, MarkFile};
use skyzfs_upload::{Chain, StartCheck};

/// The shard size of a volume `create` makes in object storage: 128 MiB
/// (decided for M2.4: a shard's tree holds at most a level of extents,
/// which 4 KiB blocks do not fill in shards of at most 256 MiB).
pub const SHARD_BYTES: u64 = 128 << 20;

/// How long the start waits for the first take of the lease (decision 3).
pub const LEASE_LIMIT: Duration = Duration::from_secs(10);

/// The lease's time unless `--lease-ttl-s` is given, in seconds.
pub const DEFAULT_LEASE_TTL_S: u64 = 30;

/// The shortest lease `--lease-ttl-s` takes: it is renewed every third of
/// its time, and a renewal is a read and a write in object storage.
pub const MIN_LEASE_TTL_S: u64 = 3;

/// The longest lease `--lease-ttl-s` takes: an hour, for which another
/// holder waits after a daemon that was killed.
pub const MAX_LEASE_TTL_S: u64 = 3600;

/// How long `create` waits for object storage to make or find the
/// volume. Not in the design: this module's reading, so that a create
/// against a store that does not answer ends, and says so.
pub const PLACE_LIMIT: Duration = Duration::from_secs(30);

/// How long exit 0 waits for the lease to be let go.
pub const RELEASE_LIMIT: Duration = Duration::from_secs(5);

/// How long any other end waits for the uploader's thread: it stops at
/// once unless a call outside the runtime holds it, and the process ends
/// after it all the same.
pub const END_LIMIT: Duration = Duration::from_secs(1);

/// The region the daemon names to an S3 client where `AWS_REGION` names
/// none: the one node B and the rigs' MinIO use.
pub const REGION: &str = "us-east-1";

/// The objects of a volume's bucket, through a view of a meter (M4.1).
pub type Objects = Arc<MeteredStore<S3Store>>;

/// The refs object over them.
pub type Refs = Arc<ObjectRefStore<Objects>>;

/// The engine's configuration for a volume of SkyZFS, writing under the
/// lease's `epoch` (0: no lease, at `create`), with the volume's
/// `encryption` (M4.5f: sealed under the key the start unlocked, or
/// plain). No emap is ever taken (M4.5b, the encryption design's §1): an
/// emap is an unauthenticated copy of the block map that nothing ties to
/// the tree, so every open walks the tree and checks every node's hash.
pub fn engine_config(epoch: u64, encryption: Encryption) -> EngineConfig {
    EngineConfig {
        shard_bytes: SHARD_BYTES,
        epoch,
        use_emap: false,
        encryption,
        ..EngineConfig::default()
    }
}

/// The engine's encryption under `key`, or plain with none.
pub fn encryption_of(key: Option<&Arc<LineageKey>>) -> Encryption {
    match key {
        Some(key) => Encryption::Sealed(Arc::clone(key)),
        None => Encryption::Plain,
    }
}

/// A new meter of the bytes PUT, which counts what `encryption` adds to
/// them (`put_bytes_crypto`, M4.5e6) by the engine's function.
fn meter_of(encryption: &Encryption) -> Arc<Meter> {
    Meter::with_crypto(keys::kind_of, keys::crypto_bytes(encryption))
}

/// A runtime of one thread, for `create`, the lease at the start and the
/// uploader's thread.
pub fn runtime() -> io::Result<Runtime> {
    let inner = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    Ok(Runtime { inner: Some(inner) })
}

/// A runtime whose drop does not wait for the work left on its blocking
/// pool, where the HTTP client looks names up. A plain runtime's drop
/// waits for it, so a lookup that hangs would hold `create` past
/// [`PLACE_LIMIT`] (Codex on #118), a serve that ends after the lease's
/// take past its end, and the uploader's end past its limit (F2 of
/// #118's review). The work left ends with the process.
pub struct Runtime {
    /// `None` only in `drop`.
    inner: Option<tokio::runtime::Runtime>,
}

impl Runtime {
    /// Run `future` to its end on the runtime. The error is only for a
    /// runtime shut down, which nothing but its drop does.
    pub fn block_on<F: std::future::Future>(&self, future: F) -> io::Result<F::Output> {
        match &self.inner {
            Some(runtime) => Ok(runtime.block_on(future)),
            None => Err(io::Error::other("the runtime has been shut down")),
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        if let Some(runtime) = self.inner.take() {
            runtime.shutdown_background();
        }
    }
}

/// The bucket of `remote` and its refs. With fixed keys in the
/// environment ([`fixed_keys`]), the client signs with those keys;
/// otherwise it takes the AWS SDK's ambient chain (decision 2), which
/// reads the environment's keys first, with their session token. Either
/// signs in the region [`region`] gives: `AWS_REGION`'s, or [`REGION`]
/// where it names none (a profile's region is not read, so that no
/// region is looked for on a network the SDK would ask). The keys are
/// never on the command line. Nothing is asked of the store here.
///
/// The objects are the cut view of a meter of their own (M4.1), beneath
/// the refs object, as each of [`connect_views`]'s; nothing reads that
/// meter but a caller that takes it from the objects. The refs object
/// is sealed under `key` where one is given, and plain otherwise
/// (M4.5f, `view_of`).
pub async fn connect(remote: &Remote, key: Option<Arc<LineageKey>>) -> (Objects, Refs) {
    let meter = meter_of(&encryption_of(key.as_ref()));
    view_of(&client(remote).await, &meter, View::Cut, key)
}

/// The three views of one serve's bytes PUT (M4.1, [module
/// docs](self)): each a store over one client of the bucket, counted on
/// `meter` as its view's, with a refs object over it.
pub struct Views {
    /// The meter the three count on.
    pub meter: Arc<Meter>,
    /// The uploader's engine's.
    pub cut: (Objects, Refs),
    /// The lease's: the [`Keeper`]'s refs.
    pub lease: Refs,
    /// The lease's objects: what step 8 reads `sb/0` through (M4.5f).
    pub lease_objects: Objects,
    /// The publishes' and retires'.
    pub publish: (Objects, Refs),
}

/// [`connect`]'s client of `remote`'s bucket, as three views of a new
/// meter ([`Views`]), each sealed under `key` where one is given.
/// Nothing is asked of the store here.
pub async fn connect_views(
    remote: &Remote,
    key: Option<Arc<LineageKey>>,
    guard: Option<Arc<dyn RefsGuard>>,
) -> Views {
    views_guarded(&client(remote).await, key, guard)
}

/// The three views of a new meter over clients made from `s3`
/// ([`connect_views`]): the meter counts what encryption adds by the
/// engine's function (M4.5e6), and each refs object expects the refs
/// `key` seals, or plain ones with none (M4.5f).
pub fn views_of(s3: &S3Store, key: Option<Arc<LineageKey>>) -> Views {
    views_guarded(s3, key, None)
}

/// [`views_of`], every write of the three refs stores passing `guard`
/// where one is given: an encrypted volume's refs mark (M4.5f step f4).
pub fn views_guarded(
    s3: &S3Store,
    key: Option<Arc<LineageKey>>,
    guard: Option<Arc<dyn RefsGuard>>,
) -> Views {
    let meter = meter_of(&encryption_of(key.as_ref()));
    let view = |view: View, key: Option<Arc<LineageKey>>| {
        let (objects, refs) = view_of(s3, &meter, view, key);
        let refs = match &guard {
            Some(guard) => match Arc::try_unwrap(refs) {
                Ok(refs) => Arc::new(refs.with_guard(Arc::clone(guard))),
                Err(refs) => refs,
            },
            None => refs,
        };
        (objects, refs)
    };
    let (lease_objects, lease) = view(View::Lease, key.clone());
    let cut = view(View::Cut, key.clone());
    let publish = view(View::Publish, key);
    Views {
        cut,
        lease,
        lease_objects,
        publish,
        meter,
    }
}

/// `s3` as `view` of `meter`: its client counting the SDK's resends as
/// the view's, the meter's view of it, and the refs object over that,
/// so that every PUT of the refs passes the meter. The refs object
/// expects the refs `key` seals, or plain ones with none
/// (`ObjectRefStore::expecting`, M4.5f): the one constructor of every
/// view, so that no store of the daemon reads a volume's refs as the
/// other kind.
fn view_of(
    s3: &S3Store,
    meter: &Arc<Meter>,
    view: View,
    key: Option<Arc<LineageKey>>,
) -> (Objects, Refs) {
    let objects = Arc::new(meter.view(s3.counting_resends(Arc::clone(meter), view), view));
    let refs = if crate::encrypted::plant::planted(crate::encrypted::plant::Plant::PlainView) {
        ObjectRefStore::new(Arc::clone(&objects))
    } else {
        ObjectRefStore::expecting(Arc::clone(&objects), key)
    };
    (objects, Arc::new(refs))
}

/// The client of `remote`'s bucket ([`connect`]).
async fn client(remote: &Remote) -> S3Store {
    let env = |name: &str| std::env::var(name).ok();
    match fixed_keys(env) {
        Some(keys) => {
            S3Store::new(
                &remote.endpoint,
                &remote.bucket,
                &keys.key,
                &keys.secret,
                &keys.region,
                true,
            )
            .await
        }
        None => {
            let region = ambient_region(env);
            S3Store::from_env(Some(&remote.endpoint), &remote.bucket, region, true).await
        }
    }
}

/// What a client of fixed keys signs with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixedKeys {
    /// `AWS_ACCESS_KEY_ID`.
    pub key: String,
    /// `AWS_SECRET_ACCESS_KEY`.
    pub secret: String,
    /// The region, as [`region`] reads it.
    pub region: String,
}

/// The fixed keys the client signs with, read through `env`:
/// `AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY`, where both are set
/// and `AWS_SESSION_TOKEN` is unset or empty, and the region they sign
/// in. Keys that come with a token are temporary, and the client of
/// fixed keys would sign without the token, so every request would be
/// refused: those go to the ambient chain, which sends all three (Codex
/// on #118).
pub fn fixed_keys(env: impl Fn(&str) -> Option<String>) -> Option<FixedKeys> {
    if env("AWS_SESSION_TOKEN").is_some_and(|token| !token.is_empty()) {
        return None;
    }
    Some(FixedKeys {
        key: env("AWS_ACCESS_KEY_ID")?,
        secret: env("AWS_SECRET_ACCESS_KEY")?,
        region: region(&env),
    })
}

/// The region the ambient chain's client is given, read through `env`:
/// [`REGION`] where `AWS_REGION` is unset or empty, as with fixed keys
/// ([`region`]); else none, and the SDK reads `AWS_REGION` itself. An
/// empty one was left to the SDK (#118's review, 2.4).
pub fn ambient_region(env: impl Fn(&str) -> Option<String>) -> Option<&'static str> {
    env("AWS_REGION")
        .filter(|region| !region.is_empty())
        .is_none()
        .then_some(REGION)
}

/// The region a client of fixed keys signs in, read through `env`:
/// `AWS_REGION` where it is set and not empty, else [`REGION`] (F5 of
/// #118's review: a bucket in another region refused every request).
pub fn region(env: impl Fn(&str) -> Option<String>) -> String {
    env("AWS_REGION")
        .filter(|region| !region.is_empty())
        .unwrap_or_else(|| REGION.to_owned())
}

/// [`place`] in the bucket `remote` names, within [`PLACE_LIMIT`]:
/// what `create` calls. The making of the client counts in the limit
/// too, and what the work leaves on the runtime at the limit, a name
/// lookup that hangs, is not waited for ([`Runtime`]; Codex on #118).
pub fn place_within(remote: &Remote, size: u64) -> Result<Placed, String> {
    within(PLACE_LIMIT, async {
        // A plain volume's: `create` of an encrypted one is step f5's.
        let (objects, refs) = connect(remote, None).await;
        place(objects, refs, remote, size).await
    })
}

/// [`head_of`] on a runtime of its own, ended at [`PLACE_LIMIT`].
pub fn head_within(remote: &Remote, size: u64) -> Result<Placed, String> {
    within(PLACE_LIMIT, async {
        // A plain volume's: `create` of an encrypted one is step f5's.
        let (objects, refs) = connect(remote, None).await;
        head_of(objects, refs, remote, size).await
    })
}

/// Test hook `create --cache-of-head` (M3.1c's rigs): the head of the
/// volume of `remote` in `store` and `refs`, as [`Placed::Head`], where
/// the volume is there, of `size` bytes and of skyzfsd's shards; else
/// why not. Unlike [`place`], a volume that has been served is taken:
/// the cache volume made from its head uploads to it, under a lease of
/// its own, and nothing else may serve it meanwhile (the rig's
/// business). A clone is refused.
pub async fn head_of<S, R>(store: S, refs: R, remote: &Remote, size: u64) -> Result<Placed, String>
where
    S: ObjectStore,
    R: RefStore,
{
    let vol = remote.id;
    let named = format!("the volume {} in object storage", remote.name);
    let read = |what: &'static str, e: &dyn std::fmt::Display| {
        format!("reading the {what} of {named}: {e}")
    };
    let head = refs
        .get(vol, "head")
        .await
        .map_err(|e| read("head", &e))?
        .ok_or_else(|| format!("{named} has no head: there is no base to take"))?;
    let block = store
        .get(&keys::superblock(vol, 0), None)
        .await
        .map_err(|e| read("superblock", &e))?;
    let superblock = Superblock::decode(&block).map_err(|e| read("superblock", &e))?;
    if (superblock.size, superblock.shard_bytes) != (size, SHARD_BYTES) {
        return Err(format!(
            "{named} holds {} bytes in shards of {}, not {size} in shards of {SHARD_BYTES}",
            superblock.size, superblock.shard_bytes
        ));
    }
    let clone = store
        .exists(&keys::clone_base(vol))
        .await
        .map_err(|e| read("clone base", &e))?;
    if clone {
        return Err(format!("{named} is a clone of another volume"));
    }
    Ok(Placed::Head(head.commit))
}

/// `work` on a runtime of its own, ended at `limit`, with no wait for
/// what it leaves on the runtime ([`Runtime`]).
pub(crate) fn within<T>(
    limit: Duration,
    work: impl std::future::Future<Output = Result<T, String>>,
) -> Result<T, String> {
    let runtime = runtime().map_err(|e| format!("a runtime for object storage: {e}"))?;
    runtime
        .block_on(async { tokio::time::timeout(limit, work).await })
        .map_err(|e| format!("a runtime for object storage: {e}"))?
        .unwrap_or_else(|_| {
            Err(format!(
                "object storage did not answer within {} s",
                limit.as_secs()
            ))
        })
}

/// What [`place`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placed {
    /// It made the volume.
    Made,
    /// It found the volume as a create leaves it, and took it.
    Found,
    /// Test hook `create --cache-of-head`: it found the volume with this
    /// head, the base of the `cache` volume made from it ([`head_of`]).
    Head([u8; 32]),
}

impl Placed {
    /// In words, for `create`'s line.
    pub fn said(self) -> &'static str {
        match self {
            Placed::Made => "made",
            Placed::Found => "found empty",
            Placed::Head(_) => "its head taken as the cache volume's base",
        }
    }
}

/// Make the volume of `remote`, of `size` bytes, in `store` and `refs`,
/// or take it where a create left it: see the module's documentation.
/// The error says why it is refused.
pub async fn place<S, R>(store: S, refs: R, remote: &Remote, size: u64) -> Result<Placed, String>
where
    S: ObjectStore + Clone,
    R: RefStore + Clone,
{
    let vol = remote.id;
    let named = format!("the volume {} in object storage", remote.name);
    unserved(&refs, vol, &named).await?;
    let head = refs
        .get(vol, "head")
        .await
        .map_err(|e| format!("reading the head of {named}: {e}"))?;
    let Some(head) = head else {
        // A clone cut off before its head leaves a superblock that may be
        // of this size and shards, and a clone base: the name is the
        // clone's, which its own command takes again, and is not taken
        // here (D3 of #210's review).
        let begun = store
            .exists(&keys::clone_base(vol))
            .await
            .map_err(|e| format!("reading the clone base of {named}: {e}"))?;
        if begun {
            return Err(format!(
                "{named} has no head, and a clone was begun under the name. The name is \
                 another volume's"
            ));
        }
        let there = reserve(&store, vol, size)
            .await
            .map_err(|e| format!("making {named}: {e}"))?;
        if let Some(superblock) = there {
            if (superblock.size, superblock.shard_bytes) != (size, SHARD_BYTES) {
                return Err(refused_over(&refs, remote, &named, &superblock, size).await);
            }
        }
        match Engine::create_volume(
            store.clone(),
            refs.clone(),
            vol,
            size,
            engine_config(0, Encryption::Plain),
        )
        .await
        {
            Ok(_) => return Ok(Placed::Made),
            // Another create of the name, of this size and shards (the
            // superblock is of them), swapped its head in first (#118's
            // review, 2.2): what it made is looked at as any volume found
            // under the name, its lease row first.
            Err(EngineError::Conflict) => {
                unserved(&refs, vol, &named).await?;
                let head = refs
                    .get(vol, "head")
                    .await
                    .map_err(|e| format!("reading the head of {named}: {e}"))?;
                let Some(head) = head else {
                    return Err(format!("making {named}: {}", EngineError::Conflict));
                };
                return found(&store, vol, &named, &head, size).await;
            }
            Err(e) => return Err(format!("making {named}: {e}")),
        }
    };
    found(&store, vol, &named, &head, size).await
}

/// The words of an encrypted create whose name another create took
/// (M4.5f step f5): the same whichever passphrase either was given.
pub const TAKEN: &str = "the name is taken by another create: its superblock in object storage is \
                         not this create's";

/// An encrypted create's `sb/0` (M4.5f step f5, `crate::create`'s
/// steps 2 and 3): `superblock`, S, put where there is none
/// (`IfNoneMatch`); on a 412 the object there is read back, and taken
/// where it is S (this create's own put, its reply lost) or a successor
/// that `key` verifies for `vol` (its lineage, key id and KCV, by the
/// MAC under the key: no KDF) with a higher generation. The bytes there;
/// anything else is [`PlaceError::Taken`](crate::create::PlaceError),
/// a store error `Failed`.
pub async fn reserve_sealed<S: ObjectStore>(
    store: &S,
    vol: skynbd_types::VolumeId,
    superblock: &[u8],
    key: &LineageKey,
) -> Result<Vec<u8>, crate::create::PlaceError> {
    use crate::create::plant::{planted, Plant};
    use crate::create::PlaceError;
    let at = keys::superblock(vol, 0);
    let bytes = superblock.to_vec();
    let put = if planted(Plant::UnconditionalSb) {
        store.put(&at, bytes.into()).await
    } else {
        store
            .put_if(&at, bytes.into(), Precondition::IfNoneMatch)
            .await
            .map(|_| ())
    };
    match put {
        Ok(()) => Ok(superblock.to_vec()),
        Err(StoreError::PreconditionFailed(_)) => {
            let there = store
                .get(&at, None)
                .await
                .map_err(|e| PlaceError::Failed(format!("reading the superblock there: {e}")))?;
            if there[..] == *superblock || successor(&there, superblock, key, vol) {
                Ok(there.to_vec())
            } else {
                Err(PlaceError::Taken(TAKEN.into()))
            }
        }
        Err(e) => Err(PlaceError::Failed(format!(
            "writing the superblock where there is none: {e}"
        ))),
    }
}

/// Whether `there` is a successor of `ours` under `key` for `vol`: it
/// verifies under the key (no KDF) and its generation is higher.
fn successor(there: &[u8], ours: &[u8], key: &LineageKey, vol: skynbd_types::VolumeId) -> bool {
    use skynbd_format::UnverifiedSuperblock;
    // No expectation is needed: `key` is S's own, and `verify` requires
    // the superblock's lineage id and key id to be the key's, its MAC to
    // hold under the key for `vol` (which binds the lineage and key id
    // too), and its KCV to be the key's. That is all an expectation
    // would add, from the same key.
    let generation = |bytes: &[u8]| {
        UnverifiedSuperblock::parse(bytes)
            .and_then(|parsed| parsed.verify(key, vol, None))
            .map(|verified| verified.generation())
            .ok()
    };
    matches!((generation(there), generation(ours)), (Some(t), Some(o)) if t > o)
}

/// An encrypted create's volume (M4.5f step f5, `crate::create`'s step
/// 4): no lease row of a serve, then `Engine::create_reserved` on
/// `there` under `refs`, sealed under `key`; a head there already is
/// taken where it is the empty commit a create makes. With the mark of
/// the refs version it ends at (`refs.mark`'s first). Only a superblock
/// in object storage that is not `there` is
/// [`PlaceError::Taken`](crate::create::PlaceError): any other refusal is
/// of the volume this create's key made, and keeps its files.
pub async fn make_sealed<S: ObjectStore + Clone>(
    store: S,
    refs: Arc<ObjectRefStore<S>>,
    remote: &Remote,
    there: &[u8],
    key: &Arc<LineageKey>,
) -> Result<(Placed, MarkFile), crate::create::PlaceError> {
    use crate::create::PlaceError;
    let vol = remote.id;
    let named = format!("the volume {} in object storage", remote.name);
    unserved(&refs, vol, &named)
        .await
        .map_err(PlaceError::Failed)?;
    let made = Engine::create_reserved(
        store.clone(),
        Arc::clone(&refs),
        vol,
        there,
        engine_config(0, Encryption::Sealed(Arc::clone(key))),
    )
    .await;
    let placed = match made {
        Ok(_) => Placed::Made,
        Err(EngineError::VolumeExists(_)) => return Err(PlaceError::Taken(TAKEN.into())),
        // An earlier run of this create swapped its head in, or another
        // run of it now: what is there is looked at as `place` looks at
        // a volume found, its lease row first.
        Err(EngineError::Conflict) => {
            unserved(&refs, vol, &named)
                .await
                .map_err(PlaceError::Failed)?;
            let head = refs
                .get(vol, "head")
                .await
                .map_err(|e| PlaceError::Failed(format!("reading the head of {named}: {e}")))?
                .ok_or_else(|| {
                    PlaceError::Failed(format!("making {named}: {}", EngineError::Conflict))
                })?;
            let size = skynbd_format::UnverifiedSuperblock::parse(there)
                .and_then(|parsed| parsed.verify(key, vol, None))
                .map(|verified| verified.plain().size)
                .map_err(|e| PlaceError::Failed(format!("the superblock: {e}")))?;
            found_as_created(&store, vol, &named, &head, size)
                .await
                .map_err(PlaceError::Failed)?
        }
        Err(e) => return Err(PlaceError::Failed(format!("making {named}: {e}"))),
    };
    let mark = marked(&refs, remote, key)
        .await
        .map_err(PlaceError::Failed)?;
    Ok((placed, mark))
}

/// The mark of the refs version `refs` holds now, for the volume of
/// `remote` under `key`.
pub(crate) async fn marked<S: ObjectStore>(
    refs: &ObjectRefStore<S>,
    remote: &Remote,
    key: &LineageKey,
) -> Result<MarkFile, String> {
    let named = format!("the volume {} in object storage", remote.name);
    let view = refs
        .version_view(remote.id)
        .await
        .map_err(|e| format!("reading the refs of {named}: {e}"))?
        .ok_or_else(|| format!("{named} has no refs"))?;
    let identity = crate::encrypted::identity_of(remote.id, key)
        .map_err(|e| format!("the key's identity: {e}"))?;
    MarkFile::of(identity, &view).ok_or_else(|| format!("the refs of {named} name no head"))
}

/// Test hook `create --cache-of-head` on an encrypted volume (M4.5f step
/// f5): [`head_of`] with `sb/0` verified under `key` (no KDF: the caller
/// unlocked it) and the head read through `refs`, sealed under `key`;
/// with the mark of the refs version read after it.
pub async fn head_sealed<S: ObjectStore + Clone>(
    store: S,
    refs: Arc<ObjectRefStore<S>>,
    remote: &Remote,
    size: u64,
    key: &Arc<LineageKey>,
) -> Result<(Placed, MarkFile), String> {
    let vol = remote.id;
    let named = format!("the volume {} in object storage", remote.name);
    let read = |what: &'static str, e: &dyn std::fmt::Display| {
        format!("reading the {what} of {named}: {e}")
    };
    let head = refs
        .get(vol, "head")
        .await
        .map_err(|e| read("head", &e))?
        .ok_or_else(|| format!("{named} has no head: there is no base to take"))?;
    let block = store
        .get(&keys::superblock(vol, 0), None)
        .await
        .map_err(|e| read("superblock", &e))?;
    let superblock = skynbd_format::UnverifiedSuperblock::parse(&block)
        .and_then(|parsed| parsed.verify(key, vol, None))
        .map_err(|e| read("superblock", &e))?;
    let plain = superblock.plain();
    if (plain.size, plain.shard_bytes) != (size, SHARD_BYTES) {
        return Err(format!(
            "{named} holds {} bytes in shards of {}, not {size} in shards of {SHARD_BYTES}",
            plain.size, plain.shard_bytes
        ));
    }
    let clone = store
        .exists(&keys::clone_base(vol))
        .await
        .map_err(|e| read("clone base", &e))?;
    if clone {
        return Err(format!("{named} is a clone of another volume"));
    }
    let mark = marked(&refs, remote, key).await?;
    Ok((Placed::Head(head.commit), mark))
}

/// No lease row for `vol`, `named` in words, or one that a delete of the
/// name let go: a volume that a daemon has served is not one a create
/// left. A lease of `skyzfsd delete --clone` ([`crate::clone::delete::HOLDER`])
/// is no serve at any epoch once it is let go: what was under the name
/// is deleted, and what is there now was made since (the lead's ruling
/// on #233's D1 and D3). One not let go is refused: the delete was cut
/// off, or runs now, and what it leaves is neither another volume nor
/// free (a pin may be left on its source).
pub(crate) async fn unserved<R: RefStore>(
    refs: &R,
    vol: skynbd_types::VolumeId,
    named: &str,
) -> Result<(), String> {
    let lease = refs
        .lease_get(vol)
        .await
        .map_err(|e| format!("reading the lease of {named}: {e}"))?;
    match lease {
        None => Ok(()),
        Some(lease) if lease.holder == crate::clone::delete::HOLDER => {
            if lease.expires_at_ms == 0 {
                Ok(())
            } else {
                Err(format!(
                    "{named}: its lease is held by a delete, at epoch {}: a delete of the name \
                     was cut off or runs now. Run `skyzfsd delete --clone` of the name, with its \
                     source, to its end first",
                    lease.epoch
                ))
            }
        }
        Some(lease) => Err(format!(
            "{named} has been served: its lease names {} at epoch {}. The name is another \
             volume's",
            lease.holder, lease.epoch
        )),
    }
}

/// `Found` where the volume `vol` (`named` in words), whose head is
/// `head`, is as a create of `size` bytes leaves it; else why it is
/// another volume's.
async fn found<S: ObjectStore>(
    store: &S,
    vol: skynbd_types::VolumeId,
    named: &str,
    head: &skynbd_refs::RefValue,
    size: u64,
) -> Result<Placed, String> {
    let read = |what: &'static str, e: &dyn std::fmt::Display| {
        format!("reading the {what} of {named}: {e}")
    };
    let block = store
        .get(&keys::superblock(vol, 0), None)
        .await
        .map_err(|e| read("superblock", &e))?;
    let superblock = Superblock::decode(&block).map_err(|e| read("superblock", &e))?;
    if superblock.size != size {
        return Err(format!(
            "{named} holds {} bytes, not {size}. The name is another volume's",
            superblock.size
        ));
    }
    if superblock.shard_bytes != SHARD_BYTES {
        return Err(format!(
            "{named} has shards of {} bytes, not {SHARD_BYTES}: it was not made by skyzfsd. The \
             name is another volume's",
            superblock.shard_bytes
        ));
    }
    found_as_created(store, vol, named, head, size).await
}

/// The rest of [`found`] once the superblock is checked (an encrypted
/// create's too, whose superblock is verified under its key): not a
/// clone, and its head the empty commit a create of `size` bytes makes.
async fn found_as_created<S: ObjectStore>(
    store: &S,
    vol: skynbd_types::VolumeId,
    named: &str,
    head: &skynbd_refs::RefValue,
    size: u64,
) -> Result<Placed, String> {
    let read = |what: &'static str, e: &dyn std::fmt::Display| {
        format!("reading the {what} of {named}: {e}")
    };
    let clone = store
        .exists(&keys::clone_base(vol))
        .await
        .map_err(|e| read("clone base", &e))?;
    if clone {
        return Err(format!(
            "{named} is a clone of another volume: what it reads is its base's. The name is \
             another volume's"
        ));
    }
    let object = store
        .get(&keys::commit(vol, &head.commit), None)
        .await
        .map_err(|e| read("head commit", &e))?;
    let commit = Commit::decode(&object).map_err(|e| read("head commit", &e))?;
    let empty = empty_index(size).map_err(|e| format!("the empty shard index: {e}"))?;
    if !as_created(&commit, vol, &empty) {
        return Err(format!(
            "{named} holds data: its head is not the empty commit a create makes. The name is \
             another volume's"
        ));
    }
    Ok(Placed::Found)
}

/// Write the superblock of a create of `size` bytes where there is none,
/// and only there (Codex on #118). `Engine::create_volume` writes the
/// superblock unconditionally before its head's compare-and-swap: of two
/// creates of the name that both read no head, the one that loses the
/// swap would otherwise have written its superblock over the winner's. A
/// create goes on to the engine only where this write made the
/// superblock, or where the one there is of its own size and shards, so
/// that any superblock the engine writes again is the same but for its
/// time. `None` where this write made it; else the superblock there.
///
/// The conditional write is no new demand on the store: the refs' swaps
/// are conditional writes in it too.
async fn reserve<S: ObjectStore>(
    store: &S,
    vol: skynbd_types::VolumeId,
    size: u64,
) -> Result<Option<Superblock>, String> {
    let created_at_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        });
    let superblock = Superblock {
        vol_id: vol,
        size,
        format_major: 1,
        created_at_ms,
        shard_bytes: SHARD_BYTES,
    }
    .encode()
    .map_err(|e| format!("the superblock: {e}"))?;
    let key = keys::superblock(vol, 0);
    match store
        .put_if(&key, superblock.into(), Precondition::IfNoneMatch)
        .await
    {
        Ok(_) => Ok(None),
        Err(StoreError::PreconditionFailed(_)) => {
            let there = store
                .get(&key, None)
                .await
                .map_err(|e| format!("reading the superblock there: {e}"))?;
            Superblock::decode(&there)
                .map(Some)
                .map_err(|e| format!("reading the superblock there: {e}"))
        }
        Err(e) => Err(format!("writing the superblock where there is none: {e}")),
    }
}

/// Why a create of `size` bytes is refused over `there`, a superblock of
/// another size or shards that another create of the name wrote. The
/// head is read again: where that create has made it, the name is that
/// volume's. Where there is still none, that create is under way or
/// stopped before its head, and the message names the object whose
/// deletion frees the name (the lead's ask on #118; a `create
/// --replace` that would do it is for later).
async fn refused_over<R: RefStore>(
    refs: &R,
    remote: &Remote,
    named: &str,
    there: &Superblock,
    size: u64,
) -> String {
    let what = format!("{} bytes in shards of {}", there.size, there.shard_bytes);
    let asked = format!("{size} in shards of {SHARD_BYTES}");
    match refs.get(remote.id, "head").await {
        Ok(Some(_)) => format!(
            "{named} holds {what}, not {asked}: another create of the name made it first. The \
             name is another volume's"
        ),
        Ok(None) => {
            let same = if there.shard_bytes == SHARD_BYTES {
                format!("; a create with --size {} goes on with it", there.size)
            } else {
                String::new()
            };
            format!(
                "{named} has a superblock of {what}, not {asked}, and no head: another create of \
                 the name is under way, or stopped before its head. If none is under way, delete \
                 the object {} in the bucket {} to free the name{same}",
                keys::superblock(remote.id, 0),
                remote.bucket
            )
        }
        Err(e) => format!(
            "{named} has a superblock of {what}, not {asked}, from another create of the name, \
             and its head could not be read again: {e}"
        ),
    }
}

/// The hash of the shard index a create makes for a volume of `size`
/// bytes: every shard a hole, so that the volume reads as zeros.
fn empty_index(size: u64) -> Result<skynbd_types::NodeHash, skynbd_format::FormatError> {
    let shards = usize::try_from(size.div_ceil(SHARD_BYTES)).unwrap_or(usize::MAX);
    Node::ShardIndex(vec![None; shards]).content_hash()
}

/// Whether `commit` is the commit a create makes for `vol`, the time it
/// was made aside: no parent, segment or group, no flush, written under
/// no lease, a checkpoint, and the index `empty` ([`empty_index`]). A
/// commit with no parent, segment or group is not enough: a clone's
/// first commit is one, with its base's index (Codex on #118).
fn as_created(
    commit: &Commit,
    vol: skynbd_types::VolumeId,
    empty: &skynbd_types::NodeHash,
) -> bool {
    commit.vol_id == vol
        && commit.parent.is_none()
        && commit.segments.is_empty()
        && commit.group.is_none()
        && commit.flush_seq == 0
        && commit.epoch == 0
        && commit.kind == CommitKind::Checkpoint
        && commit.shard_index == *empty
}

/// What the start's take of the lease found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AtStart {
    /// Taken, at this epoch: the uploader's thread starts.
    Taken {
        /// The epoch.
        epoch: u64,
    },
    /// Another holder has it, and `--serve-without-upload` serves the
    /// volume with no uploader.
    Another {
        /// The holder.
        holder: String,
        /// Its epoch.
        epoch: u64,
    },
    /// Object storage could not be reached, or did not answer within the
    /// limit, and why: the volume is served, and the uploader's thread
    /// takes the lease when it can.
    Unreached(String),
    /// The keeper refused before any take (M4.5f): an encrypted volume's
    /// step 8 refused its superblock (`sb_refused`), or a refs store of
    /// the other expectation. The volume is served, and nothing is
    /// uploaded by this instance: the uploader's thread starts to say so,
    /// and answers the channel's publishes `stopped`.
    Refused(String),
}

impl AtStart {
    /// Whether the uploader's thread starts: there is a lease, or one may
    /// come.
    pub fn uploads(&self) -> bool {
        !matches!(self, AtStart::Another { .. })
    }

    /// The daemon's line about it.
    pub fn said(&self, spent: Duration) -> String {
        let ms = spent.as_millis();
        match self {
            AtStart::Taken { epoch } => format!("lease: held at epoch {epoch}, taken in {ms} ms"),
            AtStart::Another { holder, epoch } => format!(
                "lease: held by {holder} at epoch {epoch}: served with no upload \
                 (--serve-without-upload)"
            ),
            AtStart::Unreached(why) => format!(
                "lease: none after {ms} ms: {why}. Served, and the uploader takes the lease \
                 when it can"
            ),
            AtStart::Refused(why) => {
                format!("lease: not taken: {why}. Served, and nothing is uploaded by this instance")
            }
        }
    }
}

/// The lease at the start: the runtime and the lease's keeper that the
/// uploader's thread takes over afterwards.
pub struct Start<R> {
    runtime: Runtime,
    keeper: Keeper<R>,
    serve_without_upload: bool,
    limit: Duration,
    found: Option<AtStart>,
    spent: Duration,
}

impl<R: RefStore> Start<R> {
    /// The lease kept by `keeper`, taken on `runtime` within
    /// [`LEASE_LIMIT`]. With `serve_without_upload`, another holder's
    /// lease does not refuse the volume.
    pub fn new(runtime: Runtime, keeper: Keeper<R>, serve_without_upload: bool) -> Self {
        Self {
            runtime,
            keeper,
            serve_without_upload,
            limit: LEASE_LIMIT,
            found: None,
            spent: Duration::ZERO,
        }
    }

    /// The same, with another limit, for the tests.
    pub fn with_limit(self, limit: Duration) -> Self {
        Self { limit, ..self }
    }

    /// Take the lease (the module's documentation). `Err` refuses the
    /// volume, with why: another holder has it, and the operator did not
    /// say `--serve-without-upload`.
    pub fn take(&mut self) -> Result<(), String> {
        let began = Instant::now();
        let (keeper, limit) = (&mut self.keeper, self.limit);
        let taken = self
            .runtime
            .block_on(async move { tokio::time::timeout(limit, keeper.keep()).await.cloned() });
        self.spent += began.elapsed();
        if let Some(refused) = self.keeper.refused() {
            self.found = Some(AtStart::Refused(refused.to_string()));
            return Ok(());
        }
        let found = match taken {
            Ok(Ok(LeaseState::Held { epoch, .. } | LeaseState::Unsure { epoch, .. })) => {
                AtStart::Taken { epoch }
            }
            Ok(Ok(LeaseState::Lost { holder, epoch })) if !self.serve_without_upload => {
                return Err(format!(
                    "another holder has the volume's lease in object storage: {holder} at \
                     epoch {epoch}. Nothing was served, and this refusal did not fail the volume. \
                     --serve-without-upload serves it with no upload"
                ));
            }
            Ok(Ok(LeaseState::Lost { holder, epoch })) => AtStart::Another { holder, epoch },
            Ok(Ok(LeaseState::None(why))) => {
                AtStart::Unreached(format!("object storage could not be reached: {why}"))
            }
            Ok(Err(_)) => AtStart::Unreached(format!(
                "object storage did not answer within {} ms",
                limit.as_millis()
            )),
            Err(e) => AtStart::Unreached(format!("the uploader's runtime: {e}")),
        };
        self.found = Some(found);
        Ok(())
    }

    /// What the take found, and how long it took: `None` before a take.
    pub fn found(&self) -> Option<(&AtStart, Duration)> {
        self.found.as_ref().map(|found| (found, self.spent))
    }

    /// What the status shows before the uploader's first turn.
    pub fn shown(&self) -> Option<UploadShown> {
        let shown = match self.found.as_ref()? {
            AtStart::Another { holder, epoch } => {
                return Some(UploadShown {
                    state: UploadStateShown::NoLease,
                    why: Text::new(&format!("held by {holder} at epoch {epoch}")),
                    holder: Text::new(holder),
                    epoch: *epoch,
                    ..UploadShown::default()
                })
            }
            AtStart::Taken { .. } => Shown {
                state: State::Idle,
                lease: self.keeper.state().clone(),
                figures: Figures::default(),
                publishes: Default::default(),
                sweeps: None,
            },
            AtStart::Unreached(why) => Shown {
                state: State::NoLease(why.clone()),
                lease: LeaseState::None(why.clone()),
                figures: Figures::default(),
                publishes: Default::default(),
                sweeps: None,
            },
            AtStart::Refused(why) => Shown {
                state: match self.keeper.refused() {
                    Some(skyzfs_upload::Refused::Expectation(_)) => State::Stopped(why.clone()),
                    _ => State::SbRefused(why.clone()),
                },
                lease: LeaseState::None(why.clone()),
                figures: Figures::default(),
                publishes: Default::default(),
                sweeps: None,
            },
        };
        Some(shown_of(&shown, self.keeper.holder()))
    }

    /// The lease's time, in milliseconds.
    pub fn ttl_ms(&self) -> u64 {
        self.keeper.ttl_ms()
    }

    /// The runtime and the keeper, for the uploader's thread.
    pub fn into_parts(self) -> (Runtime, Keeper<R>) {
        (self.runtime, self.keeper)
    }
}

/// The uploads of a volume with a place in object storage, from the
/// serve's start to the uploader's thread: the client, and the lease
/// taken at the start.
pub struct Uploads {
    vol: skynbd_types::VolumeId,
    remote: Remote,
    holder: String,
    views: Views,
    start: Start<Refs>,
    /// An encrypted volume's key and what the status says of it (M4.5f);
    /// `None` for a plain volume.
    crypto: Option<Arc<Crypto>>,
    /// An encrypted volume's refs mark (step f4); `None` for a plain one.
    mark: Option<Arc<Mark>>,
    /// Whether the uploader's driver makes its start check: false under
    /// the test build's `--plant no-start-check` ([`Uploads::skip_start_check`]).
    #[cfg(all(target_os = "linux", feature = "test-hooks"))]
    start_check: bool,
}

impl Uploads {
    /// The client of `remote`'s bucket, on a runtime of one thread, and
    /// the lease of `holder` for `ttl_s` seconds, not yet taken. With
    /// `serve_without_upload`, another holder's lease does not refuse the
    /// volume. Nothing is asked of object storage here.
    ///
    /// An encrypted volume gives `key` (M4.5f): its views are sealed
    /// under it, the meter counts what it adds, and step 8
    /// ([`SbCheck`]) is made before the lease's first take. The lease's
    /// keeper compares its refs store with what `remote` says the
    /// volume's refs are before its first request, plain or sealed.
    pub fn new(
        remote: &Remote,
        holder: String,
        ttl_s: u64,
        serve_without_upload: bool,
        key: Option<UploadKey>,
    ) -> io::Result<Self> {
        let runtime = runtime()?;
        // An encrypted volume's refs mark (step f4), the guard of every
        // write of its three views, written at most once per renewal.
        let mark = match (&key, remote.encryption.as_ref()) {
            (Some(key), Some(_)) => {
                let identity = crate::encrypted::identity_of(remote.id, key.crypto.key())
                    .map_err(|e| io::Error::other(format!("the key's check value: {e}")))?;
                let lazy = Duration::from_millis(ttl_s.saturating_mul(1000) / 3);
                let mark = Mark::new(
                    identity,
                    key.mark.clone(),
                    Box::new(crate::encrypted::DirFiles(key.dir.clone())),
                    lazy.max(Duration::from_secs(1)),
                )
                .map_err(|e| io::Error::other(e.to_string()))?;
                key.crypto.set_mark(Arc::clone(&mark));
                Some(mark)
            }
            _ => None,
        };
        let views = runtime.block_on(connect_views(
            remote,
            key.as_ref().map(|key| Arc::clone(key.crypto.key())),
            mark.clone().map(|mark| mark as Arc<dyn RefsGuard>),
        ))?;
        let mut keeper = Keeper::new(
            Arc::clone(&views.lease),
            remote.id,
            holder.clone(),
            ttl_s.saturating_mul(1000),
        )
        .expecting(crate::encrypted::ref_expectation(remote));
        let mut crypto = None;
        if let (Some(key), Some(encryption)) = (key, remote.encryption.as_ref()) {
            let check = SbCheck::new(
                Arc::clone(&views.lease_objects),
                remote.id,
                key.dir,
                encryption.expect,
                key.sb_copy,
                Arc::clone(&key.crypto),
                key.kdf,
            );
            // Step 8, then the mark's check (step f4), before the first take.
            let mut checks: Vec<Box<dyn StartCheck>> = vec![Box::new(check)];
            if let Some(mark) = &mark {
                checks.push(Box::new(MarkCheck::new(
                    Arc::clone(mark),
                    Arc::clone(&views.lease),
                    Arc::clone(&views.lease_objects),
                    remote.id,
                )));
            }
            keeper = keeper.with_start_check(Box::new(Chain::new(checks)));
            crypto = Some(key.crypto);
        }
        Ok(Self {
            vol: remote.id,
            remote: remote.clone(),
            holder,
            views,
            start: Start::new(runtime, keeper, serve_without_upload),
            crypto,
            mark,
            #[cfg(all(target_os = "linux", feature = "test-hooks"))]
            start_check: true,
        })
    }

    /// The test build's `serve --plant no-start-check`: the uploader's
    /// driver makes no start check (`skyzfs_upload::Driver`'s
    /// `skip_start_check`), so a `cache` volume restarted with no cut
    /// held starts as it did before M3.8 brought the check: eviction not
    /// allowed, and nothing judged until a cut's check.
    #[cfg(all(target_os = "linux", feature = "test-hooks"))]
    pub fn skip_start_check(&mut self) {
        self.start_check = false;
    }

    /// Whether the uploader's driver is to make its start check: false
    /// once [`Uploads::skip_start_check`] asked it not to.
    #[cfg(all(target_os = "linux", feature = "test-hooks"))]
    pub fn makes_start_check(&self) -> bool {
        self.start_check
    }

    /// The lease at the start.
    pub fn start(&mut self) -> &mut Start<Refs> {
        &mut self.start
    }

    /// The lease at the start, to read.
    pub fn started(&self) -> &Start<Refs> {
        &self.start
    }

    /// The volume's place in object storage: the channel's `look` reads
    /// its refs with a client of its own (work package M2.6a).
    pub fn remote(&self) -> &Remote {
        &self.remote
    }

    /// An encrypted volume's key and what the status says of it; `None`
    /// for a plain volume.
    pub fn crypto(&self) -> Option<&Arc<Crypto>> {
        self.crypto.as_ref()
    }

    /// An encrypted volume's refs mark (step f4): the channel's
    /// `accept-refs` writes it; `None` for a plain volume.
    pub fn mark(&self) -> Option<&Arc<Mark>> {
        self.mark.as_ref()
    }

    /// Start the uploader's thread over `desk`, posting with `publish`:
    /// see [`Uploading::start`]. Its remote writes as `holder` under the
    /// epoch the lease holds when its first turn makes it.
    ///
    /// `kill` is `serve --kill-at-upload`, which only a build with the
    /// test hooks takes (`crate::kill`); a default build has none.
    /// A build with the test hooks also puts `serve --plant
    /// no-start-check` around the uploader (`Planted`), as
    /// `Uploads::skip_start_check` asked.
    pub fn begin(
        self,
        desk: Arc<Desk>,
        publishes: Publishes,
        publish: impl FnMut(UploadShown) + Send + 'static,
        kill: Option<crate::cli::KillAt>,
    ) -> io::Result<Uploading> {
        let (runtime, keeper) = self.start.into_parts();
        let Views {
            meter,
            cut: (objects, refs),
            publish: (publish_objects, publish_refs),
            ..
        } = self.views;
        let (holder, vol) = (self.holder, self.vol);
        let mut publishes = publishes;
        publishes.meter = Some(meter);
        if let Some(encryption) = publishes.encryption.as_mut() {
            encryption.crypto = self.crypto.clone();
        }
        publishes.mark = self.mark.clone();
        publishes.sweeps = checked_sweeps(publishes.sweeps.take(), self.mark.as_ref(), &refs, vol);
        let base_pin = publishes.base_pin;
        let sealed = encryption_of(self.crypto.as_ref().map(|crypto| crypto.key()));
        #[cfg(all(target_os = "linux", feature = "test-hooks"))]
        {
            let start_check = self.start_check;
            let die = crate::kill::sigkill();
            let carry = crate::kill::Carry::new(kill, Arc::clone(&die), crate::kill::said());
            let bases = crate::kill::KillBases::new(kill, Arc::clone(&die));
            let make = crate::kill::maker_publishing(
                (objects, refs),
                (publish_objects, publish_refs),
                holder,
                vol,
                base_pin,
                sealed,
                kill,
                die,
                carry.clone(),
            );
            match (carry, bases) {
                (Some(carry), _) => {
                    let around = Planted::new(carry, start_check);
                    Uploading::start(runtime, keeper, make, desk, publishes, publish, around)
                }
                (None, Some(bases)) => {
                    let around = Planted::new(bases, start_check);
                    Uploading::start(runtime, keeper, make, desk, publishes, publish, around)
                }
                (None, None) => {
                    let around = Planted::new(Plain, start_check);
                    Uploading::start(runtime, keeper, make, desk, publishes, publish, around)
                }
            }
        }
        #[cfg(not(all(target_os = "linux", feature = "test-hooks")))]
        {
            let _ = kill;
            let make = maker_publishing(
                (objects, refs),
                (publish_objects, publish_refs),
                holder,
                vol,
                base_pin,
                sealed,
            );
            Uploading::start(runtime, keeper, make, desk, publishes, publish, Plain)
        }
    }
}

/// What the uploader's thread puts around the uploader: nothing in a
/// default build ([`Plain`]). A build with the test hooks puts the hook of
/// `--kill-at-upload carry-put:N` and `carry-swap:N` there
/// (`crate::kill::Carry`), which must see the store's cuts offered and
/// read, and the channel's publishes and the uploader's answers to them,
/// and says whether the driver makes its start check, which `--plant
/// no-start-check` skips (`Planted`).
pub trait Around: Send + 'static {
    /// The uploader's store.
    type Local: skyzfs_upload::Local;
    /// The uploader's store, over `queued`, the queue's side of the desk.
    fn local(&self, queued: Queued) -> Self::Local;
    /// The channel's requests as the uploader reads them, from `inbox`.
    /// Called on the uploader's runtime.
    fn inbox(
        &self,
        inbox: tokio::sync::mpsc::Receiver<Control>,
    ) -> tokio::sync::mpsc::Receiver<Control>;
    /// After each post of the uploader, which follows each request it
    /// answered, on its thread, with the publishes that ended in it.
    fn posted(&self, ended: &[(String, Progress)]);
    /// Whether the uploader's driver makes its start check: true but
    /// under the test build's `--plant no-start-check` ([`Planted`]).
    #[cfg(all(target_os = "linux", feature = "test-hooks"))]
    fn start_check(&self) -> bool {
        true
    }
}

/// What a build with the test hooks puts around the uploader: `around`,
/// and whether the uploader's driver makes its start check, which `serve
/// --plant no-start-check` skips (`skyzfs_upload::Driver`'s
/// `skip_start_check`).
#[cfg(all(target_os = "linux", feature = "test-hooks"))]
pub struct Planted<A> {
    around: A,
    start_check: bool,
}

#[cfg(all(target_os = "linux", feature = "test-hooks"))]
impl<A> Planted<A> {
    /// `around`, its driver making its start check only if `start_check`.
    pub fn new(around: A, start_check: bool) -> Self {
        Self {
            around,
            start_check,
        }
    }
}

#[cfg(all(target_os = "linux", feature = "test-hooks"))]
impl<A: Around> Around for Planted<A> {
    type Local = A::Local;

    fn local(&self, queued: Queued) -> A::Local {
        self.around.local(queued)
    }

    fn inbox(
        &self,
        inbox: tokio::sync::mpsc::Receiver<Control>,
    ) -> tokio::sync::mpsc::Receiver<Control> {
        self.around.inbox(inbox)
    }

    fn posted(&self, ended: &[(String, Progress)]) {
        self.around.posted(ended)
    }

    fn start_check(&self) -> bool {
        self.start_check && self.around.start_check()
    }
}

/// Nothing around the uploader.
pub struct Plain;

impl Around for Plain {
    type Local = Queued;

    fn local(&self, queued: Queued) -> Queued {
        queued
    }

    fn inbox(
        &self,
        inbox: tokio::sync::mpsc::Receiver<Control>,
    ) -> tokio::sync::mpsc::Receiver<Control> {
        inbox
    }

    fn posted(&self, _ended: &[(String, Progress)]) {}
}

/// What is told of each publish that ends, after its line on standard
/// error: the request log's `ended` line in a build with the test hooks
/// (`crate::record`), nothing otherwise.
pub type Told = Box<dyn FnMut(&str, &Progress) + Send>;

/// What the uploader's thread publishes from: the attachment the daemon
/// serves (its attachment record's nonce; `None` where the record could
/// not be read, and every publish is then refused), the store's cut
/// state at the start (`InPlace::cut_state_id`: named from the start in
/// a store that holds cuts, as an uploading daemon's does, and changed
/// only at a start; F5 of the review of #127), and the channel's
/// requests. An inbox whose sender is gone (the
/// channel could not be made) is no longer read.
pub struct Publishes {
    /// The attachment record's nonce.
    pub attachment: Option<[u8; 16]>,
    /// The store's cut state.
    pub state: Option<[u8; 16]>,
    /// The store's rewind mark at the start
    /// (`skyzfs_upload::Publishing::set_rewound`).
    pub rewound: u64,
    /// The channel's requests.
    pub inbox: tokio::sync::mpsc::Receiver<Control>,
    /// Told of each publish that ends.
    pub told: Told,
    /// The meter of the uploads' bytes (M4.1): the uploader's driver
    /// charges each cut's attempt on it, and each post carries its
    /// figures. [`Uploads::begin`] gives its views' meter; `None`
    /// counts nothing, and posts no bytes.
    pub meter: Option<Arc<Meter>>,
    /// How the uploader sweeps the volume's objects (M4.4); `None` where
    /// it does not.
    pub sweeps: Option<skyzfs_upload::Sweeps>,
    /// Whether each commit writes the holder's base pin row: a `cache`
    /// volume's (M4.4, `EngineRemote::with_base_pin`).
    pub base_pin: bool,
    /// Where the status's encryption goes after each post (M4.5f,
    /// version 32); `None` posts none.
    pub encryption: Option<EncryptionPost>,
    /// An encrypted volume's refs mark (M4.5f step f4): [`Uploads::begin`]
    /// gives its own; `None` for a plain volume.
    pub mark: Option<Arc<Mark>>,
}

/// What an encrypted volume's step 8 and engine need of the start's
/// unlock (M4.5f): the key, `sb.copy`'s bytes as verified, the volume's
/// directory where `sb.copy` is replaced, and the KDF, which step 8 never
/// runs (only its plant does).
pub struct UploadKey {
    /// The key, and what the status says of it.
    pub crypto: Arc<Crypto>,
    /// `sb.copy` as verified at the start.
    pub sb_copy: Vec<u8>,
    /// The volume's directory.
    pub dir: std::path::PathBuf,
    /// The KDF.
    pub kdf: Arc<dyn skyzfs_crypt::Kdf + Send + Sync>,
    /// `refs.mark` as the start read it (step f4); `None` where there was
    /// none.
    pub mark: Option<MarkFile>,
}

/// Where the uploader's thread posts the status's encryption (M4.5f,
/// [`Board::post_encryption`](skyzfs_ublk::status::Board::post_encryption)),
/// from its figures and the meter's after each post. A plain volume's
/// posts every key 0.
pub struct EncryptionPost {
    /// The key and what the status says of it; `None`: a plain volume.
    /// [`Uploads::begin`] gives its own.
    pub crypto: Option<Arc<Crypto>>,
    /// Where it goes.
    pub post: Box<dyn FnMut(EncryptionShown) + Send>,
}

impl EncryptionPost {
    /// Post what the status says of the encryption, from the uploader's
    /// `figures` and the meter's `put_bytes_crypto`.
    fn post(&mut self, figures: &Figures, put_bytes_crypto: u64) {
        let shown = match &self.crypto {
            Some(crypto) => crypto.shown(Some(figures), put_bytes_crypto),
            None => crate::encrypted::shown_without_key(false),
        };
        (self.post)(shown);
    }
}

/// The daemon's line for the publish of `name` that ended as `progress`:
/// its answer in the channel's words.
pub fn publish_ended_said(name: &str, progress: &Progress) -> String {
    format!(
        "publish {name}: {}",
        crate::control::reply_of(progress).line()
    )
}

/// [`maker`], the publishes and retires through `publish` (the
/// objects and refs of the publish view, M4.1) and the engine through
/// `cut`, each refs object acting as `holder` under the epoch; each
/// commit writing the holder's base pin row where `base_pin` (a `cache`
/// volume's, M4.4), and a `complete` volume letting only the holder's row
/// go.
pub fn maker_publishing<S, F>(
    cut: (S, F),
    publish: (S, F),
    holder: String,
    vol: skynbd_types::VolumeId,
    base_pin: bool,
    encryption: Encryption,
) -> impl FnMut(u64) -> EngineRemote<S, Arc<ActingRefStore<F>>> + Send + 'static
where
    S: ObjectStore + Clone + 'static,
    F: RefStore + Clone + 'static,
{
    let ((objects, refs), (publish_objects, publish_refs)) = (cut, publish);
    move |epoch| {
        let acting = ActingRefStore::new(refs.clone(), holder.clone(), epoch);
        let publishing = ActingRefStore::new(publish_refs.clone(), holder.clone(), epoch);
        let config = engine_config(epoch, encryption.clone());
        let remote = EngineRemote::new(objects.clone(), Arc::new(acting), vol, config)
            .publishing_through(publish_objects.clone(), Arc::new(publishing));
        // The base pin row is the holder's own (B2 of the review of #313).
        if base_pin {
            remote.with_base_pin(&holder)
        } else {
            remote.with_instance(&holder)
        }
    }
}

/// The remote the uploader makes at its first take, under the lease's
/// `epoch`: the engine over `objects` of a plain volume, writing as
/// `holder` with every commit fenced by that epoch.
pub fn maker<S, F>(
    objects: S,
    refs: F,
    holder: String,
    vol: skynbd_types::VolumeId,
) -> impl FnMut(u64) -> EngineRemote<S, Arc<ActingRefStore<F>>> + Send + 'static
where
    S: ObjectStore + Clone + 'static,
    F: RefStore + Clone + 'static,
{
    move |epoch| {
        let acting = ActingRefStore::new(refs.clone(), holder.clone(), epoch);
        let config = engine_config(epoch, Encryption::Plain);
        EngineRemote::new(objects.clone(), Arc::new(acting), vol, config)
    }
}

/// A volume whose open is followed by a take of the lease, under the
/// volume's lock: [`Volume::open`] succeeds only where `take` does. A
/// take that refuses gives the lock back, held by `share` from the open
/// store, which is dropped, with [`OpenError::Refused`]. A volume whose
/// open fails is not taken for.
pub struct Leased<'a, V: Volume, F> {
    inner: &'a mut V,
    share: fn(&V::Open) -> V::Lock,
    take: F,
}

impl<'a, V: Volume, F: FnMut() -> Result<(), String>> Leased<'a, V, F> {
    /// `inner`, whose open is followed by `take`.
    pub fn new(inner: &'a mut V, share: fn(&V::Open) -> V::Lock, take: F) -> Self {
        Self { inner, share, take }
    }
}

impl<V: Volume, F: FnMut() -> Result<(), String>> Volume for Leased<'_, V, F> {
    type Lock = V::Lock;
    type Open = V::Open;

    fn lock(&mut self) -> Result<V::Lock, LockError> {
        self.inner.lock()
    }

    fn open(
        &mut self,
        lock: V::Lock,
        acknowledge_failure: bool,
    ) -> Result<(V::Open, u64), (OpenError, V::Lock)> {
        let (open, size) = self.inner.open(lock, acknowledge_failure)?;
        match (self.take)() {
            Ok(()) => Ok((open, size)),
            Err(why) => {
                let lock = (self.share)(&open);
                drop(open);
                Err((OpenError::Refused(why), lock))
            }
        }
    }
}

/// `sweeps`, each checked by `mark` where the volume has one (M4.5g): the
/// version of `vol`'s refs the sweep reads its roots from is read through
/// `refs` and judged by the mark's rules before any DELETE. A plain volume's
/// sweeps are as they were.
pub fn checked_sweeps<S: ObjectStore + 'static>(
    sweeps: Option<skyzfs_upload::Sweeps>,
    mark: Option<&Arc<Mark>>,
    refs: &Arc<ObjectRefStore<S>>,
    vol: skynbd_types::VolumeId,
) -> Option<skyzfs_upload::Sweeps> {
    match (sweeps, mark) {
        (Some(sweeps), Some(mark)) => Some(sweeps.checked_by(Arc::new(
            skyzfs_upload::SweepCheck::new(Arc::clone(mark), Arc::clone(refs), vol),
        ))),
        (sweeps, _) => sweeps,
    }
}

/// The sweeps' figures as the status file says them (M4.4, version
/// 31): all 0 where the uploader does not sweep.
pub fn sweeps_shown(f: Option<&skyzfs_upload::SweepFigures>) -> SweepsShown {
    use skynbd_engine::sweep::{Phase, SweepEnd};
    let mut out = SweepsShown::default();
    let Some(f) = f else {
        return out;
    };
    let ms = |d: std::time::Duration| u64::try_from(d.as_millis()).unwrap_or(u64::MAX);
    for (key, value) in [
        ("sweep_sweeping", 1),
        ("sweeps", f.sweeps),
        ("sweeps_done", f.done),
        ("sweeps_given_up", f.given_up),
        ("sweeps_refused", f.refused),
        ("sweeps_failed", f.failed),
        ("sweeps_given_up_in_a_row", f.given_up_in_a_row),
        ("sweep_deleted", f.deleted),
        ("sweep_deleted_bytes", f.deleted_bytes),
        ("sweep_longest_ms", ms(f.longest)),
        ("sweep_retired_since", f.retired_since),
        ("sweep_asked", u64::from(f.asked)),
        (
            "sweep_last_began_unix_ms",
            f.last_began_unix_ms.unwrap_or(0),
        ),
    ] {
        out.set(key, value);
    }
    out.last_why = match f.last_why {
        Some("forced") => SweepWhyShown::Forced,
        Some("asked") => SweepWhyShown::Asked,
        Some("first after the start") => SweepWhyShown::First,
        Some("growth") => SweepWhyShown::Growth,
        Some("after a retire") => SweepWhyShown::Retire,
        Some(_) => SweepWhyShown::Unsaid,
        None => SweepWhyShown::None,
    };
    if f.last_failed {
        out.last_ended = SweepEndShown::Failed;
    }
    let Some(r) = &f.last else {
        return out;
    };
    out.last_ended = match &r.ended {
        Some(SweepEnd::Done) => SweepEndShown::Done,
        Some(SweepEnd::Refused(_)) => SweepEndShown::Refused,
        Some(SweepEnd::GaveUp { .. }) | None => SweepEndShown::GivenUp,
    };
    let given_up: u64 = r.phases.iter().map(|p| p.given_up + p.failed).sum();
    for (key, value) in [
        ("sweep_last_reference_ms", r.reference_ms.unwrap_or(0)),
        ("sweep_last_mark_ms", ms(r.mark)),
        ("sweep_last_took_ms", ms(r.took)),
        ("sweep_last_roots", r.roots as u64),
        ("sweep_last_young", r.young as u64),
        ("sweep_last_gets", r.gets),
        ("sweep_last_given_up", given_up),
        ("sweep_last_live_slice_bytes", r.live_slice_bytes),
        ("sweep_last_dead_slice_bytes", r.dead_slice_bytes),
        ("sweep_last_segment_bytes", r.segment_bytes),
        ("sweep_last_unsized_segments", r.unsized_segments),
        ("sweep_last_stray", r.stray.len() as u64),
    ] {
        out.set(key, value);
    }
    for phase in Phase::ALL {
        let count = r.phase(phase);
        let name = phase.name();
        out.set(&format!("sweep_last_deleted_{name}"), count.deleted);
        out.set(&format!("sweep_last_deleted_bytes_{name}"), count.bytes);
    }
    out
}

/// What the status shows of the uploader as it is, whose lease is kept
/// as `holder`. The holder shown is the one the lease row names: this
/// daemon's while the lease is held, or unsure (as last held), and
/// another's when it is lost.
pub fn shown_of(shown: &Shown, holder: &str) -> UploadShown {
    let mut out = UploadShown {
        sweeps: Some(sweeps_shown(shown.sweeps.as_ref())),
        ..UploadShown::default()
    };
    match &shown.lease {
        LeaseState::None(_) => out.lease = LeaseShown::None,
        LeaseState::Held {
            epoch,
            expires_at_ms,
        } => {
            out.lease = LeaseShown::Held;
            out.epoch = *epoch;
            out.expires_unix_ms = *expires_at_ms;
            out.holder = Text::new(holder);
        }
        LeaseState::Unsure { epoch, why } => {
            out.lease = LeaseShown::Unsure;
            out.epoch = *epoch;
            out.why = Text::new(&format!("the lease's last renewal failed: {why}"));
            out.holder = Text::new(holder);
        }
        LeaseState::Lost { holder, epoch } => {
            out.lease = LeaseShown::Lost;
            out.epoch = *epoch;
            out.holder = Text::new(holder);
        }
    }
    match &shown.state {
        State::NoLease(why) => {
            out.state = UploadStateShown::NoLease;
            out.why = Text::new(why);
        }
        State::LeaseLost { holder, epoch } => {
            out.state = UploadStateShown::LeaseLost;
            out.holder = Text::new(holder);
            out.epoch = *epoch;
        }
        State::Idle => out.state = UploadStateShown::Idle,
        State::Working(doing, cut) => {
            out.state = match doing {
                Doing::Checking => UploadStateShown::Checking,
                Doing::Reading => UploadStateShown::Reading,
                Doing::Syncing => UploadStateShown::Syncing,
                Doing::Committing => UploadStateShown::Committing,
                Doing::Stopped => UploadStateShown::Stopped,
                Doing::NoDescent => UploadStateShown::NoDescent,
            };
            out.cut = cut.unwrap_or(0);
        }
        State::Backoff { why, wait } => {
            out.state = UploadStateShown::Backoff;
            out.why = Text::new(why);
            out.wait_ms = u64::try_from(wait.as_millis()).unwrap_or(u64::MAX);
        }
        State::WholeLost { why, wait } => {
            out.state = UploadStateShown::WholeLost;
            out.why = Text::new(why);
            out.wait_ms = u64::try_from(wait.as_millis()).unwrap_or(u64::MAX);
        }
        State::Stopped(why) => {
            out.state = UploadStateShown::Stopped;
            out.why = Text::new(why);
        }
        State::NoDescent(why) => {
            out.state = UploadStateShown::NoDescent;
            out.why = Text::new(why);
        }
        State::SbRefused(why) => {
            out.state = UploadStateShown::SbRefused;
            out.why = Text::new(why);
        }
        State::RefsRefused(why) => {
            out.state = UploadStateShown::RefsRefused;
            out.why = Text::new(why);
        }
    }
    let f = &shown.figures;
    out.figures = UploadFigures {
        uploaded: f.uploaded,
        uploaded_whole: f.uploaded_whole,
        blocks: f.blocks,
        found_committed: f.found_committed,
        not_held: f.not_held,
        named: f.named,
        kept: f.kept,
        mismatches: f.mismatches,
        abandoned_at_mismatch: f.abandoned_at_mismatch,
        lost: f.lost,
        gave_up: f.gave_up,
        errors: f.errors,
        zero_blocks: Some(f.zero_blocks),
        not_offered: Some(f.not_offered),
        lost_whole: Some(f.lost_whole),
        bases_advanced: Some(f.bases_advanced),
        eviction: Some(match f.eviction {
            None => EvictionShown::NotTold,
            Some(true) => EvictionShown::Allowed,
            Some(false) => EvictionShown::Stopped,
        }),
        discard_saved_blocks: Some(f.discard_saved_blocks),
        discard_holes: Some(f.discard_holes),
    };
    out.checked = match f.checked {
        Checked::Unchecked => CheckedShown::Unchecked,
        Checked::Matched => CheckedShown::Matched,
        Checked::Mismatched(Mismatch::NoRow) => CheckedShown::NoRow,
        Checked::Mismatched(Mismatch::NotTheBase) => CheckedShown::NotTheBase,
        Checked::Mismatched(Mismatch::HeadMoved) => CheckedShown::HeadMoved,
        Checked::Mismatched(Mismatch::RowV1) => CheckedShown::RowV1,
        Checked::Mismatched(Mismatch::Unreadable) => CheckedShown::Unreadable,
        Checked::NoDescent => CheckedShown::NoDescent,
    };
    out.rule = match f.last_rule {
        None => RuleShown::None,
        Some(Rule::Delta) => RuleShown::Delta,
        Some(Rule::Whole) => RuleShown::Whole,
    };
    if let Some(error) = &f.last_error {
        out.last_error = Text::new(&error.to_string());
    }
    out.publish = Some(publish_shown(&shown.publishes));
    out
}

/// What the status shows of the bytes PUT (M4.1, version 29): the
/// meter's figures, field by field.
pub fn bytes_shown(f: &skynbd_store::meter::Figures) -> PutBytesShown {
    PutBytesShown {
        put: f.put_bytes,
        committed: f.committed,
        lost_resent: f.lost_resent,
        lost_cut: f.lost_cut,
        abandoned: f.abandoned,
        not_a_cut_lease: f.not_a_cut_lease,
        not_a_cut_publish: f.not_a_cut_publish,
        sdk_extra_cut: f.sdk_extra_cut,
        sdk_extra_not_a_cut: f.sdk_extra_not_a_cut,
        sdk_interceptor: f.sdk_counting.code(),
        last_cut: f.last_cut,
        last_cut_bytes: f.last_cut_bytes,
    }
}

/// What the status shows of the publishes (M2.5-2). The oldest pending
/// one's age is as of this post: the status is written when a post
/// changes it, not as the age grows.
fn publish_shown(p: &skyzfs_upload::PublishesShown) -> PublishShown {
    let f = &p.figures;
    let (last, last_cut, last_group) = match &f.last {
        Some((name, cut, _)) => (name.as_str(), cut.number, cut.group),
        None => ("", 0, 0),
    };
    let (oldest, oldest_ms) = match &p.oldest {
        Some((name, age)) => (
            name.as_str(),
            u64::try_from(age.as_millis()).unwrap_or(u64::MAX),
        ),
        None => ("", 0),
    };
    PublishShown {
        accepted: f.accepted,
        published: f.published,
        found: f.found,
        refused: f.refused,
        expired: f.expired,
        withdrawn: f.withdrawn,
        pending: u64::try_from(p.pending).unwrap_or(u64::MAX),
        oldest_ms,
        last_cut,
        last_group,
        oldest: Text::new(oldest),
        last: Text::new(last),
        retires: Some(RetiresShown {
            retired: f.retired,
            gone: f.retire_gone,
            other: f.retire_other,
        }),
    }
}

/// How the uploader's thread ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// The lease was let go (exit 0).
    Released,
    /// The lease was kept, as at every other exit, or there was none to
    /// let go.
    Kept,
    /// The release failed, and why: the lease runs out in its time.
    NotReleased(String),
    /// The thread did not end within the limit, and was left to the
    /// process's end.
    NoAnswer,
}

/// The uploader's thread, while the volume is served.
pub struct Uploading {
    desk: Arc<Desk>,
    stop: tokio::sync::watch::Sender<Option<bool>>,
    ended: mpsc::Receiver<Ended>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Uploading {
    /// Start the thread: the uploader of the store behind `desk`, under
    /// the lease `keeper` keeps, uploading through what `make` makes for
    /// the epoch held, on `runtime`, answering the channel's requests from
    /// `publishes`. `publish` is given what the status shows after each
    /// turn, and each publish that ends is said on standard error and
    /// told to `publishes`' [`Told`]. `around` is put around the uploader
    /// ([`Around`]).
    pub fn start<F, M, R, A>(
        runtime: Runtime,
        keeper: Keeper<F>,
        make: M,
        desk: Arc<Desk>,
        publishes: Publishes,
        mut publish: impl FnMut(UploadShown) + Send + 'static,
        around: A,
    ) -> io::Result<Self>
    where
        F: RefStore + Send + 'static,
        M: FnMut(u64) -> R + Send + 'static,
        R: skyzfs_upload::Remote + Send + 'static,
        A: Around,
    {
        let (stop, mut stopped) = tokio::sync::watch::channel(None::<bool>);
        let (said, ended) = mpsc::channel();
        let queued = Queued::new(Arc::clone(&desk));
        let holder = keeper.holder().to_owned();
        let posted = Arc::clone(&desk);
        let thread = std::thread::Builder::new()
            .name("skyzfsd-upload".into())
            .spawn(move || {
                let mut uploader = Uploader::new(around.local(queued), keeper, make);
                let meter = publishes.meter;
                if let Some(meter) = &meter {
                    uploader = uploader.with_meter(Arc::clone(meter));
                }
                if let Some(sweeps) = publishes.sweeps {
                    uploader = uploader.with_sweeps(sweeps);
                }
                if let Some(mark) = publishes.mark {
                    uploader = uploader.with_mark(mark);
                }
                // The test build's `--plant no-start-check`.
                #[cfg(all(target_os = "linux", feature = "test-hooks"))]
                if !around.start_check() {
                    uploader.skip_start_check();
                }
                if let Some(attachment) = publishes.attachment {
                    uploader.publishing().set_attachment(attachment);
                }
                if let Some(state) = publishes.state {
                    uploader.publishing().set_state(state);
                }
                uploader.publishing().set_rewound(publishes.rewound);
                let mut told = publishes.told;
                let mut encryption = publishes.encryption;
                let end = runtime.block_on(async {
                    let asked = async {
                        let _ = stopped.wait_for(Option::is_some).await;
                    };
                    // Once the desk is closed the turns' figures are not
                    // what happened (a cut counted lost, or committed and
                    // gone, where the daemon was only stopping): the
                    // status keeps the last figures from before the close.
                    let inbox = around.inbox(publishes.inbox);
                    let mut keeper = uploader
                        .run_with(asked, inbox, |s| {
                            around.posted(&s.publishes.ended);
                            for (name, progress) in &s.publishes.ended {
                                crate::to_stderr(&format!(
                                    "{}\n",
                                    publish_ended_said(name, progress)
                                ));
                                told(name, progress);
                            }
                            if !posted.closed() {
                                let mut shown = shown_of(&s, &holder);
                                let figures = meter.as_ref().map(|meter| meter.figures());
                                shown.bytes = figures.as_ref().map(bytes_shown);
                                publish(shown);
                                if let Some(encryption) = encryption.as_mut() {
                                    let crypto =
                                        figures.as_ref().map(|f| f.put_bytes_crypto).unwrap_or(0);
                                    encryption.post(&s.figures, crypto);
                                }
                            }
                        })
                        .await;
                    let release = stopped.borrow().unwrap_or(false);
                    if !release {
                        return Ended::Kept;
                    }
                    let held = keeper.state().epoch().is_some();
                    match tokio::time::timeout(RELEASE_LIMIT, keeper.release()).await {
                        Ok(Ok(())) if held => Ended::Released,
                        Ok(Ok(())) => Ended::Kept,
                        Ok(Err(why)) => Ended::NotReleased(why),
                        Err(_) => Ended::NotReleased(format!(
                            "no answer within {} s",
                            RELEASE_LIMIT.as_secs()
                        )),
                    }
                });
                let end = end
                    .unwrap_or_else(|e| Ended::NotReleased(format!("the uploader's runtime: {e}")));
                // Dropped before the answer: the drop does not wait for
                // the runtime's blocking pool ([`Runtime`]), so neither
                // does the join in `finish`, and `end`'s limit holds (F2
                // of #118's review).
                drop(runtime);
                let _ = said.send(end);
            })?;
        Ok(Self {
            desk,
            stop,
            ended,
            thread: Some(thread),
        })
    }

    /// End the thread: the desk closed (a call waiting is dropped), the
    /// upload under way dropped, and the lease let go if `release`.
    /// Waits at most `limit` for the thread's answer; once it has
    /// answered, the thread ends without waiting for work left on its
    /// runtime's blocking pool.
    pub fn end(mut self, release: bool, limit: Duration) -> Ended {
        self.finish(release, limit)
    }

    fn finish(&mut self, release: bool, limit: Duration) -> Ended {
        let Some(thread) = self.thread.take() else {
            return Ended::Kept;
        };
        self.desk.close();
        let _ = self.stop.send(Some(release));
        match self.ended.recv_timeout(limit) {
            Ok(end) => {
                let _ = thread.join();
                end
            }
            Err(_) => Ended::NoAnswer,
        }
    }
}

/// An end that was not asked for (an early return, a panic): the lease
/// is kept.
impl Drop for Uploading {
    fn drop(&mut self) {
        self.finish(false, END_LIMIT);
    }
}

#[cfg(test)]
mod tests;
