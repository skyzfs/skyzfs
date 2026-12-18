//! The volume's place in object storage (M2.4c): the file [`REMOTE`] in
//! the volume's directory.
//!
//! `create --endpoint E --bucket B --volume NAME` makes the volume in
//! object storage and writes the file; `serve` reads it, uploads to that
//! volume, and takes no option of object storage of its own. A volume
//! created without the options has no file and is served with no upload,
//! as before M2.4. (A volume created so cannot be given a place later:
//! open, the lead's decision 1 on M2.4c's plan.)
//!
//! Why a file and not options at each serve: a serve given the wrong
//! volume's name would upload a whole cut onto that volume's head, since
//! a whole cut needs no base (`skyzfs_upload::check`, rule 3). The name
//! is given once, where the volume is made, and `create` refuses a name
//! whose volume in object storage holds anything but its first, empty
//! commit.
//!
//! # The file
//!
//! UTF-8 text, each line ending in a line feed. Version 1, five lines:
//!
//! ```text
//! skyzfs-remote 1
//! endpoint https://objects.example:9000
//! bucket volumes
//! volume pg-data
//! id 4C8DB5WVJ4ZQ9Q5N3V2M1T0R8S
//! ```
//!
//! Version 2 (M4.5f, `docs/skyzfs-m4-encryption-daemon-plan.md` §1.3,
//! the encryption note's §4.1) adds a sixth line, the **expectation**
//! node A pins outside the bucket (B1):
//!
//! ```text
//! skyzfs-remote 2
//! endpoint https://objects.example:9000
//! bucket volumes
//! volume pg-data
//! id 4C8DB5WVJ4ZQ9Q5N3V2M1T0R8S
//! encryption 1 64k 01JF8Z4C8DB5WVJ4ZQ9Q5N3V2M 1 9b2c0d4e5f60718293a4b5c6d7e8f901
//! ```
//!
//! `encryption none`, or `encryption SUITE F LINEAGE KEYID KCV`: the
//! suite (1), the frame size (`64k`), the lineage id as a ULID, the key
//! id in decimal and the KCV as 32 lowercase hexadecimal digits, each
//! as this module writes it and no other spelling. A version 1 file is
//! read as `encryption none`: a volume made before M4.5f stays plain.
//! Since M4.5f step f5 this daemon writes version 2 for every volume
//! ([`Remote::encode`]), `encryption none` for a plain one; the other
//! readers of the file (`skyzfs-agent`'s `volume_id` and the clone rig's
//! `clone_check.py`) read version 2 from the same step, and
//! `tests/fixtures/remote` holds a file of each version that every
//! reader's tests read. A daemon from before f5 refuses a version 2 file:
//! going back to one past a create of f5 is not supported.
//!
//! The first line names the version; a file of another version, or that
//! is not exactly its version's lines in this order, is refused, and
//! the daemon does not guess. The id is the volume's in object storage, derived from
//! the name as `skynbd-api`'s provisioner and node B derive it
//! ([`volume_id`]); it is written so that whoever reads the file sees it,
//! and a file whose id is not its name's is refused (one line edited by
//! hand). Credentials are never in it: they come from the environment
//! (`AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY`, or else the ambient
//! chain of the AWS SDK).
//!
//! The file is written whole under [`REMOTE_NEW`], synced, renamed, and
//! the directory synced.

use std::fmt;
use std::io::{self, Write};
use std::path::Path;

use skynbd_types::VolumeId;
use skyzfs_crypt::{Expectation, FrameSize, KeyId, Suite, KCV_LEN};

/// The file's name in the volume's directory.
pub const REMOTE: &str = "remote";

/// What the file is written under before it is renamed.
pub const REMOTE_NEW: &str = "remote.new";

/// The first line of version 1: a plain volume, five lines.
const FIRST_LINE: &str = "skyzfs-remote 1";

/// The first line of version 2: the line `encryption` after the id.
const FIRST_LINE_V2: &str = "skyzfs-remote 2";

/// What an encrypted volume's `remote` pins (the plan's §1.3): the
/// suite, the frame size and the [`Expectation`] (lineage id, key id,
/// KCV), which every open of the volume compares with its superblock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Encryption {
    /// The suite.
    pub suite: Suite,
    /// The frame size F.
    pub frame: FrameSize,
    /// The lineage id, the key id and the KCV.
    pub expect: Expectation,
}

/// The longest endpoint or bucket, in bytes.
const MAX_VALUE: usize = 255;

/// The volume's place in object storage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    /// The endpoint's URL.
    pub endpoint: String,
    /// The bucket.
    pub bucket: String,
    /// The volume's name in object storage.
    pub name: String,
    /// Its id there: [`volume_id`] of the name.
    pub id: VolumeId,
    /// What its key must be, where the volume is encrypted (version 2's
    /// line `encryption`); `None`: plain (version 1, or `encryption
    /// none`).
    pub encryption: Option<Encryption>,
}

/// A value of the file or of `create`'s options that is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RemoteError {
    /// The file is not this version's five lines.
    #[error("the file {REMOTE} is not a place in object storage this daemon reads: {0}")]
    Unreadable(String),
    /// A value is not one the file can hold.
    #[error("{0}")]
    Value(String),
}

/// The id of the volume named `name` in object storage: the first sixteen
/// bytes of the name's BLAKE3 hash, as a ULID. The provisioner of
/// `skynbd-api` (`provision::volume_id`) and node B derive it so, so that
/// each finds the volume the others name.
pub fn volume_id(name: &str) -> VolumeId {
    let hash = blake3::hash(name.as_bytes());
    let mut first = [0u8; 16];
    first.copy_from_slice(&hash.as_bytes()[..16]);
    VolumeId(ulid::Ulid::from(u128::from_be_bytes(first)))
}

/// Whether `name` is a volume's name: 1 to 63 characters of `A-Z`, `a-z`,
/// `0-9`, `.`, `-` and `_`, beginning with a letter or a digit. The rule
/// of `skynbd-api`'s provisioner (`validate_name`).
pub fn check_name(name: &str) -> Result<(), RemoteError> {
    let chars = name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    let first = name.starts_with(|c: char| c.is_ascii_alphanumeric());
    if !name.is_empty() && name.len() <= 63 && chars && first {
        Ok(())
    } else {
        Err(RemoteError::Value(format!(
            "--volume {name:?}: 1 to 63 characters of A-Z, a-z, 0-9, '.', '-' and '_', beginning \
             with a letter or a digit"
        )))
    }
}

/// Whether `value` can be the file's `key`: not empty, at most
/// [`MAX_VALUE`] bytes, and no space or control character, so that it is
/// one word of one line.
fn check_value(key: &str, value: &str) -> Result<(), RemoteError> {
    if value.is_empty()
        || value.len() > MAX_VALUE
        || value.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(RemoteError::Value(format!(
            "--{key} {value:?}: 1 to {MAX_VALUE} bytes with no space or control character"
        )));
    }
    Ok(())
}

impl Remote {
    /// The place of the volume `name` in `bucket` at `endpoint`, with its
    /// id; refused where a value cannot be written in the file.
    pub fn new(endpoint: &str, bucket: &str, name: &str) -> Result<Self, RemoteError> {
        check_value("endpoint", endpoint)?;
        check_value("bucket", bucket)?;
        check_name(name)?;
        Ok(Self {
            endpoint: endpoint.into(),
            bucket: bucket.into(),
            name: name.into(),
            id: volume_id(name),
            encryption: None,
        })
    }

    /// The same place, encrypted with `encryption`.
    pub fn encrypted(self, encryption: Encryption) -> Self {
        Self {
            encryption: Some(encryption),
            ..self
        }
    }

    /// What every open of the volume expects of its key: `None` for a
    /// plain volume.
    pub fn expectation(&self) -> Option<&Expectation> {
        self.encryption.as_ref().map(|e| &e.expect)
    }

    /// The file's bytes: version 2, with the line `encryption none` for
    /// a plain volume and the key's expectation for an encrypted one (the
    /// module's docs).
    pub fn encode(&self) -> String {
        let place = format!(
            "endpoint {}\nbucket {}\nvolume {}\nid {}\n",
            self.endpoint, self.bucket, self.name, self.id.0
        );
        let encryption = self
            .encryption
            .as_ref()
            .map_or_else(|| "none".to_owned(), encryption_line);
        format!("{FIRST_LINE_V2}\n{place}encryption {encryption}\n")
    }

    /// The file's bytes, read back: refused unless they are exactly what
    /// [`Remote::encode`] writes for values [`Remote::new`] takes, or
    /// version 2 with `encryption none`.
    pub fn decode(bytes: &[u8]) -> Result<Self, RemoteError> {
        let unreadable = |why: &str| RemoteError::Unreadable(why.to_string());
        let text = std::str::from_utf8(bytes).map_err(|_| unreadable("not UTF-8"))?;
        let body = text
            .strip_suffix('\n')
            .ok_or_else(|| unreadable("its last line has no line feed"))?;
        let mut lines = body.split('\n');
        let v2 = match lines.next() {
            Some(FIRST_LINE) => false,
            Some(FIRST_LINE_V2) => true,
            Some(first) if first.starts_with("skyzfs-remote ") => {
                return Err(RemoteError::Unreadable(format!(
                    "a version this daemon does not know ({first:?})"
                )))
            }
            _ => {
                return Err(unreadable(
                    "its first line is not \"skyzfs-remote 1\" or \"skyzfs-remote 2\"",
                ))
            }
        };
        let mut value = |key: &str| {
            let line = lines
                .next()
                .ok_or_else(|| RemoteError::Unreadable(format!("no line {key:?}")))?;
            line.strip_prefix(key)
                .and_then(|rest| rest.strip_prefix(' '))
                .ok_or_else(|| {
                    RemoteError::Unreadable(format!("{line:?} where the line {key:?} belongs"))
                })
        };
        let (endpoint, bucket, name, id) = (
            value("endpoint")?,
            value("bucket")?,
            value("volume")?,
            value("id")?,
        );
        let encryption = if v2 { Some(value("encryption")?) } else { None };
        if lines.next().is_some() {
            return Err(unreadable(if v2 {
                "a line after the encryption"
            } else {
                "a line after the id"
            }));
        }
        let mut remote = Self::new(endpoint, bucket, name)
            .map_err(|e| RemoteError::Unreadable(e.to_string()))?;
        if id != remote.id.0.to_string() {
            return Err(RemoteError::Unreadable(format!(
                "the id {id} is not the volume {name:?}'s ({})",
                remote.id.0
            )));
        }
        if let Some(line) = encryption {
            remote.encryption = encryption_of(line)?;
        }
        Ok(remote)
    }
}

/// The line `encryption`'s value for `e`: `SUITE F LINEAGE KEYID KCV`.
fn encryption_line(e: &Encryption) -> String {
    let lineage = ulid::Ulid::from(u128::from_be_bytes(e.expect.lineage));
    let kcv: String = e.expect.kcv.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{} {} {lineage} {} {kcv}",
        e.suite.number(),
        frame_word(e.frame),
        e.expect.key_id.0
    )
}

/// F as the file spells it.
fn frame_word(frame: FrameSize) -> &'static str {
    match frame {
        FrameSize::K64 => "64k",
    }
}

/// The line `encryption`'s value read back: `none`, or exactly what
/// [`encryption_line`] writes for a suite and an F of the fixed sets, a
/// key id above 0 and a KCV of 32 lowercase hexadecimal digits.
fn encryption_of(line: &str) -> Result<Option<Encryption>, RemoteError> {
    let bad = |why: String| RemoteError::Unreadable(format!("the line encryption {line:?}: {why}"));
    if line == "none" {
        return Ok(None);
    }
    let words: Vec<&str> = line.split(' ').collect();
    let [suite, frame, lineage, key_id, kcv] = words[..] else {
        return Err(bad(
            "not \"none\" or five words: SUITE F LINEAGE KEYID KCV".into()
        ));
    };
    let suite = suite
        .parse::<u8>()
        .ok()
        .filter(|n| n.to_string() == suite)
        .and_then(Suite::from_number)
        .ok_or_else(|| bad(format!("suite {suite:?} is not one this daemon knows (1)")))?;
    let frame = [FrameSize::K64]
        .into_iter()
        .find(|f| frame_word(*f) == frame)
        .ok_or_else(|| bad(format!("F {frame:?} is not one this daemon knows (64k)")))?;
    let lineage = ulid::Ulid::from_string(lineage)
        .ok()
        .filter(|u| u.to_string() == lineage)
        .map(|u| u128::from(u).to_be_bytes())
        .ok_or_else(|| {
            bad(format!(
                "lineage {lineage:?} is not a ULID as this daemon writes one"
            ))
        })?;
    let key_id = key_id
        .parse::<u32>()
        .ok()
        .filter(|n| *n > 0 && n.to_string() == key_id)
        .map(KeyId)
        .ok_or_else(|| bad(format!("key id {key_id:?} is not a number above 0")))?;
    let digits = kcv.as_bytes();
    let hex = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let mut bytes = [0u8; KCV_LEN];
    let read = digits.len() == 2 * KCV_LEN
        && bytes.iter_mut().zip(digits.chunks(2)).all(|(b, pair)| {
            match (hex(pair[0]), hex(pair[1])) {
                (Some(h), Some(l)) => {
                    *b = h << 4 | l;
                    true
                }
                _ => false,
            }
        });
    if !read {
        return Err(bad(format!(
            "KCV {kcv:?} is not {} lowercase hexadecimal digits",
            2 * KCV_LEN
        )));
    }
    Ok(Some(Encryption {
        suite,
        frame,
        expect: Expectation {
            lineage,
            key_id,
            kcv: bytes,
        },
    }))
}

impl fmt::Display for Remote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "volume {} ({}) in bucket {} at {}",
            self.name, self.id.0, self.bucket, self.endpoint
        )
    }
}

/// The volume's place, read from the directory `dir`: `Ok(None)` where it
/// has no file [`REMOTE`].
pub fn read(dir: &Path) -> Result<Option<Remote>, String> {
    let path = dir.join(REMOTE);
    match std::fs::read(&path) {
        Ok(bytes) => Remote::decode(&bytes)
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Write `remote` into the directory `dir`: whole under [`REMOTE_NEW`],
/// synced, renamed over [`REMOTE`], and the directory synced.
pub fn write(dir: &Path, remote: &Remote) -> io::Result<()> {
    let new = dir.join(REMOTE_NEW);
    {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&new)?;
        file.write_all(remote.encode().as_bytes())?;
        file.sync_all()?;
    }
    std::fs::rename(&new, dir.join(REMOTE))?;
    std::fs::File::open(dir)?.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use skyzfs_crypt::KeyId;

    fn sample() -> Remote {
        Remote::new("http://127.0.0.1:9000", "volumes", "pg-data").expect("a place")
    }

    /// The id is the provisioner's: the same name gives the same id as
    /// `skynbd-api` and node B, and two names two ids.
    #[test]
    fn the_id_is_the_names_as_the_provisioner_derives_it() {
        let hash = blake3::hash(b"pg-data");
        let mut first = [0u8; 16];
        first.copy_from_slice(&hash.as_bytes()[..16]);
        assert_eq!(
            volume_id("pg-data").0,
            ulid::Ulid::from(u128::from_be_bytes(first))
        );
        assert_ne!(volume_id("pg-data"), volume_id("pg-data2"));
        assert_eq!(sample().id, volume_id("pg-data"));
    }

    /// The five lines of version 1, as a daemon before M4.5f step f5
    /// wrote them for every place.
    fn version_1() -> String {
        format!(
            "skyzfs-remote 1\nendpoint http://127.0.0.1:9000\nbucket volumes\nvolume \
             pg-data\nid {}\n",
            volume_id("pg-data").0
        )
    }

    /// A plain place is written as version 2 with `encryption none`
    /// (M4.5f step f5, the plan's §1.3 and §7 item 18: forward-only), and
    /// read back as it was written; version 1, which daemons before step
    /// f5 wrote, is still read, as plain.
    #[test]
    fn the_file_is_six_lines_and_reads_back() {
        let remote = sample();
        let text = remote.encode();
        assert_eq!(
            text,
            format!(
                "skyzfs-remote 2\nendpoint http://127.0.0.1:9000\nbucket volumes\nvolume \
                 pg-data\nid {}\nencryption none\n",
                volume_id("pg-data").0
            )
        );
        assert_eq!(Remote::decode(text.as_bytes()), Ok(remote.clone()));
        assert_eq!(Remote::decode(version_1().as_bytes()), Ok(remote));
    }

    /// Anything but exactly those lines is refused, with what is wrong:
    /// another version, a missing or extra line, a key out of its place,
    /// no last line feed, an id that is not the name's, a value the
    /// options would refuse.
    #[test]
    fn a_file_that_is_not_exactly_the_five_lines_is_refused() {
        let good = version_1();
        let id = volume_id("pg-data").0.to_string();
        let other = volume_id("other").0.to_string();
        let cases: Vec<(String, &str)> = vec![
            (
                good.replace("skyzfs-remote 1", "skyzfs-remote 3"),
                "version",
            ),
            (
                good.replace("skyzfs-remote 1", "skyzfs-remote 2"),
                "no line \"encryption\"",
            ),
            (good.replace("skyzfs-remote 1", "remote 1"), "first line"),
            (good.trim_end().to_string(), "line feed"),
            (good.replace(&format!("id {id}\n"), ""), "no line \"id\""),
            (format!("{good}more\n"), "after the id"),
            (
                good.replace(
                    "bucket volumes\nvolume pg-data",
                    "volume pg-data\nbucket volumes",
                ),
                "where the line \"bucket\" belongs",
            ),
            (good.replace(&id, &other), "is not the volume"),
            (good.replace("pg-data", "-pg"), "--volume"),
            (
                good.replace("bucket volumes", "bucket two words"),
                "--bucket \"two words\": 1 to 255 bytes with no space",
            ),
            (good.replace("bucket volumes", "bucket "), "--bucket"),
            (
                String::from_utf8_lossy(&[0xff, b'\n']).into_owned(),
                "first line",
            ),
        ];
        for (text, said) in cases {
            let refused = Remote::decode(text.as_bytes()).expect_err(&text);
            assert!(refused.to_string().contains(said), "{text:?}: {refused}");
        }
        assert!(Remote::decode(&[0xff, b'\n'][..]).is_err());
    }

    /// The options are refused where the file could not hold them: a
    /// name outside the provisioner's rule, an endpoint or bucket that is
    /// empty, too long, or has a space or a control character.
    #[test]
    fn values_the_file_cannot_hold_are_refused() {
        for name in ["", "-a", ".a", "a/b", "a b", &"a".repeat(64), "é"] {
            assert!(Remote::new("http://e", "b", name).is_err(), "{name:?}");
        }
        assert!(Remote::new("http://e", "b", &"a".repeat(63)).is_ok());
        assert!(Remote::new("http://e", "b", "a.b-c_9").is_ok());
        for value in ["", "a b", "a\nb", "a\tb", &"x".repeat(256)] {
            assert!(Remote::new(value, "b", "n").is_err(), "endpoint {value:?}");
            assert!(
                Remote::new("http://e", value, "n").is_err(),
                "bucket {value:?}"
            );
        }
    }

    /// The expectation of an encrypted volume, for D-T4.
    fn encryption() -> Encryption {
        Encryption {
            suite: Suite::One,
            frame: FrameSize::K64,
            expect: Expectation {
                lineage: u128::from(
                    ulid::Ulid::from_string("01JF8Z4C8DB5WVJ4ZQ9Q5N3V2M").expect("a ULID"),
                )
                .to_be_bytes(),
                key_id: KeyId(1),
                kcv: [
                    0x9b, 0x2c, 0x0d, 0x4e, 0x5f, 0x60, 0x71, 0x82, 0x93, 0xa4, 0xb5, 0xc6, 0xd7,
                    0xe8, 0xf9, 0x01,
                ],
            },
        }
    }

    /// D-T4 `remote_v2_pins_the_expectation` (M4.5f step f2, the plan's
    /// §1.3): an encrypted volume's file is version 2, six lines, the
    /// last its expectation, and reads back as written; version 1 reads
    /// as plain, and so does version 2 with `encryption none`, which is
    /// what a plain place is written as since step f5 (the plan's §7
    /// item 18); every malformed line `encryption`, a line missing or
    /// added, and an id not its name's are refused, saying what.
    #[test]
    fn remote_v2_pins_the_expectation() {
        let remote = sample().encrypted(encryption());
        let text = remote.encode();
        let id = volume_id("pg-data").0;
        assert_eq!(
            text,
            format!(
                "skyzfs-remote 2\nendpoint http://127.0.0.1:9000\nbucket volumes\nvolume \
                 pg-data\nid {id}\nencryption 1 64k 01JF8Z4C8DB5WVJ4ZQ9Q5N3V2M 1 \
                 9b2c0d4e5f60718293a4b5c6d7e8f901\n"
            )
        );
        assert_eq!(Remote::decode(text.as_bytes()), Ok(remote.clone()));
        assert_eq!(remote.expectation(), Some(&encryption().expect));
        let v1 = version_1();
        assert_eq!(Remote::decode(v1.as_bytes()), Ok(sample()));
        assert_eq!(sample().expectation(), None);
        let none = v1.replace("skyzfs-remote 1", "skyzfs-remote 2") + "encryption none\n";
        assert_eq!(Remote::decode(none.as_bytes()), Ok(sample()));
        assert_eq!(
            sample().encode(),
            none,
            "a plain place is written as version 2"
        );

        let line = "encryption 1 64k 01JF8Z4C8DB5WVJ4ZQ9Q5N3V2M 1 9b2c0d4e5f60718293a4b5c6d7e8f901";
        let with = |new: &str| text.replace(line, new);
        let other = volume_id("other").0.to_string();
        let cases: Vec<(String, &str)> = vec![
            (with("encryption"), "where the line \"encryption\" belongs"),
            (with("encryption "), "not \"none\" or five words"),
            (with("encryption None"), "not \"none\" or five words"),
            (with(&line.replace(" 1 64k", " 2 64k")), "suite \"2\""),
            (with(&line.replace(" 1 64k", " 01 64k")), "suite \"01\""),
            (with(&line.replace("64k", "128k")), "F \"128k\""),
            (with(&line.replace("64k", "65536")), "F \"65536\""),
            (
                with(&line.replace("01JF8Z4C8DB5WVJ4ZQ9Q5N3V2M", "01jf8z4c8db5wvj4zq9q5n3v2m")),
                "lineage",
            ),
            (
                with(&line.replace("01JF8Z4C8DB5WVJ4ZQ9Q5N3V2M", "01JF8Z")),
                "lineage",
            ),
            (with(&line.replace("V2M 1 9b", "V2M 0 9b")), "key id \"0\""),
            (
                with(&line.replace("V2M 1 9b", "V2M 01 9b")),
                "key id \"01\"",
            ),
            (
                with(&line.replace("V2M 1 9b", "V2M -1 9b")),
                "key id \"-1\"",
            ),
            (with(&line.replace("9b2c", "9B2C")), "KCV"),
            (with(&line.replace("f901", "f9")), "KCV"),
            (with(&line.replace("f901", "f9010")), "KCV"),
            (with(&line.replace("f901", "f90g")), "KCV"),
            (with(&format!("{line} 7")), "five words"),
            (with(&line.replace(" 1 64k", "  1 64k")), "five words"),
            (
                text.replace(&format!("{line}\n"), ""),
                "no line \"encryption\"",
            ),
            (format!("{text}more\n"), "a line after the encryption"),
            (text.replace(&id.to_string(), &other), "is not the volume"),
            (text.trim_end().to_string(), "line feed"),
        ];
        for (bad, said) in cases {
            let refused = Remote::decode(bad.as_bytes()).expect_err(&bad);
            assert!(refused.to_string().contains(said), "{bad:?}: {refused}");
        }
        let dir = tempfile::tempdir().expect("a directory");
        write(dir.path(), &remote).expect("written");
        assert_eq!(read(dir.path()), Ok(Some(remote)));
    }

    /// The file is written whole and read back; a directory with none
    /// reads as no place, and a damaged one is an error naming the file.
    #[test]
    fn the_file_is_written_and_read_in_the_directory() {
        let dir = tempfile::tempdir().expect("a directory");
        assert_eq!(read(dir.path()), Ok(None));
        write(dir.path(), &sample()).expect("written");
        assert_eq!(read(dir.path()), Ok(Some(sample())));
        assert!(!dir.path().join(REMOTE_NEW).exists());
        std::fs::write(dir.path().join(REMOTE), "skyzfs-remote 9\n").expect("damaged");
        let refused = read(dir.path()).expect_err("refused");
        assert!(refused.contains("remote: the file remote"), "{refused}");
    }

    /// Where the fixtures of the file are, from the repository's root:
    /// what this daemon writes, which every other reader is tested on.
    const FIXTURES: &str = "tests/fixtures/remote";

    /// The fixtures by name, each as this daemon writes it (`v1` as a
    /// daemon before M4.5f step f5 did).
    fn fixtures() -> [(&'static str, String); 3] {
        [
            ("v1", version_1()),
            ("v2-plain", sample().encode()),
            ("v2-encrypted", sample().encrypted(encryption()).encode()),
        ]
    }

    /// Every program or script but this module that reads the file
    /// `remote`, with the test file that holds it to the fixtures.
    const READERS: [(&str, &str); 2] = [
        (
            "crates/skyzfs-agent/src/program.rs",
            "crates/skyzfs-agent/src/program/tests.rs",
        ),
        (
            "tests/kernel/clone_check.py",
            "tests/kernel/test_clone_check.py",
        ),
    ];

    /// The repository's root.
    fn root() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    /// Whether `rel`, a path from the root, is a test's (it may write a
    /// file `remote` of any shape on purpose) and not a reader's.
    fn a_test(rel: &str) -> bool {
        let name = rel.rsplit('/').next().unwrap_or(rel);
        name.starts_with("test_")
            || name == "tests.rs"
            || rel.starts_with("tests/fixtures/")
            || ((rel.starts_with("bins/") || rel.starts_with("crates/"))
                && rel.split('/').any(|part| part == "tests"))
    }

    /// The files under `dir` (a path from the root) of the kinds that
    /// hold code: Rust, Python and shell.
    fn code_under(dir: &str, found: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(root().join(dir)) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = format!("{dir}/{name}");
            if name == "target" || name.starts_with('.') {
                continue;
            }
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => code_under(&rel, found),
                Ok(kind)
                    if kind.is_file()
                        && [".rs", ".py", ".sh"].iter().any(|ext| name.ends_with(ext)) =>
                {
                    found.push(rel)
                }
                _ => {}
            }
        }
    }

    /// M4.5f step f5 (the lead's decision on #358's f2 deviation 1): a
    /// plain `create` writes version 2 only once every other reader of
    /// the file takes it. The fixtures are exactly what this module
    /// writes; every file outside a test that names the file's first
    /// line is this module or a reader listed in [`READERS`], so that a
    /// reader added elsewhere, or one moved, fails here; and each
    /// reader's test file reads each fixture, so that a reader's test
    /// dropped fails here (each of those tests fails where its reader
    /// refuses a fixture of version 2).
    #[test]
    fn the_readers_of_the_file_take_what_this_daemon_writes() {
        for (name, text) in fixtures() {
            let path = root().join(FIXTURES).join(name);
            let there = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert_eq!(
                there, text,
                "the fixture {name} is not what this daemon writes"
            );
            assert!(Remote::decode(there.as_bytes()).is_ok(), "{name}");
        }
        let mut code = Vec::new();
        for dir in ["bins", "crates", "tests", "scripts", "contrib"] {
            code_under(dir, &mut code);
        }
        code.sort();
        let mut readers: Vec<String> = code
            .iter()
            .filter(|rel| !a_test(rel) && rel.as_str() != "bins/skyzfsd/src/remote.rs")
            .filter(|rel| {
                std::fs::read_to_string(root().join(rel.as_str())).is_ok_and(|text| {
                    // A Rust file's own tests may write any shape on
                    // purpose: only the code above them reads.
                    let code = text
                        .split_once("\n#[cfg(test)]\nmod tests")
                        .map_or(text.as_str(), |(code, _)| code);
                    code.contains("skyzfs-remote ")
                })
            })
            .cloned()
            .collect();
        readers.sort();
        let mut listed: Vec<String> = READERS.iter().map(|(r, _)| (*r).to_string()).collect();
        listed.sort();
        assert_eq!(readers, listed, "the readers of the file remote");
        for (reader, test) in READERS {
            let text = std::fs::read_to_string(root().join(test))
                .unwrap_or_else(|e| panic!("{test}: {e}"));
            assert!(
                text.contains(FIXTURES),
                "{test} ({reader}'s) reads no fixture of {FIXTURES}"
            );
            for (name, _) in fixtures() {
                assert!(
                    text.contains(&format!("\"{name}\"")) || text.contains(&format!("'{name}'")),
                    "{test} ({reader}'s) does not read the fixture {name}"
                );
            }
        }
    }
}
