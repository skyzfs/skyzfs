//! What the daemon answers on its channel: its uploader's answers, or
//! a refusal where it has none ([module docs](super)).
//!
//! The count of cuts is not asked of the uploader: it is the store's,
//! asked at the desk where the queue's thread answers the uploader's
//! calls ([`Desk::cuts_now`]), and given at the queue's next turn,
//! whatever step the uploader is in. A stalled PUT or a slow lookup
//! holds up the publishes' answers, which wait for the step under way,
//! but not `cuts` (F1 and F4 of the review of #127).
//!
//! Nor is `look` (work package M2.6a): the channel reads `snap/T` and its
//! row in the refs object itself, through a client of object storage of
//! its own ([`Lookup`]), made on the channel's runtime when the handler
//! is, and kept. The uploader's client is on the uploader's runtime, and
//! a look made through it would wait for the uploader's thread; and the
//! uploader's own lookups are steps of its publishes, not answers to the
//! agent. A look is answered while the uploader steps, after it has
//! stopped, and after it has ended.
//!
//! Nor are `read` and `volume` (protocol 4, M3.3), which a daemon
//! answers with or without an uploader ([`Served`]): `read` is asked at
//! the store's desk as `cuts` is ([`Desk::read_now`]), and `volume` is
//! what the daemon serves, known at its start. A daemon with no uploader
//! refuses every other request `no-upload`, but `scrub`.
//!
//! Nor is `scrub` (M3.8, steps 6 and 6b), which a daemon answers with or
//! without an uploader: the agent's word that a scrub of the pool runs
//! is told the store at its desk ([`Desk::scrub_now`]), as `cuts` is
//! asked, and the answer echoes it once the store has it. A `cache`
//! volume's store then passes its misses through (the M3 notes' N3,
//! "Scrub": fetched, returned, not stored); a `complete` volume has no
//! miss, and the answer echoes all the same.

use std::future::Future;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use skynbd_refs::RefStore;
use skynbd_types::VolumeId;
use skyzfs_upload::mark::{AcceptDesk, AcceptRefused, Answer as MarkAnswer, Challenge, Descent};
use skyzfs_upload::publish::{Request as Ask, EXPIRY_DEFAULT};
use skyzfs_upload::queued::Desk;
use skyzfs_upload::{Answer, Control, SweepAsked};
use tokio::sync::{mpsc, oneshot};

use super::{
    code_of, reply_of, retired_reply, seen_reply, AcceptRefsAnswer, ChallengeReply, Code,
    CutsReply, Handler, ReadRange, Reply, Request, VolumeReply,
};
use crate::upload::Runtime;

/// How many requests may wait in the uploader's inbox. The channel asks
/// one at a time, so more wait only after `no-answer`s, whose requests
/// the uploader then skips.
pub const INBOX: usize = 16;

/// What a daemon answers `read` and `volume` from, with or without an
/// uploader.
pub struct Served {
    /// What `volume` answers but for `uploads`, which the handler sets:
    /// the volume's id, size, block size and base.
    pub volume: VolumeReply,
    /// The store's desk, where `read` is asked (and, with an uploader,
    /// `cuts`).
    pub desk: Arc<Desk>,
}

/// A handler that answers `read` and `volume` from `served` and refuses
/// every other request `no-upload`, saying `why`. Each read is waited
/// for at most `limit`. Where the channel's runtime cannot be made,
/// `read` is refused `ended`, saying so.
pub fn no_upload(why: String, served: Served, limit: Duration) -> Handler {
    let Served { volume, desk } = served;
    let volume = VolumeReply {
        uploads: false,
        ..volume
    };
    let runtime = crate::upload::runtime().map_err(|e| format!("the channel's runtime: {e}"));
    Box::new(move |request: &Request, _: Vec<u8>| match request {
        Request::Volume => Reply::Volume(volume),
        Request::Read(_) | Request::Scrub(_) => match &runtime {
            Ok(runtime) => {
                let waiter = Waiter {
                    runtime,
                    limit,
                    began: std::time::Instant::now(),
                };
                let answered = match request {
                    Request::Read(range) => read(&waiter, &desk, &volume, *range),
                    _ => scrub(&waiter, &desk, matches!(request, Request::Scrub(true))),
                };
                match answered {
                    Ok(reply) | Err(reply) => reply,
                }
            }
            Err(why) => Reply::Refused(Code::Ended, why.clone()),
        },
        _ => Reply::Refused(Code::NoUpload, why.clone()),
    })
}

/// What `look` reads: the volume's refs object in object storage,
/// through the channel's own client.
pub struct Lookup<R> {
    /// The volume's id in object storage.
    pub vol: VolumeId,
    /// Its refs.
    pub refs: R,
    /// An encrypted volume's `accept-refs` (M4.5f step f4): its mark,
    /// over the channel's own client; `None` for a plain volume, which
    /// refuses it `no-upload`.
    pub accept: Option<Arc<dyn AcceptDesk>>,
}

/// A handler that asks the uploader through `inbox` (read by
/// `Uploader::run_with`), the store's count of cuts and its reads at
/// `served`'s desk, and `look`s of what `lookup` makes, for the daemon
/// that serves `attachment`, and answers `volume` from `served`. Each
/// answer is waited for at most `limit`
/// ([`ANSWER_LIMIT`](super::ANSWER_LIMIT) in the daemon), and a
/// `publish`, which asks the desk and then the uploader, waits for both
/// within it. `lookup` is
/// made here, on the channel's runtime, and asks nothing of object
/// storage.
pub fn uploader<R, F>(
    attachment: [u8; 16],
    inbox: mpsc::Sender<Control>,
    served: Served,
    lookup: impl FnOnce() -> F,
    limit: Duration,
) -> io::Result<Handler>
where
    R: RefStore + 'static,
    F: Future<Output = Lookup<R>>,
{
    // The channel's thread is not the runtime's: it waits on its own,
    // with time to limit the wait. The runtime's I/O is the lookup's
    // client, and its drop does not wait for a name lookup that hangs
    // (`crate::upload::Runtime`).
    let Served { volume, desk } = served;
    let volume = VolumeReply {
        uploads: true,
        ..volume
    };
    let runtime = crate::upload::runtime()?;
    let lookup = runtime.block_on(lookup())?;
    Ok(Box::new(move |request: &Request, manifest: Vec<u8>| {
        let waiter = Waiter {
            runtime: &runtime,
            limit,
            began: std::time::Instant::now(),
        };
        let asked = Asked {
            inbox: &inbox,
            desk: &desk,
            lookup: &lookup,
            attachment,
            volume: &volume,
        };
        match answer(&waiter, &asked, request, manifest) {
            Ok(reply) | Err(reply) => reply,
        }
    }))
}

struct Waiter<'a> {
    runtime: &'a Runtime,
    /// How long a request's answer is waited for, all its waits counted.
    limit: Duration,
    /// When the request began.
    began: std::time::Instant,
}

impl Waiter<'_> {
    /// Run `future` on the runtime, for at most what is left of the
    /// limit: `None` where it did not end in time.
    fn within<F: Future>(&self, future: F) -> Result<Option<F::Output>, Reply> {
        let limit = self.limit.saturating_sub(self.began.elapsed());
        // The timeout is made inside the runtime: its timer needs the
        // runtime's context.
        self.runtime
            .block_on(async move { tokio::time::timeout(limit, future).await.ok() })
            .map_err(|e| Reply::Refused(Code::Ended, format!("the channel's runtime: {e}")))
    }
}

/// What the handler asks.
struct Asked<'a, R> {
    inbox: &'a mpsc::Sender<Control>,
    desk: &'a Desk,
    lookup: &'a Lookup<R>,
    attachment: [u8; 16],
    volume: &'a VolumeReply,
}

fn answer<R: RefStore>(
    waiter: &Waiter<'_>,
    asked: &Asked<'_, R>,
    request: &Request,
    manifest: Vec<u8>,
) -> Result<Reply, Reply> {
    let Asked {
        inbox,
        desk,
        lookup,
        attachment,
        volume,
    } = *asked;
    Ok(match request {
        Request::Cuts => {
            let now = count(waiter, desk)?;
            Reply::Cuts(CutsReply {
                attachment,
                state: now.state,
                count: now.count,
                newest: now.newest.map(|cut| (cut.group, cut.itself)),
                rewound: now.rewound,
            })
        }
        Request::Publish(p) => {
            // The store's rewind mark now, read at the desk as for
            // `cuts`, goes with the request: the uploader's own is given
            // at its checks of cuts, and can be a rewind behind while a
            // cut uploads (B3 of the review of #140). A rewind counted
            // after this read was counted after the agent's snapshot
            // (`skyzfs_upload::publish`'s module docs).
            let now = count(waiter, desk)?;
            let ask = Ask {
                name: p.name.clone(),
                attachment: p.attachment,
                state: p.state,
                after: p.after,
                group: p.group,
                manifest,
                expiry: p.expiry.unwrap_or(EXPIRY_DEFAULT),
            };
            let (tx, rx) = oneshot::channel();
            send(
                inbox,
                Control::Ask {
                    request: ask,
                    rewound: now.rewound,
                    reply: tx,
                },
            )?;
            match wait(waiter, rx, &PUBLISH_AGAIN)? {
                Answer::Accepted => Reply::Accepted,
                Answer::Refused(why) => Reply::Refused(code_of(&why), why.to_string()),
            }
        }
        Request::Progress(name) => {
            let (tx, rx) = oneshot::channel();
            send(inbox, Control::Progress(name.clone(), tx))?;
            reply_of(&wait(waiter, rx, &PUBLISH_AGAIN)?)
        }
        Request::Withdraw(name) => {
            let (tx, rx) = oneshot::channel();
            send(inbox, Control::Withdraw(name.clone(), tx))?;
            reply_of(&wait(waiter, rx, &PUBLISH_AGAIN)?)
        }
        Request::Look(name) => look(waiter, lookup, name)?,
        Request::Retire(r) => {
            // Through the uploader, under its lease and fence (the lead's
            // ?6 of M2.7b): its answer waits for the step under way.
            let (tx, rx) = oneshot::channel();
            send(
                inbox,
                Control::Retire {
                    name: r.name.clone(),
                    commit: r.commit,
                    reply: tx,
                },
            )?;
            retired_reply(&wait(waiter, rx, &RETIRE_AGAIN)?)
        }
        Request::Read(range) => read(waiter, desk, volume, *range)?,
        Request::Volume => Reply::Volume(*volume),
        Request::Scrub(running) => scrub(waiter, desk, *running)?,
        Request::AcceptRefsBegin => accept_begin(waiter, lookup)?,
        Request::AcceptRefsAnswer(a) => accept_answer(waiter, lookup, a)?,
        Request::Sweep(force) => {
            let (tx, rx) = oneshot::channel();
            send(
                inbox,
                Control::Sweep {
                    force: *force,
                    reply: tx,
                },
            )?;
            match wait(waiter, rx, &SWEEP_AGAIN)? {
                SweepAsked::Accepted => Reply::Accepted,
                SweepAsked::NotSweeping => Reply::Refused(
                    Code::NoUpload,
                    "this daemon's uploader does not sweep (served without --sweep)".into(),
                ),
                SweepAsked::Stopped => Reply::Refused(
                    Code::Stopped,
                    "the uploader steps no more: it sweeps nothing".into(),
                ),
            }
        }
    })
}

/// The answer to `scrub` (M3.8, steps 6 and 6b), with or without an
/// uploader: `running` told the store at the desk and waited for at most
/// the waiter's limit, then echoed. A closed desk is `ended`, as for
/// `cuts`; a queue that takes no turn within the limit is `no-answer`,
/// and the store is told at its next turn all the same.
fn scrub(waiter: &Waiter<'_>, desk: &Desk, running: bool) -> Result<Reply, Reply> {
    match waiter.within(desk.scrub_now(running))? {
        Some(Some(now)) => Ok(Reply::Scrub(now)),
        Some(None) => Err(Reply::Refused(
            Code::Ended,
            "the store is no longer served".into(),
        )),
        None => Err(Reply::Refused(
            Code::NoAnswer,
            format!(
                "the store was not told within what was left of the request's {} s: its \
                 queue takes no turn; it is told at its next",
                waiter.limit.as_secs_f64()
            ),
        )),
    }
}

/// The volume's bytes in `range`, read at the desk on the store's queue
/// and waited for at most the waiter's limit. A range not wholly inside
/// the volume is `range` and asks nothing of the store; a read the disk
/// failed, or one of a failed volume, is `disk`; a closed desk is `ended`, as for `cuts`.
fn read(
    waiter: &Waiter<'_>,
    desk: &Desk,
    volume: &VolumeReply,
    range: ReadRange,
) -> Result<Reply, Reply> {
    let len = u64::try_from(range.len).unwrap_or(u64::MAX);
    if range
        .offset
        .checked_add(len)
        .is_none_or(|end| end > volume.size)
    {
        return Err(Reply::Refused(
            Code::Range,
            format!(
                "{len} bytes from {} are not inside the volume's {}",
                range.offset, volume.size
            ),
        ));
    }
    let first = range.offset / skyzfs_blk::BLOCK_SIZE;
    let blocks = range.len / skyzfs_blk::BLOCK_USIZE;
    match waiter.within(desk.read_now(first, blocks))? {
        Some(Some(Ok(buf))) => Ok(Reply::Data(buf.to_vec())),
        // The range was checked against the volume above, so any error of
        // the store, `InvalidInput` included, is one of its disk: an
        // EINVAL of the direct read is the disk's and not the asker's
        // (N4 of the review of #195).
        Some(Some(Err(e))) => Err(Reply::Refused(
            Code::Disk,
            format!("the volume's disk failed the read: {e}"),
        )),
        Some(None) => Err(Reply::Refused(
            Code::Ended,
            "the store is no longer served".into(),
        )),
        None => Err(Reply::Refused(
            Code::NoAnswer,
            format!(
                "the store did not read within what was left of the request's {} s: its \
                 queue takes no turn, or writes keep overlapping the range",
                waiter.limit.as_secs_f64()
            ),
        )),
    }
}

/// What `snap/<name>` is in object storage, read within the waiter's
/// limit. An error of object storage is `store`, and not `absent`.
fn look<R: RefStore>(waiter: &Waiter<'_>, lookup: &Lookup<R>, name: &str) -> Result<Reply, Reply> {
    match waiter.within(skyzfs_upload::look::look(&lookup.refs, lookup.vol, name))? {
        Some(Ok(seen)) => Ok(seen_reply(&seen)),
        Some(Err(e)) => Err(Reply::Refused(Code::Store, format!("object storage: {e}"))),
        None => Err(Reply::Refused(
            Code::NoAnswer,
            format!(
                "object storage did not answer within what was left of the \
                 request's {} s",
                waiter.limit.as_secs_f64()
            ),
        )),
    }
}

/// The `accept-refs` of `lookup`, or the refusal of a volume that has
/// none.
fn accept_of<R>(lookup: &Lookup<R>) -> Result<&Arc<dyn AcceptDesk>, Reply> {
    lookup.accept.as_ref().ok_or_else(|| {
        Reply::Refused(
            Code::NoUpload,
            "this volume is not encrypted, or its uploads have no refs mark: there is nothing \
             to accept"
                .into(),
        )
    })
}

/// No answer from object storage within the waiter's limit.
fn no_answer(waiter: &Waiter<'_>) -> Reply {
    Reply::Refused(
        Code::NoAnswer,
        format!(
            "object storage did not answer within what was left of the request's {} s",
            waiter.limit.as_secs_f64()
        ),
    )
}

/// `accept-refs-begin` (M4.5f step f4): a challenge, and what it would
/// accept.
fn accept_begin<R>(waiter: &Waiter<'_>, lookup: &Lookup<R>) -> Result<Reply, Reply> {
    let desk = accept_of(lookup)?;
    match waiter.within(desk.begin())? {
        Some(Ok(c)) => Ok(Reply::Challenge(Box::new(challenge_reply(&c)))),
        Some(Err(why)) => Err(Reply::Refused(Code::Store, why)),
        None => Err(no_answer(waiter)),
    }
}

/// The answer to a begin, as the channel says it.
fn challenge_reply(c: &Challenge) -> ChallengeReply {
    let mut names: Vec<String> = Vec::new();
    for (mark, of) in [
        ('+', &c.diff.added),
        ('-', &c.diff.removed),
        ('~', &c.diff.changed),
    ] {
        names.extend(of.iter().map(|n| format!("{mark}{n}")));
    }
    ChallengeReply {
        challenge: c.challenge,
        mark: c.mark,
        refused: c.refused.map(|r| (r.seq, r.rule.number())),
        seq: c.view.seq,
        digest: c.view.digest,
        head: c.view.rows.head(),
        descends: match &c.descent {
            Descent::By(by) => Some(Some(*by)),
            Descent::Not => Some(None),
            Descent::Unknown(_) => None,
        },
        added: c.diff.added.len() as u64,
        removed: c.diff.removed.len() as u64,
        changed: c.diff.changed.len() as u64,
        names: names.join(","),
    }
}

/// `accept-refs-answer` (M4.5f step f4): the proof checked, the mark
/// written from the version the challenge named.
fn accept_answer<R>(
    waiter: &Waiter<'_>,
    lookup: &Lookup<R>,
    a: &AcceptRefsAnswer,
) -> Result<Reply, Reply> {
    let desk = accept_of(lookup)?;
    let answer = MarkAnswer {
        challenge: a.challenge,
        seq: a.seq,
        digest: a.digest,
        mac: a.mac,
    };
    match waiter.within(desk.answer(answer))? {
        Some(Ok(())) => Ok(Reply::Accepted),
        Some(Err(refused)) => {
            let code = match refused {
                AcceptRefused::Proof => Code::Proof,
                AcceptRefused::Unknown | AcceptRefused::Expired => Code::Challenge,
                AcceptRefused::Moved(_) => Code::Moved,
                AcceptRefused::Failed(_) => Code::Store,
            };
            Err(Reply::Refused(code, refused.to_string()))
        }
        None => Err(no_answer(waiter)),
    }
}

/// Put `control` in the uploader's inbox, without waiting for room.
fn send(inbox: &mpsc::Sender<Control>, control: Control) -> Result<(), Reply> {
    inbox.try_send(control).map_err(|e| match e {
        mpsc::error::TrySendError::Full(_) => Reply::Refused(
            Code::NoAnswer,
            format!("{INBOX} requests wait for the uploader"),
        ),
        mpsc::error::TrySendError::Closed(_) => ended(),
    })
}

/// What a publish, its progress or its withdrawal adds to an answer
/// that is not the uploader's: after `no-answer` and after `ended`.
const PUBLISH_AGAIN: Advice = Advice {
    no_answer: "a publish may have been taken: ask again, or withdraw it",
    ended: "a publish it took may have landed: look tells",
};

/// What a retire adds: after `no-answer`, the uploader takes it at its
/// next turn, so it may still be made; after `ended`, this daemon
/// answers `ended` from then on, so asking it again tells nothing (L4 of
/// the next look at #175).
const SWEEP_AGAIN: Advice = Advice {
    no_answer: "the sweep may still be made due: ask again",
    ended: "the uploader has ended: it sweeps nothing more",
};

const RETIRE_AGAIN: Advice = Advice {
    no_answer: "the retire may still be made: ask again, which answers gone once it is",
    ended: "the retire may have landed: look tells (absent once it has)",
};

/// What an answer that is not the uploader's adds, by the code.
struct Advice {
    no_answer: &'static str,
    ended: &'static str,
}

/// The uploader's answer, waited for at most the waiter's limit. A
/// `no-answer`, and an `ended` where the uploader took the request and
/// dropped it, end with the advice of `again` for each.
fn wait<T>(waiter: &Waiter<'_>, rx: oneshot::Receiver<T>, again: &Advice) -> Result<T, Reply> {
    match waiter.within(rx)? {
        Some(Ok(answer)) => Ok(answer),
        // The uploader dropped the request unanswered: it has ended,
        // perhaps in the request's own step, which may have landed.
        Some(Err(_)) => Err(Reply::Refused(
            Code::Ended,
            format!("the uploader has ended; {}", again.ended),
        )),
        None => Err(Reply::Refused(
            Code::NoAnswer,
            format!(
                "the uploader did not answer within what was left of the \
                 request's {} s; {}",
                waiter.limit.as_secs_f64(),
                again.no_answer
            ),
        )),
    }
}

/// The store's count of cuts, asked at the desk and waited for at most
/// the waiter's limit. A closed desk is a store no longer served:
/// `ended`, and not a count of nothing (F5 of the review of #127).
fn count(waiter: &Waiter<'_>, desk: &Desk) -> Result<skyzfs_upload::CutsNow, Reply> {
    match waiter.within(desk.cuts_now())? {
        Some(Some(now)) => Ok(now),
        Some(None) => Err(Reply::Refused(
            Code::Ended,
            "the store is no longer served".into(),
        )),
        None => Err(Reply::Refused(
            Code::NoAnswer,
            format!(
                "the store did not answer within what was left of the \
                 request's {} s: its queue takes no turn",
                waiter.limit.as_secs_f64()
            ),
        )),
    }
}

fn ended() -> Reply {
    Reply::Refused(Code::Ended, "the uploader has ended".into())
}
