//! The agent's record of a volume (the plan of M2.6, §2): what it has
//! enrolled, the publishes it has under way and how far each has come,
//! and the names it has given up and why. The agent acts on what it
//! sees of the pool and the daemon; the record is what it cannot see
//! there: which snapshots are its own, what it asked, and what it holds.
//!
//! # The file
//!
//! One file, [`RECORD`] in the agent's directory of the volume. Its
//! bytes are the magic [`MAGIC`], the version [`VERSION`] (u16, little
//! endian), flags (u16, zero), the body's length (u32), the body
//! (postcard), and the BLAKE3 hash of everything before it. It is
//! written as a file beside it, synced, renamed over it, and the
//! directory synced: a crash leaves the old record or the new one. Each
//! of those steps is a call of [`Fs`], and the tests cut the power after
//! each, or fail each, on a model of a file system (D2 of #142's review).
//!
//! One agent keeps a directory: [`Store::open`] takes the lock of the
//! file [`LOCK`] in it and holds it while the store lives, and a second
//! agent's open is refused ([`OpenError::Held`]; S6 of #142's review).
//!
//! A file that does not read as a record of this version, whose hash
//! does not match, or whose body breaks a rule of the record (more than
//! [`UNDER_WAY_MAX`] under way, a name given twice, a hold believed
//! placed before the snapshot was taken) loads [`Loaded::Corrupt`]. The
//! agent then publishes nothing and reports, and [`Store::save`] does
//! not write over it: what it held (which snapshots are held, and by
//! whom) is for a person to judge. A record of another version is
//! corrupt to this agent, except version 2, which it reads (below).
//! Version 2 (M2.6b2) added a publish's stalls and the time it
//! was begun, and [`Why::NoProgress`] and [`Why::TooOld`]; M2.6c-1
//! appended [`Why::Stopped`] to it, before any agent ran it (S11 of
//! #146's review), M2.6c-3 a person's part in a publish ([`Person`])
//! and [`Why::Person`], and M2.6c-2b [`Why::NotWhole`], and took
//! [`Publish::attempts`] to count the failed checks of a take at
//! [`Phase::Intent`] as well (D1 of #153's review), all before any
//! agent ran it; version 1
//! (M2.6b1) is not read, since no agent that wrote it ever ran: the
//! crate had no engine and no program then. No agent has run version 2
//! either; from the first run of the program (M2.6c), any change to the
//! record takes a new version and a test that decodes the version
//! before it (the lead's decision on #144).
//!
//! Version 3 (M2.7b-2, retention) adds the names published
//! ([`Record::published`]), the names whose destroy failed
//! ([`Record::stuck`], the lead's ruling on #179), and what each
//! give-up left on the pool
//! ([`Abandoned::left`]), and a publish being given up
//! ([`Phase::Abandoning`]). A record of version 2 reads as version 3
//! with no name published and each name given up leaving
//! [`Left::Unknown`]: version 2 kept no member's GUID of a name given
//! up, so its snapshot is left for a person ([`Left`]). The next save
//! writes version 3.
//!
//! # The marker
//!
//! The file [`MARKER`] says that the directory is an agent's directory
//! of a volume (L4 of #149's review). Its bytes are the magic
//! [`MARKER_MAGIC`] and the version [`MARKER_VERSION`] (u16, little
//! endian). [`Store::save`] writes it, in one step as the record is
//! written, before the first record, and again before any save that
//! finds it missing; so a record on the disk has a marker beside it
//! unless a person removed it. The engine's sweep releases a hold no
//! publish names only where the marker is there: an agent given a
//! mistyped `--dir` finds no marker and no record, and releases nothing
//! (`engine::Error::Unmarked`). A file of that name with other bytes is
//! not a marker, and is written over at the next save.
//!
//! # The manifests
//!
//! A publish's ZFS manifest (design §5.4, [`crate::manifest`]) is in
//! [`MANIFESTS`]`/<t>` beside the record, written and synced before the
//! record names it (phase [`Phase::Taken`]), and removed once the
//! publish has left the record.

use std::io;
use std::path::{Path, PathBuf};

use crate::fs::{Disk, Fs};

use serde::{Deserialize, Serialize};

/// The record's magic.
pub const MAGIC: [u8; 4] = *b"SZAG";

/// The record's version.
pub const VERSION: u16 = 3;

/// The version before, which [`Record::decode`] reads too.
pub const VERSION_2: u16 = 2;

/// The publishes that may be under way at once (the lead's Q11).
pub const UNDER_WAY_MAX: usize = 8;

/// The names given up that a record of version 2 kept: the newest 64.
pub const ABANDONED_KEPT_V2: usize = 64;

/// The most names given up that the record holds (version 3). A name
/// leaves once retention has done with what its give-up left, a day
/// after by default; it is not dropped to make room. A publish is not
/// begun where its give-up could find no room ([`Record::room`]).
pub const ABANDONED_MAX: usize = 256;

/// The most names published that the record keeps unretired: the bound
/// of `--keep` (the lead's ruling on M2.7b-2).
pub const KEEP_MAX: usize = 1000;

/// The most names published that are being retired at once, or that
/// retention stopped for a person ([`Retire`]). A name whose retire is
/// refused `pinned` (a clone holds its snapshot, D1 of #210's review)
/// stays marked and is asked again, apart from the round's steps, so
/// that the names marked behind it are retired all the same (N1 of
/// #210's review); it keeps one of these places until the clone lets its
/// pin go (M3.7's delete). Once all 64 places are held by clones' pins,
/// no further name is marked: the names past `--keep` wait, kept, and
/// once the record holds [`PUBLISHED_MAX`] names no publish is begun
/// ([`Record::room`]) until a pin is let go.
pub const RETIRING_MAX: usize = 64;

/// The room the record keeps for names published above the newest
/// `--keep` and the [`RETIRING_MAX`] being retired: the names that finish
/// before a round marks them (the lead's ruling on decision 5 of #179's
/// review: a slack of at least 64 above `--keep`, at its bound too).
pub const PUBLISHED_SLACK: usize = 64;

/// The most names published that the record holds.
pub const PUBLISHED_MAX: usize = KEEP_MAX + RETIRING_MAX + PUBLISHED_SLACK;

/// The most names whose destroy failed that the record holds
/// ([`Record::stuck`]); past it the oldest is forgotten.
pub const STUCK_MAX: usize = 64;

/// The agent's marker in its directory of a volume ([module docs](self)).
pub const MARKER: &str = "agent";

/// The marker's magic.
pub const MARKER_MAGIC: [u8; 4] = *b"SZAD";

/// The marker's version.
pub const MARKER_VERSION: u16 = 1;

/// The marker's bytes: [`MARKER_MAGIC`], then [`MARKER_VERSION`].
pub fn marker_bytes() -> [u8; 6] {
    let [a, b, c, d] = MARKER_MAGIC;
    let [v0, v1] = MARKER_VERSION.to_le_bytes();
    [a, b, c, d, v0, v1]
}

/// The record's file in the agent's directory of a volume.
pub const RECORD: &str = "record";

/// The directory of the manifests in the agent's directory of a volume.
pub const MANIFESTS: &str = "manifests";

/// The file whose lock the agent that keeps the directory holds.
pub const LOCK: &str = "lock";

/// The magic, the version, the flags and the body's length.
const HEAD: usize = 4 + 2 + 2 + 4;

/// The BLAKE3 hash at the end.
const SUM: usize = 32;

/// The agent's record of a volume ([module docs](self)).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// The volume's id in object storage.
    pub volume: [u8; 16],
    /// The pool and the leaf the agent enrolled at its first publish
    /// (the lead's Q4); `None` before it.
    pub enrolled: Option<Enrolled>,
    /// The publishes under way, oldest first.
    pub under_way: Vec<Publish>,
    /// The names given up, oldest first.
    pub abandoned: Vec<Abandoned>,
    /// The names published, oldest first (version 3).
    pub published: Vec<Published>,
    /// The names whose ref is retired, or that were given up, and whose
    /// members' destroy failed, oldest first (version 3; the lead's
    /// ruling on #179). They count for no room ([`Record::room`]).
    pub stuck: Vec<Stuck>,
}

/// A name whose members' destroy failed after nothing else of it was
/// left to retire: its ref retired (or never made, for a name given
/// up) and its hold released. Retention tries the destroy again at each
/// round; at most [`STUCK_MAX`] are kept, and past that the oldest is
/// forgotten, its `@t` left for a person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stuck {
    /// The snapshot's name, `t`.
    pub name: String,
    /// Each member's `@<name>` and its GUID: what is destroyed.
    pub members: Vec<Member>,
    /// When its destroy first failed (the wall clock, in ms since 1970).
    pub at_ms: u64,
}

/// A name published: `snap/<name>` named `commit` when the publish
/// left those under way, and the members' `@<name>` it was taken as.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Published {
    /// The snapshot's name, `t`.
    pub name: String,
    /// The commit `snap/<name>` names.
    pub commit: [u8; 32],
    /// `createtxg` of `pool@<name>`.
    pub group: u64,
    /// Each member's `@<name>` and its GUID: what retention destroys.
    pub members: Vec<Member>,
    /// When it was published (the wall clock, in ms since 1970).
    pub at_ms: u64,
    /// Where its retirement has come; `None` while it is kept.
    pub retire: Option<Retire>,
}

/// How far the retirement of a name published has come. Recorded at
/// each step before the next, so that a restart takes it up where it
/// was; each step may be made again (a `retire` asked again answers
/// `gone`, a member's `@<name>` destroyed already is not there).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Retire {
    /// Past `--keep`: `snap/<name>` is to be retired, then the members'
    /// `@<name>` destroyed.
    Ref,
    /// The daemon answered `retired` or `gone`: the members' `@<name>`
    /// are to be destroyed, after which the name leaves the record.
    Members,
    /// The daemon answered `refused other`: `snap/<name>` names another
    /// commit than this publish's. Stopped for a person: the local
    /// snapshot is kept and no ref is touched (the lead's ruling ?2 on
    /// M2.7b-2).
    Other,
}

/// What the agent enrolled at its first publish: the pool on the volume
/// and the leaf vdev that is the volume (the lead's Q4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Enrolled {
    /// The pool's name.
    pub pool: String,
    /// The pool's GUID.
    pub pool_guid: u64,
    /// The data leaf's vdev GUID.
    pub leaf_guid: u64,
}

/// A publish under way: snapshot `pool@<name>` and the cut that holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Publish {
    /// The snapshot's name, `t` ([`crate::names`]).
    pub name: String,
    /// The count the publish is asked after.
    pub count: Count,
    /// How far it has come.
    pub phase: Phase,
    /// Whether the agent believes its hold placed on `pool@<name>`.
    pub held: bool,
    /// At [`Phase::Intent`], the takes of it in a row that failed their
    /// check (not one whole take of the pool, or not as read before
    /// them; [`crate::plan::CHECKS_FAILED_MAX`]); from
    /// [`Phase::Taken`], those and the requests made of the daemon for
    /// it.
    pub attempts: u32,
    /// The requests in a row that ended with no cut counted after their
    /// count ([`crate::plan::stalls`]).
    pub stalls: u32,
    /// When it was begun (the wall clock, in ms since 1970): its age
    /// bounds it ([`crate::plan::AGE_MAX`]).
    pub begun_ms: u64,
    /// What a person is to do, or has done, about it; `None` while it is
    /// the agent's alone.
    pub person: Option<Person>,
}

/// A person's part in a publish under way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Person {
    /// Stopped for a person: the daemon said `done`, and `look` did not
    /// see this publish's `snap/<t>` with the commit `done` named
    /// ([`crate::plan::Stop::DoneNotSeen`]). Recorded, so that the stop
    /// outlasts a restart of the agent (S5 of #144's review): the hold and
    /// the record are kept until a person runs `recover`.
    Stopped,
    /// A person gave it up (`recover --give-up`): its request is
    /// withdrawn where one may pend, its hold released, and it is given
    /// up as [`Why::Person`].
    GiveUp,
}

/// The daemon's count of cuts that a publish is asked after, read before
/// the snapshot was taken or after its hold was verified (the plan, §3,
/// "The rule for AskAnew"), and the pool's `load_guid` read with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Count {
    /// The daemon's attachment, A.
    pub attachment: [u8; 16],
    /// The store's cut state, S.
    pub state: [u8; 16],
    /// The cuts counted in it, C.
    pub after: u64,
    /// The pool's `load_guid`, which a new import changes (rule (L)).
    pub load_guid: u64,
}

/// How far a publish has come (the plan, §2). Each is recorded once its
/// step is done and before the next begins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    /// The name chosen and the count read: the snapshot may or may not
    /// have been taken.
    Intent,
    /// The snapshot taken and its manifest on disk.
    Taken(Taken),
    /// The hold placed, and the members, the layout and `load_guid`
    /// verified; no request of the publish is out (the engine records
    /// [`Phase::Asked`] before it sends one: L1 of #149's review).
    Held(Taken),
    /// A request to publish sent, or about to be: recorded before it is
    /// sent, with `held_until_ms` past what its expiry can be, and again
    /// once the daemon answered `accepted`, with `held_until_ms` from the
    /// answer. The agent holds the snapshot until `held_until_ms` while
    /// the daemon does not answer. Times are the wall clock, in ms since
    /// 1970.
    Asked {
        /// What was taken.
        taken: Taken,
        /// When the daemon last answered `accepted`; in the record made
        /// before the send, and until an `accepted` is read, the time
        /// read before that record (L1 of #149's review; nit 6 of its
        /// look at 6ec5909).
        asked_ms: u64,
        /// After an `accepted`: its time, plus the expiry, plus the
        /// channel's margin ([`crate::plan::held_until`]). Before one:
        /// `asked_ms` plus the slack and the channel's wait
        /// ([`crate::plan::ASKING_SLACK`], `ASK_LIMIT`), plus the expiry
        /// and the margin, which covers a request sent within the slack
        /// but in the cases [`crate::plan::ASKING_SLACK`] calls not
        /// bounded (n3 of the review of #191).
        held_until_ms: u64,
    },
    /// Published: `snap/<name>` names `commit`, and `look` read it as this
    /// publish's.
    Done {
        /// What was taken.
        taken: Taken,
        /// The commit `snap/<name>` names.
        commit: [u8; 32],
    },
    /// Being given up (version 3): recorded before the give-up is told,
    /// so that a kill between the two tells it again at the next run and
    /// none is lost (D3 of #167's review), with what the give-up leaves
    /// on the pool. The hold is released before.
    Abandoning {
        /// Why.
        why: Why,
        /// What it leaves on the pool.
        left: Left,
    },
}

/// What the snapshot is: what its manifest says of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Taken {
    /// `createtxg` of `pool@<name>`: G of the request.
    pub group: u64,
    /// Each member's `@<name>`, as the manifest names it.
    pub members: Vec<Member>,
    /// The manifest's length in bytes.
    pub manifest_len: u32,
    /// The manifest's BLAKE3 hash.
    pub manifest_hash: [u8; 32],
}

/// A member's snapshot: the dataset's name and the GUID of its `@<name>`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Member {
    /// The dataset's name.
    pub name: String,
    /// The GUID of its `@<name>`.
    pub snapshot_guid: u64,
}

/// A name given up, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Abandoned {
    /// The snapshot's name.
    pub name: String,
    /// Why.
    pub why: Why,
    /// When (the wall clock, in ms since 1970).
    pub at_ms: u64,
    /// What the give-up left on the pool (version 3).
    pub left: Left,
}

/// What a give-up left on the pool: what retention destroys once the
/// name is older than its bound (`--abandoned-keep-s`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Left {
    /// No `pool@<name>` was there when it was given up, and the agent
    /// takes none after: nothing to destroy.
    Nothing,
    /// The members' `@<name>` as the record took them, each with its
    /// GUID: each is destroyed where its GUID still matches.
    Members(Vec<Member>),
    /// A `pool@<name>` may be there, and the record holds no member's
    /// GUID (a take it could not adopt, or a record of version 2). The
    /// agent destroys nothing of it, says so once, and at the bound
    /// drops the name with a line for a person (the lead's ruling ?4 on
    /// M2.7b-2).
    Unknown,
}

/// A record of version 2 ([`VERSION_2`]), read and made version 3.
#[derive(Deserialize)]
struct RecordV2 {
    volume: [u8; 16],
    enrolled: Option<Enrolled>,
    under_way: Vec<Publish>,
    abandoned: Vec<AbandonedV2>,
}

/// A name given up, in version 2.
#[derive(Deserialize)]
struct AbandonedV2 {
    name: String,
    why: Why,
    at_ms: u64,
}

impl From<RecordV2> for Record {
    fn from(v2: RecordV2) -> Self {
        Record {
            volume: v2.volume,
            enrolled: v2.enrolled,
            under_way: v2.under_way,
            abandoned: v2
                .abandoned
                .into_iter()
                .map(|a| Abandoned {
                    name: a.name,
                    why: a.why,
                    at_ms: a.at_ms,
                    left: Left::Unknown,
                })
                .collect(),
            published: Vec::new(),
            stuck: Vec::new(),
        }
    }
}

/// Why a publish was given up (the plan, §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Why {
    /// A take of `pool@<name>` that the agent could not adopt (not one
    /// whole take of the pool, or its members not as read before it, or
    /// no reading from before it in this process) and could not destroy
    /// (a hold, a clone). The snapshot is kept, unpublished. Before
    /// M2.6c-2b: `pool@<name>` existed and its manifest did not (the
    /// lead's Q5), which a record may still say; since then such a take
    /// is adopted or destroyed and taken again, and this is reached only
    /// through a destroy that failed.
    ManifestLost,
    /// The manifest is over the protocol's limit.
    ManifestTooLarge,
    /// `pool@<name>` was destroyed before it was published.
    Destroyed,
    /// A member's `@<name>` is not the one the manifest names (destroyed,
    /// or destroyed and taken again).
    Replaced,
    /// The pool's layout or its state no longer allows a publish.
    Premise,
    /// `snap/<name>` names a snapshot that is not this publish's.
    NameTaken,
    /// A rewind of the pool lost `pool@<name>`.
    Rewound,
    /// It was asked anew [`crate::plan::STALLS_ABANDONED`] times in a row
    /// with no cut counted (the lead's decision for M2.6b2).
    NoProgress,
    /// It was older than its bound ([`crate::plan::AGE_MAX`]), whatever
    /// the daemon said (L2 of #144's review).
    TooOld,
    /// The daemon's uploader stopped for good (`refused stopped`) before
    /// it published it (the lead's ruling on #146).
    Stopped,
    /// A person gave it up ([`Person::GiveUp`]). Where the daemon could
    /// not be asked whether the request had landed (away, or silent)
    /// until the hold's time was over, the request may still land after
    /// the give-up: object storage then has `snap/<t>` though the outcome
    /// says given up (an observation of the next look at #149).
    Person,
    /// [`crate::plan::CHECKS_FAILED_MAX`] takes in a row were not one
    /// whole take of the pool, or their members not as read before them
    /// (a dataset that `zfs snapshot -r` skips, for one); the last was
    /// destroyed (the lead's ruling on D1 of #153's review).
    NotWhole,
}

/// Why a record's bytes are not read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Corrupt {
    /// Shorter than a record of no body.
    #[error("{0} bytes: shorter than any record")]
    Short(usize),
    /// Another magic.
    #[error("the magic {0:?} is not SZAG")]
    Magic([u8; 4]),
    /// Another version than [`VERSION`] and [`VERSION_2`].
    #[error("version {0}: this agent reads versions {VERSION_2} and {VERSION}")]
    Version(u16),
    /// Flags that are not zero.
    #[error("flags {0:#x}: none are defined")]
    Flags(u16),
    /// A length that is not the body's.
    #[error("a body of {said} bytes said, {is} there")]
    Length {
        /// What the head says.
        said: u64,
        /// What is there.
        is: u64,
    },
    /// The hash does not match.
    #[error("the hash does not match the bytes")]
    Hash,
    /// The body does not decode.
    #[error("the body does not decode: {0}")]
    Body(String),
    /// The body breaks a rule of the record.
    #[error("{0}")]
    Rule(String),
}

impl Record {
    /// A record of `volume` with nothing in it.
    pub fn new(volume: [u8; 16]) -> Self {
        Record {
            volume,
            enrolled: None,
            under_way: Vec::new(),
            abandoned: Vec::new(),
            published: Vec::new(),
            stuck: Vec::new(),
        }
    }

    /// The publish under way of `name`.
    pub fn publish(&self, name: &str) -> Option<&Publish> {
        self.under_way.iter().find(|p| p.name == name)
    }

    /// Give up the publish of `name`: it leaves those under way, and the
    /// name is kept with `why` and what it `left` until retention has
    /// done with it. A record with no room for it ([`ABANDONED_MAX`])
    /// breaks its rules and is not saved: [`Record::room`] keeps a
    /// publish from being begun where that could come.
    pub fn abandon(&mut self, name: &str, why: Why, at_ms: u64, left: Left) {
        self.under_way.retain(|p| p.name != name);
        self.abandoned.push(Abandoned {
            name: name.to_string(),
            why,
            at_ms,
            left,
        });
    }

    /// The publish of `name`, done, leaves those under way and is kept
    /// among the names published, at `at_ms`. Nothing where it is not
    /// at [`Phase::Done`].
    pub fn leave_published(&mut self, name: &str, at_ms: u64) {
        let Some(at) = self.under_way.iter().position(|p| p.name == name) else {
            return;
        };
        let Phase::Done { taken, commit } = &self.under_way[at].phase else {
            return;
        };
        let published = Published {
            name: name.to_string(),
            commit: *commit,
            group: taken.group,
            members: taken.members.clone(),
            at_ms,
            retire: None,
        };
        self.under_way.remove(at);
        self.published.push(published);
    }

    /// Whether a publish may be begun: each publish under way, and one
    /// more, would find room among the names given up and among those
    /// published, whichever way it ends. The names [`Record::stuck`]
    /// count for none: a destroy that keeps failing (a clone of the
    /// snapshot, a hold of another's) does not stop the publishes.
    pub fn room(&self) -> bool {
        let ending = self.under_way.len() + 1;
        self.under_way.len() < UNDER_WAY_MAX
            && self.abandoned.len() + ending <= ABANDONED_MAX
            && !self.published_at_bound()
    }

    /// Whether the names published refuse a publish ([`Record::room`]):
    /// each publish under way, and one more, would not find room among
    /// them, whatever else refuses it as well. The bound that names held
    /// by clones' pins can keep (#210's review, N7: the refusal names
    /// the pins only then).
    pub fn published_at_bound(&self) -> bool {
        self.published.len() + self.under_way.len() + 1 > PUBLISHED_MAX
    }

    /// How many names given up stand between the record and its
    /// [`Record::room`] where nothing else does: none where there is
    /// room, or where the publishes under way or the names published
    /// are short of it too. Retention retires so many of the oldest
    /// early (the lead's ruling on M1 of #179's review).
    pub fn abandoned_over(&self) -> usize {
        let ending = self.under_way.len() + 1;
        if self.under_way.len() >= UNDER_WAY_MAX || self.published.len() + ending > PUBLISHED_MAX {
            return 0;
        }
        (self.abandoned.len() + ending).saturating_sub(ABANDONED_MAX)
    }

    /// Whether `name` is in the record: under way, given up, published
    /// or stuck.
    pub fn names(&self, name: &str) -> bool {
        self.publish(name).is_some()
            || self.abandoned.iter().any(|a| a.name == name)
            || self.published.iter().any(|p| p.name == name)
            || self.stuck.iter().any(|s| s.name == name)
    }

    /// Let go of the name published `name` that retention stopped as
    /// [`Retire::Other`], once a person has settled it (`skyzfs-agent
    /// forget`; the lead's ruling on decision 3 of #179's review): it
    /// leaves the record, and nothing else changes. Neither the pool nor
    /// the ref is touched; that was the person's to do. A name anywhere
    /// else is refused with where it is, and the record is unchanged:
    /// only a name stopped `other` waits for a person this way, and every
    /// other has a way out of its own (a conservative reading: the
    /// ruling names this case only).
    pub fn forget(&mut self, name: &str) -> Result<Published, NotForgotten> {
        if let Some(at) = self.published.iter().position(|p| p.name == name) {
            return match self.published[at].retire {
                Some(Retire::Other) => Ok(self.published.remove(at)),
                Some(Retire::Ref | Retire::Members) => Err(NotForgotten::Retiring),
                None => Err(NotForgotten::Kept),
            };
        }
        Err(if self.publish(name).is_some() {
            NotForgotten::UnderWay
        } else if self.abandoned.iter().any(|a| a.name == name) {
            NotForgotten::GivenUp
        } else if self.stuck.iter().any(|s| s.name == name) {
            NotForgotten::Stuck
        } else {
            NotForgotten::Absent
        })
    }

    /// Whether the record keeps its rules: at most [`UNDER_WAY_MAX`]
    /// under way, each with a name the protocol takes and given once, a
    /// snapshot with members and a manifest within the protocol's limit,
    /// no hold believed placed before the snapshot was taken, and at
    /// most [`ABANDONED_MAX`] names given up and [`PUBLISHED_MAX`]
    /// published ([`RETIRING_MAX`] of them being retired), each published
    /// once, with members, and not under way.
    pub fn check(&self) -> Result<(), Corrupt> {
        let rule = |why: String| Err(Corrupt::Rule(why));
        if self.under_way.len() > UNDER_WAY_MAX {
            return rule(format!(
                "{} publishes under way; at most {UNDER_WAY_MAX}",
                self.under_way.len()
            ));
        }
        if self.abandoned.len() > ABANDONED_MAX {
            return rule(format!(
                "{} names given up kept; at most {ABANDONED_MAX}",
                self.abandoned.len()
            ));
        }
        if self.published.len() > PUBLISHED_MAX {
            return rule(format!(
                "{} names published kept; at most {PUBLISHED_MAX}",
                self.published.len()
            ));
        }
        let retiring = self.published.iter().filter(|p| p.retire.is_some()).count();
        if retiring > RETIRING_MAX {
            return rule(format!(
                "{retiring} names published being retired; at most {RETIRING_MAX}"
            ));
        }
        for (i, published) in self.published.iter().enumerate() {
            let name = &published.name;
            if !file_name(name) {
                return rule(format!("`{name}` is not a name the agent gives"));
            }
            if self.published[..i].iter().any(|p| p.name == *name) {
                return rule(format!("`{name}` is published twice"));
            }
            if self.publish(name).is_some() {
                return rule(format!("`{name}` is published and under way"));
            }
            if published.members.is_empty() {
                return rule(format!("`{name}` is published with no members"));
            }
        }
        if self.stuck.len() > STUCK_MAX {
            return rule(format!(
                "{} names stuck kept; at most {STUCK_MAX}",
                self.stuck.len()
            ));
        }
        for (i, stuck) in self.stuck.iter().enumerate() {
            let name = &stuck.name;
            if !file_name(name) {
                return rule(format!("`{name}` is not a name the agent gives"));
            }
            if self.stuck[..i].iter().any(|s| s.name == *name) {
                return rule(format!("`{name}` is stuck twice"));
            }
            if self.publish(name).is_some()
                || self.abandoned.iter().any(|a| a.name == *name)
                || self.published.iter().any(|p| p.name == *name)
            {
                return rule(format!("`{name}` is stuck and kept otherwise too"));
            }
            if stuck.members.is_empty() {
                return rule(format!("`{name}` is stuck with no members"));
            }
        }
        for abandoned in &self.abandoned {
            if matches!(&abandoned.left, Left::Members(m) if m.is_empty()) {
                return rule(format!(
                    "`{}` is given up leaving no members; it leaves nothing",
                    abandoned.name
                ));
            }
        }
        for (i, publish) in self.under_way.iter().enumerate() {
            let name = &publish.name;
            if !file_name(name) {
                return rule(format!("`{name}` is not a name the agent gives"));
            }
            if self.under_way[..i].iter().any(|p| p.name == *name) {
                return rule(format!("`{name}` is under way twice"));
            }
            match publish.phase.taken() {
                None if publish.held && matches!(publish.phase, Phase::Abandoning { .. }) => {
                    return rule(format!("`{name}` is held while it is given up"));
                }
                None if publish.held => {
                    return rule(format!("`{name}` is held before it was taken"));
                }
                None => {}
                Some(taken) if taken.members.is_empty() => {
                    return rule(format!("`{name}` has no members"));
                }
                Some(taken) if taken.manifest_len as usize > skyzfs_control::MANIFEST_MAX => {
                    return rule(format!(
                        "`{name}` has a manifest of {} bytes",
                        taken.manifest_len
                    ));
                }
                Some(_) => {}
            }
        }
        Ok(())
    }

    /// The record's bytes ([module docs](self)), or the rule it breaks.
    pub fn encode(&self) -> Result<Vec<u8>, Corrupt> {
        self.check()?;
        let body = postcard::to_allocvec(self).map_err(|e| Corrupt::Body(e.to_string()))?;
        Ok(frame(&body))
    }

    /// The record in `bytes`, or why it is not read.
    pub fn decode(bytes: &[u8]) -> Result<Self, Corrupt> {
        if bytes.len() < HEAD + SUM {
            return Err(Corrupt::Short(bytes.len()));
        }
        let (head, rest) = bytes.split_at(HEAD);
        let field = |at: usize| u16::from_le_bytes([head[at], head[at + 1]]);
        let magic = [head[0], head[1], head[2], head[3]];
        if magic != MAGIC {
            return Err(Corrupt::Magic(magic));
        }
        let version = field(4);
        if version != VERSION && version != VERSION_2 {
            return Err(Corrupt::Version(version));
        }
        if field(6) != 0 {
            return Err(Corrupt::Flags(field(6)));
        }
        let said = u32::from_le_bytes([head[8], head[9], head[10], head[11]]);
        let is = rest.len() - SUM;
        if u64::from(said) != is as u64 {
            return Err(Corrupt::Length {
                said: u64::from(said),
                is: is as u64,
            });
        }
        let (body, sum) = rest.split_at(is);
        if blake3::hash(&bytes[..HEAD + is]).as_bytes() != sum {
            return Err(Corrupt::Hash);
        }
        let body_error = |e: postcard::Error| Corrupt::Body(e.to_string());
        let (record, left): (Record, &[u8]) = if version == VERSION_2 {
            let (v2, left): (RecordV2, &[u8]) =
                postcard::take_from_bytes(body).map_err(body_error)?;
            (v2.into(), left)
        } else {
            postcard::take_from_bytes(body).map_err(body_error)?
        };
        if !left.is_empty() {
            return Err(Corrupt::Body(format!(
                "{} bytes after the body",
                left.len()
            )));
        }
        // Version 2 knew no phase of a give-up: one in its bytes is not a
        // record that a version-2 agent wrote.
        if version == VERSION_2
            && record
                .under_way
                .iter()
                .any(|p| matches!(p.phase, Phase::Abandoning { .. }))
        {
            return Err(Corrupt::Body(
                "a phase of version 3 in a record of version 2".into(),
            ));
        }
        record.check()?;
        Ok(record)
    }
}

impl Phase {
    /// What was taken, from [`Phase::Taken`] on.
    pub fn taken(&self) -> Option<&Taken> {
        match self {
            Phase::Intent | Phase::Abandoning { .. } => None,
            Phase::Taken(taken) | Phase::Held(taken) => Some(taken),
            Phase::Asked { taken, .. } | Phase::Done { taken, .. } => Some(taken),
        }
    }
}

/// The bytes of a record whose body is `body`.
pub(crate) fn frame(body: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(HEAD + body.len() + SUM);
    bytes.extend_from_slice(&MAGIC);
    bytes.extend_from_slice(&VERSION.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    // A body over 4 GiB is no record: its length is written as the most,
    // and decode refuses it.
    let len = u32::try_from(body.len()).unwrap_or(u32::MAX);
    bytes.extend_from_slice(&len.to_le_bytes());
    bytes.extend_from_slice(body);
    let sum = blake3::hash(&bytes);
    bytes.extend_from_slice(sum.as_bytes());
    bytes
}

/// Whether `name` may name a file of the record's directory: a name the
/// protocol takes, and not `.` or `..` (which it takes).
fn file_name(name: &str) -> bool {
    skyzfs_control::valid_name(name) && !name.starts_with('.')
}

/// Why [`Record::forget`] let go of no name: where the name is, each with
/// its own way out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NotForgotten {
    /// In no list of the record.
    #[error("not in the record")]
    Absent,
    /// A publish under way.
    #[error(
        "under way; `run` or `settle` goes on with it, and `recover --give-up` or `--retry` \
         decides it once it is stopped for a person"
    )]
    UnderWay,
    /// Given up: retention lets it go.
    #[error(
        "given up; `run`'s retention lets it go after --abandoned-keep-s, or sooner when the \
         names given up fill the room"
    )]
    GivenUp,
    /// Its members' destroy failed: retention tries it again.
    #[error(
        "stuck: its members' destroy failed, and `run`'s retention tries it again (a few \
         names stuck a round)"
    )]
    Stuck,
    /// Published and kept, or past `--keep` and not marked yet.
    #[error("published and kept by `run`'s retention, or past --keep and not marked yet")]
    Kept,
    /// Published and being retired.
    #[error("published and being retired by `run`'s retention")]
    Retiring,
}

/// What the agent's directory of a volume holds of its record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loaded {
    /// No record: the agent has published nothing from this directory.
    Absent,
    /// A file that is not a record ([module docs](self)).
    Corrupt(Corrupt),
    /// The record.
    Present(Record),
}

/// Why a record was not saved.
#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    /// The file there is not a record, and is not written over.
    #[error("the record there is corrupt ({0}), and is kept for a person to judge")]
    Corrupt(Corrupt),
    /// The record breaks a rule, and is not written.
    #[error("the record breaks a rule: {0}")]
    Rule(Corrupt),
    /// The file system's error.
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Why a store was not opened.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    /// Another agent holds the directory's lock.
    #[error("another agent holds the record in {0}")]
    Held(PathBuf),
    /// The file system's error.
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// The agent's directory of a volume: its record and its manifests, on
/// the file system `F`, its lock held while it lives.
#[derive(Debug)]
pub struct Store<F: Fs = Disk> {
    dir: PathBuf,
    fs: F,
    _lock: F::Lock,
}

impl Store<Disk> {
    /// Open the store in `dir` on the disk ([`Store::open_on`]).
    pub fn open(dir: impl Into<PathBuf>) -> Result<Self, OpenError> {
        Store::open_on(Disk, dir)
    }
}

impl<F: Fs> Store<F> {
    /// Open the store in `dir` on `fs`: the directory is made where it
    /// is not (its parent must be there), and its lock taken.
    pub fn open_on(fs: F, dir: impl Into<PathBuf>) -> Result<Self, OpenError> {
        let dir = dir.into();
        make_dir(&fs, &dir)?;
        let lock = match fs.lock(&dir.join(LOCK)) {
            Ok(lock) => lock,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Err(OpenError::Held(dir)),
            Err(e) => return Err(e.into()),
        };
        Ok(Store {
            dir,
            fs,
            _lock: lock,
        })
    }

    /// The directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The record there.
    pub fn load(&self) -> io::Result<Loaded> {
        peek_on(&self.fs, &self.dir)
    }

    /// Save `record` over the one there, which must be absent or a
    /// record ([module docs](self)).
    pub fn save(&self, record: &Record) -> Result<(), SaveError> {
        let bytes = record.encode().map_err(SaveError::Rule)?;
        if let Loaded::Corrupt(why) = self.load()? {
            return Err(SaveError::Corrupt(why));
        }
        if !self.marked()? {
            replace(&self.fs, &self.dir, MARKER, &marker_bytes())?;
        }
        replace(&self.fs, &self.dir, RECORD, &bytes)?;
        Ok(())
    }

    /// Whether the directory holds the agent's marker ([module
    /// docs](self)).
    pub fn marked(&self) -> io::Result<bool> {
        match self.fs.read(&self.dir.join(MARKER)) {
            Ok(bytes) => Ok(bytes == marker_bytes()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Write the manifest of `name`, synced, before the record names it.
    pub fn write_manifest(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let dir = self.manifests(name)?;
        make_dir(&self.fs, &dir)?;
        replace(&self.fs, &dir, name, bytes)
    }

    /// The manifest of `name`, or `None` where there is none.
    pub fn read_manifest(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        match self.fs.read(&self.manifests(name)?.join(name)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Remove the manifest of `name`, synced; none there is removed. The
    /// directory is synced where there was none too: an earlier call may
    /// have removed it and failed, or stopped, before its sync.
    pub fn remove_manifest(&self, name: &str) -> io::Result<()> {
        let dir = self.manifests(name)?;
        match self.fs.unlink(&dir.join(name)) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        match self.fs.sync_dir(&dir) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }

    /// The names whose manifests are on disk, sorted.
    pub fn manifest_names(&self) -> io::Result<Vec<String>> {
        let entries = match self.fs.list(&self.dir.join(MANIFESTS)) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut names: Vec<_> = entries.into_iter().filter(|n| file_name(n)).collect();
        names.sort();
        Ok(names)
    }

    /// The manifests' directory, for a file of `name`.
    fn manifests(&self, name: &str) -> io::Result<PathBuf> {
        if !file_name(name) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("`{name}` is not a name the agent gives"),
            ));
        }
        Ok(self.dir.join(MANIFESTS))
    }
}

/// Where the engine keeps the record and the manifests: [`Store`] in the
/// program, a store in memory in the engine's tests, where a save that
/// returned is kept by a power cut as [`Store::save`]'s is.
pub trait Keep {
    /// [`Store::load`].
    fn load(&self) -> io::Result<Loaded>;
    /// [`Store::save`].
    fn save(&self, record: &Record) -> Result<(), SaveError>;
    /// [`Store::write_manifest`].
    fn write_manifest(&self, name: &str, bytes: &[u8]) -> io::Result<()>;
    /// [`Store::read_manifest`].
    fn read_manifest(&self, name: &str) -> io::Result<Option<Vec<u8>>>;
    /// [`Store::remove_manifest`].
    fn remove_manifest(&self, name: &str) -> io::Result<()>;
    /// [`Store::manifest_names`].
    fn manifest_names(&self) -> io::Result<Vec<String>>;
    /// [`Store::marked`].
    fn marked(&self) -> io::Result<bool>;
}

impl<F: Fs> Keep for Store<F> {
    fn load(&self) -> io::Result<Loaded> {
        Store::load(self)
    }
    fn save(&self, record: &Record) -> Result<(), SaveError> {
        Store::save(self, record)
    }
    fn write_manifest(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        Store::write_manifest(self, name, bytes)
    }
    fn read_manifest(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        Store::read_manifest(self, name)
    }
    fn remove_manifest(&self, name: &str) -> io::Result<()> {
        Store::remove_manifest(self, name)
    }
    fn manifest_names(&self) -> io::Result<Vec<String>> {
        Store::manifest_names(self)
    }
    fn marked(&self) -> io::Result<bool> {
        Store::marked(self)
    }
}

/// The record in the directory `dir` on the disk, read without its lock
/// and without changing anything: for a person, or a rig, to look at
/// while an agent may be running (`skyzfs-agent record`). A save
/// renames a whole file over the record, so what is read is one record
/// or the next, never a part of one.
pub fn peek(dir: &Path) -> io::Result<Loaded> {
    peek_on(&Disk, dir)
}

/// [`peek`] on the file system `fs`.
pub fn peek_on(fs: &impl Fs, dir: &Path) -> io::Result<Loaded> {
    let bytes = match fs.read(&dir.join(RECORD)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Loaded::Absent),
        Err(e) => return Err(e),
    };
    Ok(match Record::decode(&bytes) {
        Ok(record) => Loaded::Present(record),
        Err(why) => Loaded::Corrupt(why),
    })
}

/// Make `dir` where it is not, and sync its parent so that it stays.
/// The parent is synced where `dir` was there too: an earlier call may
/// have made it and stopped, or failed, before its sync.
fn make_dir(fs: &impl Fs, dir: &Path) -> io::Result<()> {
    match fs.create_dir(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    match parent_of(dir) {
        Some(parent) => fs.sync_dir(parent),
        None => Ok(()),
    }
}

/// The directory that holds `dir`'s entry: its parent, or `.` for a
/// relative path of one part (whose parent is empty); `None` only for a
/// root, which no directory holds.
fn parent_of(dir: &Path) -> Option<&Path> {
    match dir.parent() {
        Some(parent) if parent.as_os_str().is_empty() => Some(Path::new(".")),
        parent => parent,
    }
}

/// Put `bytes` at `dir/name` in one step: written beside it, synced,
/// renamed over it, and the directory synced.
pub(crate) fn replace(fs: &impl Fs, dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let tmp = dir.join(format!(".{name}.tmp"));
    fs.write(&tmp, bytes)?;
    fs.sync_file(&tmp)?;
    fs.rename(&tmp, &dir.join(name))?;
    fs.sync_dir(dir)
}

#[cfg(test)]
mod crash;
#[cfg(test)]
mod tests;
