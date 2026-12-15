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
//! UTF-8 text, eleven lines, each ending in a line feed:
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
//! local-volume 3031...66
//! ```
//!
//! Hashes and commits are 64 lowercase hex digits; `local-volume`, the
//! id of the volume on this node that the command makes beside the file,
//! is 32. A file of another
//! version, or that is not exactly these lines in this order, is
//! refused, as is one whose source id or volume id is not its name's.
//! It is written whole under a name of its own ([`staging`]), synced,
//! put at [`CLONE`] only where no file is there ([`write()`]), and the
//! directory synced.
//!
//! `volume` is the clone's own name in the bucket. The file is written
//! first, before the volume beside it (the lead's ruling on the clone
//! cut off after its place, #210), so a directory that holds a volume
//! and this file names the clone it is. The same command finds its own
//! record by the clone's name, the source and the snapshot before it asks
//! object storage ([`Record::names`]), holds it to the rest but the last
//! line once object storage has answered ([`Record::same_clone`]: the
//! snapshot's commit, the manifest and the clone's first commit), finds
//! its own volume by the last line, and takes it again. The
//! last line tells apart two clones into one directory at the same time
//! (#210's review, N6): the volume one made is not taken by the other,
//! whose record it is not, however alike the two volumes are.

use std::io::{self, Write};
use std::path::Path;

use skynbd_types::CommitHash;

use super::Cloned;
use super::Source;

/// The file's name in the volume's directory.
pub const CLONE: &str = "clone";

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
    /// The id of the volume on this node that the command writing the
    /// record makes beside it.
    pub local: [u8; 16],
}

impl Record {
    /// The record of `cloned`, the clone `volume` made from `source`,
    /// whose volume on this node is to be `local`.
    pub fn of(volume: &str, source: &Source, cloned: &Cloned, local: [u8; 16]) -> Self {
        Self {
            volume: volume.to_owned(),
            source: source.name.clone(),
            snapshot: source.snapshot.clone(),
            commit: cloned.commit,
            manifest_len: cloned.row.manifest_len,
            manifest_hash: cloned.row.manifest_hash,
            base: cloned.base,
            local,
        }
    }

    /// Whether this records a clone named `volume` of `source`'s
    /// snapshot: what a clone's command knows before it asks object
    /// storage, which says the rest ([`Record::same_clone`]).
    pub fn names(&self, volume: &str, source: &Source) -> bool {
        self.volume == volume && self.source == source.name && self.snapshot == source.snapshot
    }

    /// Whether `other` records the same clone: all but the volume on
    /// this node, which each run of the command chooses anew.
    pub fn same_clone(&self, other: &Self) -> bool {
        Self {
            local: other.local,
            ..self.clone()
        } == *other
    }

    /// The file's bytes.
    pub fn encode(&self) -> String {
        format!(
            "{FIRST_LINE}\nvolume {}\nvolume-id {}\nsource {}\nsource-id {}\nsnapshot {}\n\
             commit {}\nmanifest-len {}\nmanifest-hash {}\nbase {}\nlocal-volume {}\n",
            self.volume,
            crate::remote::volume_id(&self.volume).0,
            self.source,
            crate::remote::volume_id(&self.source).0,
            self.snapshot,
            hex(&self.commit),
            self.manifest_len,
            hex(&self.manifest_hash),
            hex(&self.base),
            self.local
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>(),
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
        let local = unhex_n::<16>(value("local-volume")?)?;
        if lines.next().is_some() {
            return Err("a line after the local volume".into());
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
            local,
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
    unhex_n::<32>(text)
}

fn unhex_n<const N: usize>(text: &str) -> Result<[u8; N], String> {
    let lower = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
    if text.len() != 2 * N || !text.chars().all(lower) {
        return Err(format!("{text:?} is not {} lowercase hex digits", 2 * N));
    }
    let mut out = [0u8; N];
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

/// Write `record` into the directory `dir`: whole under its own
/// staging name ([`staging`]: [`STAGING`] and the id of the volume on
/// this node the record names, which each run of the command chooses
/// anew), created only where no file of that name is there, synced, put
/// at [`CLONE`], and the directory synced.
///
/// The staging name is this run's alone (#221's review, F6): two clones
/// into one directory at the same time never write into one file, so
/// that what one puts at [`CLONE`] is always its own whole record. It
/// is put there only if no file is there, atomically (`renameat2` with
/// `RENAME_NOREPLACE`), so that of two clones into one directory at the
/// same time the second finds the first's record and is refused, rather
/// than replacing it (#210's review, N8; the lead's ruling). On a file
/// system that refuses the flag (`EINVAL`, `ENOSYS` or `EOPNOTSUPP`), and
/// on a system other than Linux, it is a hard link to [`CLONE`], which
/// fails as well when a file is there, and then the removal of the
/// staging name; a file system that refuses hard links too refuses the
/// clone. Where a record is there, the error is `AlreadyExists`. On any
/// error the staging file is removed, being this run's own; a run killed
/// before it is removed leaves it, and the look takes it as what a
/// clone leaves ([`is_staging`]). No record is ever put over another: a
/// clone's command that finds its own record left by a run cut off takes
/// that record as it is (`commands::look_here`).
pub fn write(dir: &Path, record: &Record) -> io::Result<()> {
    write_with(dir, record, rename_noreplace)
}

/// The prefix of the name a record is written under before it is put at
/// [`CLONE`]: [`staging`].
pub const STAGING: &str = "clone.new.";

/// The name the record of the volume `local` on this node is written
/// under before it is put at [`CLONE`]: [`STAGING`] and `local` in 32
/// lowercase hex digits.
pub fn staging(local: &[u8; 16]) -> String {
    let hex: String = local.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{STAGING}{hex}")
}

/// Whether `name` is a staging name ([`staging`]): one that a clone's
/// command killed while it wrote its record leaves.
pub fn is_staging(name: &str) -> bool {
    name.strip_prefix(STAGING).is_some_and(|hex| {
        hex.len() == 32
            && hex
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
    })
}

/// The one name a clone's command before #221 wrote its record under
/// before it put it at [`CLONE`]. A run of that version killed as it
/// wrote leaves it, so a directory that holds it is still taken as one
/// a clone left (#221's review at 48d06c9), and the file is left as it
/// is, like a [`staging`] name. This version never writes it.
pub const LEGACY_STAGING: &str = "clone.new";

/// Whether `name` is one that a clone's command killed as it wrote its
/// record leaves beside it: a [`staging`] name of this version, or
/// [`LEGACY_STAGING`] of the version before.
pub fn is_left_staging(name: &str) -> bool {
    name == LEGACY_STAGING || is_staging(name)
}

/// `renameat2(from, to, RENAME_NOREPLACE)`.
#[cfg(target_os = "linux")]
fn rename_noreplace(from: &Path, to: &Path) -> io::Result<()> {
    use rustix::fs::{renameat_with, RenameFlags, CWD};
    renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE).map_err(io::Error::from)
}

/// No `renameat2` but on Linux (#221's review, F5): the hard link puts
/// the record.
#[cfg(not(target_os = "linux"))]
fn rename_noreplace(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// [`write()`], with `noreplace` for `renameat2` with `RENAME_NOREPLACE`
/// (the tests give one that a file system without the flag would be).
pub(crate) fn write_with(
    dir: &Path,
    record: &Record,
    noreplace: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    let new = dir.join(staging(&record.local));
    let target = dir.join(CLONE);
    let text = record.encode();
    // Created only where no file of the name is there: a file there is
    // not this run's, and is neither written nor removed.
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&new)
        .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", new.display())))?;
    let placed = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .and_then(|()| match noreplace(&new, &target) {
            Err(e) if refuses_the_flag(&e) => std::fs::hard_link(&new, &target).map(|()| {
                // The record is in place: a staging name left beside it
                // is what a run killed here leaves, and is no error.
                let _ = std::fs::remove_file(&new);
            }),
            placed => placed,
        });
    drop(file);
    if let Err(e) = placed {
        let _ = std::fs::remove_file(&new);
        return Err(e);
    }
    std::fs::File::open(dir)?.sync_all()
}

/// Whether `e` is a file system's refusal of `RENAME_NOREPLACE` itself,
/// or a system's that has no `renameat2`.
fn refuses_the_flag(e: &io::Error) -> bool {
    if e.kind() == io::ErrorKind::Unsupported {
        return true;
    }
    #[cfg(target_os = "linux")]
    {
        [
            rustix::io::Errno::INVAL,
            rustix::io::Errno::NOSYS,
            rustix::io::Errno::OPNOTSUPP,
        ]
        .iter()
        .any(|errno| e.raw_os_error() == Some(errno.raw_os_error()))
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The staging names in the directory `dir` ([`is_staging`]), sorted.
    fn staged(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .expect("listed")
            .map(|entry| {
                entry
                    .expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .filter(|name| is_staging(name))
            .collect();
        names.sort();
        names
    }

    /// Two clones into one directory whose writes overlap (#221's review,
    /// F6): the second writes and puts its whole record while the first
    /// is between its write and its put. Each writes under its own name,
    /// so the record at [`CLONE`] is the second's whole, the first is
    /// refused with `AlreadyExists` (the race refusal), and neither
    /// leaves a staging file. Plant: one staging name shared by both
    /// (the second's write is refused, or truncates the first's, and
    /// the record is not the second's, or the first's put fails with
    /// `NotFound`).
    #[test]
    fn two_writes_that_overlap_each_put_their_own_record_or_none() {
        let keep = tempfile::tempdir().expect("a directory");
        let first = sample();
        let second = Record {
            volume: "pg-other".into(),
            local: *b"fedcba9876543210",
            ..sample()
        };
        let e = write_with(keep.path(), &first, |from, to| {
            assert_eq!(
                std::fs::read(from).expect("the first's own"),
                first.encode().as_bytes()
            );
            write(keep.path(), &second).expect("the second's put");
            assert_eq!(
                std::fs::read(from).expect("the first's own, untouched"),
                first.encode().as_bytes()
            );
            rename_noreplace(from, to)
        })
        .expect_err("refused");
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists, "{e}");
        assert_eq!(read(keep.path()), Ok(Some(second)));
        assert_eq!(staged(keep.path()), Vec::<String>::new());
    }

    /// A refused put removes the run's own staging file whatever it holds
    /// by then (#221's review, M6): the name is the run's alone. A file
    /// already under the run's staging name is not the run's: the write
    /// is refused, and that file left as it is.
    #[test]
    fn a_refused_put_removes_only_its_own_staging_file() {
        let keep = tempfile::tempdir().expect("a directory");
        let e = write_with(keep.path(), &sample(), |from, _| {
            std::fs::write(from, b"other bytes").expect("written over");
            Err(io::Error::from(io::ErrorKind::AlreadyExists))
        })
        .expect_err("refused");
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists, "{e}");
        assert_eq!(staged(keep.path()), Vec::<String>::new());
        assert_eq!(read(keep.path()), Ok(None));

        let theirs = keep.path().join(staging(&sample().local));
        std::fs::write(&theirs, b"theirs").expect("written");
        let e = write(keep.path(), &sample()).expect_err("refused");
        assert!(e.to_string().contains(STAGING), "{e}");
        assert_eq!(std::fs::read(&theirs).expect("kept"), b"theirs");
        assert_eq!(read(keep.path()), Ok(None));
    }

    /// The staging name is [`STAGING`] and the volume's id on this node
    /// in 32 lowercase hex digits; nothing else is taken for one.
    #[test]
    fn a_staging_name_is_the_prefix_and_the_local_id() {
        let name = staging(b"0123456789abcdef");
        assert_eq!(name, "clone.new.30313233343536373839616263646566");
        assert!(is_staging(&name));
        assert!(is_left_staging(&name));
        assert!(is_left_staging(LEGACY_STAGING));
        for other in [
            "clone.new.",
            "clone",
            "clone.new.3031323334353637383961626364656",
            "clone.new.303132333435363738396162636465666",
            "clone.new.30313233343536373839616263646566.tmp",
            "clone.new.3031323334353637383961626364656G",
            "clone.new.3031323334353637383961626364656F",
            "x.clone.new.30313233343536373839616263646566",
        ] {
            assert!(!is_staging(other), "{other}");
            assert!(!is_left_staging(other), "{other}");
        }
        // The name of the version before is left as found, never written.
        assert!(!is_staging(LEGACY_STAGING));
    }

    fn sample() -> Record {
        Record {
            volume: "pg-clone".into(),
            source: "pg-data".into(),
            snapshot: "t.1".into(),
            commit: [3; 32],
            manifest_len: 30,
            manifest_hash: [0xa5; 32],
            base: [9; 32],
            local: *b"0123456789abcdef",
        }
    }

    /// Of two clones into one directory at the same time, the second's
    /// record is not put over the first's (#210's review, N8): its
    /// write fails with `AlreadyExists`, the first's is left as it was,
    /// and the second leaves no `clone.new` behind.
    #[test]
    fn a_record_is_not_put_over_another_clones() {
        let keep = tempfile::tempdir().expect("a directory");
        let first = sample();
        let second = Record {
            volume: "pg-other".into(),
            ..sample()
        };
        write(keep.path(), &first).expect("written");
        let e = write(keep.path(), &second).expect_err("refused");
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists, "{e}");
        assert_eq!(read(keep.path()), Ok(Some(first)));
        assert_eq!(staged(keep.path()), Vec::<String>::new());
    }

    /// On a file system that refuses `RENAME_NOREPLACE`, a hard link puts
    /// the record there, and refuses as the flag would where a record is
    /// there; any other error of the rename is the write's.
    #[cfg(target_os = "linux")]
    #[test]
    fn without_the_flag_a_hard_link_puts_the_record_or_refuses() {
        for errno in [
            rustix::io::Errno::INVAL,
            rustix::io::Errno::NOSYS,
            rustix::io::Errno::OPNOTSUPP,
        ] {
            let refused = |_: &Path, _: &Path| Err(io::Error::from(errno));
            let keep = tempfile::tempdir().expect("a directory");
            write_with(keep.path(), &sample(), refused).expect("written");
            assert_eq!(read(keep.path()), Ok(Some(sample())), "{errno:?}");
            assert_eq!(staged(keep.path()), Vec::<String>::new(), "{errno:?}");
            let other = Record {
                volume: "pg-other".into(),
                ..sample()
            };
            let e = write_with(keep.path(), &other, refused).expect_err("refused");
            assert_eq!(e.kind(), io::ErrorKind::AlreadyExists, "{errno:?}: {e}");
            assert_eq!(read(keep.path()), Ok(Some(sample())), "{errno:?}");
            assert_eq!(staged(keep.path()), Vec::<String>::new(), "{errno:?}");
        }
        let keep = tempfile::tempdir().expect("a directory");
        let denied = |_: &Path, _: &Path| Err(io::Error::from(rustix::io::Errno::ACCESS));
        let e = write_with(keep.path(), &sample(), denied).expect_err("refused");
        assert_eq!(
            e.raw_os_error(),
            Some(rustix::io::Errno::ACCESS.raw_os_error())
        );
        assert_eq!(read(keep.path()), Ok(None));
    }

    /// With no `renameat2` (a system other than Linux, #221's review, F5)
    /// the hard link puts the record, and refuses where one is there.
    #[test]
    fn with_no_renameat2_a_hard_link_puts_the_record_or_refuses() {
        let unsupported = |_: &Path, _: &Path| Err(io::Error::from(io::ErrorKind::Unsupported));
        let keep = tempfile::tempdir().expect("a directory");
        write_with(keep.path(), &sample(), unsupported).expect("written");
        assert_eq!(read(keep.path()), Ok(Some(sample())));
        let other = Record {
            volume: "pg-other".into(),
            local: *b"fedcba9876543210",
            ..sample()
        };
        let e = write_with(keep.path(), &other, unsupported).expect_err("refused");
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists, "{e}");
        assert_eq!(read(keep.path()), Ok(Some(sample())));
        assert_eq!(staged(keep.path()), Vec::<String>::new());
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
                 snapshot t.1\ncommit {}\nmanifest-len 30\nmanifest-hash {}\nbase {}\n\
                 local-volume 30313233343536373839616263646566\n",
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
        assert_eq!(staged(keep.path()), Vec::<String>::new());
    }

    /// Two records are of the same clone where all but the volume on this
    /// node are equal, and not where anything else differs.
    #[test]
    fn the_same_clone_is_all_but_the_volume_here() {
        let record = sample();
        let again = Record {
            local: [7; 16],
            ..sample()
        };
        assert!(record.same_clone(&again) && again.same_clone(&record));
        assert_ne!(record, again);
        let others = [
            Record {
                volume: "pg-other".into(),
                ..sample()
            },
            Record {
                source: "pg-other".into(),
                ..sample()
            },
            Record {
                snapshot: "t.2".into(),
                ..sample()
            },
            Record {
                commit: [4; 32],
                ..sample()
            },
            Record {
                manifest_len: 31,
                ..sample()
            },
            Record {
                manifest_hash: [0xa6; 32],
                ..sample()
            },
            Record {
                base: [8; 32],
                ..sample()
            },
        ];
        for other in others {
            assert!(!record.same_clone(&other), "{other:?}");
            assert!(!other.same_clone(&record), "{other:?}");
        }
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
            good.replace("local-volume 3031", "local-volume 31"),
            good.replace("local-volume 3031", "local-volume 3A31"),
            good.replace("local-volume ", "local "),
            good.replace("\nlocal-volume 30313233343536373839616263646566", ""),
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
