//! The store as the uploader's thread reaches it in the daemon (M2.4c):
//! one call at a time, answered on the queue's thread between its turns.
//!
//! The in-place store lives on the queue's thread and is never shared.
//! The uploader puts a call on a [`Desk`] and wakes that thread; after
//! its next turn the thread answers the call from the store
//! ([`Desk::answer`]) and the uploader's future resolves. A call costs a
//! round trip and one turn's wait, and a turn never waits on the
//! uploader: the thread answers what is there and goes on.
//!
//! Nor does a turn wait on the disk for the uploader. A read of a slice
//! is made on the queue's thread (the shape decided for M2.4), but the
//! sync of the copies file is not: the turn that takes the call begins
//! it on the file's helper ([`Store::begin_sync_copies`]) and keeps the
//! reply, and the turn that finds its end answers
//! ([`Store::copies_synced`]); the helper wakes the queue's thread when
//! the sync ends, as for the image's syncs (F1 of #117's review).
//!
//! When the queue's thread stops serving, the desk is closed
//! ([`Desk::close`]): a call waiting is dropped, a sync of the copies
//! under way is not answered, and every call after is answered as by a
//! store that holds nothing ([`Queued`]'s doc): the uploader idles and
//! lands nothing more, until the daemon stops its thread, which it does
//! when the queue stops. The daemon closes it at the queue's last turn,
//! and from the main thread when the uploader's thread is ended: a queue
//! thread that panics has no last turn, and the main thread's close is
//! the one that comes (#118's review, 2.5). A call
//! that found the desk open can still wake the queue's thread once after
//! the close (it leaves the call, the desk closes, it wakes), so the wake
//! must be harmless once the queue has ended: the daemon's is an event
//! descriptor that outlives the queue's thread.
//!
//! **The count of cuts** (M2.5-2) is asked at the desk by the daemon's
//! channel, not by the uploader ([`Desk::cuts_now`]): it has a slot of
//! its own, beside the uploader's call, and the turn after the ask
//! answers it from the store first, whatever the uploader's call waits
//! for. It reads the store's state in memory and nothing of the disk,
//! so neither a sync of the copies under way nor the uploader's step
//! holds it back: a stalled PUT or a slow lookup does not hold up a
//! `cuts` (F1 and F4 of the review of #127). A closed desk answers it
//! with nothing, as every call after the close.
//!
//! **A read of the volume** (M3.3) is asked at the desk the same way, by
//! the channel's `read` ([`Desk::read_now`]): a slot of its own, answered
//! at the next turn after the count and before the uploader's call, from
//! the store ([`Store::read_volume`]). It reads the disk on the queue's
//! thread, as a slice of a cut does: at most the channel's limit of a
//! read (`skyzfs_control::READ_MAX`, 1 MiB) a turn for each ask, and the
//! channel asks one at a time. A read that a write still on the disk
//! overlaps is not made, and stays at the desk for a later turn, so that
//! it never sees a write in part. A closed desk answers it with nothing.
//! That holds within one instance of the store: after a kill, a write
//! the dead instance applied in part stays so until the kernel issues it
//! again, and a read in that window may see it in part (the store's
//! [`Store::read_volume`]); M3 reads a pool that nothing imports.
//!
//! **A scrub's pass-through** (M3.8, step 6b) is told at the desk the
//! same way, by the channel's `scrub running=yes|no`
//! ([`Desk::scrub_now`]): a slot of its own, answered at the next turn
//! after the counts and before the reads and the uploader's call, from
//! the store ([`Store::pass_scrub_through`]). It sets a flag in memory
//! and waits on nothing, so it holds no write and waits for none; a
//! closed desk answers it with nothing.

use std::io;
use std::sync::{Arc, Mutex, MutexGuard};

use skyzfs_blk::Buf;
use skyzfs_local::inplace::{BaseChange, CutSlice};
use tokio::sync::oneshot;

use crate::local::{not_ended, CacheBase, CutsNow, Local, Released, Store, Uploadable};

/// A call of [`Local`], as it travels.
#[derive(Debug)]
pub enum Call {
    /// [`Local::uploadable`].
    Uploadable,
    /// [`Local::read`].
    Read {
        /// The cut.
        number: u64,
        /// The first block of its map to read.
        from: u64,
        /// The buffer to read into.
        buf: Buf,
    },
    /// [`Local::sync_copies`].
    SyncCopies(u64),
    /// [`Local::release`].
    Release(u64),
    /// [`Local::name_committed`].
    NameCommitted {
        /// The cut.
        number: u64,
        /// Its group.
        group: u64,
    },
    /// [`Local::abandon_all`].
    AbandonAll,
    /// [`Local::rewind_drops`].
    RewindDrops,
    /// [`Local::change_base`].
    ChangeBase(BaseChange),
    /// [`Local::base_recorded`].
    BaseRecorded,
    /// [`Local::allow_eviction`].
    AllowEviction(bool),
    /// [`Local::check_pending`].
    CheckPending(bool),
}

/// The answer to a [`Call`].
#[derive(Debug)]
pub enum Answer {
    /// To [`Call::Uploadable`].
    Uploadable(Option<Uploadable>),
    /// To [`Call::Read`]: the buffer back, and the slice.
    Read(Buf, io::Result<CutSlice>),
    /// To [`Call::SyncCopies`].
    SyncCopies(io::Result<()>),
    /// To [`Call::Release`].
    Release(Released),
    /// To [`Call::NameCommitted`].
    NameCommitted(bool),
    /// To [`Call::AbandonAll`].
    AbandonAll(Vec<u64>),
    /// To [`Call::RewindDrops`].
    RewindDrops(u64),
    /// To [`Call::ChangeBase`].
    ChangeBase(io::Result<()>),
    /// To [`Call::BaseRecorded`].
    BaseRecorded(Option<CacheBase>),
    /// To [`Call::AllowEviction`].
    AllowEviction,
    /// To [`Call::CheckPending`].
    CheckPending,
}

/// A sync on a file's helper that an earlier turn began for the
/// uploader, whose end a later turn answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Syncing {
    /// The copies file's, for [`Call::SyncCopies`].
    Copies,
    /// The present map's header, for [`Call::ChangeBase`] (M3.1c).
    Base,
}

impl Syncing {
    /// The sync's end, where it has ended.
    fn ended(self, store: &mut impl Store) -> Option<io::Result<()>> {
        match self {
            Syncing::Copies => store.copies_synced(false),
            Syncing::Base => store.base_changed(false),
        }
    }

    /// The answer its end gives.
    fn answer(self, result: io::Result<()>) -> Answer {
        match self {
            Syncing::Copies => Answer::SyncCopies(result),
            Syncing::Base => Answer::ChangeBase(result),
        }
    }
}

/// Answer `call` from `store` at once. A sync of the copies, or of a
/// base change, is begun and waited for: [`Desk::answer`] takes it in
/// two turns instead.
pub fn answer_from(store: &mut impl Store, call: Call) -> Answer {
    match call {
        Call::Uploadable => Answer::Uploadable(store.uploadable()),
        Call::Read {
            number,
            from,
            mut buf,
        } => {
            let read = store.read(number, from, &mut buf);
            Answer::Read(buf, read)
        }
        Call::SyncCopies(number) => {
            Answer::SyncCopies(store.begin_sync_copies(number).and_then(|()| {
                store
                    .copies_synced(true)
                    .unwrap_or_else(|| Err(not_ended()))
            }))
        }
        Call::Release(number) => Answer::Release(store.release(number)),
        Call::NameCommitted { number, group } => {
            Answer::NameCommitted(store.name_committed(number, group))
        }
        Call::AbandonAll => Answer::AbandonAll(store.abandon_all()),
        Call::RewindDrops => Answer::RewindDrops(store.rewind_drops()),
        Call::ChangeBase(change) => Answer::ChangeBase(
            store
                .begin_change_base(change)
                .and_then(|()| store.base_changed(true).unwrap_or_else(|| Err(not_ended()))),
        ),
        Call::BaseRecorded => Answer::BaseRecorded(store.base_recorded()),
        Call::AllowEviction(allowed) => {
            store.allow_eviction(allowed);
            Answer::AllowEviction
        }
        Call::CheckPending(pending) => {
            store.check_pending(pending);
            Answer::CheckPending
        }
    }
}

/// A read of the volume asked at the desk: its first block, the buffer
/// it fills, and where the answer goes.
struct Reading {
    first: u64,
    buf: Buf,
    reply: oneshot::Sender<io::Result<Buf>>,
}

/// Where the uploader leaves its call and the queue's thread answers it.
pub struct Desk {
    slot: Mutex<Slot>,
    /// Gives the queue's thread a turn.
    wake: Box<dyn Fn() + Send + Sync>,
}

#[derive(Default)]
struct Slot {
    call: Option<(Call, oneshot::Sender<Answer>)>,
    /// The reply to a sync that an earlier turn began (of the copies,
    /// or of a base change), sent by the turn that finds its end.
    syncing: Option<(Syncing, oneshot::Sender<Answer>)>,
    /// The asks of the count of cuts ([`Desk::cuts_now`]), answered
    /// together at the next turn.
    counts: Vec<oneshot::Sender<CutsNow>>,
    /// The asks of a read of the volume ([`Desk::read_now`]), answered
    /// at the next turn after the counts.
    reads: Vec<Reading>,
    /// What the channel said of a scrub ([`Desk::scrub_now`]), told the
    /// store in order at the next turn, after the counts.
    scrubs: Vec<(bool, oneshot::Sender<bool>)>,
    /// The ranges `(first, count)` of reads dropped because their asker
    /// stopped waiting, which the next turn tells the store to forget
    /// (`Store::forget_read`, M3.1c).
    dropped: Vec<(u64, u64)>,
    closed: bool,
    /// The calls answered, for the status and the tests.
    answered: u64,
}

impl Slot {
    /// Whether nothing waits to be answered.
    fn is_idle(&self) -> bool {
        self.call.is_none()
            && self.syncing.is_none()
            && self.counts.is_empty()
            && self.scrubs.is_empty()
            && self.reads.is_empty()
            && self.dropped.is_empty()
    }

    /// Drop the reads whose asker stopped waiting, and keep their
    /// ranges for the store to forget.
    fn drop_unwanted_reads(&mut self) {
        let Self { reads, dropped, .. } = self;
        reads.retain(|read| {
            let unwanted = read.reply.is_closed();
            if unwanted {
                dropped.push((read.first, read.buf.blocks() as u64));
            }
            !unwanted
        });
    }
}

impl Desk {
    /// A desk whose calls `wake` the queue's thread.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            slot: Mutex::new(Slot::default()),
            wake: Box::new(wake),
        })
    }

    /// The slot. A panic while it was held left nothing half done in it
    /// (each holder only moves a call in or out), so a poisoned lock is
    /// taken as it is.
    fn slot(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// On the queue's thread, after a turn: answer the call waiting, if
    /// there is one, from `store`, without waiting on the disk. The asks
    /// of the count of cuts are answered first, and the asks of a read of
    /// the volume next, whatever the call waits for. A sync of the copies
    /// under way is answered next, once it has ended; until then a call
    /// waiting stays where it is. A sync of the copies asked for is
    /// begun, and answered here at once only if it has ended already.
    /// Whether anything was done: a count given, a read made, a call
    /// taken, or a sync's end answered.
    pub fn answer(&self, store: &mut impl Store) -> bool {
        // At most turns nothing waits: one look under the lock, not one
        // for each kind of ask (the desk is there with or without an
        // uploader since M3.3).
        if self.slot().is_idle() {
            return false;
        }
        let counts = std::mem::take(&mut self.slot().counts);
        let mut done = !counts.is_empty();
        if done {
            let now = store.cuts();
            for reply in counts {
                // An ask whose asker stopped waiting is not wanted.
                let _ = reply.send(now);
            }
        }
        let scrubs = std::mem::take(&mut self.slot().scrubs);
        for (running, reply) in scrubs {
            done = true;
            store.pass_scrub_through(running);
            // An ask whose asker stopped waiting was told all the same.
            let _ = reply.send(running);
        }
        let (reads, mut dropped) = {
            let mut slot = self.slot();
            slot.drop_unwanted_reads();
            (
                std::mem::take(&mut slot.reads),
                std::mem::take(&mut slot.dropped),
            )
        };
        let mut later = Vec::new();
        for Reading {
            first,
            mut buf,
            reply,
        } in reads
        {
            // A read whose asker stopped waiting is not made, and the
            // store forgets it below (`Store::forget_read`).
            if reply.is_closed() {
                dropped.push((first, buf.blocks() as u64));
                continue;
            }
            match store.read_volume(first, &mut buf) {
                // A write on the disk overlaps it: at a later turn, once
                // that write's completion is taken back.
                Ok(false) => later.push(Reading { first, buf, reply }),
                read => {
                    done = true;
                    let _ = reply.send(read.map(|_| buf));
                }
            }
        }
        if !later.is_empty() {
            let mut slot = self.slot();
            // Put back ahead of those asked meanwhile; a desk closed
            // meanwhile drops them, which answers them with nothing.
            if !slot.closed {
                later.append(&mut slot.reads);
                slot.reads = later;
            }
        }
        if !dropped.is_empty() {
            // A range another read still waits for is kept: the store
            // knows a read by its range alone.
            let waiting: Vec<(u64, u64)> = self
                .slot()
                .reads
                .iter()
                .map(|read| (read.first, read.buf.blocks() as u64))
                .collect();
            for (first, count) in dropped {
                if !waiting.contains(&(first, count)) {
                    store.forget_read(first, count);
                }
            }
        }
        let syncing = self.slot().syncing.take();
        if let Some((kind, reply)) = syncing {
            let Some(synced) = kind.ended(store) else {
                self.park(kind, reply);
                return done;
            };
            self.reply(reply, kind.answer(synced));
            done = true;
        }
        let Some((call, reply)) = self.slot().call.take() else {
            return done;
        };
        match call {
            Call::SyncCopies(number) => {
                match store
                    .begin_sync_copies(number)
                    .map(|()| store.copies_synced(false))
                {
                    Err(e) => self.reply(reply, Answer::SyncCopies(Err(e))),
                    Ok(Some(synced)) => self.reply(reply, Answer::SyncCopies(synced)),
                    Ok(None) => self.park(Syncing::Copies, reply),
                }
            }
            Call::ChangeBase(change) => {
                match store
                    .begin_change_base(change)
                    .map(|()| store.base_changed(false))
                {
                    Err(e) => self.reply(reply, Answer::ChangeBase(Err(e))),
                    Ok(Some(changed)) => self.reply(reply, Answer::ChangeBase(changed)),
                    Ok(None) => self.park(Syncing::Base, reply),
                }
            }
            call => self.reply(reply, answer_from(store, call)),
        }
        true
    }

    /// Keep the reply to a sync under way, unless the desk closed
    /// meanwhile.
    fn park(&self, kind: Syncing, reply: oneshot::Sender<Answer>) {
        let mut slot = self.slot();
        if !slot.closed {
            slot.syncing = Some((kind, reply));
        }
    }

    /// Send `answer`. The uploader may have stopped waiting; its answer
    /// is then not wanted.
    fn reply(&self, reply: oneshot::Sender<Answer>, answer: Answer) {
        self.slot().answered += 1;
        let _ = reply.send(answer);
    }

    /// The queue's thread serves no more: drop the call waiting, the
    /// reply to a sync under way and the asks of the count, and answer
    /// every call after as a store that holds nothing would.
    pub fn close(&self) {
        let mut slot = self.slot();
        slot.closed = true;
        slot.call = None;
        slot.syncing = None;
        slot.counts.clear();
        slot.scrubs.clear();
        slot.reads.clear();
    }

    /// Whether the desk is closed.
    pub fn closed(&self) -> bool {
        self.slot().closed
    }

    /// The calls answered so far. The counts given to
    /// [`Desk::cuts_now`] are not calls, and are not in it.
    pub fn answered(&self) -> u64 {
        self.slot().answered
    }

    /// The store's count of cuts now ([`CutsNow`]), for the daemon's
    /// channel: left at the desk, the queue's thread woken, and taken
    /// from the store at its next turn, before anything else is
    /// answered ([module docs](self)). A cut counted before the ask is
    /// in it. `None` where the desk is closed, or closes before the
    /// answer: the store is no longer served. The caller bounds the
    /// wait; an ask it stops waiting for is dropped at the next turn.
    pub async fn cuts_now(&self) -> Option<CutsNow> {
        let (reply, answer) = oneshot::channel();
        {
            let mut slot = self.slot();
            if slot.closed {
                return None;
            }
            // Asks whose askers stopped waiting while the queue's thread
            // took no turn are dropped here, so that they do not pile up.
            slot.counts.retain(|waiting| !waiting.is_closed());
            slot.counts.push(reply);
        }
        (self.wake)();
        answer.await.ok()
    }

    /// The volume from block `first` on, `blocks` blocks of it, as the
    /// store holds it ([`Store::read_volume`]), for the daemon's channel
    /// (`read`, M3.3): left at the desk, the queue's thread woken, and
    /// read at its next turn, after the counts and before the uploader's
    /// call ([module docs](self)). Every write acknowledged before the
    /// ask is in it, and no write is in it in part: a read that one
    /// still on the disk overlaps waits for a later turn. `None` where the desk is closed, or closes before
    /// the answer; the store's refusal of a range past the volume's end
    /// is the answer's error. The caller bounds the wait, and `blocks`,
    /// which is allocated here; a read it stops waiting for is not made.
    pub async fn read_now(&self, first: u64, blocks: usize) -> Option<io::Result<Buf>> {
        let (reply, answer) = oneshot::channel();
        // Allocated before the lock, which the queue's thread takes at
        // every turn: up to 1 MiB zeroed is not made while it waits.
        let buf = Buf::zeroed(blocks);
        {
            let mut slot = self.slot();
            if slot.closed {
                return None;
            }
            slot.drop_unwanted_reads();
            slot.reads.push(Reading { first, buf, reply });
        }
        (self.wake)();
        answer.await.ok()
    }

    /// Tell the store whether a scrub of the pool runs
    /// ([`Store::pass_scrub_through`]), for the daemon's channel
    /// (`scrub running=yes|no`, M3.8 step 6b): left at the desk, the
    /// queue's thread woken, and told at its next turn, after the counts
    /// and before the reads and the uploader's call ([module
    /// docs](self)). The answer is what was told, once the store has
    /// it. `None` where the desk is closed, or closes before the answer.
    /// The caller bounds the wait; an ask it stops waiting for is told
    /// the store all the same, at the next turn.
    pub async fn scrub_now(&self, running: bool) -> Option<bool> {
        let (reply, answer) = oneshot::channel();
        {
            let mut slot = self.slot();
            if slot.closed {
                return None;
            }
            slot.scrubs.push((running, reply));
        }
        (self.wake)();
        answer.await.ok()
    }

    /// Leave `call`, wake the queue's thread and wait for the answer.
    /// `None` where the desk is closed, or closes before the answer.
    async fn ask(&self, call: Call) -> Option<Answer> {
        let (reply, answer) = oneshot::channel();
        {
            let mut slot = self.slot();
            if slot.closed {
                return None;
            }
            // One caller, which waits for each answer, so the slot is
            // empty, unless a turn of the uploader was dropped while its
            // call waited: that call is not wanted, and this one takes
            // its place.
            slot.call = Some((call, reply));
        }
        (self.wake)();
        answer.await.ok()
    }
}

/// [`Local`] over a [`Desk`]: the uploader's side.
///
/// Once the desk is closed each call answers as a store that holds
/// nothing: no cut to upload, a read or a sync that fails, a release that
/// finds the cut gone, a naming that does not name, and no cut abandoned.
/// None of these lands anything in object storage: the uploader idles
/// from its next turn.
pub struct Queued {
    desk: Arc<Desk>,
}

impl Queued {
    /// The uploader's side of `desk`.
    pub fn new(desk: Arc<Desk>) -> Self {
        Self { desk }
    }

    /// The desk.
    pub fn desk(&self) -> &Arc<Desk> {
        &self.desk
    }
}

fn gone() -> io::Error {
    io::Error::other("the store is no longer served")
}

impl Local for Queued {
    async fn uploadable(&mut self) -> Option<Uploadable> {
        match self.desk.ask(Call::Uploadable).await {
            Some(Answer::Uploadable(cut)) => cut,
            _ => None,
        }
    }

    async fn read(&mut self, number: u64, from: u64, buf: Buf) -> (Buf, io::Result<CutSlice>) {
        match self.desk.ask(Call::Read { number, from, buf }).await {
            Some(Answer::Read(buf, read)) => (buf, read),
            _ => (Buf::zeroed(0), Err(gone())),
        }
    }

    async fn sync_copies(&mut self, number: u64) -> io::Result<()> {
        match self.desk.ask(Call::SyncCopies(number)).await {
            Some(Answer::SyncCopies(synced)) => synced,
            _ => Err(gone()),
        }
    }

    async fn release(&mut self, number: u64) -> Released {
        match self.desk.ask(Call::Release(number)).await {
            Some(Answer::Release(released)) => released,
            _ => Released::Gone,
        }
    }

    async fn name_committed(&mut self, number: u64, group: u64) -> bool {
        match self.desk.ask(Call::NameCommitted { number, group }).await {
            Some(Answer::NameCommitted(named)) => named,
            _ => false,
        }
    }

    async fn abandon_all(&mut self) -> Vec<u64> {
        match self.desk.ask(Call::AbandonAll).await {
            Some(Answer::AbandonAll(abandoned)) => abandoned,
            _ => Vec::new(),
        }
    }

    async fn rewind_drops(&mut self) -> u64 {
        match self.desk.ask(Call::RewindDrops).await {
            Some(Answer::RewindDrops(drops)) => drops,
            _ => 0,
        }
    }

    async fn change_base(&mut self, change: BaseChange) -> io::Result<()> {
        match self.desk.ask(Call::ChangeBase(change)).await {
            Some(Answer::ChangeBase(changed)) => changed,
            _ => Err(gone()),
        }
    }

    async fn base_recorded(&mut self) -> Option<CacheBase> {
        match self.desk.ask(Call::BaseRecorded).await {
            Some(Answer::BaseRecorded(recorded)) => recorded,
            _ => None,
        }
    }

    async fn allow_eviction(&mut self, allowed: bool) {
        let _ = self.desk.ask(Call::AllowEviction(allowed)).await;
    }

    async fn check_pending(&mut self, pending: bool) {
        let _ = self.desk.ask(Call::CheckPending(pending)).await;
    }
}
