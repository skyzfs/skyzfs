//! What a clone records beside its volume (M3.2): the file [`CLONE`] in
//! the volume's directory, written by `skyzfsd clone` before the file
//! `remote`, so that a volume that can be served always has it.
//!
//! It names what the clone was made from, for whoever later restores,
//! browses or deletes it (M3.5's restore, a delete that lets the pin
//! go): the source volume, the snapshot, the snapshot's commit, the ZFS
//! manifest's length and hash as the snapshot's row records them, and
//! the clone's first commit. Nothing in this version reads it but its
//! tests. It is versioned (the lead's Q2 on M3.2's plan) so that a later
//! version can add what an encrypted clone needs (design D8: which key
//! it uses) under a new first line; it holds no field for that now.
//!
//! # The file
//!
//! UTF-8 text, ten lines, each ending in a line feed:
//!
//! ```text
//! skyzfs-clone 1
//! volume pg-clone
//! volume-id 7Q4M0ZC9A3V5K8B2N6R1T0W4XE
//! source pg-data
//! source-id 4C8DB5WVJ4ZQ9Q5N3V2M1T0R8S
//! snapshot t
//! commit 0303...03
//! manifest-len 30
//! manifest-hash 5a1f...
//! base 0909...09
//! ```
//!
//! Hashes and commits are 64 lowercase hex digits. A file of another
//! version, or that is not exactly these lines in this order, is
//! refused, as is one whose source id or volume id is not its name's.
//! It is written whole under [`CLONE_NEW`], synced, renamed, and the
//! directory synced.
//!
//! `volume` is the clone's own name in the bucket. The file is written
//! first, before the volume beside it (the lead's ruling on the clone
//! cut off after its place, #210), so a directory that holds a volume
//! and this file names the clone it is; the same command finds its own
//! by the whole record, the clone's name, the source, the snapshot, its
//! commit and the clone's first commit, and takes it again.

use std::io::{self, Write};
use std::path::Path;

use skynbd_types::CommitHash;

use super::Cloned;
use super::Source;

/// The file's name in the volume's directory.
pub const CLONE: &str = "clone";

/// What the file is written under before it is renamed.
pub const CLONE_NEW: &str = "clone.new";

/// The first line of the version this daemon writes and reads.
const FIRST_LINE: &str = "skyzfs-clone 1";

/// What a clone was made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// The clone's name in the bucket.
    pub volume: String,
    /// The source volume's name in the bucket.
    pub source: String,
    /// The snapshot's name (`snap/<snapshot>`).
    pub snapshot: String,
    /// The snapshot's commit in the source.
    pub commit: CommitHash,
    /// The manifest's length, as the snapshot's row records it.
    pub manifest_len: u32,
    /// The manifest's BLAKE3 hash, as the row records it.
    pub manifest_hash: [u8; 32],
    /// The clone's first commit: the base of the volume beside the file.
    pub base: CommitHash,
}

impl Record {
    /// The record of `cloned`, the clone `volume` made from `source`.
    pub fn of(volume: &str, source: &Source, cloned: &Cloned) -> Self {
        Self {
            volume: volume.to_owned(),
            source: source.name.clone(),
            snapshot: source.snapshot.clone(),
            commit: cloned.commit,
            manifest_len: cloned.row.manifest_len,
            manifest_hash: cloned.row.manifest_hash,
            base: cloned.base,
        }
    }

    /// The file's bytes.
    pub fn encode(&self) -> String {
        format!(
            "{FIRST_LINE}\nvolume {}\nvolume-id {}\nsource {}\nsource-id {}\nsnapshot {}\n\
             commit {}\nmanifest-len {}\nmanifest-hash {}\nbase {}\n",
            self.volume,
            crate::remote::volume_id(&self.volume).0,
            self.source,
            crate::remote::volume_id(&self.source).0,
            self.snapshot,
            hex(&self.commit),
            self.manifest_len,
            hex(&self.manifest_hash),
            hex(&self.base),
        )
    }

    /// The file's bytes, read back: refused unless they are exactly what
    /// [`Record::encode`] writes.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let text = std::str::from_utf8(bytes).map_err(|_| "not UTF-8".to_string())?;
        let body = text
            .strip_suffix('\n')
            .ok_or_else(|| "its last line has no line feed".to_string())?;
        let mut lines = body.split('\n');
        match lines.next() {
            Some(FIRST_LINE) => {}
            Some(first) if first.starts_with("skyzfs-clone ") => {
                return Err(format!("a version this daemon does not know ({first:?})"))
            }
            _ => return Err(format!("its first line is not {FIRST_LINE:?}")),
        }
        let mut value = |key: &str| {
            let line = lines.next().ok_or_else(|| format!("no line {key:?}"))?;
            line.strip_prefix(key)
                .and_then(|rest| rest.strip_prefix(' '))
                .ok_or_else(|| format!("{line:?} where the line {key:?} belongs"))
        };
        let volume = value("volume")?.to_owned();
        let volume_id = value("volume-id")?.to_owned();
        let source = value("source")?.to_owned();
        let source_id = value("source-id")?.to_owned();
        let snapshot = value("snapshot")?.to_owned();
        let commit = unhex(value("commit")?)?;
        let manifest_len = value("manifest-len")?
            .parse::<u32>()
            .map_err(|e| format!("manifest-len: {e}"))?;
        let manifest_hash = unhex(value("manifest-hash")?)?;
        let base = unhex(value("base")?)?;
        if lines.next().is_some() {
            return Err("a line after the base".into());
        }
        crate::remote::check_name(&volume).map_err(|e| e.to_string())?;
        crate::remote::check_name(&source).map_err(|e| e.to_string())?;
        if !skyzfs_upload::publish::valid_name(&snapshot) {
            return Err(format!("the snapshot {snapshot:?} is no snapshot's name"));
        }
        let id = crate::remote::volume_id(&source).0.to_string();
        if source_id != id {
            return Err(format!(
                "the source id {source_id} is not the volume {source:?}'s ({id})"
            ));
        }
        let id = crate::remote::volume_id(&volume).0.to_string();
        if volume_id != id {
            return Err(format!(
                "the volume id {volume_id} is not the volume {volume:?}'s ({id})"
            ));
        }
        let record = Self {
            volume,
            source,
            snapshot,
            commit,
            manifest_len,
            manifest_hash,
            base,
        };
        // One spelling only: a number with a leading zero or a sign is
        // not what `encode` writes.
        if record.encode().as_bytes() != bytes {
            return Err("not as this daemon writes it".into());
        }
        Ok(record)
    }
}

fn hex(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Result<[u8; 32], String> {
    let lower = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
    if text.len() != 64 || !text.chars().all(lower) {
        return Err(format!("{text:?} is not 64 lowercase hex digits"));
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// The record in the directory `dir`: `Ok(None)` where it has no file
/// [`CLONE`].
pub fn read(dir: &Path) -> Result<Option<Record>, String> {
    let path = dir.join(CLONE);
    match std::fs::read(&path) {
        Ok(bytes) => Record::decode(&bytes)
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Write `record` into the directory `dir`: whole under [`CLONE_NEW`],
/// synced, renamed over [`CLONE`], and the directory synced.
pub fn write(dir: &Path, record: &Record) -> io::Result<()> {
    let new = dir.join(CLONE_NEW);
    {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&new)?;
        file.write_all(record.encode().as_bytes())?;
        file.sync_all()?;
    }
    std::fs::rename(&new, dir.join(CLONE))?;
    std::fs::File::open(dir)?.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Record {
        Record {
            volume: "pg-clone".into(),
            source: "pg-data".into(),
            snapshot: "t.1".into(),
            commit: [3; 32],
            manifest_len: 30,
            manifest_hash: [0xa5; 32],
            base: [9; 32],
        }
    }

    /// The record reads back as written, line for line as the module's
    /// documentation shows it, and the file is written whole.
    #[test]
    fn a_record_reads_back_as_written() {
        let record = sample();
        let text = record.encode();
        assert_eq!(
            text,
            format!(
                "skyzfs-clone 1\nvolume pg-clone\nvolume-id {}\nsource pg-data\nsource-id {}\n\
                 snapshot t.1\ncommit {}\nmanifest-len 30\nmanifest-hash {}\nbase {}\n",
                crate::remote::volume_id("pg-clone").0,
                crate::remote::volume_id("pg-data").0,
                "03".repeat(32),
                "a5".repeat(32),
                "09".repeat(32)
            )
        );
        assert_eq!(Record::decode(text.as_bytes()), Ok(record.clone()));
        let keep = tempfile::tempdir().expect("a directory");
        assert_eq!(read(keep.path()), Ok(None));
        write(keep.path(), &record).expect("written");
        assert_eq!(read(keep.path()), Ok(Some(record)));
        assert!(!keep.path().join(CLONE_NEW).exists());
    }

    /// Anything but exactly what `encode` writes is refused: another
    /// version, a line missing, added or out of place, a source id or a
    /// volume id that is not its name's, a name that is no volume's, a
    /// hash that is not 64 lowercase hex digits, a number spelled
    /// otherwise, no last line feed.
    #[test]
    fn a_record_not_as_written_is_refused() {
        let good = sample().encode();
        let id = crate::remote::volume_id("pg-data").0.to_string();
        let other_id = crate::remote::volume_id("pg-other").0.to_string();
        let clone_id = crate::remote::volume_id("pg-clone").0.to_string();
        let bad = [
            good.replace(
                &format!("volume-id {clone_id}"),
                &format!("volume-id {other_id}"),
            ),
            good.replace("volume pg-clone\n", ""),
            good.replace("volume pg-clone", "volume -pg"),
            good.replace("skyzfs-clone 1", "skyzfs-clone 2"),
            good.replace("skyzfs-clone 1\n", ""),
            good.replace(&format!("source-id {id}"), &format!("source-id {other_id}")),
            good.replace("snapshot t.1\n", ""),
            good.replace("manifest-len 30", "manifest-len 030"),
            good.replace("manifest-len 30", "manifest-len +30"),
            good.replace(&"a5".repeat(32), &"A5".repeat(32)),
            good.replace(&"09".repeat(32), &"09".repeat(31)),
            good.replace("source pg-data", "source -pg"),
            good.replace("snapshot t.1", "snapshot a/b"),
            format!("{good}extra\n"),
            good.trim_end_matches('\n').to_owned(),
            {
                let mut lines: Vec<&str> = good.lines().collect();
                lines.swap(6, 7);
                format!("{}\n", lines.join("\n"))
            },
        ];
        for text in bad {
            assert!(Record::decode(text.as_bytes()).is_err(), "{text:?}");
        }
        assert!(Record::decode(&[0xff, b'\n']).is_err());
    }
}
