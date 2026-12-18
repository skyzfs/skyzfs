use std::io::{self, Cursor, Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use skyzfs_upload::publish::{EXPIRY_DEFAULT, EXPIRY_MAX, MANIFEST_MAX};
use skyzfs_upload::{Progress, Refusal, RetireRefused, Retired};

use super::*;

const A: [u8; 16] = [0xa1; 16];
const S: [u8; 16] = [0x5e; 16];

fn publish(expiry: Option<Duration>) -> Request {
    Request::Publish(Publish {
        name: "pool-7.b_c".into(),
        attachment: A,
        state: S,
        after: 3,
        group: 41,
        manifest: 5,
        expiry,
    })
}

/// Mutant: a publish's refusal given another code.
#[test]
fn a_publishs_refusal_keeps_its_own_code() {
    let cases = [
        (Refusal::Name, Code::Name),
        (Refusal::Attachment, Code::Attachment),
        (Refusal::State, Code::State),
        (Refusal::Manifest(9), Code::Manifest),
        (Refusal::Expiry(Duration::ZERO), Code::Expiry),
        (Refusal::Asked, Code::Asked),
        (Refusal::Busy, Code::Busy),
        (Refusal::Taken, Code::Taken),
        (Refusal::Stopped, Code::Stopped),
        (Refusal::Rewound, Code::Rewound),
    ];
    for (refusal, code) in cases {
        assert_eq!(code_of(&refusal), code);
        assert_eq!(
            reply_of(&Progress::Refused(refusal.clone())),
            Reply::Refused(code, refusal.to_string())
        );
    }
    assert_eq!(reply_of(&Progress::Pending), Reply::Pending);
    assert_eq!(reply_of(&Progress::Done([3; 32])), Reply::Done([3; 32]));
    assert_eq!(reply_of(&Progress::Expired), Reply::Expired);
    assert_eq!(reply_of(&Progress::Withdrawn), Reply::Withdrawn);
    assert_eq!(reply_of(&Progress::Unknown), Reply::Unknown);
}

/// Mutant: a field of what was seen lost or swapped, or a reason why a
/// row is not read given another word.
#[test]
fn a_looks_answer_keeps_what_was_seen() {
    use skynbd_types::SnapId;
    use skyzfs_local::inplace::CommittedCut;
    use skyzfs_upload::publish::{SnapRow, SnapRowError};
    use skyzfs_upload::Seen;

    let row = SnapRow {
        cut: CommittedCut {
            state: S,
            number: 0x0102_0304_0506_0708,
            group: 0x1112_1314_1516_1718,
        },
        commit: [0x22; 32],
        snap: SnapId(ulid::Ulid::from(9u128)),
        manifest_len: 0x3132_3334,
        manifest_hash: [0x44; 32],
    };
    assert_eq!(seen_reply(&Seen::Absent), Reply::Absent);
    assert_eq!(
        seen_reply(&Seen::Snap {
            commit: [0x23; 32],
            row
        }),
        Reply::Snap(SnapReply {
            commit: [0x23; 32],
            state: S,
            number: 0x0102_0304_0506_0708,
            group: 0x1112_1314_1516_1718,
            manifest_len: 0x3132_3334,
            manifest_hash: [0x44; 32],
        })
    );
    for (why, wanted) in [
        (skyzfs_upload::Unread::NoRow, Unread::NoRow),
        (
            skyzfs_upload::Unread::Row(SnapRowError::Version(2)),
            Unread::Version,
        ),
        (
            skyzfs_upload::Unread::Row(SnapRowError::Length(117)),
            Unread::Length,
        ),
        (
            skyzfs_upload::Unread::OtherCommit([1; 32]),
            Unread::OtherCommit,
        ),
    ] {
        assert_eq!(
            seen_reply(&Seen::Unreadable {
                commit: [0x24; 32],
                why
            }),
            Reply::Unreadable(UnreadableReply {
                commit: [0x24; 32],
                why: wanted
            })
        );
    }
}

/// One end of a connection, in memory: what the peer sent, and what is
/// written back.
struct Duplex {
    input: Cursor<Vec<u8>>,
    output: Vec<u8>,
}

impl Read for Duplex {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.input.read(buf)
    }
}

impl Write for Duplex {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.output.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What a handler was asked, and how often.
#[derive(Default)]
struct Asked {
    count: AtomicU64,
    manifest: std::sync::Mutex<Vec<u8>>,
}

fn recording(asked: &Arc<Asked>, reply: Reply) -> Handler {
    let asked = Arc::clone(asked);
    Box::new(move |_: &Request, manifest: Vec<u8>| {
        asked.count.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut kept) = asked.manifest.lock() {
            *kept = manifest;
        }
        reply.clone()
    })
}

/// Answer `sent` as one connection, with a handler that answers
/// `accepted`: the answer, what was written back, and how often the
/// handler was asked.
fn answered(sent: &[u8]) -> (io::Result<Reply>, String, Arc<Asked>) {
    let asked = Arc::new(Asked::default());
    let mut handler = recording(&asked, Reply::Accepted);
    let mut stream = Duplex {
        input: Cursor::new(sent.to_vec()),
        output: Vec::new(),
    };
    let reply = answer(&mut stream, &mut handler, || false);
    let written = String::from_utf8_lossy(&stream.output).into_owned();
    (reply, written, asked)
}

/// A request whose client has hung up by the time it is read whole is
/// not handed to the handler and gets no answer (F1 (a) of the review of
/// #149): a client that gave up while its connection waited in the
/// queue must not have its publish made behind its back. A request that
/// is refused before the handler is not asked about its client.
///
/// Mutant: the client not looked at, or looked at only after the
/// handler.
#[test]
fn a_request_whose_client_hung_up_is_not_handled() {
    for sent in [
        format!("{HELLO}\n{}\nhello", publish(None).line()),
        format!("{HELLO}\ncuts\n"),
        format!("{HELLO}\nprogress name=t\n"),
    ] {
        let asked = Arc::new(Asked::default());
        let mut handler = recording(&asked, Reply::Accepted);
        let mut stream = Duplex {
            input: Cursor::new(sent.clone().into_bytes()),
            output: Vec::new(),
        };
        let looked = AtomicU64::new(0);
        let reply = answer(&mut stream, &mut handler, || {
            looked.fetch_add(1, Ordering::SeqCst);
            true
        });
        let Err(e) = reply else {
            panic!("{sent:?}: {reply:?}");
        };
        assert_eq!(e.kind(), io::ErrorKind::ConnectionAborted, "{sent:?}");
        assert!(e.to_string().contains("hung up"), "{e}");
        assert_eq!(asked.count.load(Ordering::SeqCst), 0, "{sent:?}");
        assert!(stream.output.is_empty(), "{sent:?}");
        assert_eq!(looked.load(Ordering::SeqCst), 1, "{sent:?}");
    }
    let asked = Arc::new(Asked::default());
    let mut handler = recording(&asked, Reply::Accepted);
    let mut stream = Duplex {
        input: Cursor::new(format!("{HELLO}\ncuts please\n").into_bytes()),
        output: Vec::new(),
    };
    let reply = answer(&mut stream, &mut handler, || {
        panic!("a refusal does not look at the client")
    });
    assert!(
        matches!(reply, Ok(Reply::Refused(Code::Malformed, _))),
        "{reply:?}"
    );
    assert_eq!(asked.count.load(Ordering::SeqCst), 0);
}

/// Mutant: the manifest not read, read short, or the answer written
/// without the greeting.
#[test]
fn a_publish_hands_its_manifest_to_the_handler() {
    let sent = format!("{HELLO}\n{}\nhello", publish(None).line());
    let (reply, written, asked) = answered(sent.as_bytes());
    assert_eq!(reply.ok(), Some(Reply::Accepted));
    assert_eq!(written, format!("{HELLO}\naccepted\n"));
    assert_eq!(asked.count.load(Ordering::SeqCst), 1);
    assert_eq!(
        asked.manifest.lock().map(|m| m.clone()).ok(),
        Some(b"hello".to_vec())
    );
}

/// Mutant: a request taken without the greeting, or one cut short
/// taken, or a name the uploader would refuse handed on (a minor point
/// of the review of #127: the request log writes names in columns
/// separated by tabs).
#[test]
fn a_request_that_cannot_be_taken_is_refused_without_asking() {
    let long = format!("progress name={}", "n".repeat(LINE_MAX));
    let over = Request::Publish(Publish {
        manifest: MANIFEST_MAX + 1,
        ..match publish(None) {
            Request::Publish(p) => p,
            _ => unreachable!(),
        }
    });
    let expiry = |e| publish(Some(e)).line().replace("manifest=5", "manifest=0");
    for (sent, code) in [
        (format!("{HELLO}x\ncuts\n"), Code::Version),
        // A client of an earlier version (each line of which reads the
        // same in this one) is refused at its greeting, before a word it
        // would not read; and so is one of a version after this one. The
        // deploy order of versions 3 and 4 rests on it: the daemon and the
        // agent together (M2.7b-1, M3.3).
        ("skyzfs-control 1\ncuts\n".to_string(), Code::Version),
        ("skyzfs-control 2\ncuts\n".to_string(), Code::Version),
        ("skyzfs-control 3\ncuts\n".to_string(), Code::Version),
        ("skyzfs-control 5\ncuts\n".to_string(), Code::Version),
        (format!("cuts\n{HELLO}\n"), Code::Version),
        (format!("{}\ncuts\n", "h".repeat(LINE_MAX)), Code::Version),
        (format!("{HELLO}\n{long}\n"), Code::Malformed),
        (format!("{HELLO}\ncuts please\n"), Code::Malformed),
        (format!("{HELLO}\n\u{7f}\u{0}\n"), Code::Malformed),
        (format!("{HELLO}\n{}\n", over.line()), Code::Manifest),
        (format!("{HELLO}\nprogress name=a\tb\n"), Code::Name),
        (format!("{HELLO}\nwithdraw name=a/b\n"), Code::Name),
        (format!("{HELLO}\nlook name=a b\n"), Code::Malformed),
        (format!("{HELLO}\nlook name=a:b\n"), Code::Name),
        (format!("{HELLO}\nlook name=\n"), Code::Name),
        (
            format!("{HELLO}\nretire name=a/b commit={}\n", "c0".repeat(32)),
            Code::Name,
        ),
        (
            format!("{HELLO}\nretire name=t commit={}\n", "c0".repeat(31)),
            Code::Malformed,
        ),
        (
            format!(
                "{HELLO}\n{}\n",
                publish(None).line().replace("pool-7.b_c", "a\tb")
            ),
            Code::Name,
        ),
        (
            format!("{HELLO}\n{}\n", expiry(Duration::ZERO)),
            Code::Expiry,
        ),
        (
            format!("{HELLO}\n{}\n", expiry(EXPIRY_MAX + Duration::from_secs(1))),
            Code::Expiry,
        ),
    ] {
        let (reply, written, asked) = answered(sent.as_bytes());
        let Ok(Reply::Refused(got, _)) = reply else {
            panic!("{sent:?}: {reply:?}");
        };
        assert_eq!(got, code, "{sent:?}");
        assert!(written.starts_with(&format!("{HELLO}\nrefused {} ", code.word())));
        assert_eq!(asked.count.load(Ordering::SeqCst), 0, "{sent:?}");
    }
    let bytes = [HELLO.as_bytes(), b"\n\xff\xfe\n"].concat();
    let (reply, _, asked) = answered(&bytes);
    assert!(matches!(reply, Ok(Reply::Refused(Code::Malformed, _))));
    assert_eq!(asked.count.load(Ordering::SeqCst), 0);
    // An expiry of exactly the most is taken.
    let sent = format!("{HELLO}\n{}\n", expiry(EXPIRY_MAX));
    assert_eq!(answered(sent.as_bytes()).0.ok(), Some(Reply::Accepted));
}

/// Mutant: a manifest cut short handed on as it came, or a connection
/// that ended answered.
#[test]
fn a_connection_that_ends_early_is_not_a_request() {
    for sent in [
        String::new(),
        format!("{HELLO}\n"),
        format!("{HELLO}\ncuts"),
        format!("{HELLO}\n{}\nhel", publish(None).line()),
    ] {
        let (reply, written, asked) = answered(sent.as_bytes());
        assert!(reply.is_err(), "{sent:?}: {reply:?}");
        assert_eq!(written, "", "{sent:?}");
        assert_eq!(asked.count.load(Ordering::SeqCst), 0, "{sent:?}");
    }
}

#[cfg(target_os = "linux")]
mod socket {
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};

    use super::*;

    fn dir() -> tempfile::TempDir {
        tempfile::tempdir().expect("a directory")
    }

    /// The errors of `accept` after which the channel's thread takes the
    /// next connection at once: a peer that gave up, a signal, nothing
    /// waiting, and a protocol error of the peer's. After the socket's own
    /// errors, such as no descriptor left, it pauses first, and does not
    /// spin while they last. Mutant: every error retried at once (N5 of
    /// the review of #127), or none.
    #[test]
    fn accept_is_tried_again_at_once_only_after_a_peer_or_a_signal() {
        use rustix::io::Errno;
        let error = |errno: Errno| io::Error::from_raw_os_error(errno.raw_os_error());
        for errno in [Errno::CONNABORTED, Errno::INTR, Errno::AGAIN, Errno::PROTO] {
            assert!(server::gave_up(&error(errno)), "{errno:?}: at once");
        }
        for errno in [
            Errno::MFILE,
            Errno::NFILE,
            Errno::NOBUFS,
            Errno::NOMEM,
            Errno::BADF,
            Errno::INVAL,
        ] {
            assert!(!server::gave_up(&error(errno)), "{errno:?}: after a pause");
        }
    }

    /// Mutant: the socket left with the umask's mode, or answers not
    /// counted.
    #[test]
    fn the_channel_answers_through_its_socket() {
        let dir = dir();
        let path = dir.path().join(SOCKET);
        let asked = Arc::new(Asked::default());
        let channel = Channel::open(&path, recording(&asked, Reply::Pending)).expect("open");
        let meta = std::fs::symlink_metadata(&path).expect("the socket");
        assert!(meta.file_type().is_socket());
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        let reply = ask(&path, &Request::Progress("t".into()), &[], IO_LIMIT).expect("asked");
        assert_eq!(reply, Reply::Pending);
        let reply = ask(&path, &publish(None), b"12345", IO_LIMIT).expect("asked");
        assert_eq!(reply, Reply::Pending);
        assert_eq!(
            asked.manifest.lock().map(|m| m.clone()).ok(),
            Some(b"12345".to_vec())
        );
        let mut raw = UnixStream::connect(&path).expect("connect");
        raw.write_all(b"hello\n").expect("write");
        let mut back = String::new();
        raw.read_to_string(&mut back).expect("read");
        assert!(
            back.starts_with(&format!("{HELLO}\nrefused version ")),
            "{back}"
        );
        assert_eq!(
            channel.figures(),
            ChannelFigures {
                answered: 3,
                peer: 0,
                malformed: 1,
                hung_up: 0
            }
        );
        assert_eq!(asked.count.load(Ordering::SeqCst), 2);
        assert!(channel.close());
        assert!(!path.exists());
    }

    /// Mutant: the peer check skipped, or a refused peer's request read
    /// and handed on.
    #[test]
    fn a_peer_of_another_user_is_refused_and_its_request_not_asked() {
        let dir = dir();
        let path = dir.path().join(SOCKET);
        let asked = Arc::new(Asked::default());
        let channel = Channel::open_checked(
            &path,
            recording(&asked, Reply::Accepted),
            |_| false,
            quiet(),
        )
        .expect("open");
        let reply = ask(&path, &publish(None), b"12345", IO_LIMIT).expect("asked");
        assert!(matches!(reply, Reply::Refused(Code::Peer, _)), "{reply:?}");
        assert_eq!(asked.count.load(Ordering::SeqCst), 0);
        assert_eq!(channel.figures().peer, 1);
        assert_eq!(channel.figures().answered, 0);
        assert!(channel.close());
    }

    /// A handler that holds the channel's thread on `progress name=hold`
    /// until `gate` gives way, and records the names it was asked.
    fn holding(
        asked: &Arc<std::sync::Mutex<Vec<String>>>,
        gate: std::sync::mpsc::Receiver<()>,
    ) -> Handler {
        let asked = Arc::clone(asked);
        let gate = std::sync::Mutex::new(gate);
        Box::new(move |request: &Request, _| {
            let name = match request {
                Request::Cuts => "cuts".to_string(),
                Request::Publish(p) => format!("publish {}", p.name),
                Request::Progress(name) | Request::Withdraw(name) | Request::Look(name) => {
                    name.clone()
                }
                Request::Retire(r) => format!("retire {}", r.name),
                Request::Read(r) => format!("read {}", r.offset),
                Request::Volume => "volume".to_string(),
                Request::Scrub(_) => "scrub".to_string(),
                Request::Sweep(force) => format!("sweep {force}"),
                Request::AcceptRefsBegin => "accept-refs-begin".to_string(),
                Request::AcceptRefsAnswer(_) => "accept-refs-answer".to_string(),
            };
            if let Ok(mut names) = asked.lock() {
                names.push(name.clone());
            }
            if name == "hold" {
                if let Ok(gate) = gate.lock() {
                    let _ = gate.recv_timeout(Duration::from_secs(30));
                }
            }
            Reply::Pending
        })
    }

    /// Wait until `asked` holds `n` names, for at most ten seconds.
    fn asked_at_least(asked: &std::sync::Mutex<Vec<String>>, n: usize) -> Vec<String> {
        let until = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            let names = asked.lock().map(|names| names.clone()).unwrap_or_default();
            if names.len() >= n || std::time::Instant::now() > until {
                return names;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// One connection at a time is answered, and Linux keeps a queued
    /// connection, and the request its client wrote, after the client
    /// has closed it. A publish whose client gave up while it waited in
    /// the queue is dropped when its turn comes: the handler is not
    /// asked, so no publish is made behind the back of a client that
    /// stopped waiting (F1 (a) of the review of #149, where a queued
    /// publish reached the handler 1.47 s after its client gave up). A
    /// client queued behind it, still waiting, is answered, and the
    /// dropped one is not counted as answered.
    ///
    /// The dropped request is counted on its own (`control_hung_up`),
    /// and posted for the status like an answer.
    ///
    /// The counts are read from the channel's posts and not from its
    /// figures once the clients have their answers: the channel counts a
    /// connection after its answer is written, so a read of the figures
    /// as soon as the second client has its answer can come before the
    /// count (9 runs in 401 did, in the review of #166). The channel
    /// posts after each count, so the test waits for the posts of one
    /// answered, one dropped, and two answered, in that order, and then
    /// for no fourth post.
    ///
    /// Mutants: the client not looked at (the publish is handed on); a
    /// dropped request counted as answered; a dropped request not
    /// counted, or counted and not posted.
    #[test]
    fn a_publish_whose_client_gave_up_in_the_queue_is_dropped() {
        let dir = dir();
        let path = dir.path().join(SOCKET);
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (release, gate) = std::sync::mpsc::channel();
        let (posted, posts) = std::sync::mpsc::channel();
        let channel = Channel::open_posting(
            &path,
            holding(&asked, gate),
            Box::new(move |figures| {
                let _ = posted.send(figures);
            }),
        )
        .expect("open");
        let first = {
            let path = path.clone();
            std::thread::spawn(move || ask(&path, &Request::Progress("hold".into()), &[], IO_LIMIT))
        };
        assert_eq!(asked_at_least(&asked, 1), vec!["hold".to_string()]);
        // Queued behind the held request: a whole publish, whose client
        // then gives up and closes.
        let mut gone = UnixStream::connect(&path).expect("connect");
        gone.write_all(format!("{HELLO}\n{}\nhello", publish(None).line()).as_bytes())
            .expect("write");
        drop(gone);
        let waiting = {
            let path = path.clone();
            std::thread::spawn(move || {
                ask(&path, &Request::Progress("waits".into()), &[], IO_LIMIT)
            })
        };
        // Give the waiting client the time to connect behind the other.
        std::thread::sleep(Duration::from_millis(200));
        release.send(()).expect("release");
        assert_eq!(first.join().expect("first").ok(), Some(Reply::Pending));
        assert_eq!(waiting.join().expect("waiting").ok(), Some(Reply::Pending));
        assert_eq!(
            asked_at_least(&asked, 2),
            vec!["hold".to_string(), "waits".to_string()]
        );
        let counted = |posts: &std::sync::mpsc::Receiver<ChannelFigures>| {
            posts
                .recv_timeout(IO_LIMIT)
                .map(|figures| (figures.answered, figures.hung_up))
        };
        assert_eq!(counted(&posts), Ok((1, 0)));
        assert_eq!(counted(&posts), Ok((1, 1)));
        assert_eq!(counted(&posts), Ok((2, 1)));
        assert!(
            posts.recv_timeout(Duration::from_millis(300)).is_err(),
            "a fourth connection was counted"
        );
        assert_eq!(channel.figures().hung_up, 1);
        assert!(channel.close());
    }

    /// A connection that ends before its request is whole is not a
    /// request dropped for its client: it is in no count, and posts
    /// nothing. `control_hung_up` counts the requests read whole that
    /// the handler was not asked, and not every connection that failed.
    ///
    /// Mutant: every failed connection counted as hung up.
    #[test]
    fn a_connection_that_ends_before_its_request_is_whole_is_not_counted() {
        let dir = dir();
        let path = dir.path().join(SOCKET);
        let asked = Arc::new(Asked::default());
        let (posted, posts) = std::sync::mpsc::channel();
        let channel = Channel::open_posting(
            &path,
            recording(&asked, Reply::Accepted),
            Box::new(move |figures| {
                let _ = posted.send(figures);
            }),
        )
        .expect("open");
        let mut cut = UnixStream::connect(&path).expect("connect");
        cut.write_all(format!("{HELLO}\n").as_bytes())
            .expect("write");
        drop(cut);
        ask(&path, &Request::Cuts, &[], IO_LIMIT).expect("answered");
        assert_eq!(
            posts.recv_timeout(IO_LIMIT),
            Ok(ChannelFigures {
                answered: 1,
                peer: 0,
                malformed: 0,
                hung_up: 0,
            })
        );
        assert_eq!(asked.count.load(Ordering::SeqCst), 1);
        assert!(channel.close());
    }

    /// A client that only shuts its writing down, once its request is
    /// sent, still waits for the answer and gets it: the channel drops a
    /// request only when its client has closed both ways (`POLLHUP`),
    /// not when it has stopped writing (`POLLRDHUP`).
    ///
    /// Mutant: `POLLRDHUP` taken as hung up.
    #[test]
    fn a_client_that_only_stops_writing_is_answered() {
        let dir = dir();
        let path = dir.path().join(SOCKET);
        let asked = Arc::new(Asked::default());
        let channel = Channel::open(&path, recording(&asked, Reply::Accepted)).expect("open");
        let mut stream = UnixStream::connect(&path).expect("connect");
        stream
            .write_all(format!("{HELLO}\n{}\nhello", publish(None).line()).as_bytes())
            .expect("write");
        stream
            .shutdown(std::net::Shutdown::Write)
            .expect("shutdown");
        stream.set_read_timeout(Some(IO_LIMIT)).expect("timeout");
        let mut back = String::new();
        stream.read_to_string(&mut back).expect("read");
        assert_eq!(back, format!("{HELLO}\naccepted\n"));
        assert_eq!(asked.count.load(Ordering::SeqCst), 1);
        assert!(channel.close());
    }

    /// The same, for a client whose request waits in the queue: one that
    /// sent its request and shut its writing down while another was
    /// handled is answered when its turn comes, and its request handed
    /// on. The case above reaches the channel at once, before its
    /// shutdown can be seen; this one is looked at well after it.
    ///
    /// Mutant: `POLLRDHUP` taken as hung up.
    #[test]
    fn a_queued_client_that_only_stops_writing_is_answered() {
        let dir = dir();
        let path = dir.path().join(SOCKET);
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (release, gate) = std::sync::mpsc::channel();
        let channel = Channel::open(&path, holding(&asked, gate)).expect("open");
        let first = {
            let path = path.clone();
            std::thread::spawn(move || ask(&path, &Request::Progress("hold".into()), &[], IO_LIMIT))
        };
        assert_eq!(asked_at_least(&asked, 1), vec!["hold".to_string()]);
        let mut stream = UnixStream::connect(&path).expect("connect");
        stream
            .write_all(format!("{HELLO}\n{}\n", Request::Progress("half".into()).line()).as_bytes())
            .expect("write");
        stream
            .shutdown(std::net::Shutdown::Write)
            .expect("shutdown");
        release.send(()).expect("release");
        assert_eq!(first.join().expect("first").ok(), Some(Reply::Pending));
        stream.set_read_timeout(Some(IO_LIMIT)).expect("timeout");
        let mut back = String::new();
        stream.read_to_string(&mut back).expect("read");
        assert_eq!(back, format!("{HELLO}\n{}\n", Reply::Pending.line()));
        assert_eq!(
            asked_at_least(&asked, 2),
            vec!["hold".to_string(), "half".to_string()]
        );
        assert!(channel.close());
    }

    /// A post that goes nowhere.
    fn quiet() -> super::super::server::Post {
        Box::new(|_| {})
    }

    /// The channel posts its figures after each connection it counts,
    /// for the status (M2.5-2): an answer, a malformed request, and a
    /// peer refused. Mutant: a count not posted.
    #[test]
    fn the_channel_posts_its_figures_after_each_connection() {
        use std::io::{Read as _, Write as _};
        let wait = Duration::from_secs(10);
        let dir = dir();
        let path = dir.path().join(SOCKET);
        let asked = Arc::new(Asked::default());
        let (posted, posts) = std::sync::mpsc::channel();
        let channel = Channel::open_checked(
            &path,
            recording(&asked, Reply::Accepted),
            super::super::server::same_user_or_root,
            Box::new(move |figures| {
                let _ = posted.send(figures);
            }),
        )
        .expect("open");
        ask(&path, &Request::Cuts, &[], IO_LIMIT).expect("answered");
        let first = posts.recv_timeout(wait).expect("a post");
        assert_eq!(
            first,
            ChannelFigures {
                answered: 1,
                peer: 0,
                malformed: 0,
                hung_up: 0
            }
        );
        let mut stream = UnixStream::connect(&path).expect("connect");
        stream
            .write_all(format!("{HELLO}\nnonsense\n").as_bytes())
            .expect("write");
        let mut answer = String::new();
        stream.read_to_string(&mut answer).expect("read");
        assert!(answer.contains("refused malformed"), "{answer:?}");
        let second = posts.recv_timeout(wait).expect("a post");
        assert_eq!(
            second,
            ChannelFigures {
                answered: 2,
                peer: 0,
                malformed: 1,
                hung_up: 0
            }
        );
        assert_eq!(channel.figures(), second);
        assert!(channel.close());

        let (posted, posts) = std::sync::mpsc::channel();
        let refusing = Channel::open_checked(
            &path,
            recording(&asked, Reply::Accepted),
            |_| false,
            Box::new(move |figures| {
                let _ = posted.send(figures);
            }),
        )
        .expect("open");
        ask(&path, &Request::Cuts, &[], IO_LIMIT).expect("answered");
        assert_eq!(
            posts.recv_timeout(wait).expect("a post"),
            ChannelFigures {
                answered: 0,
                peer: 1,
                malformed: 0,
                hung_up: 0
            }
        );
        assert!(refusing.close());
    }

    /// The check itself: this test's own user and root pass it, and
    /// another user does not (T1 of the review of #127).
    ///
    /// Mutant: the check that lets every user ask.
    #[test]
    fn the_daemons_own_user_and_root_may_ask() {
        let own = rustix::process::geteuid().as_raw();
        assert!(super::super::server::same_user_or_root(0));
        assert!(super::super::server::same_user_or_root(own));
        let other = if own == 1 {
            2
        } else {
            own.wrapping_add(1).max(1)
        };
        assert!(!super::super::server::same_user_or_root(other), "{other}");
    }

    /// Mutant: a stale socket not removed (the bind fails), or anything
    /// at the path removed.
    #[test]
    fn a_stale_socket_is_replaced_and_anything_else_left() {
        let dir = dir();
        let path = dir.path().join(SOCKET);
        drop(UnixListener::bind(&path).expect("a socket left behind"));
        assert!(UnixStream::connect(&path).is_err());
        let asked = Arc::new(Asked::default());
        let channel = Channel::open(&path, recording(&asked, Reply::Unknown)).expect("open");
        let reply = ask(&path, &Request::Cuts, &[], IO_LIMIT).expect("asked");
        assert_eq!(reply, Reply::Unknown);
        assert!(channel.close());

        std::fs::write(&path, b"not a socket").expect("a file");
        let opened = Channel::open(&path, recording(&asked, Reply::Unknown));
        assert!(opened.is_err());
        assert_eq!(std::fs::read(&path).ok(), Some(b"not a socket".to_vec()));
    }

    /// Mutant: the client gives up on its write's error (the daemon
    /// refused before reading the manifest, and closed).
    #[test]
    fn a_refusal_before_the_manifest_is_read_reaches_the_client() {
        let dir = dir();
        let path = dir.path().join(SOCKET);
        let asked = Arc::new(Asked::default());
        let channel = Channel::open(&path, recording(&asked, Reply::Accepted)).expect("open");
        let over = Request::Publish(Publish {
            manifest: 4 * MANIFEST_MAX,
            ..match publish(None) {
                Request::Publish(p) => p,
                _ => unreachable!(),
            }
        });
        let manifest = vec![0u8; 4 * MANIFEST_MAX];
        let reply = ask(&path, &over, &manifest, IO_LIMIT).expect("asked");
        assert!(
            matches!(reply, Reply::Refused(Code::Manifest, _)),
            "{reply:?}"
        );
        assert_eq!(asked.count.load(Ordering::SeqCst), 0);
        assert!(channel.close());
    }

    /// Mutant: close() that does not wake the thread (it would wait the
    /// whole limit and say false).
    #[test]
    fn close_ends_the_thread_at_once() {
        let dir = dir();
        let path = dir.path().join(SOCKET);
        let served = handler::Served {
            volume: skyzfs_control::VolumeReply {
                id: [0; 16],
                size: 1 << 20,
                block: 4096,
                uploads: false,
                base: None,
            },
            desk: skyzfs_upload::queued::Desk::new(|| {}),
        };
        let none = handler::no_upload("none".into(), served, Duration::from_secs(1));
        let channel = Channel::open(&path, none).expect("open");
        let began = std::time::Instant::now();
        assert!(channel.close());
        assert!(began.elapsed() < server::CLOSE_LIMIT);
        assert!(!path.exists());
        assert!(ask(&path, &Request::Cuts, &[], IO_LIMIT).is_err());
    }

    /// A listener at `path` with a backlog of one, answered by nobody
    /// until it is given to a channel.
    fn small_backlog(path: &std::path::Path) -> UnixListener {
        use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType};
        let socket = rustix::net::socket_with(
            AddressFamily::UNIX,
            SocketType::STREAM,
            SocketFlags::CLOEXEC,
            None,
        )
        .expect("a socket");
        let address = SocketAddrUnix::new(path).expect("an address");
        rustix::net::bind(&socket, &address).expect("bound");
        rustix::net::listen(&socket, 1).expect("listening");
        UnixListener::from(socket)
    }

    /// Connections to `path` that wait in its backlog until it is full:
    /// the next connect would wait (or, made not to, fails at once).
    fn fill_backlog(path: &std::path::Path) -> Vec<rustix::fd::OwnedFd> {
        use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType};
        let address = SocketAddrUnix::new(path).expect("an address");
        let mut waiting = Vec::new();
        for _ in 0..64 {
            let socket = rustix::net::socket_with(
                AddressFamily::UNIX,
                SocketType::STREAM,
                SocketFlags::NONBLOCK | SocketFlags::CLOEXEC,
                None,
            )
            .expect("a socket");
            match rustix::net::connect(&socket, &address) {
                Ok(()) => waiting.push(socket),
                Err(rustix::io::Errno::AGAIN) => return waiting,
                Err(e) => panic!("a connect: {e}"),
            }
        }
        panic!("the backlog took 64 connections");
    }

    /// The wake does not wait where the backlog is full (F2 of the review
    /// of #127, Codex's P2 on `server.rs`).
    ///
    /// Mutant: the wake's connect made blocking (it waits until a
    /// connection is taken, which nobody does here).
    #[test]
    fn the_wake_does_not_wait_for_a_full_backlog() {
        let dir = dir();
        let path = dir.path().join(SOCKET);
        let listener = small_backlog(&path);
        let waiting = fill_backlog(&path);
        assert!(!waiting.is_empty());
        let (woke, woken) = std::sync::mpsc::channel();
        let waker = path.clone();
        std::thread::spawn(move || {
            server::wake(&waker);
            let _ = woke.send(());
        });
        assert!(
            woken.recv_timeout(Duration::from_secs(2)).is_ok(),
            "the wake waits"
        );
        drop(listener);
    }

    /// A channel whose thread is held in a request, and whose backlog is
    /// full, closes within its limit and says the thread did not end
    /// (F2 of the review of #127).
    ///
    /// Mutant: the wake's connect made blocking (the close waits until
    /// the request ends, 60 s here).
    #[test]
    fn close_does_not_wait_on_a_full_backlog() {
        let dir = dir();
        let path = dir.path().join(SOCKET);
        let (entered, inside) = std::sync::mpsc::channel();
        let (release, held) = std::sync::mpsc::channel::<()>();
        let handler: Handler = Box::new(move |_: &Request, _: Vec<u8>| {
            let _ = entered.send(());
            let _ = held.recv_timeout(Duration::from_secs(60));
            Reply::Pending
        });
        let channel = Channel::answering(
            small_backlog(&path),
            &path,
            handler,
            server::same_user_or_root,
            quiet(),
            REQUEST_LIMIT,
        )
        .expect("open");
        let asker = path.clone();
        let first =
            std::thread::spawn(move || ask(&asker, &Request::Cuts, &[], Duration::from_secs(70)));
        inside
            .recv_timeout(Duration::from_secs(10))
            .expect("the request is in the handler");
        let waiting = fill_backlog(&path);
        let (closed, close) = std::sync::mpsc::channel();
        let began = std::time::Instant::now();
        std::thread::spawn(move || {
            let _ = closed.send(channel.close());
        });
        let ended = close.recv_timeout(server::CLOSE_LIMIT + Duration::from_secs(3));
        let took = began.elapsed();
        drop(release);
        assert_eq!(ended, Ok(false), "the close after {took:?}");
        assert!(
            took < server::CLOSE_LIMIT + Duration::from_secs(2),
            "{took:?}"
        );
        drop(waiting);
        let _ = first.join();
    }

    /// A peer that sends its request a byte at a time, each well within
    /// the limit of one read, holds the thread no longer than the
    /// request's own limit: the next peer is answered (F3 of the review
    /// of #127).
    ///
    /// Mutant: each read given its own limit (the trickle holds the
    /// thread for as long as it goes on, 20 s here).
    #[test]
    fn a_request_that_trickles_holds_the_thread_no_longer_than_its_limit() {
        let dir = dir();
        let path = dir.path().join(SOCKET);
        let asked = Arc::new(Asked::default());
        let channel = Channel::answering(
            UnixListener::bind(&path).expect("bound"),
            &path,
            recording(&asked, Reply::Unknown),
            server::same_user_or_root,
            quiet(),
            Duration::from_millis(500),
        )
        .expect("open");
        let mut slow = UnixStream::connect(&path).expect("connect");
        let trickle = std::thread::spawn(move || {
            let mut sent = format!("{HELLO}\nprogress name=").into_bytes();
            sent.extend(std::iter::repeat_n(b'a', 400));
            for byte in sent {
                if slow.write_all(&[byte]).is_err() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            false
        });
        std::thread::sleep(Duration::from_millis(100));
        let began = std::time::Instant::now();
        let reply = ask(&path, &Request::Cuts, &[], Duration::from_secs(5));
        let took = began.elapsed();
        assert_eq!(reply.ok(), Some(Reply::Unknown), "after {took:?}");
        assert!(took < Duration::from_secs(3), "{took:?}");
        assert!(
            trickle.join().expect("the trickle"),
            "the trickling peer was cut off"
        );
        assert_eq!(asked.count.load(Ordering::SeqCst), 1);
        assert!(channel.close());
    }

    /// A peer that takes a long answer a little at a time holds the
    /// thread no longer than the answer's own limit, from its first
    /// write: the next peer is answered, and the slow one is cut off
    /// before it has the whole answer. A `data` of 1 MiB is more than a
    /// socket's buffer, so it is written in many writes, each of which
    /// such a peer lets through within a write's limit.
    ///
    /// Mutant: each write given its own limit (the slow peer holds the
    /// thread for as long as it reads, about 13 s here).
    #[test]
    fn an_answer_taken_slowly_holds_the_thread_no_longer_than_its_limit() {
        let dir = dir();
        let path = dir.path().join(SOCKET);
        let asked = Arc::new(Asked::default());
        let channel = Channel::answering(
            UnixListener::bind(&path).expect("bound"),
            &path,
            recording(&asked, Reply::Data(vec![0x5a; READ_MAX])),
            server::same_user_or_root,
            quiet(),
            Duration::from_millis(500),
        )
        .expect("open");
        let mut slow = UnixStream::connect(&path).expect("connect");
        slow.write_all(format!("{HELLO}\n{}\n", Request::Cuts.line()).as_bytes())
            .expect("the request");
        slow.set_read_timeout(Some(Duration::from_secs(20)))
            .expect("a timeout");
        let reader = std::thread::spawn(move || {
            let mut got = 0;
            let mut chunk = [0u8; 8192];
            loop {
                match slow.read(&mut chunk) {
                    Ok(0) | Err(_) => return got,
                    Ok(n) => got += n,
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        std::thread::sleep(Duration::from_millis(100));
        let began = std::time::Instant::now();
        let reply = ask(&path, &Request::Cuts, &[], Duration::from_secs(20));
        let took = began.elapsed();
        assert!(matches!(reply, Ok(Reply::Data(_))), "after {took:?}");
        assert!(took < Duration::from_secs(4), "{took:?}");
        let got = reader.join().expect("the reader");
        assert!(got < READ_MAX, "the slow peer took the whole answer: {got}");
        assert_eq!(asked.count.load(Ordering::SeqCst), 2);
        assert!(channel.close());
    }

    /// A peer that sends part of its request and then nothing holds the
    /// thread no longer than the request's limit either: the read that
    /// waits for the rest is given the time left, not a read's whole
    /// limit (F3 of the review of #127).
    ///
    /// Mutant: each read given `IO_LIMIT` (the stalled peer holds the
    /// thread for 10 s).
    #[test]
    fn a_request_that_stops_part_way_holds_the_thread_no_longer_than_its_limit() {
        let dir = dir();
        let path = dir.path().join(SOCKET);
        let asked = Arc::new(Asked::default());
        let channel = Channel::answering(
            UnixListener::bind(&path).expect("bound"),
            &path,
            recording(&asked, Reply::Unknown),
            server::same_user_or_root,
            quiet(),
            Duration::from_millis(500),
        )
        .expect("open");
        let mut stalled = UnixStream::connect(&path).expect("connect");
        stalled
            .write_all(format!("{HELLO}\nprogress name=").as_bytes())
            .expect("the first part");
        std::thread::sleep(Duration::from_millis(100));
        let began = std::time::Instant::now();
        let reply = ask(&path, &Request::Cuts, &[], Duration::from_secs(15));
        let took = began.elapsed();
        assert_eq!(reply.ok(), Some(Reply::Unknown), "after {took:?}");
        assert!(took < Duration::from_secs(3), "{took:?}");
        stalled
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("a timeout");
        let mut rest = Vec::new();
        assert!(
            stalled.read_to_end(&mut rest).is_ok(),
            "the stalled peer's connection was closed"
        );
        assert_eq!(asked.count.load(Ordering::SeqCst), 1);
        assert!(channel.close());
    }
}

mod uploader {
    use std::sync::Weak;

    use skynbd_refs::{MemoryRefStore, ObjectRefStore, RefOp, RefStore, TxnOutcome};
    use skynbd_store::{FaultOp, FaultStore, MemoryStore, ObjectStore};
    use skynbd_types::{SnapId, VolumeId};
    use skyzfs_blk::Buf;
    use skyzfs_local::inplace::CommittedCut;
    use skyzfs_local::inplace::{Cut, CutSlice};
    use skyzfs_upload::publish::{snap_ref, snap_row_key, Request as Ask, SnapRow};
    use skyzfs_upload::queued::Desk;
    use skyzfs_upload::{Answer, Control, CutsNow, Released, Store, Uploadable};
    use tokio::sync::mpsc;

    use super::*;

    const LIMIT: Duration = Duration::from_secs(10);

    /// The volume the channel looks snapshots up in.
    const VOL: VolumeId = VolumeId(ulid::Ulid(0x51));

    /// A lookup in refs that hold no snapshot.
    async fn no_snapshots() -> handler::Lookup<MemoryRefStore> {
        handler::Lookup {
            vol: VOL,
            refs: MemoryRefStore::new(),
            accept: None,
        }
    }

    /// The count of cuts the store of [`answered_desk`] holds.
    const NOW: CutsNow = CutsNow {
        state: Some(S),
        count: 4,
        newest: Some(Cut {
            number: 4,
            group: 9,
            itself: false,
        }),
        rewound: 2,
    };

    /// A store that holds no cut to upload, and counts [`NOW`].
    struct Counting;

    impl Store for Counting {
        fn uploadable(&mut self) -> Option<Uploadable> {
            None
        }
        fn read(&mut self, _: u64, _: u64, _: &mut Buf) -> io::Result<CutSlice> {
            Err(io::Error::other("no cut"))
        }
        fn begin_sync_copies(&mut self, _: u64) -> io::Result<()> {
            Err(io::Error::other("no cut"))
        }
        fn copies_synced(&mut self, _: bool) -> Option<io::Result<()>> {
            None
        }
        fn release(&mut self, _: u64) -> Released {
            Released::Gone
        }
        fn name_committed(&mut self, _: u64, _: u64) -> bool {
            false
        }
        fn abandon_all(&mut self) -> Vec<u64> {
            Vec::new()
        }
        fn cuts(&mut self) -> CutsNow {
            NOW
        }

        /// Kept in [`SCRUBS_TOLD`], for the test of `scrub`.
        fn pass_scrub_through(&mut self, running: bool) {
            SCRUBS_TOLD
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(running);
        }

        /// Each block reads as its number's low byte; block
        /// [`FAILING`] fails, as a disk would.
        fn read_volume(&mut self, first: u64, buf: &mut skyzfs_blk::Buf) -> std::io::Result<bool> {
            let blocks = u64::try_from(buf.blocks()).unwrap_or(u64::MAX);
            if (first..first + blocks).contains(&FAILING) {
                return Err(std::io::Error::other("an I/O error"));
            }
            for (i, block) in buf.chunks_mut(skyzfs_blk::BLOCK_USIZE).enumerate() {
                block.fill((first + i as u64) as u8);
            }
            Ok(true)
        }
    }

    /// What [`Counting`] was told of a scrub, in order; only
    /// [`a_scrub_is_told_the_store_and_echoed`] tells it.
    static SCRUBS_TOLD: std::sync::Mutex<Vec<bool>> = std::sync::Mutex::new(Vec::new());

    /// The block [`Counting`] fails to read.
    const FAILING: u64 = 200;

    /// What the handlers serve: a volume of 1 MiB (256 blocks), whose
    /// `uploads` each handler sets.
    const VOLUME: VolumeReply = VolumeReply {
        id: [0x1d; 16],
        size: 1 << 20,
        block: 4096,
        uploads: false,
        base: None,
    };

    fn served(desk: Arc<Desk>) -> handler::Served {
        handler::Served {
            volume: VOLUME,
            desk,
        }
    }

    fn read(offset: u64, len: usize) -> Request {
        Request::Read(ReadRange::new(offset, len).expect("a range a request may name"))
    }

    /// The bytes [`Counting`] holds from block `first`, `blocks` of them.
    fn pattern(first: u64, blocks: u64) -> Vec<u8> {
        (first..first + blocks)
            .flat_map(|block| vec![block as u8; skyzfs_blk::BLOCK_USIZE])
            .collect()
    }

    /// A desk whose queue's thread answers it from [`Counting`] at each
    /// wake, until the desk closes or is dropped.
    fn answered_desk() -> Arc<Desk> {
        let (wake, woken) = std::sync::mpsc::channel::<()>();
        let desk = Desk::new(move || {
            let _ = wake.send(());
        });
        let weak: Weak<Desk> = Arc::downgrade(&desk);
        std::thread::spawn(move || {
            while woken.recv().is_ok() {
                let Some(desk) = weak.upgrade() else {
                    return;
                };
                if desk.closed() {
                    return;
                }
                desk.answer(&mut Counting);
            }
        });
        desk
    }

    /// An uploader on a thread of its own that answers each control with
    /// `answer`, after keeping what it was asked; the count of cuts is
    /// the desk's.
    fn uploader_with(
        answer: impl Fn(Control, &mut Vec<String>) + Send + 'static,
    ) -> (Handler, std::thread::JoinHandle<Vec<String>>) {
        let (tx, mut rx) = mpsc::channel(handler::INBOX);
        let thread = std::thread::spawn(move || {
            let mut seen = Vec::new();
            while let Some(control) = rx.blocking_recv() {
                answer(control, &mut seen);
            }
            seen
        });
        let handler = handler::uploader(A, tx, served(answered_desk()), no_snapshots, LIMIT)
            .expect("a handler");
        (handler, thread)
    }

    /// Mutant: a field of a request or an answer lost on the way (the
    /// attachment answered is the daemon's, not the request's; a
    /// retire's commit; one retire answer given as another), the count
    /// of cuts asked of the uploader, or the store's rewind mark not given
    /// with a publish (B3 of the review of #140).
    #[test]
    fn each_request_goes_to_the_uploader_and_its_answer_back() {
        let (mut handler, thread) = uploader_with(|control, seen| match control {
            Control::Ask {
                request: ask,
                rewound,
                reply,
            } => {
                seen.push(format!("{ask:?} at mark {rewound}"));
                let _ = reply.send(match ask.name.as_str() {
                    "taken" => Answer::Refused(Refusal::Taken),
                    _ => Answer::Accepted,
                });
            }
            Control::Progress(name, reply) => {
                seen.push(format!("progress {name}"));
                let _ = reply.send(Progress::Done([2; 32]));
            }
            Control::Withdraw(name, reply) => {
                seen.push(format!("withdraw {name}"));
                let _ = reply.send(Progress::Withdrawn);
            }
            Control::Retire {
                name,
                commit,
                reply,
            } => {
                seen.push(format!("retire {name} {}", hex(&commit)));
                let _ = reply.send(match name.as_str() {
                    "r" => Ok(Retired::Retired),
                    "g" => Ok(Retired::Gone),
                    "o" => Ok(Retired::Other([5; 32])),
                    "p" => Ok(Retired::Pinned(vec!["clone:a".into(), "clone:b".into()])),
                    "s" => Err(RetireRefused::Stopped),
                    "a" => Err(RetireRefused::Asked),
                    // The uploader words the text whole (`RemoteError`'s
                    // `object storage: …`); the channel adds no prefix.
                    _ => Err(RetireRefused::Store("object storage: down".into())),
                });
            }
            Control::Sweep { force, reply } => {
                seen.push(format!("sweep {force}"));
                let _ = reply.send(skyzfs_upload::SweepAsked::Accepted);
            }
        });
        assert_eq!(
            handler(&Request::Cuts, Vec::new()),
            Reply::Cuts(CutsReply {
                attachment: A,
                state: Some(S),
                count: 4,
                newest: Some((9, false)),
                rewound: 2,
            })
        );
        assert_eq!(handler(&publish(None), b"12345".to_vec()), Reply::Accepted);
        let taken = Request::Publish(Publish {
            name: "taken".into(),
            expiry: Some(Duration::from_secs(5)),
            ..match publish(None) {
                Request::Publish(p) => p,
                _ => unreachable!(),
            }
        });
        assert_eq!(
            handler(&taken, b"12345".to_vec()),
            Reply::Refused(Code::Taken, Refusal::Taken.to_string())
        );
        assert_eq!(
            handler(&Request::Progress("t".into()), Vec::new()),
            Reply::Done([2; 32])
        );
        assert_eq!(
            handler(&Request::Withdraw("u".into()), Vec::new()),
            Reply::Withdrawn
        );
        let retire = |name: &str| {
            Request::Retire(Retire {
                name: name.into(),
                commit: [0xc0; 32],
            })
        };
        let words: Vec<_> = ["r", "g", "o", "p", "s", "a", "e"]
            .into_iter()
            .map(|name| handler(&retire(name), Vec::new()).line())
            .collect();
        let other = format!(
            "refused other snap/T names commit {}, not the request's; it is left as it is",
            hex(&[5; 32])
        );
        assert_eq!(
            words,
            [
                "retired",
                "gone",
                other.as_str(),
                "refused pinned snap/T names the request's commit and is pinned for it by \
                 clone:a, clone:b; it is left as it is",
                "refused stopped the uploader steps no more; nothing was retired",
                "refused asked a publish of the name pends on this daemon",
                "refused store object storage: down; the retire may have landed: ask again",
            ]
        );
        drop(handler);
        let seen = thread.join().expect("the uploader");
        let ask = |name: &str, expiry| {
            format!(
                "{:?} at mark 2",
                Ask {
                    name: name.into(),
                    attachment: A,
                    state: S,
                    after: 3,
                    group: 41,
                    manifest: b"12345".to_vec(),
                    expiry,
                }
            )
        };
        assert_eq!(
            seen,
            [
                ask("pool-7.b_c", EXPIRY_DEFAULT),
                ask("taken", Duration::from_secs(5)),
                "progress t".into(),
                "withdraw u".into(),
            ]
            .into_iter()
            .chain(
                ["r", "g", "o", "p", "s", "a", "e"]
                    .map(|name| format!("retire {name} {}", hex(&[0xc0; 32])))
            )
            .collect::<Vec<_>>()
        );
    }

    /// M4.4: `sweep` goes to the uploader with its force, and each of
    /// the uploader's three answers comes back as its own word.
    /// Mutant: the force lost on the way; a refusal answered `accepted`;
    /// one refusal's code given for the other.
    #[test]
    fn a_sweep_goes_to_the_uploader_and_its_answer_back() {
        let (mut handler, thread) = uploader_with(|control, seen| {
            if let Control::Sweep { force, reply } = control {
                let answer = match seen.len() {
                    0 | 1 => skyzfs_upload::SweepAsked::Accepted,
                    2 => skyzfs_upload::SweepAsked::NotSweeping,
                    _ => skyzfs_upload::SweepAsked::Stopped,
                };
                seen.push(format!("sweep {force}"));
                let _ = reply.send(answer);
            }
        });
        let words: Vec<_> = [true, false, false, true]
            .into_iter()
            .map(|force| handler(&Request::Sweep(force), Vec::new()).line())
            .collect();
        assert_eq!(
            words,
            [
                "accepted",
                "accepted",
                "refused no-upload this daemon's uploader does not sweep (served without --sweep)",
                "refused stopped the uploader steps no more: it sweeps nothing",
            ]
        );
        drop(handler);
        let seen = thread.join().expect("the uploader");
        assert_eq!(
            seen,
            ["sweep true", "sweep false", "sweep false", "sweep true"]
        );
    }

    /// Mutant: a wait with no limit (the test would not end), or the
    /// wrong code.
    #[test]
    fn an_uploader_that_does_not_answer_in_time_reads_no_answer() {
        let (tx, rx) = mpsc::channel(handler::INBOX);
        let mut handler = handler::uploader(
            A,
            tx,
            served(answered_desk()),
            no_snapshots,
            Duration::from_millis(50),
        )
        .expect("a handler");
        let reply = handler(&Request::Progress("t".into()), Vec::new());
        assert!(
            matches!(reply, Reply::Refused(Code::NoAnswer, _)),
            "{reply:?}"
        );
        drop(rx);
    }

    /// A `publish` asks the desk for the store's rewind mark, then the
    /// uploader, and waits for both within the one limit: the agent's
    /// client waits [`ASK_LIMIT`](skyzfs_control::ASK_LIMIT), the limit
    /// and a margin for the channel, and not twice the limit (B3 of the
    /// review of #140). Here the store answers after 0.8 of the limit and
    /// the uploader never does: `no-answer` comes at the limit.
    ///
    /// Mutant: each wait given the whole limit (the answer comes at 1.8
    /// of it).
    #[test]
    fn a_publish_waits_for_the_store_and_the_uploader_within_one_limit() {
        let limit = Duration::from_secs(1);
        let (wake, woken) = std::sync::mpsc::channel::<()>();
        let desk = Desk::new(move || {
            let _ = wake.send(());
        });
        let weak: Weak<Desk> = Arc::downgrade(&desk);
        std::thread::spawn(move || {
            while woken.recv().is_ok() {
                std::thread::sleep(limit * 4 / 5);
                let Some(desk) = weak.upgrade() else {
                    return;
                };
                desk.answer(&mut Counting);
            }
        });
        let (tx, rx) = mpsc::channel(handler::INBOX);
        let mut handler =
            handler::uploader(A, tx, served(desk), no_snapshots, limit).expect("a handler");
        let began = std::time::Instant::now();
        let reply = handler(&publish(None), Vec::new());
        let took = began.elapsed();
        let Reply::Refused(Code::NoAnswer, why) = reply else {
            panic!("{reply:?}");
        };
        assert!(why.contains("the uploader did not answer"), "{why}");
        assert!(
            took >= limit && took < limit * 8 / 5,
            "answered after {took:?}, with a limit of {limit:?}"
        );
        drop(rx);
    }

    /// The one limit is each request's own: it begins when the request
    /// does, not when the handler was made. A handler made and left idle
    /// past its limit still answers a request whose uploader answers
    /// within it (after a quarter of it: an answer at once can slip
    /// through a timeout of zero, whose timer ticks in milliseconds).
    ///
    /// Mutant: the limit's start taken once, when the handler is made
    /// (plant Wb of the next look at #140; the request then reads
    /// `no-answer` at once).
    #[test]
    fn the_limit_begins_with_each_request() {
        let limit = Duration::from_millis(200);
        let (tx, mut rx) = mpsc::channel(handler::INBOX);
        let uploader = std::thread::spawn(move || {
            while let Some(control) = rx.blocking_recv() {
                if let Control::Ask { reply, .. } = control {
                    std::thread::sleep(limit / 4);
                    let _ = reply.send(Answer::Accepted);
                }
            }
        });
        let mut handler = handler::uploader(A, tx, served(answered_desk()), no_snapshots, limit)
            .expect("a handler");
        std::thread::sleep(limit * 2);
        assert_eq!(handler(&publish(None), Vec::new()), Reply::Accepted);
        drop(handler);
        uploader.join().expect("the fake uploader");
    }

    /// A `publish` to a store no longer served reads `ended`, as `cuts`
    /// does, and is not given to the uploader: no mark could go with it.
    ///
    /// Mutant: the uploader asked with no mark, or a mark of 0.
    #[test]
    fn a_publish_to_a_store_no_longer_served_reads_ended() {
        let (tx, mut rx) = mpsc::channel(handler::INBOX);
        let desk = answered_desk();
        desk.close();
        let mut handler =
            handler::uploader(A, tx, served(desk), no_snapshots, LIMIT).expect("a handler");
        let reply = handler(&publish(None), Vec::new());
        assert!(
            matches!(&reply, Reply::Refused(Code::Ended, why) if why.contains("store")),
            "{reply:?}"
        );
        assert!(rx.try_recv().is_err(), "the uploader was asked");
    }

    /// A store whose queue takes no turn leaves `cuts` unanswered: the
    /// channel waits its limit and says `no-answer`, naming the store.
    ///
    /// Mutant: the count waited for with no limit (the test would not
    /// end), or the wrong code.
    #[test]
    fn a_store_whose_queue_takes_no_turn_reads_no_answer_for_cuts() {
        let (tx, rx) = mpsc::channel(handler::INBOX);
        let desk = Desk::new(|| {});
        let mut handler =
            handler::uploader(A, tx, served(desk), no_snapshots, Duration::from_millis(50))
                .expect("a handler");
        // On a thread of its own, so that a handler that waits for the
        // store with no limit fails the test and does not hang it.
        let (done, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = done.send(handler(&Request::Cuts, Vec::new()));
        });
        let reply = answer
            .recv_timeout(Duration::from_secs(5))
            .expect("the handler answers within its limit, not when the store does");
        let Reply::Refused(Code::NoAnswer, why) = reply else {
            panic!("{reply:?}");
        };
        assert!(why.contains("the store did not answer"), "{why}");
        drop(rx);
    }

    /// A closed desk is a store no longer served: `cuts` reads `ended`,
    /// and not a count of nothing (F5 of the review of #127).
    ///
    /// Mutant: a closed desk answered with an empty count.
    #[test]
    fn a_closed_desk_reads_ended_for_cuts() {
        let (tx, rx) = mpsc::channel(handler::INBOX);
        let desk = answered_desk();
        desk.close();
        let mut handler =
            handler::uploader(A, tx, served(desk), no_snapshots, LIMIT).expect("a handler");
        let reply = handler(&Request::Cuts, Vec::new());
        assert!(
            matches!(&reply, Reply::Refused(Code::Ended, why) if why.contains("store")),
            "the store's queue has ended, not the uploader: {reply:?}"
        );
        drop(rx);
    }

    /// Mutant: a closed inbox, or a request dropped unanswered, read as
    /// anything but `ended`.
    #[test]
    fn an_uploader_that_has_ended_reads_ended() {
        let (tx, rx) = mpsc::channel(handler::INBOX);
        let mut handler = handler::uploader(A, tx, served(answered_desk()), no_snapshots, LIMIT)
            .expect("a handler");
        drop(rx);
        let reply = handler(&Request::Progress("t".into()), Vec::new());
        assert!(matches!(reply, Reply::Refused(Code::Ended, _)), "{reply:?}");

        let (mut handler, thread) = uploader_with(|control, _| drop(control));
        let reply = handler(&Request::Withdraw("t".into()), Vec::new());
        assert!(matches!(reply, Reply::Refused(Code::Ended, _)), "{reply:?}");
        drop(handler);
        let _ = thread.join();
    }

    /// A request that the uploader took and dropped unanswered reads
    /// `ended` with the advice of its verb: `look` tells whether it
    /// landed, and not "ask again", which this daemon would answer
    /// `ended` (G10 and L4 of the next look at #175, its scratch test S4).
    ///
    /// Mutants: the bare text, or no-answer's advice after `ended`.
    #[test]
    fn a_request_the_uploader_dropped_reads_ended_with_advice() {
        let (mut handler, thread) = uploader_with(|control, _| drop(control));
        let retire = Request::Retire(Retire {
            name: "t".into(),
            commit: [0xc0; 32],
        });
        let words = [
            handler(&retire, Vec::new()).line(),
            handler(&publish(None), b"12345".to_vec()).line(),
        ];
        for line in &words {
            assert!(
                line.starts_with("refused ended the uploader has ended; "),
                "{line}"
            );
            assert!(line.contains("look tells"), "{line}");
            assert!(!line.contains("ask again"), "{line}");
        }
        assert!(words[0].contains("retire"), "{}", words[0]);
        assert!(words[1].contains("publish"), "{}", words[1]);
        drop(handler);
        let _ = thread.join();
    }

    /// A full inbox is not waited on, and does not hold back the count of
    /// cuts, which the desk gives (F1 of the review of #127).
    ///
    /// Mutant: a full inbox waited on (the channel would hang), or the
    /// count asked through the inbox (`no-answer`).
    #[test]
    fn a_full_inbox_is_not_waited_on() {
        let (tx, rx) = mpsc::channel(handler::INBOX);
        let mut handler = handler::uploader(
            A,
            tx.clone(),
            served(answered_desk()),
            no_snapshots,
            Duration::from_secs(5),
        )
        .expect("a handler");
        for _ in 0..handler::INBOX {
            let (reply, _) = tokio::sync::oneshot::channel();
            tx.try_send(Control::Progress("t".into(), reply))
                .expect("room");
        }
        let began = std::time::Instant::now();
        let reply = handler(&Request::Progress("t".into()), Vec::new());
        assert!(
            matches!(reply, Reply::Refused(Code::NoAnswer, _)),
            "{reply:?}"
        );
        assert!(
            began.elapsed() < Duration::from_secs(1),
            "{:?}",
            began.elapsed()
        );
        assert_eq!(
            handler(&Request::Cuts, Vec::new()),
            Reply::Cuts(CutsReply {
                attachment: A,
                state: Some(S),
                count: 4,
                newest: Some((9, false)),
                rewound: 2,
            })
        );
        drop(rx);
    }

    /// Without an uploader, `read` and `volume` are answered (protocol
    /// 4, M3.3) and every other request is refused `no-upload`.
    ///
    /// Mutant: `read` or `volume` refused `no-upload`; `uploads` said yes.
    #[test]
    fn without_an_uploader_only_read_and_volume_are_answered() {
        let mut handler =
            handler::no_upload("no `remote` file".into(), served(answered_desk()), LIMIT);
        for request in [
            Request::Cuts,
            publish(None),
            Request::Progress("t".into()),
            Request::Withdraw("t".into()),
            Request::Look("t".into()),
            Request::Retire(Retire {
                name: "t".into(),
                commit: [0; 32],
            }),
        ] {
            assert_eq!(
                handler(&request, Vec::new()),
                Reply::Refused(Code::NoUpload, "no `remote` file".into())
            );
        }
        assert_eq!(
            handler(&Request::Volume, Vec::new()),
            Reply::Volume(VolumeReply {
                uploads: false,
                ..VOLUME
            })
        );
        assert_eq!(
            handler(&read(8192, 3 * 4096), Vec::new()),
            Reply::Data(pattern(2, 3))
        );
    }

    /// `scrub` (M3.8, steps 6 and 6b) is told the store at its desk by
    /// either handler, and echoed once the store has it: in order, each
    /// time. A closed desk is `ended`; a queue that takes no turn within
    /// the limit is `no-answer`, and its next turn tells the store all
    /// the same.
    ///
    /// Mutants: `scrub` refused as before step 6b; the answer not the
    /// request's (`yes` for `no`); the store not told; `no-upload` without
    /// an uploader.
    #[test]
    fn a_scrub_is_told_the_store_and_echoed() {
        let (tx, _rx) = mpsc::channel(handler::INBOX);
        let uploading = handler::uploader(A, tx, served(answered_desk()), no_snapshots, LIMIT)
            .expect("a handler");
        let refusing = handler::no_upload("none".into(), served(answered_desk()), LIMIT);
        for mut handler in [uploading, refusing] {
            for running in [true, false] {
                assert_eq!(
                    handler(&Request::Scrub(running), Vec::new()),
                    Reply::Scrub(running)
                );
            }
        }
        assert_eq!(
            *SCRUBS_TOLD.lock().unwrap_or_else(|e| e.into_inner()),
            [true, false, true, false]
        );
        let desk = answered_desk();
        let mut handler = handler::no_upload("none".into(), served(Arc::clone(&desk)), LIMIT);
        desk.close();
        let reply = handler(&Request::Scrub(true), Vec::new());
        assert!(matches!(reply, Reply::Refused(Code::Ended, _)), "{reply:?}");
        // A desk no queue answers.
        let desk = Desk::new(|| {});
        let mut handler = handler::no_upload(
            "none".into(),
            served(Arc::clone(&desk)),
            Duration::from_millis(50),
        );
        let reply = handler(&Request::Scrub(true), Vec::new());
        assert!(
            matches!(reply, Reply::Refused(Code::NoAnswer, ref why) if why.contains("told at its next")),
            "{reply:?}"
        );
        assert!(desk.answer(&mut Counting), "the store was not told");
        assert_eq!(
            SCRUBS_TOLD.lock().unwrap_or_else(|e| e.into_inner()).last(),
            Some(&true)
        );
    }

    /// `read` answers the store's bytes from the desk, on either handler;
    /// a range past the volume's end is refused `range` and asks nothing
    /// of the store; a block the disk fails is `disk`; a closed desk is
    /// `ended`. `volume` says the volume and whether this daemon uploads.
    ///
    /// Mutants: the offset taken as a block number, or the length as
    /// blocks; the end check off by one; a disk error read as a range;
    /// `uploads` not set by the handler.
    #[test]
    fn read_and_volume_answer_the_served_volume() {
        let (tx, _rx) = mpsc::channel(handler::INBOX);
        let uploading = handler::uploader(A, tx, served(answered_desk()), no_snapshots, LIMIT)
            .expect("a handler");
        let refusing = handler::no_upload("none".into(), served(answered_desk()), LIMIT);
        for (mut handler, uploads) in [(uploading, true), (refusing, false)] {
            assert_eq!(
                handler(&Request::Volume, Vec::new()),
                Reply::Volume(VolumeReply { uploads, ..VOLUME })
            );
            assert_eq!(
                handler(&read(0, 4096), Vec::new()),
                Reply::Data(pattern(0, 1))
            );
            assert_eq!(
                handler(&read(4096 * 7, READ_MAX - 4096 * 64), Vec::new()),
                Reply::Data(pattern(7, 192))
            );
            // The volume's last block, and one past it.
            assert_eq!(
                handler(&read((1 << 20) - 4096, 4096), Vec::new()),
                Reply::Data(pattern(255, 1))
            );
            for range in [
                read(1 << 20, 4096),
                read((1 << 20) - 4096, 8192),
                read(u64::MAX - 4095, 4096),
            ] {
                let reply = handler(&range, Vec::new());
                assert!(
                    matches!(reply, Reply::Refused(Code::Range, _)),
                    "{range:?}: {reply:?}"
                );
            }
            let reply = handler(&read(FAILING * 4096, 4096), Vec::new());
            assert!(
                matches!(reply, Reply::Refused(Code::Disk, ref why) if why.contains("an I/O error")),
                "{reply:?}"
            );
        }
        let desk = answered_desk();
        let mut handler = handler::no_upload("none".into(), served(Arc::clone(&desk)), LIMIT);
        desk.close();
        let reply = handler(&read(0, 4096), Vec::new());
        assert!(matches!(reply, Reply::Refused(Code::Ended, _)), "{reply:?}");
    }

    /// A read the store's queue does not make within the limit is
    /// `no-answer`, and the read is not made after (the desk drops a read
    /// whose asker stopped waiting).
    ///
    /// Mutant: a wait with no limit (the test would not end).
    #[test]
    fn a_read_the_queue_does_not_make_in_time_is_no_answer() {
        // A desk no queue answers.
        let desk = Desk::new(|| {});
        let mut handler = handler::no_upload(
            "none".into(),
            served(Arc::clone(&desk)),
            Duration::from_millis(50),
        );
        let reply = handler(&read(0, 4096), Vec::new());
        assert!(
            matches!(reply, Reply::Refused(Code::NoAnswer, _)),
            "{reply:?}"
        );
        // The queue's next turn makes no read: its asker is gone.
        let mut store = Counting;
        assert!(!desk.answer(&mut store), "a read no one waits for was made");
    }

    fn row(commit: u8) -> SnapRow {
        SnapRow {
            cut: CommittedCut {
                state: S,
                number: 5,
                group: 44,
            },
            commit: [commit; 32],
            snap: SnapId(ulid::Ulid::from(7u128)),
            manifest_len: 12,
            manifest_hash: [0x4d; 32],
        }
    }

    /// Make `snap/<name>` of [`VOL`] on `commit` in `refs`, with `row`
    /// beside it where one is given.
    fn make(refs: &impl RefStore, name: &str, commit: u8, row: Option<SnapRow>) {
        let mut ops = vec![RefOp::CasRef {
            name: snap_ref(name),
            expected: None,
            new_commit: Some([commit; 32]),
        }];
        if let Some(row) = row {
            ops.push(RefOp::MetaPut {
                key: snap_row_key(name),
                value: row.encode(),
            });
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        let outcome = runtime.block_on(refs.transact(VOL, ops)).expect("made");
        assert_eq!(outcome, TxnOutcome::Committed);
    }

    /// A look reads `snap/T` and its row in object storage, through the
    /// channel's own client: it is not asked of the uploader, and is
    /// answered after the uploader has ended.
    ///
    /// Mutant: a look asked of the uploader (`ended`), the volume's id
    /// not the lookup's (`absent`), or a field of what was seen lost.
    #[test]
    fn a_look_answers_what_object_storage_holds_without_the_uploader() {
        let refs = Arc::new(MemoryRefStore::new());
        make(&*refs, "ours", 3, Some(row(3)));
        make(&*refs, "bare", 3, None);
        make(&*refs, "other", 4, Some(row(3)));
        let (tx, rx) = mpsc::channel(handler::INBOX);
        // The uploader has ended: its inbox is closed.
        drop(rx);
        let lookup = {
            let refs = Arc::clone(&refs);
            move || async move {
                handler::Lookup {
                    vol: VOL,
                    refs,
                    accept: None,
                }
            }
        };
        let mut handler =
            handler::uploader(A, tx, served(answered_desk()), lookup, LIMIT).expect("a handler");
        let look =
            |handler: &mut Handler, name: &str| handler(&Request::Look(name.into()), Vec::new());
        assert_eq!(
            look(&mut handler, "ours"),
            Reply::Snap(SnapReply {
                commit: [3; 32],
                state: S,
                number: 5,
                group: 44,
                manifest_len: 12,
                manifest_hash: [0x4d; 32],
            })
        );
        assert_eq!(look(&mut handler, "never"), Reply::Absent);
        assert_eq!(
            look(&mut handler, "bare"),
            Reply::Unreadable(UnreadableReply {
                commit: [3; 32],
                why: Unread::NoRow
            })
        );
        assert_eq!(
            look(&mut handler, "other"),
            Reply::Unreadable(UnreadableReply {
                commit: [4; 32],
                why: Unread::OtherCommit
            })
        );
        // Each look reads anew: a snapshot made since is seen.
        make(&*refs, "never", 3, Some(row(3)));
        assert!(matches!(look(&mut handler, "never"), Reply::Snap(_)));
        // The uploader's requests still read `ended`.
        let reply = handler(&Request::Progress("ours".into()), Vec::new());
        assert!(matches!(reply, Reply::Refused(Code::Ended, _)), "{reply:?}");
    }

    /// Mutant: an error of object storage answered `absent` (the agent
    /// would ask anew for a name that may be published), or the wrong
    /// code.
    #[test]
    fn a_look_that_object_storage_fails_reads_store() {
        let store = FaultStore::new(MemoryStore::new());
        let refs = ObjectRefStore::new(store.clone());
        make(&refs, "t", 3, Some(row(3)));
        let lookup = move || async move {
            handler::Lookup {
                vol: VOL,
                refs,
                accept: None,
            }
        };
        let (tx, rx) = mpsc::channel(handler::INBOX);
        let mut handler =
            handler::uploader(A, tx, served(answered_desk()), lookup, LIMIT).expect("a handler");
        assert!(matches!(
            handler(&Request::Look("t".into()), Vec::new()),
            Reply::Snap(_)
        ));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        runtime.block_on(store.arm(FaultOp::Any, "", 0));
        for name in ["t", "never"] {
            let reply = handler(&Request::Look(name.into()), Vec::new());
            let Reply::Refused(Code::Store, why) = &reply else {
                panic!("{name}: {reply:?}");
            };
            assert!(why.starts_with("object storage: "), "{why}");
        }
        drop(rx);
    }

    /// Objects whose reads never end while `stall` is set.
    #[derive(Clone)]
    struct Stalling {
        inner: MemoryStore,
        stall: Arc<std::sync::atomic::AtomicBool>,
    }

    #[async_trait::async_trait]
    impl ObjectStore for Stalling {
        async fn put(&self, key: &str, data: bytes::Bytes) -> skynbd_store::Result<()> {
            self.inner.put(key, data).await
        }
        async fn get(
            &self,
            key: &str,
            range: Option<std::ops::Range<u64>>,
        ) -> skynbd_store::Result<bytes::Bytes> {
            if self.stall.load(Ordering::SeqCst) {
                std::future::pending::<()>().await;
            }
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
        async fn get_versioned(&self, key: &str) -> skynbd_store::Result<(bytes::Bytes, String)> {
            if self.stall.load(Ordering::SeqCst) {
                std::future::pending::<()>().await;
            }
            self.inner.get_versioned(key).await
        }
        async fn put_if(
            &self,
            key: &str,
            data: bytes::Bytes,
            pre: skynbd_store::Precondition,
        ) -> skynbd_store::Result<String> {
            self.inner.put_if(key, data, pre).await
        }
    }

    /// Object storage that does not answer leaves the look unanswered:
    /// the channel waits its limit and says `no-answer`, naming object
    /// storage.
    ///
    /// Mutant: the look waited for with no limit (the test would not
    /// end), or the wrong code.
    #[test]
    fn a_look_that_object_storage_does_not_answer_reads_no_answer() {
        let stall = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let objects = Stalling {
            inner: MemoryStore::new(),
            stall: Arc::clone(&stall),
        };
        let lookup = move || async move {
            handler::Lookup {
                vol: VOL,
                refs: ObjectRefStore::new(objects),
                accept: None,
            }
        };
        let (tx, rx) = mpsc::channel(handler::INBOX);
        let mut handler = handler::uploader(
            A,
            tx,
            served(answered_desk()),
            lookup,
            Duration::from_millis(50),
        )
        .expect("a handler");
        // On a thread of its own, so that a look that waits with no
        // limit fails the test and does not hang it.
        let (done, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let first = handler(&Request::Look("t".into()), Vec::new());
            stall.store(false, Ordering::SeqCst);
            let _ = done.send((first, handler(&Request::Look("t".into()), Vec::new())));
        });
        let (first, then) = answer
            .recv_timeout(Duration::from_secs(5))
            .expect("the handler answers within its limit");
        let Reply::Refused(Code::NoAnswer, why) = first else {
            panic!("{first:?}");
        };
        assert!(why.contains("object storage did not answer"), "{why}");
        assert_eq!(then, Reply::Absent);
        drop(rx);
    }
}
