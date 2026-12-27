//! What the agent reads of the volume's daemon's status (M3.8, step 6;
//! M3 notes, "M3.8: design note", item 1, point 7, and item 2): whether
//! the volume is a `cache` volume, and whether the daemon holds writes,
//! how many, for how long and in which hold. The agent links nothing of
//! the daemon: it reads the few fields it needs at their places.
//!
//! # The file
//!
//! [`STATUS`] in the volume's own directory under the run directory,
//! beside the channel's socket ([`skyzfs_control::volume_run_dir`]):
//! the file `skyzfsd status` reads (`skyzfs_ublk::status`), replaced
//! whole by a rename, never torn. The agent reads it in its
//! twenty-fourth version (`SKYZST24`, 1664 bytes), its twenty-fifth
//! (`SKYZST25`, 1680 bytes), its twenty-sixth (`SKYZST26`, 1704
//! bytes, M3.8 step 6b: the scrub passed through, after these), its
//! twenty-seventh (`SKYZST27`, 1760 bytes, M3.7: hydration, after
//! these), its twenty-eighth (`SKYZST28`, 1816 bytes, M3.9's
//! preparation: the ENOSPC pass-through's counts and G2's figures,
//! after these), its twenty-ninth (`SKYZST29`, 2016 bytes, M4.1: the
//! bytes PUT, after these), its thirtieth (`SKYZST30`, 2048 bytes,
//! M4.2: the discards, after these), its thirty-first (`SKYZST31`,
//! 2328 bytes, M4.4: the sweeps, after these), its thirty-second
//! (`SKYZST32`, 2488 bytes, M4.5f: the encryption, after these) and its
//! thirty-third (`SKYZST33`, 2520 bytes: the imports that went back,
//! after these), which keep these fields at the same places, each 8 bytes little endian:
//!
//! | Offset | Field |
//! |---|---|
//! | 1472 | `cache_volume`: 1 a `cache` volume; any other value not |
//! | 1568 | `cache_hold`: 0 none, 1 the bound's, 2 free space, 3 ENOSPC; any other value "not said" |
//! | 1576 | `cache_writes_held`: the writes held now |
//! | 1592 | `cache_held_oldest_ms`: the oldest held write's age, in milliseconds |
//!
//! A test checks them against the daemon's own writing of the file.
//!
//! - **No file**: no daemon serves the volume, and none holds a write:
//!   read as no status (`None`).
//! - **A version before the twenty-fourth** (`SKYZSTA8`, `SKYZSTA9`,
//!   `SKYZST10` to `SKYZST23`): a daemon before M3.8's step 3, which
//!   holds no write. Read as no status.
//! - **Any other file** (another length, a foreign magic, or a version
//!   after the thirty-third): an error. The agent cannot tell whether a
//!   write is held, so a person's barred command is refused and the
//!   agent's own waits, as during a hold ([`crate::engine::admin`]).
//!   Agent and daemon are deployed together, and a later status
//!   version adds this reader's versions to it.
//!
//! A daemon killed while it held writes leaves its last status: the
//! writes it held stay unanswered in the kernel until the next daemon
//! serves the volume and the kernel issues them again, so the hold
//! read from that file is still a hold, until the next daemon writes
//! its own.
//!
//! # A hold
//!
//! The daemon holds a write while `cache_writes_held` is above 0 (the
//! brief of step 6: the hold the commands are barred during). A latched
//! `cache_hold` 3 with no write held (skyzfs/skyzfs#246) is no hold.
//!
//! # The reports
//!
//! N3: "The agent reports to the user after 60 s, and again at 240 s"
//! ([`REPORT_AT`]): before the kernel's hung-task reports (120 s) and
//! ZFS's slow-I/O deadman (300 s), so that the user hears of the hold
//! from the product first. [`Reports`] says when, from successive reads
//! of the file; `skyzfs-agent run` reads it about once a second on a
//! thread of its own, since the engine's thread may itself wait in a
//! ZFS command that the hold holds (`zfs snapshot`, `zfs set`, `zpool
//! sync`, M3.8a), and prints [`held_line`].

use std::fmt;
use std::io;
use std::path::Path;
use std::time::Duration;

use crate::host::Host;
use crate::zfs::Barred;

/// The file's name in the volume's run directory: the daemon's
/// (`skyzfs_ublk::status::STATUS`).
pub const STATUS: &str = "status";

/// The magic's first six bytes, shared by every version.
const MAGIC_STEM: &[u8; 6] = b"SKYZST";

/// The versions read, by magic and length.
const READ: [(&[u8; 8], usize); 10] = [
    (b"SKYZST24", 1664),
    (b"SKYZST25", 1680),
    (b"SKYZST26", 1704),
    (b"SKYZST27", 1760),
    (b"SKYZST28", 1816),
    (b"SKYZST29", 2016),
    (b"SKYZST30", 2048),
    (b"SKYZST31", 2328),
    (b"SKYZST32", 2488),
    (b"SKYZST33", 2520),
];

/// The places of the fields read ([module docs](self)).
const CACHE_VOLUME_AT: usize = 1472;
const CACHE_HOLD_AT: usize = 1568;
const WRITES_HELD_AT: usize = 1576;
const HELD_OLDEST_AT: usize = 1592;

/// When the agent reports a hold: after 60 s, and again at 240 s (N3).
pub const REPORT_AT: [Duration; 2] = [Duration::from_secs(60), Duration::from_secs(240)];

/// What the agent reads of the status ([module docs](self)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    /// Whether the volume is a `cache` volume.
    pub cache: bool,
    /// The writes held, where any is.
    pub held: Option<Held>,
}

/// Writes the daemon holds ([module docs](self), "A hold").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    /// How many, above 0.
    pub writes: u64,
    /// The oldest's age, in milliseconds.
    pub oldest_ms: u64,
    /// The oldest's hold.
    pub hold: Hold,
}

/// Which hold the oldest held write is in (`cache_hold`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// The bound's (1).
    Bound,
    /// Free space's (2).
    FreeSpace,
    /// ENOSPC's (3).
    Enospc,
    /// Not said: 0 with writes held, or a value the agent does not know.
    Unsaid,
}

impl Hold {
    /// Its word, as `skyzfsd status` prints it (`-` where not said).
    pub fn word(self) -> &'static str {
        match self {
            Hold::Bound => "bound",
            Hold::FreeSpace => "free_space",
            Hold::Enospc => "enospc",
            Hold::Unsaid => "-",
        }
    }

    /// What lets it go, in words for a person (M3 notes, "M3.8: design
    /// note", item 1, points 4 and 6).
    fn until(self) -> &'static str {
        match self {
            Hold::Bound => {
                "until eviction is allowed (the uploader's next check) or an upload's release \
                 makes room"
            }
            Hold::FreeSpace | Hold::Enospc => {
                "until the volume's file system has room again (`skyzfsd status`: \
                 cache_fs_free against cache_reserve)"
            }
            Hold::Unsaid => "until the daemon makes room",
        }
    }
}

impl fmt::Display for Held {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the volume's daemon holds {} write{} (hold {}, the oldest for {} s)",
            self.writes,
            if self.writes == 1 { "" } else { "s" },
            self.hold.word(),
            self.oldest_ms / 1000
        )
    }
}

/// The fields of the file `bytes` ([module docs](self)): `Ok(None)` for
/// a version before the twenty-fourth, an error for a file the agent
/// does not read.
pub fn decode(bytes: &[u8]) -> Result<Option<Shown>, String> {
    let Some(magic) = bytes.get(..8) else {
        return Err(format!("{} bytes, not a status file", bytes.len()));
    };
    if let Some((_, len)) = READ.iter().find(|(m, _)| magic == *m) {
        if bytes.len() != *len {
            return Err(format!(
                "{} bytes, where its version has {len}",
                bytes.len()
            ));
        }
        let field = |at: usize| {
            let mut word = [0u8; 8];
            word.copy_from_slice(&bytes[at..at + 8]);
            u64::from_le_bytes(word)
        };
        let writes = field(WRITES_HELD_AT);
        let held = (writes > 0).then(|| Held {
            writes,
            oldest_ms: field(HELD_OLDEST_AT),
            hold: match field(CACHE_HOLD_AT) {
                1 => Hold::Bound,
                2 => Hold::FreeSpace,
                3 => Hold::Enospc,
                _ => Hold::Unsaid,
            },
        });
        return Ok(Some(Shown {
            cache: field(CACHE_VOLUME_AT) == 1,
            held,
        }));
    }
    if older(magic) {
        return Ok(None);
    }
    Err(format!(
        "its magic `{}` is not of a version this agent reads (24 to 29)",
        String::from_utf8_lossy(magic)
    ))
}

/// Whether `magic` is of a version before the twenty-fourth: `SKYZSTA8`,
/// `SKYZSTA9`, or `SKYZST` and two digits under 24.
fn older(magic: &[u8]) -> bool {
    let Some(tail) = magic.strip_prefix(MAGIC_STEM.as_slice()) else {
        return false;
    };
    match tail {
        b"A8" | b"A9" => true,
        [a, b] if a.is_ascii_digit() && b.is_ascii_digit() => {
            u32::from(a - b'0') * 10 + u32::from(b - b'0') < 24
        }
        _ => false,
    }
}

/// The status at `path` ([module docs](self), "The file"), read with
/// `host`: no file is no status; a file the agent does not read is an
/// error.
pub fn read<H: Host>(host: &mut H, path: &Path) -> io::Result<Option<Shown>> {
    let bytes = match host.read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    decode(&bytes).map_err(|why| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{}: {why}", path.display()),
        )
    })
}

/// Why a barred command may not run now, from the status as read
/// ([`read`]): `why` of the writes held, or of a status that could not
/// be read (`None`, the error after it); `None` where no write is held
/// ([`crate::engine::admin`], "The bar").
pub fn bar(
    status: io::Result<Option<Shown>>,
    why: impl Fn(Option<&Held>) -> String,
) -> Option<String> {
    match status {
        Ok(Some(Shown {
            held: Some(held), ..
        })) => Some(why(Some(&held))),
        Ok(_) => None,
        Err(e) => Some(format!("{} (its status: {e})", why(None))),
    }
}

/// What is barred, `what`, why, `harm`, and the hold, `held`, or the
/// status unread (`None`), in words for a person.
fn barred_words(what: &str, harm: &str, held: Option<&Held>) -> String {
    let now = match held {
        Some(held) => held.to_string(),
        None => "the volume's daemon's status could not be read, so a held write cannot be \
                 ruled out"
            .to_string(),
    };
    let until = held.map_or("until it can be read", |held| held.hold.until());
    format!(
        "{what} is barred: {now}; {harm}. The hold lasts {until}; nothing has failed, and ZFS \
         goes on once it ends"
    )
}

/// Why `command` is not issued on `pool` now: `held` ([module
/// docs](self)), or the status unread (`None`), in words for a person.
pub fn why_barred(command: Barred, pool: &str, held: Option<&Held>) -> String {
    barred_words(
        &format!("`zpool {command}` on {pool}"),
        &format!(
            "a `zpool {command}` that waits for the hold takes the pool's config lock and \
             stalls its reads too (M3.8a)"
        ),
        held,
    )
}

/// When to report a hold ([`REPORT_AT`]), from successive reads of the
/// status: each threshold once a hold, a read that shows no write held
/// starting them again. A fall of the oldest's age with writes still
/// held is the same hold, its oldest write let go (review of #258,
/// finding 3), so a long hold says each threshold once. A hold that ends
/// and another that begins between two reads (about a second apart) are
/// taken as one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reports {
    /// The thresholds told for the hold seen last.
    told: usize,
}

impl Reports {
    /// What `held`, read now, gives to report: the threshold it has
    /// passed that was not told for this hold, the higher where it has
    /// passed two at once (the lower is then not told).
    pub fn see(&mut self, held: Option<&Held>) -> Option<Duration> {
        let Some(held) = held else {
            *self = Reports::default();
            return None;
        };
        let passed = REPORT_AT
            .iter()
            .take_while(|at| u128::from(held.oldest_ms) >= at.as_millis())
            .count();
        if passed > self.told {
            self.told = passed;
            return REPORT_AT.get(passed - 1).copied();
        }
        None
    }
}

/// The line of standard error for a hold that has passed `after`
/// ([`Reports`]):
///
/// ```text
/// skyzfs-agent: held <pool> after_s=<60|240> writes=<n> oldest_s=<s> hold=<word>: <words>
/// ```
pub fn held_line(pool: &str, held: &Held, after: Duration) -> String {
    format!(
        "skyzfs-agent: held {pool} after_s={} writes={} oldest_s={} hold={}: the volume's \
         daemon has held writes of the pool for over {} s; ZFS waits for them and nothing has \
         failed. The hold lasts {}; the agent issues no scrub, clear, online, offline, attach, \
         detach, remove, add, reopen or split meanwhile\n",
        after.as_secs(),
        held.writes,
        held.oldest_ms / 1000,
        held.hold.word(),
        after.as_secs(),
        held.hold.until()
    )
}

#[cfg(test)]
mod tests;
