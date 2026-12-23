//! `skyzfsd accept-refs` (M4.5f step f4, D-T14 (j) to (l)) with a world of
//! the test's: the unlock is the start's own (`unlock_by`, the stand-in
//! KDF), the lock, the channel and the bucket are the test's.

use std::collections::{BTreeMap, VecDeque};

use skynbd_refs::{RefValue, RefsRows, VersionView};
use skynbd_types::CommitHash;
use skyzfs_upload::mark::{Descent, Identity, MarkFile, MarkFiles, Refusal, Rule};

use super::*;
use crate::accept::{accept, World};
use crate::cli::{Accepting, Volume as CliVolume};
use crate::control::{ChallengeReply, Code, Reply, Request};
use crate::encrypted::{identity_of, DirFiles};
use crate::start::{unlock_by, Unlocker};

/// What the test's world was asked, and what it answers.
struct Seen {
    log: Log,
    /// The lock: taken here, or held by a daemon.
    taken: bool,
    /// The channel's answers, in order.
    replies: VecDeque<std::io::Result<Reply>>,
    /// What the channel was asked.
    asked: Vec<Request>,
    /// The bucket's version, and the descent of its head.
    bucket: Option<(VersionView, Descent)>,
    /// Whether the bucket was read.
    read: bool,
    /// The mark written.
    written: Option<MarkFile>,
    /// How many times the process was made not dumpable, and whether
    /// that is to fail.
    dumpable: u32,
    dumpable_fails: bool,
}

impl Seen {
    fn new(taken: bool) -> Seen {
        Seen {
            log: Log::default(),
            taken,
            replies: VecDeque::new(),
            asked: Vec::new(),
            bucket: None,
            read: false,
            written: None,
            dumpable: 0,
            dumpable_fails: false,
        }
    }
}

impl World for Seen {
    fn not_dumpable(&mut self) -> std::io::Result<()> {
        self.dumpable += 1;
        if self.dumpable_fails {
            return Err(std::io::Error::other("no prctl in this test"));
        }
        Ok(())
    }

    fn unlock(
        &mut self,
        by: &Unlocker<'_>,
        remote: &Remote,
        encryption: &Encryption,
    ) -> Result<Key, Refused> {
        let mut steps = Recorded::new(&self.log);
        steps.store = Ok(None);
        let kdf = Stub {
            log: Some(Rc::clone(&self.log)),
        };
        unlock_by(by, &mut steps, &kdf, remote, encryption)
    }

    fn lock(&mut self, _: &Path) -> Result<bool, String> {
        Ok(self.taken)
    }

    fn ask(&mut self, _: &CliVolume, request: &Request) -> std::io::Result<Reply> {
        self.asked.push(request.clone());
        self.replies.pop_front().unwrap_or_else(|| {
            Err(std::io::Error::new(
                std::io::ErrorKind::ConnectionRefused,
                "no daemon in this test",
            ))
        })
    }

    fn bucket(
        &mut self,
        _: &Remote,
        _: &Arc<LineageKey>,
        _: Option<CommitHash>,
    ) -> Result<(VersionView, Descent), String> {
        self.read = true;
        self.bucket
            .clone()
            .ok_or_else(|| "no bucket in this test".into())
    }

    fn write_mark(&mut self, dir: &Path, mark: &MarkFile) -> std::io::Result<()> {
        self.written = Some(mark.clone());
        DirFiles(dir.to_path_buf()).write(&mark.encode())
    }
}

/// The test volume's identity under the key 7.
fn identity() -> Identity {
    identity_of(remote(Some(7)).id, &key_of(7)).expect("an identity")
}

/// A mark at `seq` 5, refused by rule 3 at `seq` 6.
fn refused_mark(identity: Identity) -> MarkFile {
    MarkFile {
        identity,
        seq: 5,
        body: [0x51; 32],
        head: [0x11; 32],
        rows: [0x52; 32],
        inflight: None,
        refused: Some(Refusal {
            seq: 6,
            head: Some([0x44; 32]),
            rule: Rule::Head,
        }),
        snaps: BTreeMap::new(),
    }
}

/// The bucket's version: `seq` 9, head `0x33…`, one snapshot row.
fn bucket_view() -> VersionView {
    let mut rows = RefsRows::default();
    rows.refs.insert(
        "head".into(),
        RefValue {
            commit: [0x33; 32],
            generation: 9,
        },
    );
    rows.refs.insert(
        "snap/t".into(),
        RefValue {
            commit: [0x34; 32],
            generation: 8,
        },
    );
    VersionView {
        seq: 9,
        digest: [0x99; 32],
        rows,
    }
}

/// An encrypted volume with `sb.copy`, its mark refused; the passphrase
/// file holds `pass`.
fn volume(pass: &[u8]) -> Volumed {
    let v = Volumed::new(
        Policy::Complete,
        Some(&remote(Some(7))),
        Some(&superblock()),
    );
    v.passphrase_file(pass);
    DirFiles(v.dir())
        .write(&refused_mark(identity()).encode())
        .expect("refs.mark");
    v
}

/// `accept-refs` of `v`, with `--yes` where `yes`.
fn accepting(v: &Volumed, yes: bool) -> Accepting {
    let line = format!(
        "accept-refs --dir {} --passphrase-file {} --kdf-lock-dir {}{}",
        v.dir().display(),
        v.pass_path().display(),
        v.lock_dir().display(),
        if yes { " --yes" } else { "" }
    );
    match crate::cli::parse(line.split_whitespace().map(String::from)) {
        Ok(crate::cli::Command::AcceptRefs(accepting)) => accepting,
        other => panic!("{line}: {other:?}"),
    }
}

/// The daemon's challenge, as the test's daemon gives it.
fn challenge() -> ChallengeReply {
    ChallengeReply {
        challenge: [0xc1; 32],
        mark: Some((5, [0x11; 32])),
        refused: Some((6, 3)),
        seq: 9,
        digest: [0x99; 32],
        head: Some([0x33; 32]),
        descends: Some(Some(2)),
        added: 1,
        removed: 0,
        changed: 0,
        names: "+snap/t".into(),
    }
}

/// The mark in `v`'s directory.
fn mark_in(v: &Volumed) -> MarkFile {
    skyzfs_upload::mark::read_mark(&DirFiles(v.dir()))
        .expect("refs.mark read")
        .expect("refs.mark")
}

#[test]
fn a_wrong_passphrase_is_19_before_the_channel() {
    let v = volume(b"not the passphrase");
    for taken in [false, true] {
        let mut seen = Seen::new(taken);
        seen.replies
            .push_back(Ok(Reply::Challenge(Box::new(challenge()))));
        seen.bucket = Some((bucket_view(), Descent::By(2)));
        let got = accept(&accepting(&v, true), &mut seen);
        assert_eq!(got.exit, Exit::DoesNotOpen, "{got:?}");
        assert!(got.err.contains(DOES_NOT_OPEN), "{got:?}");
        assert!(
            seen.asked.is_empty(),
            "the channel was asked: {:?}",
            seen.asked
        );
        assert!(!seen.read, "the bucket was read");
        assert_eq!(seen.written, None);
    }
    assert_eq!(mark_in(&v), refused_mark(identity()));
}

#[test]
fn it_is_not_dumpable_before_anything_else() {
    // A run clears the flag once, before the volume's files are read.
    let v = volume(&passphrase());
    let mut seen = Seen::new(true);
    seen.bucket = Some((bucket_view(), Descent::By(2)));
    let got = accept(&accepting(&v, false), &mut seen);
    assert_eq!(got.exit, Exit::Done, "{got:?}");
    assert_eq!(seen.dumpable, 1);
    // A flag that cannot be cleared ends the command with the KDF not
    // run, the channel not asked and the bucket not read.
    let mut seen = Seen::new(true);
    seen.dumpable_fails = true;
    seen.bucket = Some((bucket_view(), Descent::By(2)));
    let got = accept(&accepting(&v, true), &mut seen);
    assert_eq!(got.exit, Exit::Error, "{got:?}");
    assert!(got.err.contains("PR_SET_DUMPABLE"), "{got:?}");
    assert_eq!(count(&seen.log.borrow(), &Event::Kdf), 0);
    assert!(seen.asked.is_empty() && !seen.read && seen.written.is_none());
}

#[test]
fn a_plain_volume_has_no_mark() {
    let v = Volumed::new(Policy::Complete, Some(&remote(None)), None);
    let mut seen = Seen::new(true);
    let got = accept(&accepting(&v, true), &mut seen);
    assert_eq!(got.exit, Exit::Usage, "{got:?}");
    assert!(got.err.contains("not encrypted"), "{got:?}");
    assert_eq!(count(&seen.log.borrow(), &Event::Kdf), 0);
}

#[test]
fn offline_it_says_and_writes_only_with_yes() {
    let v = volume(&passphrase());
    let mut seen = Seen::new(true);
    seen.bucket = Some((bucket_view(), Descent::By(2)));
    let got = accept(&accepting(&v, false), &mut seen);
    assert_eq!(got.exit, Exit::Done, "{got:?}");
    for words in [
        "the mark: seq 5, head 1111111111111111",
        "refused by rule 3 at seq 6",
        "the bucket's refs: seq 9, head 3333333333333333",
        "descends from the mark's head by 2 commits",
        "snapshot rows: 1 added, 0 removed, 0 changed: +snap/t",
        "nothing written",
    ] {
        assert!(got.out.contains(words), "{words:?} not in {:?}", got.out);
    }
    assert_eq!(seen.written, None);
    assert_eq!(mark_in(&v), refused_mark(identity()));
    assert!(seen.asked.is_empty());
    assert_eq!(count(&seen.log.borrow(), &Event::Kdf), 1);

    let mut seen = Seen::new(true);
    seen.bucket = Some((bucket_view(), Descent::Not));
    let got = accept(&accepting(&v, true), &mut seen);
    assert_eq!(got.exit, Exit::Done, "{got:?}");
    assert!(got.out.contains("does NOT descend"), "{:?}", got.out);
    assert!(
        got.out.contains("refs.mark written: seq 9 accepted"),
        "{got:?}"
    );
    let mark = mark_in(&v);
    assert_eq!(Some(&mark), seen.written.as_ref());
    assert_eq!(mark.identity, identity());
    assert_eq!(
        (mark.seq, mark.body, mark.head),
        (9, [0x99; 32], [0x33; 32])
    );
    assert_eq!(mark.refused, None, "the refusal is cleared");
    assert_eq!(mark.inflight, None);
    assert!(mark.snaps.contains_key("snap/t"), "{:?}", mark.snaps);
}

/// `accept-refs --yes` in its own process, of the very version the mark
/// holds (its `seq` and body) while an S′ admitted there is unresolved: a
/// publish's PUT that a killed daemon sent on that version may still land
/// under its If-Match, so S′ is kept (the audit after the review of #364,
/// thread 4991587837); the refusal is cleared as ever. Of another version,
/// S′ is settled (`offline_it_says_and_writes_only_with_yes`).
#[test]
fn offline_on_the_marks_own_version_it_keeps_s_prime() {
    let v = volume(&passphrase());
    let view = bucket_view();
    let held = MarkFile {
        seq: view.seq,
        body: view.digest,
        head: [0x33; 32],
        inflight: Some([0x77; 32]),
        refused: Some(Refusal {
            seq: 10,
            head: Some([0x44; 32]),
            rule: Rule::Head,
        }),
        ..refused_mark(identity())
    };
    DirFiles(v.dir()).write(&held.encode()).expect("refs.mark");
    let mut seen = Seen::new(true);
    seen.bucket = Some((view, Descent::By(0)));
    let got = accept(&accepting(&v, true), &mut seen);
    assert_eq!(got.exit, Exit::Done, "{got:?}");
    let mark = mark_in(&v);
    assert_eq!(Some(&mark), seen.written.as_ref());
    assert_eq!((mark.seq, mark.body), (9, [0x99; 32]));
    assert_eq!(mark.refused, None, "the refusal is cleared");
    assert_eq!(mark.inflight, Some([0x77; 32]), "S′ kept on its version");
}

#[test]
fn held_with_a_channel_that_does_not_answer_is_5() {
    let v = volume(&passphrase());
    for reply in [
        None,
        Some(Ok(Reply::Refused(Code::NoUpload, "no uploads".into()))),
        Some(Ok(Reply::Accepted)),
    ] {
        let mut seen = Seen::new(false);
        if let Some(reply) = reply {
            seen.replies.push_back(reply);
        }
        let got = accept(&accepting(&v, true), &mut seen);
        assert_eq!(got.exit, Exit::RefusedHeld, "{got:?}");
        assert!(got.err.contains("Nothing was written"), "{got:?}");
        assert_eq!(seen.asked, vec![Request::AcceptRefsBegin]);
        assert!(!seen.read);
    }
    assert_eq!(mark_in(&v), refused_mark(identity()));
}

#[test]
fn served_it_proves_the_key_and_never_reads_the_bucket() {
    let v = volume(&passphrase());
    // Without --yes: the challenge said, not answered.
    let mut seen = Seen::new(false);
    seen.replies
        .push_back(Ok(Reply::Challenge(Box::new(challenge()))));
    let got = accept(&accepting(&v, false), &mut seen);
    assert_eq!(got.exit, Exit::Done, "{got:?}");
    assert!(
        got.out.contains("refused by rule 3 at seq 6"),
        "{:?}",
        got.out
    );
    assert!(got.out.contains("nothing written"), "{:?}", got.out);
    assert_eq!(seen.asked, vec![Request::AcceptRefsBegin]);

    // With --yes: the answer carries the MAC of N, seq and digest under
    // the key the passphrase opened.
    let mut seen = Seen::new(false);
    seen.replies
        .push_back(Ok(Reply::Challenge(Box::new(challenge()))));
    seen.replies.push_back(Ok(Reply::Accepted));
    let got = accept(&accepting(&v, true), &mut seen);
    assert_eq!(got.exit, Exit::Done, "{got:?}");
    assert!(
        got.out.contains("the daemon wrote refs.mark: seq 9"),
        "{got:?}"
    );
    assert!(!seen.read, "the bucket is the daemon's to read");
    assert_eq!(seen.written, None, "the daemon writes the mark");
    let Some(Request::AcceptRefsAnswer(answer)) = seen.asked.get(1) else {
        panic!("no answer sent: {:?}", seen.asked);
    };
    let id = remote(Some(7)).id.0.to_bytes();
    let c = challenge();
    assert_eq!(
        (answer.challenge, answer.seq, answer.digest),
        (c.challenge, c.seq, c.digest)
    );
    assert_eq!(
        answer.mac,
        key_of(7)
            .accept_refs_mac(&id, &c.challenge, c.seq, &c.digest)
            .expect("a MAC")
    );
    assert!(key_of(7)
        .accept_refs_mac_is(&id, &c.challenge, c.seq, &c.digest, &answer.mac)
        .expect("a check"));
    assert!(!key_of(8)
        .accept_refs_mac_is(&id, &c.challenge, c.seq, &c.digest, &answer.mac)
        .expect("a check"));
    assert_eq!(
        count(&seen.log.borrow(), &Event::Kdf),
        1,
        "one KDF, in this process"
    );
}

#[test]
fn served_refusals_are_said() {
    let v = volume(&passphrase());
    for (code, exit) in [
        (Code::Proof, Exit::DoesNotOpen),
        (Code::Challenge, Exit::Error),
        (Code::Moved, Exit::Error),
    ] {
        let mut seen = Seen::new(false);
        seen.replies
            .push_back(Ok(Reply::Challenge(Box::new(challenge()))));
        seen.replies
            .push_back(Ok(Reply::Refused(code, "said by the daemon".into())));
        let got = accept(&accepting(&v, true), &mut seen);
        assert_eq!(got.exit, exit, "{code:?}: {got:?}");
        assert!(got.err.contains("said by the daemon"), "{got:?}");
        assert_eq!(seen.asked.len(), 2);
    }
}

#[test]
fn serve_refuses_a_mark_of_another_volume() {
    let v = volume(&passphrase());
    let mut other = refused_mark(identity());
    other.identity.volume = skynbd_types::VolumeId(ulid::Ulid::from_bytes([0x77; 16]));
    DirFiles(v.dir())
        .write(&other.encode())
        .expect("a foreign refs.mark");
    let (got, events) = started(&v.serve(true, ""), Ok(None));
    let why = refused_with(got, Exit::Usage, "a foreign mark").unwrap_or_else(|e| panic!("{e}"));
    assert!(why.contains("is not this volume's"), "{why}");
    assert!(!events.contains(&Event::Request), "{events:?}");

    // accept-refs refuses it too, before the channel.
    let mut seen = Seen::new(false);
    let got = accept(&accepting(&v, true), &mut seen);
    assert_eq!(got.exit, Exit::Usage, "{got:?}");
    assert!(seen.asked.is_empty());

    // Its own mark is read.
    DirFiles(v.dir())
        .write(&refused_mark(identity()).encode())
        .expect("refs.mark");
    let (got, _) = started(&v.serve(true, ""), Ok(None));
    match got {
        Ok(Started {
            key: Key::Unlocked { mark, .. },
            ..
        }) => assert_eq!(mark.map(|m| *m), Some(refused_mark(identity()))),
        other => panic!("not started with its mark: {other:?}"),
    }
}
