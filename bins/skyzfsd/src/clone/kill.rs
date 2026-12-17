//! `clone --kill-at STEP` (test hooks only; the testing session's course
//! `clkill`): the clone's objects and refs, wrapped so that the daemon
//! is killed, as `kill -9` would, right after the named step of
//! [`place`](super::place) has landed in object storage. The steps after
//! the place (the manifest file, the record, the volume) are killed at
//! by `clone` itself ([`crate::commands::clone_placed`]).
//!
//! A step that does not land (a conditional write that finds its object
//! there, a pin refused) is not killed at: a clone taken again by the
//! same command writes no superblock, so `--kill-at superblock` on it
//! goes on to the end. Likewise in the directory: a clone that finds
//! the volume it left there writes no record and makes no volume, so
//! `--kill-at record` or `--kill-at volume` on it goes on to the end.

use std::ops::Range;
use std::sync::Arc;

use bytes::Bytes;
use skynbd_engine::keys;
use skynbd_refs::{
    CasOutcome, Lease, LeaseOutcome, RefEvent, RefOp, RefStore, RefValue, RenewOutcome, Result,
    TxnOutcome,
};
use skynbd_store::{ObjectStore, Precondition};
use skynbd_types::{CommitHash, VolumeId};

use super::{pin_holder, Step};

/// What a kill point does once reached: given the step's name.
pub type Die = Arc<dyn Fn(&str) + Send + Sync>;

/// The daemon's: one line on standard error naming the step, then
/// SIGKILL to the daemon itself.
pub fn sigkill() -> Die {
    Arc::new(|step: &str| {
        crate::to_stderr(&format!("skyzfsd: test hook --kill-at: killed at {step}\n"));
        let me = rustix::process::getpid();
        let _ = rustix::process::kill_process(me, rustix::process::Signal::KILL);
        // The signal is delivered before the call returns to this thread;
        // should it not be, the daemon still goes no further.
        std::process::abort();
    })
}

/// The clone `vol`'s objects, killed at by `die` right after the write
/// of its superblock, its clone base or its first commit, where `step`
/// is that one.
pub struct StepStore<S> {
    inner: S,
    vol: VolumeId,
    step: Step,
    die: Die,
}

impl<S> StepStore<S> {
    /// `inner`, killed at `step` by `die`.
    pub fn new(inner: S, vol: VolumeId, step: Step, die: Die) -> Self {
        Self {
            inner,
            vol,
            step,
            die,
        }
    }

    /// Kill where the write of `key` that landed is the step's.
    fn landed(&self, key: &str) {
        let at = match self.step {
            Step::Superblock => key == keys::superblock(self.vol, 0),
            Step::CloneBase => key == keys::clone_base(self.vol),
            // Every commit of the volume is under this (`keys::commit`).
            Step::Commit => key.starts_with(&format!("{}commit/", keys::volume_prefix(self.vol))),
            _ => false,
        };
        if at {
            (self.die)(self.step.name());
        }
    }
}

#[async_trait::async_trait]
impl<S: ObjectStore> ObjectStore for StepStore<S> {
    async fn put(&self, key: &str, data: Bytes) -> skynbd_store::Result<()> {
        self.inner.put(key, data).await?;
        self.landed(key);
        Ok(())
    }
    async fn get(&self, key: &str, range: Option<Range<u64>>) -> skynbd_store::Result<Bytes> {
        self.inner.get(key, range).await
    }
    async fn exists(&self, key: &str) -> skynbd_store::Result<bool> {
        self.inner.exists(key).await
    }
    async fn list(&self, prefix: &str) -> skynbd_store::Result<Vec<String>> {
        self.inner.list(prefix).await
    }
    async fn delete(&self, key: &str) -> skynbd_store::Result<()> {
        self.inner.delete(key).await
    }
    async fn list_with_mtime(
        &self,
        prefix: &str,
    ) -> skynbd_store::Result<Vec<(String, Option<u64>)>> {
        self.inner.list_with_mtime(prefix).await
    }
    async fn list_sized(&self, prefix: &str) -> skynbd_store::Result<Vec<skynbd_store::Listed>> {
        self.inner.list_sized(prefix).await
    }
    async fn get_versioned(&self, key: &str) -> skynbd_store::Result<(Bytes, String)> {
        self.inner.get_versioned(key).await
    }
    async fn put_if(
        &self,
        key: &str,
        data: Bytes,
        pre: Precondition,
    ) -> skynbd_store::Result<String> {
        let version = self.inner.put_if(key, data, pre).await?;
        self.landed(key);
        Ok(version)
    }
}

/// The refs a clone `name` (`vol`) writes, killed at by `die` right
/// after the transaction of its pin, or the swap of its head, landed,
/// where `step` is that one.
pub struct StepRefs<R> {
    inner: R,
    vol: VolumeId,
    holder: String,
    step: Step,
    die: Die,
}

impl<R> StepRefs<R> {
    /// `inner`, for the clone `name` of the volume `vol`, killed at
    /// `step` by `die`.
    pub fn new(inner: R, vol: VolumeId, name: &str, step: Step, die: Die) -> Self {
        Self {
            inner,
            vol,
            holder: pin_holder(name),
            step,
            die,
        }
    }

    /// Kill where the transaction `ops` on `vol` that landed holds the
    /// step's: the clone's pin, or its head.
    fn landed(&self, vol: VolumeId, ops: &[RefOp]) {
        let at = ops.iter().any(|op| match (self.step, op) {
            (Step::Pin, RefOp::Pin { holder, .. }) => *holder == self.holder,
            (Step::Head, RefOp::CasRef { name, .. }) => vol == self.vol && name == "head",
            _ => false,
        });
        if at {
            (self.die)(self.step.name());
        }
    }
}

#[async_trait::async_trait]
impl<R: RefStore> RefStore for StepRefs<R> {
    /// The inner store's (the engine plan's §1.7): a wrapper forwards it.
    fn expectation(&self) -> skynbd_refs::RefExpectation {
        self.inner.expectation()
    }

    async fn get(&self, vol: VolumeId, name: &str) -> Result<Option<RefValue>> {
        self.inner.get(vol, name).await
    }
    async fn compare_and_swap(
        &self,
        vol: VolumeId,
        name: &str,
        expected: Option<RefValue>,
        new_commit: Option<CommitHash>,
    ) -> Result<CasOutcome> {
        let outcome = self
            .inner
            .compare_and_swap(vol, name, expected, new_commit)
            .await?;
        if matches!(outcome, CasOutcome::Committed(_))
            && self.step == Step::Head
            && vol == self.vol
            && name == "head"
        {
            (self.die)(self.step.name());
        }
        Ok(outcome)
    }
    async fn list(&self, vol: VolumeId) -> Result<Vec<(String, RefValue)>> {
        self.inner.list(vol).await
    }
    fn watch(&self) -> tokio::sync::broadcast::Receiver<RefEvent> {
        self.inner.watch()
    }
    async fn transact(&self, vol: VolumeId, ops: Vec<RefOp>) -> Result<TxnOutcome> {
        let outcome = self.inner.transact(vol, ops.clone()).await?;
        if matches!(outcome, TxnOutcome::Committed) {
            self.landed(vol, &ops);
        }
        Ok(outcome)
    }
    async fn transact_as(
        &self,
        vol: VolumeId,
        ops: Vec<RefOp>,
        holder: &str,
        epoch: u64,
    ) -> Result<TxnOutcome> {
        let outcome = self
            .inner
            .transact_as(vol, ops.clone(), holder, epoch)
            .await?;
        if matches!(outcome, TxnOutcome::Committed) {
            self.landed(vol, &ops);
        }
        Ok(outcome)
    }
    async fn pins(&self, vol: VolumeId, name: &str) -> Result<Vec<String>> {
        self.inner.pins(vol, name).await
    }
    async fn meta_get(&self, vol: VolumeId, key: &str) -> Result<Option<Vec<u8>>> {
        self.inner.meta_get(vol, key).await
    }
    async fn meta_list(&self, vol: VolumeId, prefix: &str) -> Result<Vec<(String, Vec<u8>)>> {
        self.inner.meta_list(vol, prefix).await
    }
    async fn lease_acquire(
        &self,
        vol: VolumeId,
        holder: &str,
        ttl_ms: u64,
    ) -> Result<LeaseOutcome> {
        self.inner.lease_acquire(vol, holder, ttl_ms).await
    }
    async fn lease_renew(
        &self,
        vol: VolumeId,
        holder: &str,
        epoch: u64,
        ttl_ms: u64,
    ) -> Result<RenewOutcome> {
        self.inner.lease_renew(vol, holder, epoch, ttl_ms).await
    }
    async fn lease_release(&self, vol: VolumeId, holder: &str) -> Result<()> {
        self.inner.lease_release(vol, holder).await
    }
    async fn lease_get(&self, vol: VolumeId) -> Result<Option<Lease>> {
        self.inner.lease_get(vol).await
    }
    async fn flush_volume(&self, vol: VolumeId) -> Result<()> {
        self.inner.flush_volume(vol).await
    }
    async fn flush_volume_as(&self, vol: VolumeId, holder: &str, epoch: u64) -> Result<()> {
        self.inner.flush_volume_as(vol, holder, epoch).await
    }
}
