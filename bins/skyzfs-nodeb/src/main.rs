//! Node B for the rigs (M2.T2, design §9): a place that knows only the
//! object store, and a stand-in for the uploader that puts a volume
//! image there through the engine.
//!
//! ```text
//! skyzfs-nodeb put  --endpoint URL --bucket B --volume NAME --image FILE
//!                   --snapshot T [--hole OFF:LEN]...
//! skyzfs-nodeb refs --endpoint URL --bucket B --volume NAME
//! skyzfs-nodeb get  --endpoint URL --bucket B --volume NAME --ref REF --out FILE
//! skyzfs-nodeb get  --endpoint URL --bucket B --volume NAME --commit HEX --out FILE
//! skyzfs-nodeb row  --endpoint URL --bucket B --volume NAME
//! skyzfs-nodeb bucket --endpoint URL --bucket B --volume NAME
//! skyzfs-nodeb lease --endpoint URL --bucket B --volume NAME --holder H --ttl-s N
//! skyzfs-nodeb release --endpoint URL --bucket B --volume NAME --holder H
//! skyzfs-nodeb move-head --endpoint URL --bucket B --volume NAME --at OFFSET --group G|none [--row ROW] [--expect-row ROW]
//! skyzfs-nodeb set-row --endpoint URL --bucket B --volume NAME --row ROW [--expect-row ROW]
//! skyzfs-nodeb snap-row --endpoint URL --bucket B --volume NAME --snapshot T [--out FILE]
//! skyzfs-nodeb move-snap --endpoint URL --bucket B --volume NAME --snapshot T --to REF
//! skyzfs-nodeb rollback --endpoint URL --bucket B --volume NAME --snapshot T
//! skyzfs-nodeb log  --endpoint URL --bucket B --volume NAME [--from HEX]
//! skyzfs-nodeb copy-ref --endpoint URL --bucket B --volume NAME --ref REF --to NAME2
//! skyzfs-nodeb pins --endpoint URL --bucket B --volume NAME --ref REF
//! skyzfs-nodeb clone-of --endpoint URL --bucket B --volume NAME
//! skyzfs-nodeb put-manifest --endpoint URL --bucket B --volume NAME --snapshot T --file FILE
//! skyzfs-nodeb map  --endpoint URL --bucket B --volume NAME --commit HEX
//! skyzfs-nodeb decode-refs --file FILE
//! skyzfs-nodeb objects --endpoint URL --bucket B --volume NAME
//! skyzfs-nodeb fsck --endpoint URL --bucket B --volume NAME [--exact]
//! skyzfs-nodeb rows --endpoint URL --bucket B --volume NAME --prefix P
//! ```
//!
//! Each command also takes how it reads the volume (M4.5f8, `keyed.rs`):
//! `--passphrase-file PATH [--slot N] [--kdf-lock-dir DIR]
//! [--kdf-lock-wait-s S]` for an encrypted volume, `--plain` for a plain
//! one. One of the two is required: a command with neither, `bucket` and
//! `decode-refs --file` included, is refused (exit 2) before any request
//! (M4.5f10). `put` with a passphrase makes an encrypted volume and takes
//! `--recovery-key-file PATH` or `--no-recovery-key` (and no `--slot`).
//! `decode-refs` with a passphrase needs `--endpoint`, `--bucket` and
//! `--volume` to read the key. A passphrase given for a plain volume, and
//! `--plain` on an encrypted one, are refused (exit 2).
//!
//! The keys are `AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY`. The
//! refs are the object store's own (`ObjectRefStore`, one object per
//! volume): no command keeps anything on the local disk, and none takes
//! the volume's lease.
//!
//! - `put`, the stand-in: creates the volume, writes every 4 KiB block
//!   of the image that is not all zeros (a new volume reads zeros
//!   elsewhere), then each `--hole` as zeroes written explicitly (a
//!   discard), commits, and takes the engine's snapshot `T`, which is
//!   the ref `snap/T`. The volume must not exist yet: `sb/0` is put
//!   where there is none (`IfNoneMatch`, plain or encrypted), and a name
//!   that holds one is refused ("exists already", exit 2) with nothing
//!   written. The image must be a nonzero multiple of 512 bytes, checked
//!   before anything is made or asked.
//! - `refs`: lists the volume's refs, one per line: name, commit, generation.
//! - `get`: reads the ref's content into FILE, sparse where it is zeros,
//!   and prints `read REF HEX SIZE`. With `--commit HEX` (64 hex
//!   digits; M4.T0a, the efficiency harness) in place of `--ref`, it
//!   reads the commit of that hash, whatever ref names it or none, by
//!   `Engine::open_at_commit`, which checks the commit and every node
//!   against their names, into the same image, and prints `read commit
//!   HEX SIZE`; where the commit object is not in the bucket under the
//!   volume's prefix, `commit none HEX` and 3. `get` takes exactly one
//!   of `--ref` and `--commit`. Each read holds a reader's pin (M4.4,
//!   `pin.rs`): a row `skyzfs/reader/nodeb-<ULID>` in the refs object,
//!   taken with the lookup by putting back the row it read onto itself
//!   (`skyzfs/snap/T` for `snap/T`, the cut row `skyzfs/cut` for any
//!   other ref and for a commit by hash), so that a sweep of the daemon
//!   that holds the lease keeps what node B reads; renewed while it
//!   reads, let go at the end. A commit by hash is pinned only while it
//!   is head; another is read with no pin and a line on stderr that says
//!   so. A pin that cannot be taken (its row moved at each of 16
//!   lookups) or kept (it ran out, or its renewal was refused) ends the
//!   read with 2, as the rig's own error: node B needs write access to
//!   the refs object to read.
//! - `row` (M2.T3, the daemon's uploads): head's commit and generation,
//!   `head HEX GEN` or `head none`, then the cut's row that the daemon's
//!   uploader writes with each head swap (the meta row `skyzfs/cut`,
//!   `skyzfs-upload`'s row.rs): `row STATE NUMBER GROUP` for a row of
//!   version 1, 2 or 3, `row none`, or `row unreadable HEX`, then
//!   `row_commit HEX`, the commit a row of version 2 or 3 names (F1: the
//!   commit whose head swap wrote it), or `row_commit none` for any
//!   other row, then `row_token HEX`, the token a row of version 3 names
//!   (a `cache` volume's pending cut, the commit parent check), or
//!   `row_token none` for any other row. Head and the row are read
//!   one after the other, not together: a reader that wants them to
//!   agree reads them again around what it does. Then the volume's
//!   lease: `lease HOLDER EPOCH EXPIRES_UNIX_MS` or `lease none`.
//! - `snap-row` (M2.T6, the daemon's publish): the ref `snap/T`, `ref
//!   HEX GEN` or `ref none`, then the snapshot's row that the daemon
//!   writes in the same transaction (the meta row `skyzfs/snap/T`,
//!   `skyzfs-upload`'s publish.rs), decoded here and not by the
//!   uploader's code: `snaprow STATE NUMBER GROUP COMMIT SNAPID LEN
//!   HASH` for a row of version 1, `snaprow none`, or `snaprow
//!   unreadable HEX`. With `--out`, and a row that reads, the ZFS
//!   manifest it names (`<volume prefix>skyzfs/manifest/<SNAPID>`) is
//!   written to FILE: `manifest LEN BLAKE3 matches|differs`, whether
//!   its length and hash are the row's, or `manifest none` when the
//!   object is not there. The ref and the row are read one after the
//!   other, not together.
//!
//! `bucket` makes the bucket where it is not there (`put` does it too),
//! for a daemon's `create` that puts the volume there.
//!
//! Another writer, for the rig's courses on the daemon's uploads (each
//! acts on the volume as the daemon's uploader would not, with the
//! refs object unfenced, as `put` does):
//! - `lease`: takes the volume's lease as HOLDER for N seconds, as any
//!   holder takes it (`RefStore::lease_acquire`): `lease acquired
//!   HOLDER EPOCH EXPIRES` (exit 0), or `lease held HOLDER EPOCH
//!   EXPIRES` when another's has not run out (exit 5);
//! - `release`: lets HOLDER's lease go;
//! - `move-head`: opens the volume at head, writes one 4 KiB block of
//!   0x5a bytes at OFFSET (a multiple of 4096), sets the commit's group
//!   to G or none, and commits: head moves, the row does not;
//!   `head HEX`. With `--row ROW` (the forms `v1:`, `hex:`,
//!   `STATE:NUMBER:GROUP:COMMIT` and `STATE:NUMBER:GROUP:COMMIT:TOKEN`,
//!   whose bytes do not depend on the head being written) the commit
//!   also writes the row, in the same transaction, and it prints `row
//!   set ROW` and `row_commit HEX|none` as set-row does: another writer
//!   that moves head and leaves a row of version 1 in one step (the cut
//!   rig's uv1 courses);
//! - `set-row`: puts the cut's row, deletes it, or puts bytes, and
//!   prints `row set ROW` and `row_commit HEX` (`row_commit none` for a
//!   row with no commit); head does not move. ROW is one of
//!   - `STATE:NUMBER:GROUP` (a state of 32 hex digits, a number and a
//!     group): version 2, naming the commit head holds when node B reads
//!     it, as the uploader names the commit of its head swap;
//!   - `STATE:NUMBER:GROUP:COMMIT`: version 2 naming COMMIT (64 hex
//!     digits);
//!   - `STATE:NUMBER:GROUP:COMMIT:TOKEN`: version 3 naming COMMIT and
//!     TOKEN (32 hex digits), as a `cache` volume's head swap writes it;
//!   - `v1:STATE:NUMBER:GROUP`: version 1, which names no commit (a row
//!     from before F1);
//!   - `none`: no row; `hex:BYTES`: BYTES as they are (a row the
//!     uploader cannot read).
//! - `move-snap` (M2.T5, the agent's `forget`): points the ref `snap/T`
//!   at the commit the ref REF names (`snap/T2`, `head`), in one
//!   compare-and-swap on the value it read, and prints `snap moved T
//!   FROM TO`. Nothing else changes: the snapshot's row
//!   `skyzfs/snap/T` still names FROM. A daemon asked to retire T on
//!   FROM then finds that `snap/T` names another commit (`refused
//!   other`), as when another writer has published T again. Where
//!   `snap/T` or REF is not there, it prints `snap none NAME` and ends
//!   with 3; where `snap/T` changed after the read, `snap raced` and 6;
//!   where REF names FROM already, it is a usage error.
//!
//! - `rollback` (M3.8 Q8, the cache rig's crebase): head goes back to
//!   the commit the ref `snap/T` names, by `Engine::rollback`, in one
//!   compare-and-swap of head; the row and every other ref are left as
//!   they are, so the row names the cut it named (an operator's rollback
//!   of a `cache` volume's head). Prints `head HEX`; where `snap/T` is
//!   not there, `snap none T` and 3; where head moved under it, `head
//!   moved` and 6. `copy-ref --to snap/T` names a commit for it first.
//! - `log` (M3.1c, the cache-volume course): head and its ancestors,
//!   one line each from head down, `commit HEX PARENT GROUP EPOCH`
//!   (`none` for a parent or a group not there), read through the
//!   parents until a commit has none, at most [`LOG_LIMIT`] commits;
//!   `commit none` where there is no head. Each commit's bytes must
//!   hash to its name; a commit not there, that does not decode or does
//!   not hash to its name ends with 4, after the lines before it. With
//!   `--from HEX` (M4.T0a) the log starts at the commit HEX instead of
//!   head, with the same lines and checks: a commit whose head swap was
//!   refused, which no ref names, is read with its parent from its own
//!   object. A HEX not there ends with 4 and no line.
//! - `copy-ref` (M3.1c): makes the ref NAME2, which must not be there,
//!   name the commit that REF names, in one transaction, and prints
//!   `ref copied REF NAME2 HEX`: the rig keeps a cache volume's base
//!   under a name of its own, for node B's control that reads the base
//!   and not head. Where REF is not there, `ref none REF` and 3; where
//!   NAME2 is there already, `ref there NAME2` and 6.
//! - `pins` (M3.2, the clone course): the holders that pin REF, one
//!   line each in sorted order, `pin HOLDER`, or `pin none`. A clone
//!   pins its snapshot's ref as `clone:<name>`.
//! - `clone-of` (M3.2): what the bucket holds of NAME as a volume, read
//!   from the objects and not through the daemon's code: `volume ID`
//!   (the id of NAME), `superblock SIZE SHARD_BYTES` or `superblock
//!   none`, `clone_base VOLUME_ID COMMIT` or `clone_base none`. The
//!   source's id is `volume` of `clone-of` on the source.
//! - `put-manifest` (M3.2, another writer): puts FILE's bytes as the ZFS
//!   manifest of snapshot T (the object snap-row reads, at the snapshot
//!   id that T's row names), whatever its row records, and prints
//!   `manifest put LEN BLAKE3`: the course spoils a published manifest
//!   and puts it back. Where T has no row that reads, `snaprow none` or
//!   the unreadable row's line, and 3.
//! - `map` (M4.T0a): the ranges whose content the commit HEX changed
//!   against its parent, from the public tree, writing nothing but its
//!   pin; the lines, the two rules and the exit codes are in `map.rs`.
//!   While HEX is head, the read holds a reader's pin on it and its
//!   parent, as `get` does; otherwise none, and a line on stderr says so.
//! - `decode-refs` (M4.T0a): decodes FILE, a body of the refs object as
//!   a PUT carries it (the efficiency harness's proxy keeps them), with
//!   the engine's codec, and needs no store: `ref NAME HEX GEN` for each
//!   ref, `pin NAME HOLDER` for each pin, `meta KEY LEN BLAKE3` for each
//!   meta row (its value's length and hash), in the body's order, then
//!   `owner HOLDER EPOCH EXPIRES_UNIX_MS` or `owner none`. A body that
//!   does not decode ends with 4.
//! - `objects`, `fsck [--exact]` and `rows --prefix P` (M4.4 test
//!   tooling, for the sweep's courses): the volume's keys with their
//!   sizes and times, the refs' closures (and with `--exact` every key
//!   against SkyZFS's roots), and the refs object's meta rows under P.
//!   Their lines and exit codes are in `audit.rs`: `fsck` ends with 1
//!   for any finding.
//!
//! With `--expect-row ROW` (`none` for no row), `move-head` and
//! `set-row` act only while the row is ROW: `STATE:NUMBER:GROUP` holds
//! for a row of any of the three versions with that cut (the rig reads
//! a row's cut from `row` and passes it on), the other forms for
//! exactly the row `--row` would write. Node B reads the row, and where
//! it holds, its write holds the row at the bytes it read, in the same
//! transaction: a daemon that committed a cut since the caller read the
//! row moved the row with its head, and the command changes nothing,
//! prints `row moved`, and ends with 6. The caller reads again and acts
//! on what it finds (the review of #119, G2).
//!
//! Exit 19: the passphrase does not open the volume, or its superblock
//! is damaged (the same words for both). Exit 0: done. Exit 1: the KDF
//! could not run (`put` or an open), or `fsck` found a key missing or extra, a ref
//! that does not read, or a refusal (`audit.rs`). Exit 6: `--expect-row` did not hold, `snap/T`
//! moved under `move-snap`, head moved under `rollback`, or
//! `copy-ref`'s NAME2 is there. Exit 3: `get`, `move-snap`, `rollback`
//! or `copy-ref` found no such ref, or `get --commit` or `map` no such
//! commit. Exit 4: `log` could not read a commit, `get` found the ref
//! or the commit and the bucket does not hold its content (an object it
//! needs is not there, does not decode, or is corrupt), `map` could not
//! read a tree or found that its two rules disagree, or `decode-refs`
//! could not decode the body. For the rig that is a verdict against
//! what put the volume there, not its own error. Exit 2: anything else
//! (a usage error, a store that does not answer, the local file, a
//! clone given to `map`, a reader's pin of `get` or `map` that could not
//! be taken or kept), the rig's own error. `--commit` on a command
//! other than `get` and `map`, and `--from` on one other than `log`,
//! are usage errors: the command would read another commit.

use std::io::{Read, Seek, SeekFrom, Write};
use std::process::ExitCode;
use std::sync::Arc;

use skynbd_engine::{Engine, EngineError};
use skynbd_format::{CommitKind, FormatError, UnverifiedSuperblock};
use skynbd_refs::{LeaseOutcome, ObjectRefStore, RefOp, RefStore, TxnOutcome};
use skynbd_store::{ObjectStore, S3Store};
use skynbd_types::VolumeId;
use skyzfs_crypt::{Kdf, SlotPosition};

mod audit;
mod keyed;
mod map;
mod pin;

use keyed::{agree, Choice, Failure, KeyArgs, Recovery, Volume};

use pin::{Held, NoPause, Pause, Reading, Refs, Stage};

const BLOCK: usize = 4096;
/// Commit after this much written, so that the engine's memory stays bounded.
const COMMIT_EVERY: u64 = 128 << 20;
/// How much `get` reads at a time.
const READ_CHUNK: u64 = 4 << 20;

#[derive(Default)]
struct Args {
    cmd: String,
    endpoint: String,
    bucket: String,
    volume: String,
    image: String,
    out: String,
    reference: String,
    snapshot: String,
    holes: Vec<(u64, u64)>,
    holder: String,
    ttl_s: String,
    at: String,
    group: String,
    row: String,
    expect_row: Option<String>,
    to: String,
    file: String,
    /// `--commit HEX` of `get` and `map` (M4.T0a).
    commit: Option<[u8; 32]>,
    /// `--from HEX` of `log` (M4.T0a).
    from: Option<[u8; 32]>,
    /// `--exact` of `fsck` (M4.4 test tooling): a flag, with no value.
    exact: bool,
    /// `--prefix P` of `rows` (M4.4 test tooling); may be empty.
    prefix: Option<String>,
    /// How the volume is read (M4.5f step f8): `--passphrase-file` or
    /// `--plain`, `--slot`, the KDF lock, `put`'s recovery key.
    keys: KeyArgs,
}

fn parse(argv: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut it = argv.iter();
    a.cmd = it.next().cloned().ok_or("no command")?;
    let mut plain = false;
    let mut no_recovery = false;
    let mut source = None;
    let mut recovery_file = None;
    while let Some(k) = it.next() {
        match k.as_str() {
            "--exact" => {
                a.exact = true;
                continue;
            }
            "--plain" => {
                plain = true;
                continue;
            }
            "--no-recovery-key" => {
                no_recovery = true;
                continue;
            }
            _ => {}
        }
        let v = it
            .next()
            .ok_or_else(|| format!("{k} needs a value"))?
            .clone();
        match k.as_str() {
            "--endpoint" => a.endpoint = v,
            "--bucket" => a.bucket = v,
            "--volume" => a.volume = v,
            "--image" => a.image = v,
            "--out" => a.out = v,
            "--ref" => a.reference = v,
            "--snapshot" => a.snapshot = v,
            "--hole" => a.holes.push(parse_hole(&v)?),
            "--holder" => a.holder = v,
            "--ttl-s" => a.ttl_s = v,
            "--at" => a.at = v,
            "--group" => a.group = v,
            "--row" => a.row = v,
            "--expect-row" => a.expect_row = Some(v),
            "--to" => a.to = v,
            "--file" => a.file = v,
            "--commit" => a.commit = Some(commit_hash("--commit", &v)?),
            "--from" => a.from = Some(commit_hash("--from", &v)?),
            "--prefix" => a.prefix = Some(v),
            "--passphrase-file" => source = Some(std::path::PathBuf::from(v)),
            "--slot" => a.keys.slot = Some(slot_of(&v)?),
            "--kdf-lock-dir" => a.keys.lock_dir = Some(std::path::PathBuf::from(v)),
            "--kdf-lock-wait-s" => a.keys.lock_wait_s = Some(number("--kdf-lock-wait-s", &v)?),
            "--recovery-key-file" => recovery_file = Some(std::path::PathBuf::from(v)),
            _ => return Err(format!("unknown option {k}")),
        }
    }
    a.keys.choice = match (plain, source) {
        (true, Some(_)) => {
            return Err("give one of --passphrase-file and --plain, not both".to_string())
        }
        (true, None) => Choice::Plain,
        (false, Some(path)) => Choice::Passphrase(path),
        (false, None) => Choice::Plain,
    };
    key_options(&mut a, recovery_file, no_recovery)?;
    // Neither --plain nor a passphrase: refused (step f10), after the
    // key's options so that one given alone is named as it was.
    if !plain && !a.keys.has_source() {
        return Err(keyed::NEITHER.to_string());
    }
    // A hash under an option the command does not read would be
    // ignored, and the command would act on another commit (`log
    // --commit H` reads head's log): refused (the review of #301).
    if a.commit.is_some() && !matches!(a.cmd.as_str(), "get" | "map") {
        return Err(format!("{} does not take --commit", a.cmd));
    }
    if a.from.is_some() && a.cmd != "log" {
        return Err(format!("{} does not take --from", a.cmd));
    }
    if a.exact && a.cmd != "fsck" {
        return Err(format!("{} does not take --exact", a.cmd));
    }
    if a.prefix.is_some() && a.cmd != "rows" {
        return Err(format!("{} does not take --prefix", a.cmd));
    }
    if a.cmd == "decode-refs" {
        // A body read from a file: no store (M4.T0a); a sealed body needs
        // the volume's key, from the bucket's sb/0 (the plan's §1.9).
        if a.file.is_empty() {
            return Err("decode-refs needs --file".to_string());
        }
        if !a.keys.has_source() {
            return Ok(a);
        }
    }
    for (name, v) in [
        ("--endpoint", &a.endpoint),
        ("--bucket", &a.bucket),
        ("--volume", &a.volume),
    ] {
        if v.is_empty() {
            return Err(format!("{name} is required"));
        }
    }
    let need: &[(&str, &String)] = match a.cmd.as_str() {
        "put" => &[("--image", &a.image), ("--snapshot", &a.snapshot)],
        "get" => {
            if a.reference.is_empty() == a.commit.is_none() {
                return Err("get needs exactly one of --ref and --commit".to_string());
            }
            &[("--out", &a.out)]
        }
        "map" if a.commit.is_none() => return Err("map needs --commit".to_string()),
        "map" => &[],
        "refs" | "row" | "bucket" => &[],
        "lease" => &[("--holder", &a.holder), ("--ttl-s", &a.ttl_s)],
        "release" => &[("--holder", &a.holder)],
        "move-head" => &[("--at", &a.at), ("--group", &a.group)],
        "set-row" => &[("--row", &a.row)],
        "snap-row" => &[("--snapshot", &a.snapshot)],
        "move-snap" => &[("--snapshot", &a.snapshot), ("--to", &a.to)],
        "rollback" => &[("--snapshot", &a.snapshot)],
        "log" => &[],
        "copy-ref" => &[("--ref", &a.reference), ("--to", &a.to)],
        "pins" => &[("--ref", &a.reference)],
        "clone-of" | "objects" | "fsck" => &[],
        "rows" if a.prefix.is_none() => return Err("rows needs --prefix".to_string()),
        "rows" => &[],
        "put-manifest" => &[("--snapshot", &a.snapshot), ("--file", &a.file)],
        "decode-refs" => &[],
        c => return Err(format!("unknown command {c}")),
    };
    for (name, v) in need {
        if v.is_empty() {
            return Err(format!("{} needs {name}", a.cmd));
        }
    }
    Ok(a)
}

/// `--slot N`: a position 0 to 7.
fn slot_of(v: &str) -> Result<SlotPosition, String> {
    v.parse::<u8>()
        .ok()
        .and_then(SlotPosition::new)
        .ok_or_else(|| format!("--slot {v}: a position 0 to 7"))
}

/// The key's options against the choice and the command (M4.5f step f8):
/// `--slot`, `--kdf-lock-dir` and `--kdf-lock-wait-s` only with
/// `--passphrase-file`; `--slot` not on `put` (it makes the slots) or
/// `bucket` (it opens no volume); `--recovery-key-file` and
/// `--no-recovery-key` only on `put` with `--passphrase-file`, which
/// takes exactly one of them.
fn key_options(
    a: &mut Args,
    recovery_file: Option<std::path::PathBuf>,
    no_recovery: bool,
) -> Result<(), String> {
    let source = a.keys.has_source();
    for (given, name) in [
        (a.keys.slot.is_some(), "--slot"),
        (a.keys.lock_dir.is_some(), "--kdf-lock-dir"),
        (a.keys.lock_wait_s.is_some(), "--kdf-lock-wait-s"),
    ] {
        if given && !source {
            return Err(format!("{name} is given only with --passphrase-file"));
        }
    }
    if let Some(s) = a.keys.lock_wait_s {
        skyzfs_keys::LockConfig::new(None, Some(s)).map_err(|e| e.to_string())?;
    }
    if a.keys.slot.is_some() && matches!(a.cmd.as_str(), "put" | "bucket") {
        return Err(format!("{} does not take --slot: it opens no slot", a.cmd));
    }
    let asked = recovery_file.is_some() || no_recovery;
    if asked && a.cmd != "put" {
        return Err(format!(
            "{} does not take --recovery-key-file or --no-recovery-key: only put makes a \
             recovery key",
            a.cmd
        ));
    }
    if asked && !source {
        return Err(
            "--recovery-key-file and --no-recovery-key are given only with --passphrase-file"
                .to_string(),
        );
    }
    a.keys.recovery =
        match (recovery_file, no_recovery) {
            (Some(_), true) => {
                return Err(
                    "give one of --recovery-key-file and --no-recovery-key, not both".to_string(),
                )
            }
            (Some(path), false) => Some(Recovery::File(path)),
            (None, true) => Some(Recovery::None),
            (None, false) if a.cmd == "put" && source => return Err(
                "put with --passphrase-file needs --recovery-key-file PATH or --no-recovery-key"
                    .to_string(),
            ),
            (None, false) => None,
        };
    Ok(())
}

/// `OFF:LEN` in bytes, both multiples of 512.
fn parse_hole(s: &str) -> Result<(u64, u64), String> {
    let (o, l) = s
        .split_once(':')
        .ok_or_else(|| format!("--hole {s}: expected OFF:LEN"))?;
    let o: u64 = o.parse().map_err(|_| format!("--hole {s}: bad offset"))?;
    let l: u64 = l.parse().map_err(|_| format!("--hole {s}: bad length"))?;
    if !o.is_multiple_of(512) || !l.is_multiple_of(512) || l == 0 {
        return Err(format!(
            "--hole {s}: offset and length must be multiples of 512, the length above 0"
        ));
    }
    Ok((o, l))
}

/// The provisioner's derivation (skynbd-api's `volume_id`), so that a
/// volume put here has the id a daemon would give its name.
fn volume_id(name: &str) -> VolumeId {
    let h = blake3::hash(name.as_bytes());
    let mut b = [0u8; 16];
    b.copy_from_slice(&h.as_bytes()[..16]);
    VolumeId(ulid::Ulid::from(u128::from_be_bytes(b)))
}

fn hex(h: &[u8]) -> String {
    h.iter().map(|b| format!("{b:02x}")).collect()
}

/// The non-zero runs of `buf` at block granularity -> (offset in buf, length).
fn runs(buf: &[u8]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (k, b) in buf.chunks(BLOCK).enumerate() {
        if b.iter().all(|&x| x == 0) {
            continue;
        }
        let at = k * BLOCK;
        match out.last_mut() {
            Some((o, l)) if *o + *l == at => *l += b.len(),
            _ => out.push((at, b.len())),
        }
    }
    out
}

type S3 = Arc<S3Store>;

/// The bucket's store, with the keys from the environment.
async fn s3(a: &Args) -> Result<S3, String> {
    let key = std::env::var("AWS_ACCESS_KEY_ID").map_err(|_| "AWS_ACCESS_KEY_ID is not set")?;
    let secret =
        std::env::var("AWS_SECRET_ACCESS_KEY").map_err(|_| "AWS_SECRET_ACCESS_KEY is not set")?;
    Ok(Arc::new(
        S3Store::new(&a.endpoint, &a.bucket, &key, &secret, "us-east-1", true).await,
    ))
}

/// What every command but `put`, `bucket` and a plain `decode-refs`
/// works on: the store, the refs store, and the volume as it is read
/// (M4.5f step f8, `keyed.rs`).
struct Opened<S> {
    store: S,
    refs: Arc<ObjectRefStore<S>>,
    vol: Volume,
}

/// The one constructor of node B's refs store: over the bucket, the
/// volume opened as the command line chooses (`keyed::volume`, the KDF
/// Argon2id), the refs store sealed under its key or plain.
async fn open(a: &Args) -> Result<Opened<S3>, Failure> {
    let store = s3(a).await?;
    open_on(store, a, &skyzfs_crypt::Argon2id, &mut |line| {
        eprintln!("skyzfs-nodeb: {line}")
    })
    .await
}

/// [`open`] on any store, with the KDF `kdf` and the lock's lines to
/// `say`. No owner: no lease is taken. What node B writes (move-head,
/// set-row, move-snap) is guarded by the value it read, not by a lease,
/// beside the writer that holds it (the stand-in, or skyzfsd).
async fn open_on<S: ObjectStore + Clone>(
    store: S,
    a: &Args,
    kdf: &dyn Kdf,
    say: &mut dyn FnMut(&str),
) -> Result<Opened<S>, Failure> {
    let command = format!("skyzfs-nodeb {}", a.cmd);
    let vol = keyed::volume(
        &store,
        (&a.volume, volume_id(&a.volume)),
        &command,
        &a.keys,
        kdf,
        say,
    )
    .await?;
    let refs = if keyed::plant::planted(keyed::plant::Plant::PlainStore) {
        Arc::new(ObjectRefStore::new(store.clone()))
    } else {
        vol.refs(store.clone())
    };
    Ok(Opened { store, refs, vol })
}

struct Put {
    size: u64,
    written: u64,
    head: [u8; 32],
    snapshot: [u8; 32],
}

/// The stand-in's work on a plain volume, on any store: the volume `vol`
/// from the image, the holes, a commit and the snapshot.
async fn put_image<S: ObjectStore + Clone + 'static>(
    store: S,
    refs: Arc<ObjectRefStore<S>>,
    vol: VolumeId,
    image: &str,
    holes: &[(u64, u64)],
    snapshot: &str,
) -> Result<Put, String> {
    let (f, size) = image_of(image)?;
    let eng = Engine::create_volume(store, refs, vol, size, Volume::plain(vol).engine_config())
        .await
        .map_err(|e| format!("create the volume: {e}"))?;
    fill(eng, f, size, image, holes, snapshot).await
}

/// The image file and its size.
fn image_of(image: &str) -> Result<(std::fs::File, u64), String> {
    let f = std::fs::File::open(image).map_err(|e| format!("{image}: {e}"))?;
    let size = f.metadata().map_err(|e| format!("{image}: {e}"))?.len();
    Ok((f, size))
}

/// The stand-in's work on an encrypted volume (M4.5f step f8), on any
/// store: S put where there is none (`keyed::reserve`), the volume made
/// on it (`Engine::create_reserved`, sealed under its key), then as a
/// plain put; its snapshot is a sealed SSNP, with no emap (M4.5e5).
async fn put_sealed_image<S: ObjectStore + Clone + 'static>(
    store: S,
    name: &str,
    new: &keyed::NewVolume,
    image: &str,
    holes: &[(u64, u64)],
    snapshot: &str,
) -> Result<Put, Failure> {
    let (f, size) = image_of(image)?;
    keyed::reserve(&store, name, new).await?;
    let refs = new.vol.refs(store.clone());
    let eng = Engine::create_reserved(
        store,
        refs,
        new.vol.id,
        &new.superblock,
        new.vol.engine_config(),
    )
    .await
    .map_err(|e| format!("create the volume: {e}"))?;
    Ok(fill(eng, f, size, image, holes, snapshot).await?)
}

/// What `put` makes: a plain volume, or an encrypted one whose key, S
/// and recovery key file are made (`keyed::new_volume`, no request).
enum Making {
    Plain,
    Sealed(keyed::NewVolume),
}

/// `put`'s volume before any request: plain, or with a passphrase the
/// new key, S and the recovery key file.
fn making(a: &Args, kdf: &dyn Kdf, say: &mut dyn FnMut(&str)) -> Result<Making, Failure> {
    let (_, size) = image_of(&a.image)?;
    keyed::volume_size(&a.image, size)?;
    if !a.keys.has_source() {
        return Ok(Making::Plain);
    }
    let new = keyed::new_volume((&a.volume, volume_id(&a.volume)), size, &a.keys, kdf, say)?;
    Ok(Making::Sealed(new))
}

/// `put` of `made` in the bucket: the bucket made where it is not there,
/// then the volume. A failure to reach the store (`store`, the keys) or to
/// make the bucket says what the run left: an encrypted volume's
/// recovery key file, as `keyed::reserve`'s failures do.
async fn put_in(a: &Args, made: &Making, store: Result<S3, String>) -> Result<Put, Failure> {
    let left = |e: String| {
        let kept = match made {
            Making::Plain => String::new(),
            Making::Sealed(new) => format!(".{}", new.kept()),
        };
        Failure::from(format!("{e}{kept}"))
    };
    let store = store.map_err(left)?;
    store
        .ensure_bucket()
        .await
        .map_err(|e| left(format!("bucket: {e}")))?;
    put_made(store, a, made).await
}

/// `put` of `made` on any store.
async fn put_made<S: ObjectStore + Clone + 'static>(
    store: S,
    a: &Args,
    made: &Making,
) -> Result<Put, Failure> {
    let vol = volume_id(&a.volume);
    match made {
        Making::Plain => {
            let (_, size) = image_of(&a.image)?;
            keyed::volume_size(&a.image, size)?;
            keyed::reserve_plain(&store, &a.volume, vol, size).await?;
            let refs = Volume::plain(vol).refs(store.clone());
            Ok(put_image(store, refs, vol, &a.image, &a.holes, &a.snapshot).await?)
        }
        Making::Sealed(new) => {
            put_sealed_image(store, &a.volume, new, &a.image, &a.holes, &a.snapshot).await
        }
    }
}

/// The volume's content written: every block of the image that is not
/// all zeros, then the holes, a commit and the snapshot.
async fn fill<S: ObjectStore + Clone + 'static>(
    mut eng: Engine<S, Arc<ObjectRefStore<S>>>,
    mut f: std::fs::File,
    size: u64,
    image: &str,
    holes: &[(u64, u64)],
    snapshot: &str,
) -> Result<Put, String> {
    let mut buf = vec![0u8; 1 << 20];
    let (mut at, mut written, mut since) = (0u64, 0u64, 0u64);
    while at < size {
        let n = (size - at).min(buf.len() as u64) as usize;
        f.read_exact(&mut buf[..n])
            .map_err(|e| format!("{image}: {e}"))?;
        for (o, l) in runs(&buf[..n]) {
            eng.write(at + o as u64, &buf[o..o + l])
                .map_err(|e| format!("write at {}: {e}", at + o as u64))?;
            written += l as u64;
            since += l as u64;
        }
        if since >= COMMIT_EVERY {
            eng.commit(CommitKind::Import)
                .await
                .map_err(|e| format!("commit: {e}"))?;
            since = 0;
        }
        at += n as u64;
    }
    for &(o, l) in holes {
        eng.write_zeroes(o, l)
            .map_err(|e| format!("hole {o}:{l}: {e}"))?;
    }
    let head = eng
        .commit(CommitKind::Import)
        .await
        .map_err(|e| format!("commit: {e}"))?;
    let (_, snapshot) = eng
        .snapshot_create(snapshot)
        .await
        .map_err(|e| format!("snapshot {snapshot}: {e}"))?;
    Ok(Put {
        size,
        written,
        head,
        snapshot,
    })
}

async fn put(a: &Args) -> Result<(), Failure> {
    let made = making(a, &skyzfs_crypt::Argon2id, &mut |line| {
        eprintln!("skyzfs-nodeb: {line}")
    })?;
    let vol = volume_id(&a.volume);
    let p = put_in(a, &made, s3(a).await).await?;
    println!("volume\t{}\t{vol}\t{}", a.volume, p.size);
    println!("written\t{}", p.written);
    println!("holes\t{}", a.holes.len());
    println!("head\t{}", hex(&p.head));
    println!("snapshot\tsnap/{}\t{}", a.snapshot, hex(&p.snapshot));
    Ok(())
}

async fn list(a: &Args) -> Result<(), Failure> {
    let Opened { refs, vol, .. } = open(a).await?;
    let all = refs.list(vol.id).await.map_err(|e| format!("refs: {e}"))?;
    for (name, v) in all {
        println!("{name}\t{}\t{}", hex(&v.commit), v.generation);
    }
    Ok(())
}

/// The cut's row among the refs object's meta rows (`skyzfs-upload`'s
/// `ROW_KEY`, row.rs): version u16, the cut state's name 16 bytes, the
/// cut's number and group u64, all little endian (version 1, 34 bytes),
/// and in version 2 (66 bytes, F1) the hash of the commit whose head swap
/// wrote the row after them; version 3 (82 bytes, a `cache` volume's head
/// swap, the commit parent check) is version 2 and then the pending cut's
/// 16-byte token.
const ROW_KEY: &str = "skyzfs/cut";
const ROW_LEN_V1: usize = 34;
const ROW_LEN_V2: usize = 66;
const ROW_LEN_V3: usize = 82;

/// A row node B can read: its cut, its commit where it has one (versions
/// 2 and 3), and its token where it has one (version 3, which always has
/// a commit too).
#[derive(Debug, Clone, PartialEq, Eq)]
struct RowCut {
    state: [u8; 16],
    number: u64,
    group: u64,
    commit: Option<[u8; 32]>,
    token: Option<[u8; 16]>,
}

/// A row's bytes -> its cut, for versions 1, 2 and 3; None for anything
/// else (the version first: a version whose length is another's is not
/// read).
fn decode_row(b: &[u8]) -> Option<RowCut> {
    let (v2, v3) = match (b.len(), b.get(..2)) {
        (ROW_LEN_V1, Some([1, 0])) => (false, false),
        (ROW_LEN_V2, Some([2, 0])) => (true, false),
        (ROW_LEN_V3, Some([3, 0])) => (true, true),
        _ => return None,
    };
    let mut state = [0u8; 16];
    let mut n = [0u8; 8];
    let mut g = [0u8; 8];
    state.copy_from_slice(&b[2..18]);
    n.copy_from_slice(&b[18..26]);
    g.copy_from_slice(&b[26..34]);
    let commit = v2.then(|| {
        let mut c = [0u8; 32];
        c.copy_from_slice(&b[34..66]);
        c
    });
    let token = v3.then(|| {
        let mut t = [0u8; 16];
        t.copy_from_slice(&b[66..82]);
        t
    });
    Some(RowCut {
        state,
        number: u64::from_le_bytes(n),
        group: u64::from_le_bytes(g),
        commit,
        token,
    })
}

/// A cut's row -> its bytes: version 3 with a commit and a token, 2 with
/// a commit alone, 1 with neither. A token without a commit has no
/// version; `row_spec` makes none.
fn encode_row(c: &RowCut) -> Vec<u8> {
    let version: u16 = match (c.commit, c.token) {
        (Some(_), Some(_)) => 3,
        (Some(_), None) => 2,
        (None, _) => 1,
    };
    let mut b = version.to_le_bytes().to_vec();
    b.extend_from_slice(&c.state);
    b.extend_from_slice(&c.number.to_le_bytes());
    b.extend_from_slice(&c.group.to_le_bytes());
    if let Some(h) = c.commit {
        b.extend_from_slice(&h);
        if let Some(t) = c.token {
            b.extend_from_slice(&t);
        }
    }
    b
}

/// `row`'s lines for the row: `row STATE NUMBER GROUP` for any version
/// (`row none`, `row unreadable HEX`), then `row_commit HEX` for a row of
/// version 2 or 3 and `row_commit none` for any other, then `row_token
/// HEX` for a row of version 3 and `row_token none` for any other.
fn row_line(bytes: Option<&[u8]>) -> String {
    let Some(b) = bytes else {
        return "row\tnone\nrow_commit\tnone\nrow_token\tnone".to_string();
    };
    match decode_row(b) {
        Some(c) => format!(
            "row\t{}\t{}\t{}\nrow_commit\t{}\nrow_token\t{}",
            hex(&c.state),
            c.number,
            c.group,
            c.commit.map_or("none".to_string(), |h| hex(&h)),
            c.token.map_or("none".to_string(), |t| hex(&t))
        ),
        None => format!(
            "row\tunreadable\t{}\nrow_commit\tnone\nrow_token\tnone",
            hex(b)
        ),
    }
}

/// A row as `--row` and `--expect-row` name it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum RowSpec {
    /// `none`: no row.
    Absent,
    /// `hex:BYTES`: these bytes, whatever they hold.
    Bytes(Vec<u8>),
    /// `STATE:NUMBER:GROUP`: as `--row`, version 2 with the commit head
    /// holds when node B reads it; as `--expect-row`, a row of any of
    /// the three versions with this cut.
    Cut([u8; 16], u64, u64),
    /// `STATE:NUMBER:GROUP:COMMIT`: version 2 with this commit;
    /// `STATE:NUMBER:GROUP:COMMIT:TOKEN`: version 3 with this commit and
    /// token.
    WithCommit(RowCut),
    /// `v1:STATE:NUMBER:GROUP`: version 1, which names no commit.
    V1(RowCut),
}

fn row_spec(v: &str) -> Result<RowSpec, String> {
    if v == "none" {
        return Ok(RowSpec::Absent);
    }
    if let Some(h) = v.strip_prefix("hex:") {
        return unhex(h).map(RowSpec::Bytes);
    }
    let (v1, rest) = match v.strip_prefix("v1:") {
        Some(r) => (true, r),
        None => (false, v),
    };
    let f: Vec<&str> = rest.split(':').collect();
    let (state, n, g, commit, token) = match f[..] {
        [s, n, g] => (s, n, g, None, None),
        [s, n, g, c] if !v1 => (s, n, g, Some(c), None),
        [s, n, g, c, t] if !v1 => (s, n, g, Some(c), Some(t)),
        _ => {
            return Err(format!(
                "--row {v}: expected [v1:]STATE:NUMBER:GROUP, STATE:NUMBER:GROUP:COMMIT[:TOKEN], none or hex:BYTES"
            ))
        }
    };
    let state: [u8; 16] = unhex(state)?
        .try_into()
        .map_err(|_| format!("--row {v}: the state is 16 bytes"))?;
    let (number, group) = (number("--row's number", n)?, number("--row's group", g)?);
    let commit = commit
        .map(|c| {
            unhex(c)?
                .try_into()
                .map_err(|_| format!("--row {v}: the commit is 32 bytes"))
        })
        .transpose()?;
    let token = token
        .map(|t| {
            unhex(t)?
                .try_into()
                .map_err(|_| format!("--row {v}: the token is 16 bytes"))
        })
        .transpose()?;
    let cut = RowCut {
        state,
        number,
        group,
        commit,
        token,
    };
    Ok(match (v1, commit) {
        (true, _) => RowSpec::V1(cut),
        (false, Some(_)) => RowSpec::WithCommit(cut),
        (false, None) => RowSpec::Cut(state, number, group),
    })
}

/// `--row`'s spec -> the bytes to put (None: delete the row), head
/// being the commit head holds, for `STATE:NUMBER:GROUP`.
fn row_value(spec: &RowSpec, head: Option<[u8; 32]>) -> Result<Option<Vec<u8>>, String> {
    Ok(match spec {
        RowSpec::Absent => None,
        RowSpec::Bytes(b) => Some(b.clone()),
        RowSpec::WithCommit(c) | RowSpec::V1(c) => Some(encode_row(c)),
        RowSpec::Cut(state, number, group) => Some(encode_row(&RowCut {
            state: *state,
            number: *number,
            group: *group,
            commit: Some(
                head.ok_or("--row STATE:NUMBER:GROUP names head's commit, and there is no head")?,
            ),
            token: None,
        })),
    })
}

/// Does the row now (its bytes, None for no row) hold as `--expect-row`
/// names it?
fn row_holds(spec: &RowSpec, now: Option<&[u8]>) -> bool {
    match (spec, now) {
        (RowSpec::Absent, now) => now.is_none(),
        (_, None) => false,
        (RowSpec::Bytes(b), Some(n)) => b.as_slice() == n,
        (RowSpec::WithCommit(c) | RowSpec::V1(c), Some(n)) => encode_row(c) == n,
        (RowSpec::Cut(s, num, g), Some(n)) => {
            decode_row(n).is_some_and(|c| (c.state, c.number, c.group) == (*s, *num, *g))
        }
    }
}

/// `--expect-row` against the row as node B reads it now -> the row's
/// bytes (None for no row) where it holds, for the guard of the write
/// (the same transaction as the write holds the row at these bytes, so a
/// row that moves after this read still stops the write); None where it
/// does not hold now.
async fn expected_row<S: ObjectStore + Clone + 'static>(
    refs: &ObjectRefStore<S>,
    vol: &Volume,
    spec: &RowSpec,
) -> Result<Option<Option<Vec<u8>>>, String> {
    agree(refs, vol)?;
    let now = refs
        .meta_get(vol.id, ROW_KEY)
        .await
        .map_err(|e| format!("meta {ROW_KEY}: {e}"))?;
    Ok(row_holds(spec, now.as_deref()).then_some(now))
}

/// A snapshot's row among the refs object's meta rows (`skyzfs-upload`'s
/// `SNAP_ROW_PREFIX` and `SNAP_ROW_LEN`), version 1, 118 bytes, little
/// endian: version u16, the cut state's name 16 bytes, the cut's number
/// and group u64, the commit 32 bytes, the snapshot's id (a ULID, big
/// endian) 16 bytes, the ZFS manifest's length u32 and its BLAKE3 hash
/// 32 bytes. Decoded here so that the rig does not read the row with
/// the code that wrote it.
const SNAP_ROW_PREFIX: &str = "skyzfs/snap/";
const SNAP_ROW_LEN: usize = 118;

/// What a snapshot's row of version 1 holds.
#[derive(Debug, PartialEq, Eq)]
struct SnapRowRead {
    snap: ulid::Ulid,
    manifest_len: u32,
    manifest_hash: [u8; 32],
}

/// -> the line, and what the manifest is checked against when the row reads.
fn snap_row_line(bytes: Option<&[u8]>) -> (String, Option<SnapRowRead>) {
    let Some(b) = bytes else {
        return ("snaprow\tnone".to_string(), None);
    };
    if b.len() != SNAP_ROW_LEN || b[..2] != 1u16.to_le_bytes() {
        return (format!("snaprow\tunreadable\t{}", hex(b)), None);
    }
    let u64_at = |at: usize| {
        let mut w = [0u8; 8];
        w.copy_from_slice(&b[at..at + 8]);
        u64::from_le_bytes(w)
    };
    let mut id = [0u8; 16];
    id.copy_from_slice(&b[66..82]);
    let mut len = [0u8; 4];
    len.copy_from_slice(&b[82..86]);
    let mut manifest_hash = [0u8; 32];
    manifest_hash.copy_from_slice(&b[86..118]);
    let r = SnapRowRead {
        snap: ulid::Ulid::from_bytes(id),
        manifest_len: u32::from_le_bytes(len),
        manifest_hash,
    };
    let line = format!(
        "snaprow\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
        hex(&b[2..18]),
        u64_at(18),
        u64_at(26),
        hex(&b[34..66]),
        r.snap,
        r.manifest_len,
        hex(&r.manifest_hash)
    );
    (line, Some(r))
}

/// The line for the manifest object's bytes, as checked against the row.
fn manifest_line(bytes: &[u8], row: &SnapRowRead) -> String {
    let h = blake3::hash(bytes);
    let same =
        bytes.len() as u64 == u64::from(row.manifest_len) && *h.as_bytes() == row.manifest_hash;
    format!(
        "manifest\t{}\t{}\t{}",
        bytes.len(),
        h.to_hex(),
        if same { "matches" } else { "differs" }
    )
}

async fn snap_row(a: &Args) -> Result<(), Failure> {
    let Opened { store, refs, vol } = open(a).await?;
    for line in snap_row_lines(&store, &refs, &vol, &a.snapshot, &a.out).await? {
        println!("{line}");
    }
    Ok(())
}

/// snap-row's lines for snapshot `snapshot` of `vol`, on any store: the
/// ref `snap/T`, the row `skyzfs/snap/T`, and, where `out` names a file
/// and the row reads, the manifest object the row names (written to
/// `out`). The keys are built here and not with the uploader's code; a
/// test reads the uploader's own keys with it (the review of #139, N2).
/// On an encrypted volume the manifest object is an `SZMN`, opened under
/// the volume's key before it is held to its row (M4.5f step f8): the
/// line and `out` are of the manifest it opens to; one that does not
/// open is `manifest unreadable STORED_LEN`, with why on stderr, and
/// nothing is written to `out`.
async fn snap_row_lines<S: ObjectStore>(
    store: &S,
    refs: &ObjectRefStore<S>,
    vol: &Volume,
    snapshot: &str,
    out: &str,
) -> Result<Vec<String>, String> {
    let (volume, vol) = (vol, vol.id);
    let mut lines = Vec::new();
    let name = format!("snap/{snapshot}");
    match refs
        .get(vol, &name)
        .await
        .map_err(|e| format!("refs: {e}"))?
    {
        Some(v) => lines.push(format!("ref\t{}\t{}", hex(&v.commit), v.generation)),
        None => lines.push("ref\tnone".to_string()),
    }
    let key = format!("{SNAP_ROW_PREFIX}{snapshot}");
    let b = refs
        .meta_get(vol, &key)
        .await
        .map_err(|e| format!("meta {key}: {e}"))?;
    let (line, read) = snap_row_line(b.as_deref());
    lines.push(line);
    let (Some(r), false) = (read, out.is_empty()) else {
        return Ok(lines);
    };
    let mkey = format!(
        "{}skyzfs/manifest/{}",
        skynbd_engine::keys::volume_prefix(vol),
        r.snap
    );
    match store.get(&mkey, None).await {
        Ok(stored) => match manifest_of(&stored, volume) {
            Ok(bytes) => {
                std::fs::write(out, &bytes).map_err(|e| format!("{out}: {e}"))?;
                lines.push(manifest_line(&bytes, &r));
            }
            Err(why) => {
                eprintln!("skyzfs-nodeb: {mkey}: {why}");
                lines.push(format!("manifest\tunreadable\t{}", stored.len()));
            }
        },
        Err(skynbd_store::StoreError::NotFound(_)) => lines.push("manifest\tnone".to_string()),
        Err(e) => return Err(format!("{mkey}: {e}")),
    }
    Ok(lines)
}

/// The ZFS manifest a stored object holds: a plain volume's bytes as they
/// are; an encrypted volume's `SZMN` opened under its key for the volume,
/// with no look at the row (the caller holds the plaintext to it). Err
/// where it does not open.
fn manifest_of(stored: &[u8], vol: &Volume) -> Result<Vec<u8>, String> {
    let Some(key) = &vol.key else {
        return Ok(stored.to_vec());
    };
    if keyed::plant::planted(keyed::plant::Plant::ManifestAsStored) {
        return Ok(stored.to_vec());
    }
    if stored.get(..4) != Some(&skynbd_format::magic::ZFS_MANIFEST[..]) {
        return Err("not a sealed ZFS manifest (SZMN)".to_string());
    }
    let (header, sealed) = stored.split_at(skynbd_format::FRAME_LEN.min(stored.len()));
    key.open_object(
        skyzfs_crypt::ObjectKind::ZfsManifest,
        &skynbd_format::crypt_id(vol.id),
        header,
        sealed,
    )
    .map_err(|e| format!("the sealed manifest does not open: {e}"))
}

async fn row(a: &Args) -> Result<(), Failure> {
    let Opened { refs, vol, .. } = open(a).await?;
    let vol = vol.id;
    match refs
        .get(vol, "head")
        .await
        .map_err(|e| format!("refs: {e}"))?
    {
        Some(v) => println!("head\t{}\t{}", hex(&v.commit), v.generation),
        None => println!("head\tnone"),
    }
    let b = refs
        .meta_get(vol, ROW_KEY)
        .await
        .map_err(|e| format!("meta {ROW_KEY}: {e}"))?;
    println!("{}", row_line(b.as_deref()));
    match refs
        .lease_get(vol)
        .await
        .map_err(|e| format!("lease: {e}"))?
    {
        Some(l) => println!("lease\t{}\t{}\t{}", l.holder, l.epoch, l.expires_at_ms),
        None => println!("lease\tnone"),
    }
    Ok(())
}

fn number(name: &str, v: &str) -> Result<u64, String> {
    v.parse().map_err(|_| format!("{name} {v}: not a number"))
}

/// A commit's name on the command line: 64 hex digits.
fn commit_hash(name: &str, v: &str) -> Result<[u8; 32], String> {
    if v.len() != 64 {
        return Err(format!("{name} {v}: not 64 hex digits"));
    }
    unhex(v)
        .map_err(|e| format!("{name} {e}"))?
        .try_into()
        .map_err(|_| format!("{name} {v}: not 64 hex digits"))
}

fn unhex(h: &str) -> Result<Vec<u8>, String> {
    if !h.len().is_multiple_of(2) || !h.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("{h}: not hex"));
    }
    (0..h.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&h[i..i + 2], 16).map_err(|e| format!("{h}: {e}")))
        .collect()
}

/// `bucket`: it opens no volume, so the choice of how the volume is read
/// is taken and nothing of it is read.
async fn bucket(a: &Args) -> Result<(), Failure> {
    let store = s3(a).await?;
    store
        .ensure_bucket()
        .await
        .map_err(|e| format!("bucket: {e}"))?;
    println!("bucket\t{}", a.bucket);
    Ok(())
}

async fn lease(a: &Args) -> Result<u8, Failure> {
    let ttl = number("--ttl-s", &a.ttl_s)?;
    let Opened { refs, vol, .. } = open(a).await?;
    let got = lease_on(&refs, &vol, &a.holder, ttl.saturating_mul(1000)).await?;
    let (word, l, code) = match got {
        LeaseOutcome::Acquired(l) => ("acquired", l, 0),
        LeaseOutcome::Held(l) => ("held", l, 5),
    };
    println!(
        "lease\t{word}\t{}\t{}\t{}",
        l.holder, l.epoch, l.expires_at_ms
    );
    Ok(code)
}

/// `lease` on a volume's refs: its store agreeing with the volume
/// before the first request.
async fn lease_on<R: RefStore + ?Sized>(
    refs: &R,
    vol: &Volume,
    holder: &str,
    ttl_ms: u64,
) -> Result<LeaseOutcome, String> {
    agree(refs, vol)?;
    refs.lease_acquire(vol.id, holder, ttl_ms)
        .await
        .map_err(|e| format!("lease: {e}"))
}

async fn release(a: &Args) -> Result<(), Failure> {
    let Opened { refs, vol, .. } = open(a).await?;
    release_on(&*refs, &vol, &a.holder).await?;
    println!("released\t{}", a.holder);
    Ok(())
}

/// `release` on a volume's refs: its store agreeing with the volume
/// before the first request.
async fn release_on<R: RefStore + ?Sized>(
    refs: &R,
    vol: &Volume,
    holder: &str,
) -> Result<(), String> {
    agree(refs, vol)?;
    refs.lease_release(vol.id, holder)
        .await
        .map_err(|e| format!("release: {e}"))
}

async fn move_head(a: &Args) -> Result<u8, Failure> {
    let at = number("--at", &a.at)?;
    if !at.is_multiple_of(BLOCK as u64) {
        return Err(format!("--at {at}: not a multiple of {BLOCK}").into());
    }
    let group = match a.group.as_str() {
        "none" => None,
        g => Some(number("--group", g)?),
    };
    let row = move_head_row(&a.row)?;
    let commit = row
        .as_deref()
        .and_then(decode_row)
        .and_then(|c| c.commit)
        .map_or("none".to_string(), |h| hex(&h));
    let expect = a.expect_row.as_deref().map(row_spec).transpose()?;
    let Opened { store, refs, vol } = open(a).await?;
    let expect = match expect {
        None => None,
        Some(spec) => match expected_row(&refs, &vol, &spec).await? {
            Some(now) => Some(now),
            None => return Ok(report(None::<()>, |()| {})),
        },
    };
    let written = row.is_some();
    let moved = move_head_on(store, refs, &vol, at, group, expect, row).await?;
    Ok(report(moved, |head| {
        println!("head\t{}", hex(&head));
        if written {
            println!("row\tset\t{}\nrow_commit\t{commit}", a.row);
        }
    }))
}

/// move-head's `--row` -> the row's bytes to write with the commit, or
/// None for no `--row`. Only the forms whose bytes are known before the
/// commit: `v1:`, `hex:`, `STATE:NUMBER:GROUP:COMMIT` and
/// `STATE:NUMBER:GROUP:COMMIT:TOKEN`.
/// `STATE:NUMBER:GROUP` names the head being written, and `none` would
/// delete the row: both are refused.
fn move_head_row(r: &str) -> Result<Option<Vec<u8>>, String> {
    if r.is_empty() {
        return Ok(None);
    }
    match row_spec(r)? {
        spec @ (RowSpec::V1(_) | RowSpec::Bytes(_) | RowSpec::WithCommit(_)) => row_value(&spec, None),
        _ => Err(format!(
            "move-head --row {r}: only v1:, hex: and STATE:NUMBER:GROUP:COMMIT[:TOKEN], whose bytes are known \
             before the commit (STATE:NUMBER:GROUP would name the head being written, and none would \
             delete the row)"
        )),
    }
}

/// `Some(x)` -> print it and 0; `None` (the expected row did not hold)
/// -> `row moved` and 6.
fn report<T>(got: Option<T>, print: impl FnOnce(T)) -> u8 {
    match got {
        Some(x) => {
            print(x);
            0
        }
        None => {
            println!("row\tmoved");
            6
        }
    }
}

/// The meta op of move-head's commit: under EXPECT (the row's bytes,
/// `None` for no row), the row held and left as it is, or set to ROW;
/// with no guard, ROW put; neither, no op.
fn row_op(expect: Option<Option<Vec<u8>>>, row: Option<Vec<u8>>) -> Result<Option<RefOp>, String> {
    let key = ROW_KEY.to_string();
    Ok(match (expect, row) {
        (Some(expected), row) => {
            let value = row
                .or_else(|| expected.clone())
                .ok_or("--expect-row none: move-head keeps a row it can name, or writes --row")?;
            Some(RefOp::MetaCas {
                key,
                expected,
                value,
            })
        }
        (None, Some(value)) => Some(RefOp::MetaPut { key, value }),
        (None, None) => None,
    })
}

/// move-head on a volume's store and refs -> head's new commit, or None
/// where `expect` (the row's bytes, `Some(None)` for no row) did not hold.
/// `row`: the row's bytes to write in the same commit, or `None` to
/// leave the row as it is.
async fn move_head_on<S: ObjectStore + Clone + 'static>(
    store: S,
    refs: Arc<ObjectRefStore<S>>,
    vol: &Volume,
    at: u64,
    group: Option<u64>,
    expect: Option<Option<Vec<u8>>>,
    row: Option<Vec<u8>>,
) -> Result<Option<[u8; 32]>, String> {
    agree(&*refs, vol)?;
    // Only a guard turns a lost swap of head into "the row moved": an
    // unguarded --row also makes an op, and its lost swap is an error.
    let guarded = expect.is_some();
    let ops = row_op(expect, row)?;
    let mut eng = Engine::open(store, refs, vol.id, vol.engine_config())
        .await
        .map_err(|e| format!("open the volume: {e}"))?;
    eng.write(at, &[0x5a; BLOCK])
        .map_err(|e| format!("write at {at}: {e}"))?;
    eng.set_group(group);
    let done = match ops {
        Some(op) => eng.commit_with(CommitKind::Flush, vec![op]).await,
        None => eng.commit(CommitKind::Flush).await,
    };
    commit_outcome(done, guarded)
}

/// What move-head's commit came to: head's new commit; None where the
/// guard did not hold (the row moved, or head with it); an error for
/// any other failure, a lost swap of head without a guard included.
fn commit_outcome(
    done: Result<[u8; 32], EngineError>,
    guarded: bool,
) -> Result<Option<[u8; 32]>, String> {
    match done {
        Ok(head) => Ok(Some(head)),
        // The row, or head with it (a daemon's commit moves both): what
        // the caller read is gone.
        Err(EngineError::OpConflict { .. }) => Ok(None),
        Err(EngineError::Conflict) if guarded => Ok(None),
        Err(e) => Err(format!("commit: {e}")),
    }
}

async fn set_row(a: &Args) -> Result<u8, Failure> {
    let spec = row_spec(&a.row)?;
    let expect = a.expect_row.as_deref().map(row_spec).transpose()?;
    let Opened { refs, vol, .. } = open(a).await?;
    agree(&*refs, &vol)?;
    let head = match spec {
        RowSpec::Cut(..) => refs
            .get(vol.id, "head")
            .await
            .map_err(|e| format!("refs: {e}"))?
            .map(|v| v.commit),
        _ => None,
    };
    let bytes = row_value(&spec, head)?;
    let expect = match expect {
        None => None,
        Some(spec) => match expected_row(&refs, &vol, &spec).await? {
            Some(now) => Some(now),
            None => return Ok(report(None::<()>, |()| {})),
        },
    };
    let commit = bytes
        .as_deref()
        .and_then(decode_row)
        .and_then(|c| c.commit)
        .map_or("none".to_string(), |h| hex(&h));
    let set = set_row_on(&refs, &vol, bytes, expect).await?;
    Ok(report(set.then_some(()), |()| {
        println!("row\tset\t{}\nrow_commit\t{commit}", a.row)
    }))
}

/// set-row on a volume's refs -> whether it was set (false where
/// `expect`, the row's bytes or `Some(None)` for no row, did not hold).
async fn set_row_on<S: ObjectStore + Clone + 'static>(
    refs: &ObjectRefStore<S>,
    vol: &Volume,
    bytes: Option<Vec<u8>>,
    expect: Option<Option<Vec<u8>>>,
) -> Result<bool, String> {
    agree(refs, vol)?;
    let vol = vol.id;
    let key = ROW_KEY.to_string();
    let ops = match (bytes, expect) {
        (Some(value), None) => vec![RefOp::MetaPut { key, value }],
        (None, None) => vec![RefOp::MetaDelete { key }],
        (Some(value), Some(expected)) => vec![RefOp::MetaCas {
            key,
            expected,
            value,
        }],
        // The row held, then deleted, in one transaction.
        (None, Some(expected)) => vec![
            row_op(Some(expected), None)?.ok_or("a guard makes an op")?,
            RefOp::MetaDelete {
                key: ROW_KEY.to_string(),
            },
        ],
    };
    match refs
        .transact(vol, ops)
        .await
        .map_err(|e| format!("set the row: {e}"))?
    {
        TxnOutcome::Committed => Ok(true),
        TxnOutcome::Conflict { .. } => Ok(false),
    }
}

/// What `move-snap` did.
#[derive(Debug, PartialEq, Eq)]
enum SnapMove {
    /// `snap/T` moved from the first commit to the second.
    Moved([u8; 32], [u8; 32]),
    /// No such ref: `snap/T`, or the one named to move it to.
    Absent(String),
    /// `snap/T` changed between node B's read and its write.
    Raced,
}

/// What `rollback` did to head.
#[derive(Debug, Clone, PartialEq, Eq)]
enum RolledBack {
    /// Head now names the snapshot's commit.
    To([u8; 32]),
    /// No `snap/T`.
    Absent,
    /// Head changed between the engine's open and its swap.
    Raced,
}

async fn rollback(a: &Args) -> Result<u8, Failure> {
    let Opened { store, refs, vol } = open(a).await?;
    let done = rollback_on(store, refs, &vol, &a.snapshot).await?;
    let (line, code) = rollback_said(&a.snapshot, &done);
    println!("{line}");
    Ok(code)
}

/// `rollback`'s line and exit status: 0 rolled back (`head HEX`), 3 no
/// such snapshot, 6 head moved under it.
fn rollback_said(snapshot: &str, done: &RolledBack) -> (String, u8) {
    match done {
        RolledBack::To(head) => (format!("head\t{}", hex(head)), 0),
        RolledBack::Absent => (format!("snap\tnone\t{snapshot}"), 3),
        RolledBack::Raced => ("head\tmoved".to_string(), 6),
    }
}

/// `Engine::rollback` to `snap/<snapshot>` on a volume's store and refs:
/// head swapped to the snapshot's commit, the row and every other ref
/// left as they are.
async fn rollback_on<S: ObjectStore + Clone + 'static>(
    store: S,
    refs: Arc<ObjectRefStore<S>>,
    vol: &Volume,
    snapshot: &str,
) -> Result<RolledBack, String> {
    agree(&*refs, vol)?;
    let mut eng = Engine::open(store, refs, vol.id, vol.engine_config())
        .await
        .map_err(|e| format!("open the volume: {e}"))?;
    match eng.rollback(snapshot).await {
        Ok(head) => Ok(RolledBack::To(head)),
        Err(EngineError::SnapshotNotFound(_)) => Ok(RolledBack::Absent),
        Err(EngineError::Conflict) => Ok(RolledBack::Raced),
        Err(e) => Err(format!("rollback to snap/{snapshot}: {e}")),
    }
}

async fn move_snap(a: &Args) -> Result<u8, Failure> {
    let Opened { refs, vol, .. } = open(a).await?;
    let done = move_snap_on(&refs, &vol, &a.snapshot, &a.to).await?;
    let (line, code) = move_snap_said(&a.snapshot, &done);
    println!("{line}");
    Ok(code)
}

/// The line move-snap prints for what it did to `snap/<snapshot>`, and
/// its exit status: 0 moved (`snap moved T FROM TO`), 3 a ref absent,
/// 6 raced.
fn move_snap_said(snapshot: &str, done: &SnapMove) -> (String, u8) {
    match done {
        SnapMove::Moved(from, to) => (
            format!("snap\tmoved\t{snapshot}\t{}\t{}", hex(from), hex(to)),
            0,
        ),
        SnapMove::Absent(name) => (format!("snap\tnone\t{name}"), 3),
        SnapMove::Raced => ("snap\traced".to_string(), 6),
    }
}

/// move-snap on a volume's refs: `snap/<snapshot>` to the commit that
/// the ref `to` names, guarded by the value read. An error where `to`
/// names the commit `snap/<snapshot>` names already: nothing would move.
async fn move_snap_on<S: ObjectStore + Clone + 'static>(
    refs: &ObjectRefStore<S>,
    vol: &Volume,
    snapshot: &str,
    to: &str,
) -> Result<SnapMove, String> {
    agree(refs, vol)?;
    let vol = vol.id;
    let name = format!("snap/{snapshot}");
    let get = |n: String| async move {
        refs.get(vol, &n)
            .await
            .map_err(|e| format!("refs {n}: {e}"))
    };
    let Some(now) = get(name.clone()).await? else {
        return Ok(SnapMove::Absent(name));
    };
    let Some(target) = get(to.to_string()).await? else {
        return Ok(SnapMove::Absent(to.to_string()));
    };
    if target.commit == now.commit {
        return Err(format!("{to} names the commit {name} names already"));
    }
    let ops = vec![RefOp::CasRef {
        name,
        expected: Some(now),
        new_commit: Some(target.commit),
    }];
    match refs
        .transact(vol, ops)
        .await
        .map_err(|e| format!("move {snapshot}: {e}"))?
    {
        TxnOutcome::Committed => Ok(SnapMove::Moved(now.commit, target.commit)),
        TxnOutcome::Conflict { .. } => Ok(SnapMove::Raced),
    }
}

/// What `get` found.
#[derive(Debug, PartialEq, Eq)]
enum Got {
    /// No such ref.
    Absent,
    /// The ref's commit and the volume's size; the content is in the file.
    Read([u8; 32], u64),
    /// The ref is there and its content could not be read.
    Unreadable(String),
}

/// Is the engine's error about what the bucket holds (an object not
/// there, that does not decode, or is corrupt), and not about a store
/// that does not answer?
fn about_content(e: &EngineError) -> bool {
    matches!(
        e,
        EngineError::Store(
            skynbd_store::StoreError::NotFound(_) | skynbd_store::StoreError::BadRange { .. }
        ) | EngineError::Format(_)
            | EngineError::Corrupt(_)
    )
}

/// The exit code for what `get` found.
fn exit_code(g: &Got) -> u8 {
    match g {
        Got::Read(..) => 0,
        Got::Absent => 3,
        Got::Unreadable(_) => 4,
    }
}

/// Node B's read, on any store: the ref's content into `out`, under a
/// reader's pin (`pin.rs`). Err is the rig's own error: a store that
/// does not answer, the local file, or a pin that could not be taken or
/// kept.
async fn get_ref<S: ObjectStore + Clone + 'static>(
    store: S,
    refs: Refs<S>,
    vol: &Volume,
    reference: &str,
    out_path: &str,
) -> Result<Got, String> {
    get_ref_with(
        store,
        refs,
        vol,
        reference,
        out_path,
        &Reading::default(),
        &mut NoPause,
    )
    .await
}

/// [`get_ref`] with the pin's parameters and a pause at each stage. The
/// refs store agrees with the volume before the first request (D-T16).
async fn get_ref_with<S: ObjectStore + Clone + 'static, P: Pause>(
    store: S,
    refs: Refs<S>,
    vol: &Volume,
    reference: &str,
    out_path: &str,
    rd: &Reading,
    pause: &mut P,
) -> Result<Got, String> {
    agree(&*refs, vol)?;
    let (volume, vol) = (vol, vol.id);
    let row = pin::compare_row(reference);
    let what = format!("open {reference}");
    // The plant: the commit opened at the first lookup, before the pin,
    // and read whatever the pin then holds.
    let mut early = None;
    let mut found = None;
    for attempt in 0..pin::PIN_ATTEMPTS {
        let (rv, seen) = pin::lookup(&refs, vol, reference, &row).await?;
        let Some(rv) = rv else {
            return Ok(Got::Absent);
        };
        if rd
            .plants
            .has(skyzfs_upload::gc::GcPlants::READER_OPENS_BEFORE_PIN)
            && early.is_none()
        {
            match open_commit(store.clone(), Arc::clone(&refs), volume, rv.commit, &what).await? {
                Ok(eng) => early = Some(eng),
                Err(got) => return Ok(got),
            }
        }
        pause.at(Stage::LookedUp(attempt)).await;
        let Some(held) = pin::take(&store, &refs, vol, vec![rv.commit], &row, seen, rd).await?
        else {
            continue;
        };
        // The pin landed: the ref must still name what it holds.
        match pin::named(&refs, vol, reference).await {
            Ok(Some(now)) if now == rv.commit => {
                found = Some((rv.commit, held));
                break;
            }
            Ok(_) => held.release().await,
            Err(e) => {
                held.release().await;
                return Err(e);
            }
        }
    }
    let Some((commit, mut held)) = found else {
        return Err(format!(
            "{reference} moved at each of {} lookups: no pin taken, nothing read",
            pin::PIN_ATTEMPTS
        ));
    };
    pause.at(Stage::Pinned).await;
    let got = read_held(
        store, refs, volume, commit, &what, out_path, early, &mut held, pause,
    )
    .await;
    held.release().await;
    got
}

/// The commit `commit` opened by its hash: Ok(Err(got)) where the
/// bucket's content cannot be read.
async fn open_commit<S: ObjectStore + Clone + 'static>(
    store: S,
    refs: Refs<S>,
    vol: &Volume,
    commit: [u8; 32],
    what: &str,
) -> Result<Result<Engine<S, Refs<S>>, Got>, String> {
    match Engine::open_at_commit(store, refs, vol.id, commit, vol.engine_config()).await {
        Ok(e) => Ok(Ok(e)),
        Err(e) if about_content(&e) => Ok(Err(Got::Unreadable(format!("{what}: {e}")))),
        Err(e) => Err(format!("{what}: {e}")),
    }
}

/// The read under `held`: the commit opened after the pin (or the
/// engine `early` opened before it, the plant), its content into
/// `out_path`, with the pin checked before the open, before each chunk
/// and after the last.
#[allow(clippy::too_many_arguments)]
async fn read_held<S: ObjectStore + Clone + 'static, P: Pause>(
    store: S,
    refs: Refs<S>,
    vol: &Volume,
    commit: [u8; 32],
    what: &str,
    out_path: &str,
    early: Option<Engine<S, Refs<S>>>,
    held: &mut Held<S>,
    pause: &mut P,
) -> Result<Got, String> {
    held.check().await?;
    let eng = match early {
        Some(eng) => eng,
        None => match open_commit(store, refs, vol, commit, what).await? {
            Ok(eng) => eng,
            Err(got) => return Ok(got),
        },
    };
    let size = eng.size();
    Ok(match write_image(&eng, out_path, held, pause).await? {
        None => Got::Read(commit, size),
        Some(why) => Got::Unreadable(why),
    })
}

/// `get --commit` on any store (M4.T0a): the content of the commit
/// named `commit` into `out`, read by its hash and not through a ref,
/// under a reader's pin while it is head (`pin.rs`). Absent where the
/// commit object is not under the volume's prefix.
async fn get_commit<S: ObjectStore + Clone + 'static>(
    store: S,
    refs: Refs<S>,
    vol: &Volume,
    commit: [u8; 32],
    out_path: &str,
) -> Result<Got, String> {
    get_commit_with(
        store,
        refs,
        vol,
        commit,
        out_path,
        &Reading::default(),
        &mut NoPause,
    )
    .await
}

/// [`get_commit`] with the pin's parameters and a pause at each stage.
/// The refs store agrees with the volume before the first request
/// (D-T16).
async fn get_commit_with<S: ObjectStore + Clone + 'static, P: Pause>(
    store: S,
    refs: Refs<S>,
    vol: &Volume,
    commit: [u8; 32],
    out_path: &str,
    rd: &Reading,
    pause: &mut P,
) -> Result<Got, String> {
    agree(&*refs, vol)?;
    let (volume, vol) = (vol, vol.id);
    // The volume's own prefix, where every commit the volume made is
    // (a clone's base commit is under its base's, and reads as absent).
    let key = skynbd_engine::keys::commit(vol, &commit);
    if !store
        .exists(&key)
        .await
        .map_err(|e| format!("exists {key}: {e}"))?
    {
        return Ok(Got::Absent);
    }
    let what = format!("open commit {}", hex(&commit));
    let mut held = pin::pin_head(&store, &refs, vol, commit, None, rd, pause).await?;
    if !held.pinned() {
        eprintln!("{}", pin::unpinned_note(&commit));
    }
    pause.at(Stage::Pinned).await;
    let got = read_held(
        store, refs, volume, commit, &what, out_path, None, &mut held, pause,
    )
    .await;
    held.release().await;
    got
}

/// The engine's content into `out_path`, a file of the volume's size,
/// sparse where the content is zeros: None, or why the bucket's content
/// could not be read. Err is the rig's own error, a pin that ran out
/// among them: `held` is checked before each chunk and after the last.
async fn write_image<S: ObjectStore + Clone + 'static, P: Pause>(
    eng: &Engine<S, Refs<S>>,
    out_path: &str,
    held: &mut Held<S>,
    pause: &mut P,
) -> Result<Option<String>, String> {
    let size = eng.size();
    let mut out = std::fs::File::create(out_path).map_err(|e| format!("{out_path}: {e}"))?;
    out.set_len(size).map_err(|e| format!("{out_path}: {e}"))?;
    let mut at = 0u64;
    while at < size {
        pause.at(Stage::Chunk(at)).await;
        held.check().await?;
        let n = (size - at).min(READ_CHUNK);
        let b = match eng.read(at, n).await {
            Ok(b) => b,
            Err(e) if about_content(&e) => return Ok(Some(format!("read at {at}: {e}"))),
            Err(e) => return Err(format!("read at {at}: {e}")),
        };
        if b.len() as u64 != n {
            return Ok(Some(format!("read at {at}: {} bytes, not {n}", b.len())));
        }
        if b.iter().any(|&x| x != 0) {
            out.seek(SeekFrom::Start(at))
                .map_err(|e| format!("{out_path}: {e}"))?;
            out.write_all(&b).map_err(|e| format!("{out_path}: {e}"))?;
        }
        at += n;
    }
    held.check().await?;
    out.sync_all().map_err(|e| format!("{out_path}: {e}"))?;
    Ok(None)
}

/// `get --commit`'s line on stdout, if any, and its exit code.
fn get_commit_said(commit: &[u8; 32], g: &Got) -> (Option<String>, u8) {
    let line = match g {
        Got::Read(c, size) => Some(format!("read\tcommit\t{}\t{size}", hex(c))),
        Got::Absent => Some(format!("commit\tnone\t{}", hex(commit))),
        Got::Unreadable(_) => None,
    };
    (line, exit_code(g))
}

/// -> the exit code.
async fn get(a: &Args) -> Result<u8, Failure> {
    let Opened { store, refs, vol } = open(a).await?;
    if let Some(c) = a.commit {
        let g = get_commit(store, refs, &vol, c, &a.out).await?;
        if let Got::Unreadable(e) = &g {
            eprintln!(
                "skyzfs-nodeb: commit {} of volume {}: {e}",
                hex(&c),
                a.volume
            );
        }
        let (line, code) = get_commit_said(&c, &g);
        if let Some(line) = line {
            println!("{line}");
        }
        return Ok(code);
    }
    let g = get_ref(store, refs, &vol, &a.reference, &a.out).await?;
    match &g {
        Got::Absent => eprintln!(
            "skyzfs-nodeb: volume {} has no ref {}",
            a.volume, a.reference
        ),
        Got::Unreadable(e) => {
            eprintln!("skyzfs-nodeb: {} of volume {}: {e}", a.reference, a.volume)
        }
        Got::Read(c, size) => println!("read\t{}\t{}\t{size}", a.reference, hex(c)),
    }
    Ok(exit_code(&g))
}

/// The most commits `log` reads: a course makes tens.
const LOG_LIMIT: usize = 10_000;

/// One commit of `log`: its name, its parent, its group, its epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Logged {
    commit: [u8; 32],
    parent: Option<[u8; 32]>,
    group: Option<u64>,
    epoch: u64,
}

/// `log`'s line for a commit.
fn logged_line(c: &Logged) -> String {
    let parent = c.parent.map_or("none".to_string(), |p| hex(&p));
    let group = c.group.map_or("none".to_string(), |g| g.to_string());
    format!("commit\t{}\t{parent}\t{group}\t{}", hex(&c.commit), c.epoch)
}

/// What `log` read: head and its ancestors, from head down, and why it
/// stopped short where it did (a commit it could not read), or None.
#[derive(Debug, PartialEq, Eq)]
struct Log {
    commits: Vec<Logged>,
    unreadable: Option<String>,
}

/// `log` on any store.
async fn log_on<S: ObjectStore + Clone + 'static>(
    store: &S,
    refs: &ObjectRefStore<S>,
    vol: VolumeId,
) -> Result<Log, String> {
    let head = refs
        .get(vol, "head")
        .await
        .map_err(|e| format!("refs: {e}"))?
        .map(|v| v.commit);
    log_from(store, vol, head).await
}

/// `log --from` (M4.T0a): the commit `from` and its ancestors, read
/// and checked as `log` reads head's, whatever ref names them or none.
async fn log_from<S: ObjectStore>(
    store: &S,
    vol: VolumeId,
    from: Option<[u8; 32]>,
) -> Result<Log, String> {
    use skynbd_format::{Codec, Commit};
    let mut commits = Vec::new();
    let mut next = from;
    while let Some(hash) = next {
        if commits.len() >= LOG_LIMIT {
            return Err(format!("more than {LOG_LIMIT} commits in the log"));
        }
        let key = skynbd_engine::keys::commit(vol, &hash);
        let bytes = match store.get(&key, None).await {
            Ok(b) => b,
            Err(skynbd_store::StoreError::NotFound(_)) => {
                return Ok(Log {
                    commits,
                    unreadable: Some(format!("the commit {} is not there", hex(&hash))),
                })
            }
            Err(e) => return Err(format!("get {key}: {e}")),
        };
        if blake3::hash(&bytes).as_bytes() != &hash {
            return Ok(Log {
                commits,
                unreadable: Some(format!(
                    "the commit {} holds bytes of another hash",
                    hex(&hash)
                )),
            });
        }
        let c = match Commit::decode(&bytes) {
            Ok(c) => c,
            Err(e) => {
                return Ok(Log {
                    commits,
                    unreadable: Some(format!("the commit {} does not decode: {e}", hex(&hash))),
                })
            }
        };
        commits.push(Logged {
            commit: hash,
            parent: c.parent,
            group: c.group,
            epoch: c.epoch,
        });
        next = c.parent;
    }
    Ok(Log {
        commits,
        unreadable: None,
    })
}

/// `log`'s read: from head, or from `from` (`--from`).
async fn log_of<S: ObjectStore + Clone + 'static>(
    store: &S,
    refs: &ObjectRefStore<S>,
    vol: VolumeId,
    from: Option<[u8; 32]>,
) -> Result<Log, String> {
    match from {
        None => log_on(store, refs, vol).await,
        Some(from) => log_from(store, vol, Some(from)).await,
    }
}

/// `log`'s lines on stdout and its exit code.
fn log_said(got: &Log) -> (Vec<String>, u8) {
    let mut lines: Vec<String> = got.commits.iter().map(logged_line).collect();
    if got.commits.is_empty() && got.unreadable.is_none() {
        lines.push("commit\tnone".to_string());
    }
    (lines, if got.unreadable.is_none() { 0 } else { 4 })
}

async fn log(a: &Args) -> Result<u8, Failure> {
    let Opened { store, refs, vol } = open(a).await?;
    let got = log_of(&store, &refs, vol.id, a.from).await?;
    let (lines, code) = log_said(&got);
    for l in lines {
        println!("{l}");
    }
    if let Some(why) = &got.unreadable {
        eprintln!("skyzfs-nodeb: log of {}: {why}", a.volume);
    }
    Ok(code)
}

/// What `copy-ref` did.
#[derive(Debug, PartialEq, Eq)]
enum Copied {
    /// NAME2 now names this commit.
    Made([u8; 32]),
    /// REF is not there.
    Absent,
    /// NAME2 is there already (or came to be under the transaction).
    There,
}

/// `copy-ref` on any store's refs.
async fn copy_ref_on<S: ObjectStore + Clone + 'static>(
    refs: &ObjectRefStore<S>,
    vol: &Volume,
    from: &str,
    to: &str,
) -> Result<Copied, String> {
    agree(refs, vol)?;
    let vol = vol.id;
    if from == to {
        return Err(format!("copy-ref --ref {from} --to {to}: the same name"));
    }
    if refs
        .get(vol, to)
        .await
        .map_err(|e| format!("refs {to}: {e}"))?
        .is_some()
    {
        return Ok(Copied::There);
    }
    let Some(v) = refs
        .get(vol, from)
        .await
        .map_err(|e| format!("refs {from}: {e}"))?
    else {
        return Ok(Copied::Absent);
    };
    let ops = vec![RefOp::CasRef {
        name: to.to_string(),
        expected: None,
        new_commit: Some(v.commit),
    }];
    match refs
        .transact(vol, ops)
        .await
        .map_err(|e| format!("copy {from} to {to}: {e}"))?
    {
        TxnOutcome::Committed => Ok(Copied::Made(v.commit)),
        TxnOutcome::Conflict { .. } => Ok(Copied::There),
    }
}

/// `copy-ref`'s line and exit status.
fn copied_said(from: &str, to: &str, done: &Copied) -> (String, u8) {
    match done {
        Copied::Made(c) => (format!("ref\tcopied\t{from}\t{to}\t{}", hex(c)), 0),
        Copied::Absent => (format!("ref\tnone\t{from}"), 3),
        Copied::There => (format!("ref\tthere\t{to}"), 6),
    }
}

async fn copy_ref(a: &Args) -> Result<u8, Failure> {
    let Opened { refs, vol, .. } = open(a).await?;
    let done = copy_ref_on(&refs, &vol, &a.reference, &a.to).await?;
    let (line, code) = copied_said(&a.reference, &a.to, &done);
    println!("{line}");
    Ok(code)
}

/// `pins`' lines for `name` of `vol`, on any store's refs.
async fn pins_lines<S: ObjectStore + Clone + 'static>(
    refs: &ObjectRefStore<S>,
    vol: VolumeId,
    name: &str,
) -> Result<Vec<String>, String> {
    let mut holders = refs
        .pins(vol, name)
        .await
        .map_err(|e| format!("pins of {name}: {e}"))?;
    holders.sort();
    if holders.is_empty() {
        return Ok(vec!["pin\tnone".to_string()]);
    }
    Ok(holders.iter().map(|h| format!("pin\t{h}")).collect())
}

async fn pins(a: &Args) -> Result<(), Failure> {
    let Opened { refs, vol, .. } = open(a).await?;
    for line in pins_lines(&refs, vol.id, &a.reference).await? {
        println!("{line}");
    }
    Ok(())
}

/// `clone-of`'s lines for `vol`, on any store: its id, its superblock
/// and its clone base, each `none` where the object is not there. On an
/// encrypted volume (M4.5f step f8) the superblock is verified under the
/// volume's key (its MAC, no KDF) and the clone base opened sealed; a
/// clone shares its source's lineage, and so its key.
async fn clone_of_lines<S: ObjectStore>(store: &S, vol: &Volume) -> Result<Vec<String>, String> {
    use skynbd_format::{CloneBase, Codec, Superblock};
    let (volume, vol) = (vol, vol.id);
    let mut lines = vec![format!("volume\t{vol}")];
    let key = skynbd_engine::keys::superblock(vol, 0);
    match store.get(&key, None).await {
        Ok(b) => {
            let sb = match &volume.key {
                None => Superblock::decode(&b).map_err(|e| plain_refused(&key, &e))?,
                Some(k) => UnverifiedSuperblock::parse(&b)
                    .and_then(|parsed| parsed.verify(k, vol, None))
                    .map(|verified| verified.plain().clone())
                    .map_err(|e| format!("{key}: {e}"))?,
            };
            if sb.vol_id != vol {
                return Err(format!("{key} names volume {}, not {vol}", sb.vol_id));
            }
            lines.push(format!("superblock\t{}\t{}", sb.size, sb.shard_bytes));
        }
        Err(skynbd_store::StoreError::NotFound(_)) => lines.push("superblock\tnone".to_string()),
        Err(e) => return Err(format!("{key}: {e}")),
    }
    let key = skynbd_engine::keys::clone_base(vol);
    match store.get(&key, None).await {
        Ok(b) => {
            let cb = match &volume.key {
                None => CloneBase::decode(&b).map_err(|e| plain_refused(&key, &e))?,
                Some(k) => CloneBase::open_sealed(&b, k, vol).map_err(|e| format!("{key}: {e}"))?,
            };
            lines.push(format!(
                "clone_base\t{}\t{}",
                cb.base_vol,
                hex(&cb.base_commit)
            ));
        }
        Err(skynbd_store::StoreError::NotFound(_)) => lines.push("clone_base\tnone".to_string()),
        Err(e) => return Err(format!("{key}: {e}")),
    }
    Ok(lines)
}

/// The words of an object that a plain read refused: an encrypted
/// volume's, read with `--plain`, says so.
fn plain_refused(key: &str, e: &FormatError) -> String {
    match e {
        FormatError::SealedWherePlain { .. } => format!("{key}: {}", keyed::ENCRYPTED_WORDS),
        e => format!("{key}: {e}"),
    }
}

async fn clone_of(a: &Args) -> Result<(), Failure> {
    let Opened { store, vol, .. } = open(a).await?;
    for line in clone_of_lines(&store, &vol).await? {
        println!("{line}");
    }
    Ok(())
}

/// `put-manifest` on any store: `bytes` as the manifest object of
/// `snapshot`'s row, at the key snap-row reads -> its line and exit
/// status. On an encrypted volume (M4.5f step f8) the bytes are sealed
/// for the volume as the uploader seals a manifest (`SZMN`), so that
/// what `snap-row --out` wrote is put back as it was published; the
/// line names the plaintext.
async fn put_manifest_on<S: ObjectStore + Clone + 'static>(
    store: &S,
    refs: &ObjectRefStore<S>,
    vol: &Volume,
    snapshot: &str,
    bytes: Vec<u8>,
) -> Result<(String, u8), String> {
    let (volume, vol) = (vol, vol.id);
    let key = format!("{SNAP_ROW_PREFIX}{snapshot}");
    let b = refs
        .meta_get(vol, &key)
        .await
        .map_err(|e| format!("meta {key}: {e}"))?;
    let (line, read) = snap_row_line(b.as_deref());
    let Some(r) = read else {
        return Ok((line, 3));
    };
    let mkey = format!(
        "{}skyzfs/manifest/{}",
        skynbd_engine::keys::volume_prefix(vol),
        r.snap
    );
    let said = format!(
        "manifest\tput\t{}\t{}",
        bytes.len(),
        blake3::hash(&bytes).to_hex()
    );
    let stored = skynbd_engine::manifests::zfs_manifest_bytes(&volume.encryption(), &bytes, vol)
        .map_err(|e| format!("{mkey}: {e}"))?;
    store
        .put(&mkey, stored.into())
        .await
        .map_err(|e| format!("{mkey}: {e}"))?;
    Ok((said, 0))
}

async fn put_manifest(a: &Args) -> Result<u8, Failure> {
    let bytes = std::fs::read(&a.file).map_err(|e| format!("{}: {e}", a.file))?;
    let Opened { store, refs, vol } = open(a).await?;
    let (line, code) = put_manifest_on(&store, &refs, &vol, &a.snapshot, bytes).await?;
    println!("{line}");
    Ok(code)
}

/// `decode-refs`' lines for a body of the refs object (M4.T0a), as a
/// PUT carries it: Err where it does not decode. On an encrypted volume
/// (M4.5f step f8) the body is an SREF v2 opened under the volume's key
/// for it; plain, an SREF v1.
fn decode_refs_lines(bytes: &[u8], vol: &Volume) -> Result<Vec<String>, FormatError> {
    use skynbd_format::{Codec, RefsObject, SealedRefs};
    let o = match &vol.key {
        None => RefsObject::decode(bytes)?,
        Some(key) => SealedRefs::open(bytes, key, vol.id)?.rows,
    };
    let mut lines = Vec::with_capacity(o.refs.len() + o.pins.len() + o.meta.len() + 1);
    for (name, commit, generation) in &o.refs {
        lines.push(format!("ref\t{name}\t{}\t{generation}", hex(commit)));
    }
    for (name, holder) in &o.pins {
        lines.push(format!("pin\t{name}\t{holder}"));
    }
    for (key, value) in &o.meta {
        lines.push(audit::meta_line(key, value));
    }
    lines.push(match &o.owner {
        Some((holder, epoch, expires)) => format!("owner\t{holder}\t{epoch}\t{expires}"),
        None => "owner\tnone".to_string(),
    });
    Ok(lines)
}

/// `decode-refs` -> the exit code: 0 decoded, 4 a body that does not
/// decode (or, sealed, does not open under the volume's key); a file
/// that cannot be read is the rig's own error, and so is a sealed body
/// read with `--plain`. With `--passphrase-file` the key is
/// the bucket's `sb/0`'s (the plan's §1.9).
async fn decode_refs(a: &Args) -> Result<u8, Failure> {
    let bytes = std::fs::read(&a.file).map_err(|e| format!("{}: {e}", a.file))?;
    let vol = match a.keys.has_source() {
        true => open(a).await?.vol,
        false => Volume::plain(volume_id(&a.volume)),
    };
    match decode_refs_lines(&bytes, &vol) {
        Ok(lines) => {
            for l in lines {
                println!("{l}");
            }
            Ok(0)
        }
        Err(FormatError::SealedWherePlain { .. }) => Err(Failure::from(format!(
            "{}: a sealed refs object: {}, with --endpoint, --bucket and --volume",
            a.file,
            keyed::ENCRYPTED_WORDS
        ))),
        Err(e) => {
            eprintln!("skyzfs-nodeb: {}: not a refs object: {e}", a.file);
            Ok(4)
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let a = match parse(&argv) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("skyzfs-nodeb: {e}\nusage: put|refs|get|row|bucket|lease|release|move-head|set-row|snap-row|move-snap|rollback|log|copy-ref|pins|clone-of|put-manifest|decode-refs|map|objects|fsck|rows (--passphrase-file PATH [--slot N] | --plain) (see the source's header)");
            return ExitCode::from(2);
        }
    };
    // A passphrase is read: the process is made not dumpable first, before
    // anything else is read (the plan's §1.5).
    if a.keys.has_source() {
        if let Err(e) = skyzfs_keys::not_dumpable() {
            eprintln!(
                "skyzfs-nodeb: the process could not be made not dumpable (PR_SET_DUMPABLE): {e}"
            );
            return ExitCode::from(2);
        }
    }
    let r: Result<u8, Failure> = match a.cmd.as_str() {
        "put" => put(&a).await.map(|()| 0),
        "refs" => list(&a).await.map(|()| 0),
        "row" => row(&a).await.map(|()| 0),
        "bucket" => bucket(&a).await.map(|()| 0),
        "lease" => lease(&a).await,
        "release" => release(&a).await.map(|()| 0),
        "move-head" => move_head(&a).await,
        "set-row" => set_row(&a).await,
        "snap-row" => snap_row(&a).await.map(|()| 0),
        "move-snap" => move_snap(&a).await,
        "rollback" => rollback(&a).await,
        "log" => log(&a).await,
        "copy-ref" => copy_ref(&a).await,
        "pins" => pins(&a).await.map(|()| 0),
        "clone-of" => clone_of(&a).await.map(|()| 0),
        "put-manifest" => put_manifest(&a).await,
        "decode-refs" => decode_refs(&a).await,
        "map" => map::map(&a).await,
        "objects" => audit::objects(&a).await,
        "fsck" => audit::fsck(&a).await,
        "rows" => audit::rows(&a).await,
        _ => get(&a).await,
    };
    match r {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("skyzfs-nodeb: {}", e.why);
            ExitCode::from(e.code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use skynbd_engine::EngineConfig;

    /// The review of #134, G3: node B's row codec against the uploader's
    /// (`skyzfs_upload::row`). Each reads the other's rows of the three
    /// versions as written (version 3 with its token, a `cache`
    /// volume's), and the two refuse the same bytes: each version from 0
    /// to 5, and versions whose high byte is not 0 (both write the
    /// version as a little-endian u16), at every length up to 120 (past
    /// version 3's 82 bytes), with two fillers.
    #[test]
    fn the_row_codec_is_the_uploaders() {
        use skyzfs_local::inplace::CommittedCut;
        use skyzfs_upload::row;
        let cuts = [
            ([0u8; 16], 0u64, 0u64),
            ([0x5e; 16], 1, 7),
            (*b"0123456789abcdef", u64::MAX, u64::MAX - 1),
            ([0xff; 16], 1 << 40, 3 << 50),
        ];
        let commits = [[0u8; 32], [0xab; 32], *b"0123456789abcdef0123456789abcdef"];
        let tokens = [[0u8; 16], [0xff; 16], *b"a pending token."];
        for (state, number, group) in cuts {
            let cut = CommittedCut {
                state,
                number,
                group,
            };
            for commit in commits {
                // The uploader's row of version 2, read by node B.
                let up = row::encode(&cut, &commit);
                let read = decode_row(&up).expect("node B reads the uploader's row");
                assert_eq!(
                    (read.state, read.number, read.group, read.commit),
                    (state, number, group, Some(commit))
                );
                // Node B's row of version 2: the same bytes, and the
                // uploader reads it.
                let ours = RowCut {
                    state,
                    number,
                    group,
                    commit: Some(commit),
                    token: None,
                };
                assert_eq!(encode_row(&ours), up);
                let named = row::decode(&up).expect("the uploader reads node B's row");
                assert_eq!(
                    (named.cut, named.commit, named.token),
                    (cut, Some(commit), None)
                );
                for token in tokens {
                    // The uploader's row of version 3, read by node B
                    // with its token.
                    let up = row::encode_with(&cut, &commit, Some(&token));
                    assert_eq!(up.len(), ROW_LEN_V3);
                    let read =
                        decode_row(&up).expect("node B reads the uploader's row of version 3");
                    assert_eq!(
                        (read.state, read.number, read.group, read.commit, read.token),
                        (state, number, group, Some(commit), Some(token))
                    );
                    // Node B's row of version 3: the same bytes, and the
                    // uploader reads it with its token.
                    let ours = RowCut {
                        state,
                        number,
                        group,
                        commit: Some(commit),
                        token: Some(token),
                    };
                    assert_eq!(encode_row(&ours), up);
                    let named =
                        row::decode(&up).expect("the uploader reads node B's row of version 3");
                    assert_eq!(
                        (named.cut, named.commit, named.token),
                        (cut, Some(commit), Some(token))
                    );
                }
            }
            // Node B's row of version 1 (`v1:`): the uploader reads the
            // cut and no commit.
            let v1 = encode_row(&RowCut {
                state,
                number,
                group,
                commit: None,
                token: None,
            });
            assert_eq!(v1.len(), row::ROW_V1_LEN);
            let named = row::decode(&v1).expect("the uploader reads a row of version 1");
            assert_eq!((named.cut, named.commit, named.token), (cut, None, None));
            let read = decode_row(&v1).expect("node B reads a row of version 1");
            assert_eq!(
                (read.state, read.number, read.group, read.commit),
                (state, number, group, None)
            );
        }
        assert_eq!(row::ROW_LEN, ROW_LEN_V2);
        assert_eq!(row::ROW_V1_LEN, ROW_LEN_V1);
        assert_eq!(row::ROW_TOKEN_LEN, ROW_LEN_V3);
        assert_eq!(row::ROW_VERSION_TOKEN, 3);
        // The bytes one refuses, the other refuses too; each reads a
        // version at its own length only. Every version is tried at the
        // lengths around each row's; these, among them the three
        // versions byte-swapped (0x0100, 0x0200, 0x0300), at every
        // length up to 120.
        let versions = [
            0u16, 1, 2, 3, 4, 5, 0x0100, 0x0101, 0x0102, 0x0103, 0x0200, 0x0201, 0x0202, 0x0300,
            0x0301, 0x0302, 0xffff,
        ];
        let edges = [0usize, 1, 2, 3, 33, 34, 35, 65, 66, 67, 81, 82, 83, 120];
        let fillers: [fn(usize) -> u8; 2] = [|k| (k * 37 + 11) as u8, |_| 0xff];
        let mut read = 0;
        for version in 0..=u16::MAX {
            let lengths: Vec<usize> = if versions.contains(&version) {
                (0..=120).collect()
            } else {
                edges.to_vec()
            };
            for fill in fillers {
                for &len in &lengths {
                    let mut b: Vec<u8> = (0..len).map(fill).collect();
                    if len >= 2 {
                        b[..2].copy_from_slice(&version.to_le_bytes());
                    }
                    let ours = decode_row(&b).is_some();
                    assert_eq!(
                        ours,
                        row::decode(&b).is_ok(),
                        "version {version}, {len} bytes"
                    );
                    let at_its_length = matches!(
                        (version, len),
                        (1, ROW_LEN_V1) | (2, ROW_LEN_V2) | (3, ROW_LEN_V3)
                    );
                    assert_eq!(ours, at_its_length, "version {version}, {len} bytes");
                    read += usize::from(ours);
                }
            }
        }
        assert_eq!(read, 3 * fillers.len());
    }

    /// `s` as node B's command line, with `--plain` where it gives no
    /// choice of its own: every command takes one since step f10, and
    /// these tests are of the plain options.
    fn args(s: &str) -> Vec<String> {
        let mut words: Vec<String> = s.split_whitespace().map(String::from).collect();
        if !words
            .iter()
            .any(|w| w == "--plain" || w == "--passphrase-file")
        {
            words.push("--plain".into());
        }
        words
    }

    #[test]
    fn runs_join_adjacent_blocks_and_skip_zeros() {
        let mut b = vec![0u8; 5 * BLOCK + 512];
        b[0] = 1;
        b[BLOCK + 7] = 1;
        b[3 * BLOCK] = 1;
        b[5 * BLOCK + 100] = 1;
        assert_eq!(
            runs(&b),
            vec![(0, 2 * BLOCK), (3 * BLOCK, BLOCK), (5 * BLOCK, 512)]
        );
        assert!(runs(&vec![0u8; 3 * BLOCK]).is_empty());
    }

    fn a_snap_row() -> skyzfs_upload::publish::SnapRow {
        skyzfs_upload::publish::SnapRow {
            cut: skyzfs_local::inplace::CommittedCut {
                state: [0xab; 16],
                number: 7,
                group: 4242,
            },
            commit: [0xcd; 32],
            snap: skynbd_types::SnapId(ulid::Ulid::from_parts(1_700_000_000_000, 99)),
            manifest_len: 1234,
            manifest_hash: [0xef; 32],
        }
    }

    #[test]
    fn the_snap_row_is_read_as_the_daemon_writes_it() {
        let row = a_snap_row();
        let b = row.encode();
        assert_eq!(b.len(), SNAP_ROW_LEN);
        assert_eq!(
            skyzfs_upload::publish::snap_row_key("t1"),
            format!("{SNAP_ROW_PREFIX}t1")
        );
        let (line, read) = snap_row_line(Some(&b));
        assert_eq!(
            line,
            format!(
                "snaprow\t{}\t7\t4242\t{}\t{}\t1234\t{}",
                "ab".repeat(16),
                "cd".repeat(32),
                row.snap,
                "ef".repeat(32)
            )
        );
        let read = read.expect("a row of version 1 reads");
        assert_eq!(read.snap, row.snap.0);
        // The manifest's object is where the daemon puts it.
        let vol = volume_id("v");
        assert_eq!(
            format!(
                "{}skyzfs/manifest/{}",
                skynbd_engine::keys::volume_prefix(vol),
                read.snap
            ),
            skyzfs_upload::publish::manifest_key(vol, row.snap)
        );
        assert_eq!(snap_row_line(None), ("snaprow\tnone".to_string(), None));
        let mut v2 = b.clone();
        v2[0] = 2;
        assert!(snap_row_line(Some(&v2))
            .0
            .starts_with("snaprow\tunreadable\t02"));
        assert!(snap_row_line(Some(&b[..117])).1.is_none());
        let mut long = b.clone();
        long.push(0);
        assert!(snap_row_line(Some(&long))
            .0
            .starts_with("snaprow\tunreadable\t"));
    }

    /// The review of #139, N2: snap-row finds the ref, the row and the
    /// manifest at the keys the uploader writes them under (its own key
    /// functions, not a copy of their format strings), and refuses a
    /// row whose version's high byte is not 0.
    #[tokio::test]
    async fn snap_row_reads_what_the_uploader_writes_where_it_writes_it() {
        use skyzfs_upload::publish::{manifest_key, snap_ref, snap_row_key};
        let (store, refs, vol, _) = put_small("snaprowkeys").await;
        let m = b"0123  a/file\n".to_vec();
        let mut row = a_snap_row();
        row.manifest_len = m.len() as u32;
        row.manifest_hash = *blake3::hash(&m).as_bytes();
        let head = refs
            .get(vol, &snap_ref("t"))
            .await
            .expect("refs")
            .expect("put_image made snap/t");
        row.commit = head.commit;
        let put_row = |value: Vec<u8>| {
            let refs = Arc::clone(&refs);
            async move {
                let ops = vec![RefOp::MetaPut {
                    key: snap_row_key("t"),
                    value,
                }];
                assert!(matches!(
                    refs.transact(vol, ops).await.expect("transact"),
                    TxnOutcome::Committed
                ));
            }
        };
        put_row(row.encode()).await;
        store
            .put(&manifest_key(vol, row.snap), bytes::Bytes::from(m.clone()))
            .await
            .expect("put the manifest");
        let out =
            std::env::temp_dir().join(format!("skyzfs-nodeb-snaprowkeys-{}.m", std::process::id()));
        let out = out.to_str().expect("path").to_string();
        let lines = snap_row_lines(&store, &refs, &Volume::plain(vol), "t", &out)
            .await
            .expect("snap-row");
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert_eq!(
            lines[0],
            format!("ref\t{}\t{}", hex(&head.commit), head.generation)
        );
        assert_eq!(lines[1], snap_row_line(Some(&row.encode())).0);
        assert!(lines[1].starts_with(&format!(
            "snaprow\t{}\t7\t4242\t{}\t",
            "ab".repeat(16),
            hex(&head.commit)
        )));
        assert_eq!(
            lines[2],
            manifest_line(&m, &snap_row_line(Some(&row.encode())).1.expect("reads"))
        );
        assert!(lines[2].ends_with("\tmatches"));
        assert_eq!(std::fs::read(&out).expect("the manifest written out"), m);
        // Another name is not there at all.
        let other = snap_row_lines(&store, &refs, &Volume::plain(vol), "u", &out)
            .await
            .expect("snap-row");
        assert_eq!(
            other,
            vec!["ref\tnone".to_string(), "snaprow\tnone".to_string()]
        );
        // A row of version 257 (0x0101: low byte 1) is unreadable.
        let mut v257 = row.encode();
        v257[..2].copy_from_slice(&257u16.to_le_bytes());
        put_row(v257).await;
        let lines = snap_row_lines(&store, &refs, &Volume::plain(vol), "t", &out)
            .await
            .expect("snap-row");
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(
            lines[1].starts_with("snaprow\tunreadable\t0101"),
            "{lines:?}"
        );
        let _ = std::fs::remove_file(&out);
    }

    #[test]
    fn the_manifest_is_checked_against_the_row() {
        let m = b"0123  a/file\n".to_vec();
        let mut r = SnapRowRead {
            snap: ulid::Ulid::nil(),
            manifest_len: m.len() as u32,
            manifest_hash: *blake3::hash(&m).as_bytes(),
        };
        let line = manifest_line(&m, &r);
        assert_eq!(
            line,
            format!(
                "manifest\t{}\t{}\tmatches",
                m.len(),
                blake3::hash(&m).to_hex()
            )
        );
        r.manifest_len += 1;
        assert!(manifest_line(&m, &r).ends_with("\tdiffers"));
        r.manifest_len -= 1;
        r.manifest_hash[0] ^= 1;
        assert!(manifest_line(&m, &r).ends_with("\tdiffers"));
    }

    #[test]
    fn snap_row_needs_its_snapshot() {
        let base = "--endpoint e --bucket b --volume v";
        assert!(parse(&args(&format!("snap-row {base}"))).is_err());
        let a = parse(&args(&format!("snap-row {base} --snapshot t1 --out m"))).expect("parses");
        assert_eq!((a.snapshot.as_str(), a.out.as_str()), ("t1", "m"));
    }

    fn cut_bytes(version: u16, commit: Option<[u8; 32]>) -> Vec<u8> {
        let mut b = version.to_le_bytes().to_vec();
        b.extend_from_slice(&[0xab; 16]);
        b.extend_from_slice(&7u64.to_le_bytes());
        b.extend_from_slice(&4242u64.to_le_bytes());
        if let Some(c) = commit {
            b.extend_from_slice(&c);
        }
        b
    }

    /// `row`'s three lines for a cut of 7 in group 4242 named by
    /// `cut_bytes`, with COMMIT and TOKEN (`none` where absent).
    fn cut_lines(commit: &str, token: &str) -> String {
        format!(
            "row\t{}\t7\t4242\nrow_commit\t{commit}\nrow_token\t{token}",
            "ab".repeat(16)
        )
    }

    /// A row of version 3: version 2's 66 bytes, then 16 bytes of token.
    fn v3_bytes(token: &[u8]) -> Vec<u8> {
        let mut b = cut_bytes(3, Some([0xcd; 32]));
        b.extend_from_slice(token);
        b
    }

    fn unreadable(b: &[u8]) -> String {
        format!(
            "row\tunreadable\t{}\nrow_commit\tnone\nrow_token\tnone",
            hex(b)
        )
    }

    #[test]
    fn no_row_is_none_on_each_line() {
        assert_eq!(
            row_line(None),
            "row\tnone\nrow_commit\tnone\nrow_token\tnone"
        );
    }

    #[test]
    fn a_row_of_version_1_names_its_cut_and_no_commit() {
        let v1 = cut_bytes(1, None);
        assert_eq!(v1.len(), ROW_LEN_V1);
        assert_eq!(row_line(Some(&v1)), cut_lines("none", "none"));
        let read = decode_row(&v1).expect("node B reads a row of version 1");
        assert_eq!((read.commit, read.token), (None, None));
        assert_eq!(encode_row(&read), v1);
        // Version 1 with anything after its 34 bytes, or short of them.
        for b in [
            cut_bytes(1, Some([0xcd; 32])),
            [v1.as_slice(), &[0xcd; 48]].concat(),
            v1[..33].to_vec(),
        ] {
            assert_eq!(row_line(Some(&b)), unreadable(&b));
        }
    }

    #[test]
    fn a_row_of_version_2_names_its_commit() {
        // Version 2 (F1) adds the commit whose head swap wrote it.
        let v2 = cut_bytes(2, Some([0xcd; 32]));
        assert_eq!(v2.len(), ROW_LEN_V2);
        assert_eq!(row_line(Some(&v2)), cut_lines(&"cd".repeat(32), "none"));
        let read = decode_row(&v2).expect("node B reads a row of version 2");
        assert_eq!((read.commit, read.token), (Some([0xcd; 32]), None));
        assert_eq!(encode_row(&read), v2);
        // Version 2 at version 1's length, at version 3's (a token after
        // a row that says 2), or a byte short.
        for b in [
            cut_bytes(2, None),
            [v2.as_slice(), &[0x0f; 16]].concat(),
            v2[..65].to_vec(),
        ] {
            assert_eq!(row_line(Some(&b)), unreadable(&b));
        }
    }

    #[test]
    fn a_row_of_version_3_names_its_commit_and_token() {
        // Version 3 (a cache volume's head swap, the commit parent check)
        // is version 2 and then the pending cut's token: bytes 66..82.
        let token: Vec<u8> = (0x10..0x20).collect();
        let v3 = v3_bytes(&token);
        assert_eq!(v3.len(), ROW_LEN_V3);
        assert_eq!(
            row_line(Some(&v3)),
            cut_lines(&"cd".repeat(32), &hex(&token))
        );
        let read = decode_row(&v3).expect("node B reads a row of version 3");
        assert_eq!(read.commit, Some([0xcd; 32]));
        assert_eq!(read.token.map(|t| t.to_vec()), Some(token.clone()));
        // Node B writes the same bytes back.
        assert_eq!(encode_row(&read), v3);
        // Version 3 at version 2's length, a byte short, a byte long.
        for b in [
            cut_bytes(3, Some([0xcd; 32])),
            v3[..81].to_vec(),
            [v3.as_slice(), &[0]].concat(),
        ] {
            assert_eq!(row_line(Some(&b)), unreadable(&b));
        }
    }

    #[test]
    fn a_row_of_version_4_is_refused() {
        // A version node B does not know is never read as one it knows,
        // whatever its length: version 4 at the length of each of 1, 2
        // and 3, and longer. The uploader refuses it for its version
        // (row.rs); node B prints it unreadable, bytes and all.
        let mut v4 = v3_bytes(&[0x0f; 16]);
        v4[..2].copy_from_slice(&4u16.to_le_bytes());
        for b in [
            cut_bytes(4, None),
            cut_bytes(4, Some([0xcd; 32])),
            v4.clone(),
            [v4.as_slice(), &[0x0f; 16]].concat(),
        ] {
            assert_eq!(decode_row(&b), None, "{}", hex(&b));
            assert_eq!(row_line(Some(&b)), unreadable(&b));
        }
        // And --row cannot make one: five fields are version 3, six are
        // refused.
        let state = "5a".repeat(16);
        let commit = "cd".repeat(32);
        let token = "0f".repeat(16);
        assert!(row_spec(&format!("{state}:1:1007:{commit}:{token}:{token}")).is_err());
    }

    #[test]
    fn a_row_of_version_3_is_named_with_its_token() {
        let state = "5a".repeat(16);
        let commit = "cd".repeat(32);
        let token = "0f".repeat(16);
        let spec = row_spec(&format!("{state}:1:1007:{commit}:{token}")).expect("parses");
        let RowSpec::WithCommit(c) = &spec else {
            panic!("not a row with its commit: {spec:?}");
        };
        let b = row_value(&spec, None)
            .expect("needs no head")
            .expect("a row");
        assert_eq!(b.len(), ROW_LEN_V3);
        assert_eq!(b[..2], 3u16.to_le_bytes());
        assert_eq!(hex(&b[66..82]), token);
        assert_eq!(decode_row(&b).as_ref(), Some(c));
        // --expect-row STATE:NUMBER:GROUP holds against a row of any
        // version with that cut, version 3 included.
        let cut = row_spec(&format!("{state}:1:1007")).expect("parses");
        assert!(row_holds(&cut, Some(&b)));
        assert!(!row_holds(
            &row_spec(&format!("{state}:2:1007")).expect("parses"),
            Some(&b)
        ));
        // The exact form holds only against the same bytes.
        assert!(row_holds(&spec, Some(&b)));
        let other =
            row_spec(&format!("{state}:1:1007:{commit}:{}", "0e".repeat(16))).expect("parses");
        assert!(!row_holds(&other, Some(&b)));
        // A token of another length, or a token on v1:, is refused.
        for bad in [
            format!("{state}:1:1007:{commit}:{}", "0f".repeat(15)),
            format!("v1:{state}:1:1007:{commit}"),
            format!("v1:{state}:1:1007:{commit}:{token}"),
            format!("{state}:1:1007:{commit}:{token}:00"),
        ] {
            assert!(row_spec(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_row_is_put_as_the_uploader_reads_it() {
        let s = "ab".repeat(16);
        let head = [0xcd; 32];
        let put = |v: &str| row_value(&row_spec(v).unwrap(), Some(head)).unwrap();
        // STATE:NUMBER:GROUP: version 2 with head's commit.
        assert_eq!(put(&format!("{s}:7:4242")), Some(cut_bytes(2, Some(head))));
        // With a commit of its own, and version 1.
        assert_eq!(
            put(&format!("{s}:7:4242:{}", "ef".repeat(32))),
            Some(cut_bytes(2, Some([0xef; 32])))
        );
        assert_eq!(put(&format!("v1:{s}:7:4242")), Some(cut_bytes(1, None)));
        assert_eq!(put("none"), None);
        assert_eq!(put("hex:0200ff"), Some(vec![2, 0, 0xff]));
        // Head's commit, where there is no head: refused.
        assert!(row_value(&row_spec(&format!("{s}:7:4242")).unwrap(), None).is_err());
        for bad in [
            "ab:7:1".to_string(),
            format!("{s}:x:1"),
            "hex:0g".to_string(),
            format!("{s}:7:1:abcd"),
            format!("v1:{s}:7:1:{}", "ef".repeat(32)),
            format!("{s}:7"),
        ] {
            assert!(row_spec(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_expected_row_holds_for_its_cut_in_either_version() {
        let s = "ab".repeat(16);
        let spec = |v: &str| row_spec(v).unwrap();
        let (v1, v2) = (cut_bytes(1, None), cut_bytes(2, Some([0xcd; 32])));
        // STATE:NUMBER:GROUP: either version with this cut.
        let cut = spec(&format!("{s}:7:4242"));
        assert!(row_holds(&cut, Some(&v1)) && row_holds(&cut, Some(&v2)));
        assert!(!row_holds(&spec(&format!("{s}:8:4242")), Some(&v2)));
        assert!(!row_holds(&spec(&format!("{s}:7:4243")), Some(&v1)));
        assert!(!row_holds(
            &spec(&format!("{}:7:4242", "ac".repeat(16))),
            Some(&v2)
        ));
        assert!(!row_holds(&cut, None));
        assert!(!row_holds(&cut, Some(&v1[..33])));
        // With a commit: version 2 with that commit only.
        let with = spec(&format!("{s}:7:4242:{}", "cd".repeat(32)));
        assert!(row_holds(&with, Some(&v2)));
        assert!(!row_holds(&with, Some(&v1)));
        assert!(!row_holds(
            &spec(&format!("{s}:7:4242:{}", "ce".repeat(32))),
            Some(&v2)
        ));
        // v1: version 1 only; none and hex: exactly.
        assert!(row_holds(&spec(&format!("v1:{s}:7:4242")), Some(&v1)));
        assert!(!row_holds(&spec(&format!("v1:{s}:7:4242")), Some(&v2)));
        assert!(row_holds(&spec("none"), None) && !row_holds(&spec("none"), Some(&v1)));
        assert!(row_holds(&spec(&format!("hex:{}", hex(&v2))), Some(&v2)));
        assert!(!row_holds(&spec(&format!("hex:{}", hex(&v1))), Some(&v2)));
    }

    /// `--expect-row STATE:NUMBER:GROUP` holds the row at the bytes it
    /// has when node B reads it, whatever its version: a row that moves
    /// after that read still stops the write.
    #[tokio::test]
    async fn the_guard_holds_the_row_as_read_in_either_version() {
        let (_, refs, vol, _) = put_small("expect-v2").await;
        let s = "ab".repeat(16);
        let head = refs
            .get(vol, "head")
            .await
            .expect("get")
            .expect("head")
            .commit;
        let put = |v: &str| row_value(&row_spec(v).unwrap(), Some(head)).unwrap();
        let v2 = put(&format!("{s}:7:4242"));
        assert_eq!(
            v2.as_deref().and_then(decode_row).and_then(|c| c.commit),
            Some(head)
        );
        assert_eq!(
            set_row_on(&refs, &Volume::plain(vol), v2.clone(), None).await,
            Ok(true)
        );
        let cut = row_spec(&format!("{s}:7:4242")).unwrap();
        let now = expected_row(&refs, &Volume::plain(vol), &cut)
            .await
            .expect("read");
        assert_eq!(now, Some(v2.clone()));
        // The row moves after the read: nothing changes under that guard.
        let other = put(&format!("{s}:8:4242"));
        assert_eq!(
            set_row_on(&refs, &Volume::plain(vol), other.clone(), None).await,
            Ok(true)
        );
        assert_eq!(
            set_row_on(&refs, &Volume::plain(vol), None, now).await,
            Ok(false)
        );
        assert_eq!(refs.meta_get(vol, ROW_KEY).await.expect("meta_get"), other);
        // A cut the row does not name, or a version 1 row of it: as read.
        assert_eq!(
            expected_row(&refs, &Volume::plain(vol), &cut).await,
            Ok(None)
        );
        let v1 = put(&format!("v1:{s}:7:4242"));
        assert_eq!(
            set_row_on(&refs, &Volume::plain(vol), v1.clone(), None).await,
            Ok(true)
        );
        assert_eq!(
            expected_row(&refs, &Volume::plain(vol), &cut).await,
            Ok(Some(v1))
        );
    }

    /// The other writer acts only on the row it read (the review of #119,
    /// G2): a row that moved since leaves the volume as it is.
    #[tokio::test]
    async fn the_other_writer_acts_on_the_row_it_read() {
        let (store, refs, vol, _) = put_small("expect-row").await;
        let row = |n: u64, g: u64| {
            row_value(
                &row_spec(&format!("v1:{}:{n}:{g}", "ab".repeat(16))).unwrap(),
                None,
            )
            .unwrap()
        };
        let read = || async { refs.meta_get(vol, ROW_KEY).await.expect("meta_get") };
        // No row yet: expecting none sets it; expecting a row does not.
        assert_eq!(
            set_row_on(&refs, &Volume::plain(vol), row(1, 4), Some(row(9, 9))).await,
            Ok(false)
        );
        assert_eq!(read().await, None);
        assert_eq!(
            set_row_on(&refs, &Volume::plain(vol), row(1, 4), Some(None)).await,
            Ok(true)
        );
        assert_eq!(read().await, row(1, 4));
        // The row as read: set; a stale one: nothing changes.
        assert_eq!(
            set_row_on(&refs, &Volume::plain(vol), row(2, 5), row(1, 4).map(Some)).await,
            Ok(true)
        );
        assert_eq!(
            set_row_on(&refs, &Volume::plain(vol), row(3, 6), row(1, 4).map(Some)).await,
            Ok(false)
        );
        assert_eq!(read().await, row(2, 5));
        // Unguarded, as before.
        assert_eq!(
            set_row_on(&refs, &Volume::plain(vol), row(4, 7), None).await,
            Ok(true)
        );
        assert_eq!(read().await, row(4, 7));
        // move-head: head moves with the row as read, and the row stays.
        let head = refs
            .get(vol, "head")
            .await
            .expect("get")
            .expect("head")
            .commit;
        let moved = move_head_on(
            store.clone(),
            Arc::clone(&refs),
            &Volume::plain(vol),
            0,
            Some(1000),
            row(4, 7).map(Some),
            None,
        )
        .await
        .expect("move-head");
        let now = refs
            .get(vol, "head")
            .await
            .expect("get")
            .expect("head")
            .commit;
        assert!(moved.is_some_and(|h| h == now) && now != head);
        assert_eq!(read().await, row(4, 7));
        // A stale row: head stays.
        let stale = move_head_on(
            store.clone(),
            Arc::clone(&refs),
            &Volume::plain(vol),
            0,
            Some(1001),
            row(3, 6).map(Some),
            None,
        )
        .await
        .expect("move-head");
        assert_eq!(stale, None);
        assert_eq!(
            refs.get(vol, "head")
                .await
                .expect("get")
                .expect("head")
                .commit,
            now
        );
        // Deleting under a guard: the row held, then gone.
        assert_eq!(
            set_row_on(&refs, &Volume::plain(vol), None, row(3, 6).map(Some)).await,
            Ok(false)
        );
        assert_eq!(
            set_row_on(&refs, &Volume::plain(vol), None, row(4, 7).map(Some)).await,
            Ok(true)
        );
        assert_eq!(read().await, None);
        assert!(
            move_head_on(store, refs, &Volume::plain(vol), 0, None, Some(None), None)
                .await
                .is_err()
        );
    }

    #[test]
    fn move_head_takes_the_row_forms_known_before_the_commit() {
        let s = "cd".repeat(16);
        let c = "ef".repeat(32);
        assert_eq!(move_head_row(""), Ok(None));
        let v1 = move_head_row(&format!("v1:{s}:3:40")).expect("v1: is taken");
        assert_eq!(v1.as_ref().map(Vec::len), Some(ROW_LEN_V1));
        assert_eq!(move_head_row("hex:0102"), Ok(Some(vec![1, 2])));
        let v2 = move_head_row(&format!("{s}:3:40:{c}")).expect("a named commit is taken");
        assert_eq!(
            v2.as_deref().and_then(decode_row).and_then(|r| r.commit),
            Some([0xef; 32])
        );
        // The five-field form: version 3, its 82 bytes known before the
        // commit too.
        let t = "0a".repeat(16);
        let v3 = move_head_row(&format!("{s}:3:40:{c}:{t}"))
            .expect("a named commit and token are taken");
        assert_eq!(v3.as_ref().map(Vec::len), Some(ROW_LEN_V3));
        assert_eq!(
            v3.as_deref().and_then(decode_row).and_then(|r| r.token),
            Some([0x0a; 16])
        );
        for r in [format!("{s}:3:40"), "none".to_string()] {
            let err = move_head_row(&r).expect_err("refused");
            assert!(err.contains("only v1:"), "{err}");
            assert!(err.contains("STATE:NUMBER:GROUP:COMMIT[:TOKEN]"), "{err}");
        }
        assert!(move_head_row("none")
            .unwrap_err()
            .contains("none would delete the row"));
    }

    #[test]
    fn a_lost_swap_of_head_is_the_row_moved_only_under_a_guard() {
        let h = [7u8; 32];
        assert_eq!(commit_outcome(Ok(h), false), Ok(Some(h)));
        assert_eq!(commit_outcome(Ok(h), true), Ok(Some(h)));
        for guarded in [false, true] {
            let op = Err(EngineError::OpConflict { op_index: 0 });
            assert_eq!(commit_outcome(op, guarded), Ok(None));
        }
        assert_eq!(commit_outcome(Err(EngineError::Conflict), true), Ok(None));
        // Without a guard, --row still makes an op (a put): its lost swap
        // of head is an error, not "the expected row did not hold" (the
        // review of #137, N2).
        assert!(commit_outcome(Err(EngineError::Conflict), false).is_err());
    }

    #[tokio::test]
    async fn move_head_writes_head_and_the_row_in_one_transaction() {
        let (store, _, vol, _) = put_small("move-row-one").await;
        let faults = skynbd_store::FaultStore::new(store);
        let refs = Arc::new(ObjectRefStore::new(faults.clone()));
        let s = "cd".repeat(16);
        let before = refs
            .get(vol, "head")
            .await
            .expect("get")
            .expect("head")
            .commit;
        let v2 = row_value(&row_spec(&format!("{s}:3:40")).unwrap(), Some(before)).unwrap();
        assert_eq!(
            set_row_on(&refs, &Volume::plain(vol), v2.clone(), None).await,
            Ok(true)
        );
        let v1 = move_head_row(&format!("v1:{s}:3:40")).expect("v1");
        // One write of the refs object is allowed; a second fails.
        faults
            .arm(skynbd_store::FaultOp::Put, &skynbd_refs::refs_key(vol), 1)
            .await;
        let moved = move_head_on(
            faults.clone(),
            Arc::clone(&refs),
            &Volume::plain(vol),
            0,
            Some(40),
            Some(v2),
            v1.clone(),
        )
        .await
        .expect("head and the row in one write of the refs object");
        faults.disarm().await;
        let fresh = ObjectRefStore::new(faults.inner().clone());
        let now = fresh
            .get(vol, "head")
            .await
            .expect("get")
            .expect("head")
            .commit;
        assert!(moved.is_some_and(|h| h == now) && now != before);
        assert_eq!(fresh.meta_get(vol, ROW_KEY).await.expect("meta_get"), v1);
    }

    /// A store that, at the first PUT of a commit object, runs another
    /// node B's move-head on the same bucket: the engine PUTs its commit
    /// object before it swaps head, so the swap that follows loses.
    #[derive(Clone)]
    struct MovesHead {
        inner: skynbd_store::MemoryStore,
        vol: VolumeId,
        armed: Arc<std::sync::atomic::AtomicBool>,
    }

    #[async_trait::async_trait]
    impl ObjectStore for MovesHead {
        async fn put(&self, key: &str, data: bytes::Bytes) -> skynbd_store::Result<()> {
            let fire = key.contains("commit/")
                && self.armed.swap(false, std::sync::atomic::Ordering::SeqCst);
            if fire {
                let refs = Arc::new(ObjectRefStore::new(self.inner.clone()));
                move_head_on(
                    self.inner.clone(),
                    refs,
                    &Volume::plain(self.vol),
                    BLOCK as u64,
                    Some(7),
                    None,
                    None,
                )
                .await
                .expect("the other node B's move")
                .expect("its head");
            }
            self.inner.put(key, data).await
        }
        async fn get(
            &self,
            key: &str,
            range: Option<std::ops::Range<u64>>,
        ) -> skynbd_store::Result<bytes::Bytes> {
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
        async fn get_versioned(&self, key: &str) -> skynbd_store::Result<(bytes::Bytes, String)> {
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

    /// The commit a ref names, where it is there.
    async fn named<S: ObjectStore + Clone + 'static>(
        refs: &ObjectRefStore<S>,
        vol: VolumeId,
        name: &str,
    ) -> Option<[u8; 32]> {
        refs.get(vol, name).await.expect("get").map(|v| v.commit)
    }

    /// A new head, made as `move-head` makes it, so that `head` names
    /// another commit than `snap/t`.
    async fn new_head(store: &skynbd_store::MemoryStore, vol: VolumeId, group: u64) -> [u8; 32] {
        let refs = Arc::new(ObjectRefStore::new(store.clone()));
        move_head_on(
            store.clone(),
            refs,
            &Volume::plain(vol),
            0,
            Some(group),
            None,
            None,
        )
        .await
        .expect("move-head")
        .expect("its head")
    }

    /// `log` walks head's parents to the first commit, from head down,
    /// each with its group: the cache course reads a volume's lineage
    /// from it (M3.1c).
    #[tokio::test]
    async fn log_reads_head_and_its_ancestors_in_order() {
        let (store, refs, vol, _) = put_small("log").await;
        let first = named(&refs, vol, "head").await.expect("head");
        let second = new_head(&store, vol, 7).await;
        let third = new_head(&store, vol, 9).await;
        let fresh = ObjectRefStore::new(store.clone());
        let got = log_on(&store, &fresh, vol).await.expect("log");
        assert_eq!(got.unreadable, None);
        // put's volume begins with commits of its own below `first`.
        let names: Vec<_> = got.commits.iter().map(|c| c.commit).collect();
        assert_eq!(names[..3], [third, second, first]);
        for w in got.commits.windows(2) {
            assert_eq!(w[0].parent, Some(w[1].commit));
        }
        assert_eq!(got.commits.last().expect("a root").parent, None);
        assert_eq!(got.commits[0].group, Some(9));
        assert_eq!(got.commits[1].group, Some(7));
        assert_eq!(
            logged_line(&got.commits[0]),
            format!(
                "commit\t{}\t{}\t9\t{}",
                hex(&third),
                hex(&second),
                got.commits[0].epoch
            )
        );
        assert!(logged_line(got.commits.last().expect("a root")).contains("\tnone\t"));
    }

    /// A commit below head that is not there, or holds another commit's
    /// bytes, stops the log there, with the lines before it.
    #[tokio::test]
    async fn log_stops_at_a_commit_it_cannot_read() {
        let (store, refs, vol, _) = put_small("log-gone").await;
        let first = named(&refs, vol, "head").await.expect("head");
        let second = new_head(&store, vol, 7).await;
        let key = skynbd_engine::keys::commit(vol, &first);
        let bytes = store.get(&key, None).await.expect("get");
        store.delete(&key).await.expect("delete");
        let fresh = ObjectRefStore::new(store.clone());
        let got = log_on(&store, &fresh, vol).await.expect("log");
        assert_eq!(got.commits.len(), 1);
        assert_eq!(got.commits[0].commit, second);
        assert!(got.unreadable.expect("why").contains("is not there"));
        // Another commit's bytes under its name.
        let other = skynbd_engine::keys::commit(vol, &second);
        let theirs = store.get(&other, None).await.expect("get");
        store.put(&key, theirs).await.expect("put");
        let got = log_on(&store, &fresh, vol).await.expect("log");
        assert!(got
            .unreadable
            .expect("why")
            .contains("bytes of another hash"));
        store.put(&key, bytes).await.expect("put back");
        let got = log_on(&store, &fresh, vol).await.expect("log");
        assert_eq!(got.unreadable, None);
        assert_eq!(
            got.commits[..2]
                .iter()
                .map(|c| c.commit)
                .collect::<Vec<_>>(),
            [second, first]
        );
    }

    /// Design note M4.4 §8, test 8: a sweep keeps head, its parent and
    /// the commit `snap/t` names, and collects the commits below them
    /// that nothing names; `log` then ends at the first commit that is
    /// gone, as a result, and `get --commit` of one answers that it is
    /// not there (3), not an error.
    #[tokio::test]
    async fn after_a_sweep_log_and_get_commit_say_the_history_is_gone() {
        let (store, refs, vol, _) = put_small("log-swept").await;
        let first = named(&refs, vol, "head").await.expect("head");
        let second = new_head(&store, vol, 7).await;
        let third = new_head(&store, vol, 9).await;
        // The refs object written after every commit, on the store's
        // clock: nothing is young.
        std::thread::sleep(std::time::Duration::from_millis(5));
        refs.transact(
            vol,
            vec![skynbd_refs::RefOp::MetaPut {
                key: "test/touched".into(),
                value: vec![1],
            }],
        )
        .await
        .expect("touched");
        let report = skynbd_engine::sweep::sweep_volume(
            &store,
            refs.as_ref(),
            vol,
            &skynbd_engine::Encryption::Plain,
            &skyzfs_upload::gc::Roots::default(),
            &skynbd_engine::sweep::SweepParams {
                age_margin_ms: 0,
                ..Default::default()
            },
            &skynbd_engine::sweep::Open,
        )
        .await
        .expect("the sweep");
        assert_eq!(
            report.ended,
            Some(skynbd_engine::sweep::SweepEnd::Done),
            "{report:?}"
        );
        assert!(report.phase(skynbd_engine::sweep::Phase::Commits).deleted >= 1);
        let fresh = ObjectRefStore::new(store.clone());
        let got = log_on(&store, &fresh, vol).await.expect("log");
        // put's volume begins with commits of its own below `first`,
        // which `snap/t` names.
        assert_eq!(named(&refs, vol, "snap/t").await, Some(first));
        assert_eq!(
            got.commits.iter().map(|c| c.commit).collect::<Vec<_>>(),
            [third, second, first]
        );
        let below = got.commits[2].parent.expect("put's commits below snap/t");
        let why = got.unreadable.clone().expect("why");
        assert!(
            why.contains("is not there") && why.contains(&hex(&below)),
            "{why}"
        );
        let out = out_file("log-swept");
        let path = out.to_str().expect("path");
        let gone = get_commit(
            store.clone(),
            Arc::clone(&refs),
            &Volume::plain(vol),
            below,
            path,
        )
        .await
        .expect("get");
        assert_eq!(gone, Got::Absent);
        assert_eq!(get_commit_said(&below, &gone).1, 3);
        let kept = get_commit(store, refs, &Volume::plain(vol), second, path)
            .await
            .expect("get");
        let _ = std::fs::remove_file(&out);
        assert!(matches!(kept, Got::Read(c, _) if c == second), "{kept:?}");
    }

    /// No head: an empty log.
    #[tokio::test]
    async fn log_of_a_volume_with_no_head_is_empty() {
        let store = skynbd_store::MemoryStore::new();
        let refs = ObjectRefStore::new(store.clone());
        let got = log_on(&store, &refs, volume_id("log-none"))
            .await
            .expect("log");
        assert_eq!(
            got,
            Log {
                commits: vec![],
                unreadable: None
            }
        );
    }

    /// `copy-ref` makes a new ref name REF's commit and touches nothing
    /// else; it refuses a name that is there and a REF that is not.
    #[tokio::test]
    async fn copy_ref_names_the_commit_under_a_new_name_only() {
        let (store, refs, vol, _) = put_small("copy-ref").await;
        let head = named(&refs, vol, "head").await.expect("head");
        let before = refs.list(vol).await.expect("list");
        let fresh = ObjectRefStore::new(store.clone());
        assert_eq!(
            copy_ref_on(&fresh, &Volume::plain(vol), "head", "rig-base").await,
            Ok(Copied::Made(head))
        );
        let after = ObjectRefStore::new(store.clone());
        assert_eq!(named(&after, vol, "rig-base").await, Some(head));
        let listed = after.list(vol).await.expect("list");
        assert_eq!(listed.len(), before.len() + 1);
        for (n, v) in &before {
            assert!(
                listed.iter().any(|(m, w)| m == n && w.commit == v.commit),
                "{n} changed"
            );
        }
        // head moves on; rig-base stays.
        let moved = new_head(&store, vol, 3).await;
        let later = ObjectRefStore::new(store.clone());
        assert_eq!(named(&later, vol, "rig-base").await, Some(head));
        assert_eq!(named(&later, vol, "head").await, Some(moved));
        assert_eq!(
            copy_ref_on(&later, &Volume::plain(vol), "head", "rig-base").await,
            Ok(Copied::There)
        );
        assert_eq!(named(&later, vol, "rig-base").await, Some(head));
        assert_eq!(
            copy_ref_on(&later, &Volume::plain(vol), "snap/none", "rig-x").await,
            Ok(Copied::Absent)
        );
        assert_eq!(named(&later, vol, "rig-x").await, None);
        assert!(copy_ref_on(&later, &Volume::plain(vol), "head", "head")
            .await
            .is_err());
    }

    #[test]
    fn copy_ref_says_what_it_did() {
        let c = [3u8; 32];
        assert_eq!(
            copied_said("head", "rig-base", &Copied::Made(c)),
            (format!("ref\tcopied\thead\trig-base\t{}", hex(&c)), 0)
        );
        assert_eq!(
            copied_said("head", "b", &Copied::Absent),
            ("ref\tnone\thead".into(), 3)
        );
        assert_eq!(
            copied_said("head", "b", &Copied::There),
            ("ref\tthere\tb".into(), 6)
        );
    }

    #[test]
    fn log_and_copy_ref_take_their_options() {
        let base = |cmd: &str, more: &[&str]| {
            let mut v: Vec<String> = [
                cmd,
                "--endpoint",
                "e",
                "--bucket",
                "b",
                "--volume",
                "v",
                "--plain",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect();
            v.extend(more.iter().map(|s| s.to_string()));
            parse(&v)
        };
        assert!(base("log", &[]).is_ok());
        assert!(base("copy-ref", &["--ref", "head", "--to", "rig-base"]).is_ok());
        assert!(base("copy-ref", &["--ref", "head"]).is_err());
        assert!(base("copy-ref", &["--to", "x"]).is_err());
    }

    #[tokio::test]
    async fn move_snap_points_snap_t_at_another_ref_and_nothing_else() {
        let (store, refs, vol, _) = put_small("move-snap").await;
        let t = named(&refs, vol, "snap/t").await.expect("snap/t");
        let head = new_head(&store, vol, 900).await;
        assert_ne!(head, t);
        // put_small writes no row of the snapshot: one is written here,
        // so that "as it was" compares a row (G5 of #188's review).
        let set = refs
            .transact(
                vol,
                vec![RefOp::MetaPut {
                    key: "skyzfs/snap/t".into(),
                    value: b"the row of t".to_vec(),
                }],
            )
            .await
            .expect("transact");
        assert!(matches!(set, TxnOutcome::Committed));
        let row = refs.meta_get(vol, "skyzfs/snap/t").await.expect("meta_get");
        assert!(row.is_some(), "no row of snap/t before the move");
        let before = refs.list(vol).await.expect("list");
        let refs = ObjectRefStore::new(store.clone());
        assert_eq!(
            move_snap_on(&refs, &Volume::plain(vol), "t", "head").await,
            Ok(SnapMove::Moved(t, head))
        );
        let fresh = ObjectRefStore::new(store.clone());
        assert_eq!(named(&fresh, vol, "snap/t").await, Some(head));
        // Every other ref, and the snapshot's row, as they were.
        let after = fresh.list(vol).await.expect("list");
        let others = |l: &[(String, skynbd_refs::RefValue)]| {
            l.iter()
                .filter(|(n, _)| n != "snap/t")
                .map(|(n, v)| (n.clone(), v.commit))
                .collect::<Vec<_>>()
        };
        assert_eq!(others(&after), others(&before));
        assert_eq!(after.len(), before.len());
        assert_eq!(
            fresh
                .meta_get(vol, "skyzfs/snap/t")
                .await
                .expect("meta_get"),
            row
        );
        // Moved again to where it is: nothing would move.
        assert!(move_snap_on(&fresh, &Volume::plain(vol), "t", "head")
            .await
            .is_err());
        assert_eq!(named(&fresh, vol, "snap/t").await, Some(head));
    }

    #[test]
    fn move_snap_says_what_it_did() {
        let (from, to) = ([1u8; 32], [2u8; 32]);
        assert_eq!(
            move_snap_said("t", &SnapMove::Moved(from, to)),
            (format!("snap\tmoved\tt\t{}\t{}", hex(&from), hex(&to)), 0)
        );
        assert_eq!(
            move_snap_said("t", &SnapMove::Absent("snap/u".into())),
            ("snap\tnone\tsnap/u".to_string(), 3)
        );
        assert_eq!(
            move_snap_said("t", &SnapMove::Raced),
            ("snap\traced".to_string(), 6)
        );
    }

    #[tokio::test]
    async fn move_snap_names_the_ref_that_is_not_there() {
        let (store, refs, vol, _) = put_small("move-snap-none").await;
        let t = named(&refs, vol, "snap/t").await.expect("snap/t");
        new_head(&store, vol, 901).await;
        let refs = ObjectRefStore::new(store.clone());
        assert_eq!(
            move_snap_on(&refs, &Volume::plain(vol), "u", "head").await,
            Ok(SnapMove::Absent("snap/u".into()))
        );
        assert_eq!(
            move_snap_on(&refs, &Volume::plain(vol), "t", "snap/u").await,
            Ok(SnapMove::Absent("snap/u".into()))
        );
        assert_eq!(named(&refs, vol, "snap/t").await, Some(t));
        assert_eq!(named(&refs, vol, "snap/u").await, None);
    }

    /// A store that, at the first conditional PUT of the refs object,
    /// moves `snap/t` to `snap/u` through another node B first: the write
    /// that follows was guarded by the value read before.
    #[derive(Clone)]
    struct MovesSnap {
        inner: skynbd_store::MemoryStore,
        vol: VolumeId,
        armed: Arc<std::sync::atomic::AtomicBool>,
    }

    #[async_trait::async_trait]
    impl ObjectStore for MovesSnap {
        async fn put(&self, key: &str, data: bytes::Bytes) -> skynbd_store::Result<()> {
            self.inner.put(key, data).await
        }
        async fn get(
            &self,
            key: &str,
            range: Option<std::ops::Range<u64>>,
        ) -> skynbd_store::Result<bytes::Bytes> {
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
        async fn get_versioned(&self, key: &str) -> skynbd_store::Result<(bytes::Bytes, String)> {
            self.inner.get_versioned(key).await
        }
        async fn put_if(
            &self,
            key: &str,
            data: bytes::Bytes,
            pre: skynbd_store::Precondition,
        ) -> skynbd_store::Result<String> {
            if key == skynbd_refs::refs_key(self.vol)
                && self.armed.swap(false, std::sync::atomic::Ordering::SeqCst)
            {
                let other = ObjectRefStore::new(self.inner.clone());
                assert!(matches!(
                    move_snap_on(&other, &Volume::plain(self.vol), "t", "snap/u").await,
                    Ok(SnapMove::Moved(..))
                ));
            }
            self.inner.put_if(key, data, pre).await
        }
    }

    #[tokio::test]
    async fn move_snap_that_lost_the_race_changes_nothing() {
        // Three commits: snap/t's, snap/u's (a head made first) and head's.
        let (store, refs, vol, _) = put_small("move-snap-race").await;
        let t = named(&refs, vol, "snap/t").await.expect("snap/t");
        let u = new_head(&store, vol, 902).await;
        let r = ObjectRefStore::new(store.clone());
        let made = r
            .transact(
                vol,
                vec![RefOp::CasRef {
                    name: "snap/u".into(),
                    expected: None,
                    new_commit: Some(u),
                }],
            )
            .await
            .expect("transact");
        assert!(matches!(made, TxnOutcome::Committed));
        let head = new_head(&store, vol, 903).await;
        assert!(t != u && u != head && head != t);
        // This node B reads snap/t on t and head; before it writes, the
        // other moves snap/t to snap/u's commit.
        let moves = MovesSnap {
            inner: store.clone(),
            vol,
            armed: Arc::new(std::sync::atomic::AtomicBool::new(true)),
        };
        let refs = ObjectRefStore::new(moves.clone());
        assert_eq!(
            move_snap_on(&refs, &Volume::plain(vol), "t", "head").await,
            Ok(SnapMove::Raced)
        );
        assert!(!moves.armed.load(std::sync::atomic::Ordering::SeqCst));
        let fresh = ObjectRefStore::new(store.clone());
        assert_eq!(named(&fresh, vol, "snap/t").await, Some(u));
    }

    #[tokio::test]
    async fn a_lost_swap_of_head_through_move_head() {
        // The guard's call site (the review of #137, N2 and L1): another
        // writer moves head between node B's open and its swap. With
        // --expect-row the swap's loss is "row moved"; with --row alone
        // it is an error.
        let (store, _, vol, _) = put_small("move-lost").await;
        let s = "cd".repeat(16);
        let v1 = move_head_row(&format!("v1:{s}:3:40")).expect("v1");
        let moves = MovesHead {
            inner: store,
            vol,
            armed: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        };
        let refs = Arc::new(ObjectRefStore::new(moves.clone()));
        assert_eq!(
            set_row_on(&refs, &Volume::plain(vol), v1.clone(), None).await,
            Ok(true)
        );
        let head = || async {
            refs.get(vol, "head")
                .await
                .expect("get")
                .expect("head")
                .commit
        };
        let before = head().await;
        moves.armed.store(true, std::sync::atomic::Ordering::SeqCst);
        let guarded = move_head_on(
            moves.clone(),
            Arc::clone(&refs),
            &Volume::plain(vol),
            0,
            Some(40),
            Some(v1.clone()),
            v1.clone(),
        )
        .await
        .expect("a lost swap under a guard is no error");
        assert_eq!(guarded, None);
        let other = head().await;
        assert_ne!(other, before, "the other writer's move landed");
        moves.armed.store(true, std::sync::atomic::Ordering::SeqCst);
        let err = move_head_on(
            moves.clone(),
            Arc::clone(&refs),
            &Volume::plain(vol),
            0,
            Some(40),
            None,
            v1,
        )
        .await
        .expect_err("a lost swap without a guard is an error");
        assert!(err.starts_with("commit: "), "{err}");
        assert_ne!(head().await, other, "the second other writer's move landed");
    }

    /// move-head with --row: head moves and the row is written in one
    /// transaction (the cut rig's uv1 courses: a row of version 1 left
    /// with head moved by another writer). Under a guard that no longer
    /// holds, neither moves. The forms that name the head being written
    /// are refused.
    #[tokio::test]
    async fn move_head_writes_the_row_in_the_same_commit() {
        let (store, refs, vol, _) = put_small("move-row").await;
        let s = "cd".repeat(16);
        let v1 = |n: u64, g: u64| {
            row_value(&row_spec(&format!("v1:{s}:{n}:{g}")).unwrap(), None).unwrap()
        };
        let head = || async {
            refs.get(vol, "head")
                .await
                .expect("get")
                .expect("head")
                .commit
        };
        let read = || async { refs.meta_get(vol, ROW_KEY).await.expect("meta_get") };
        let before = head().await;
        let v2 = row_value(&row_spec(&format!("{s}:3:40")).unwrap(), Some(before)).unwrap();
        assert_eq!(
            set_row_on(&refs, &Volume::plain(vol), v2.clone(), None).await,
            Ok(true)
        );
        // The guard holds (the row as read, of version 2): head moves to
        // a commit of the row's group, and the row is now of version 1.
        let moved = move_head_on(
            store.clone(),
            Arc::clone(&refs),
            &Volume::plain(vol),
            0,
            Some(40),
            Some(v2.clone()),
            v1(3, 40),
        )
        .await
        .expect("move-head");
        let now = head().await;
        assert!(moved.is_some_and(|h| h == now) && now != before);
        assert_eq!(read().await, v1(3, 40));
        assert_eq!(
            read()
                .await
                .as_deref()
                .and_then(decode_row)
                .map(|c| c.commit),
            Some(None)
        );
        // A guard that no longer holds: neither head nor the row moves.
        let stale = move_head_on(
            store.clone(),
            Arc::clone(&refs),
            &Volume::plain(vol),
            0,
            Some(1040),
            Some(v2),
            v1(9, 99),
        )
        .await
        .expect("move-head");
        assert_eq!(stale, None);
        assert_eq!((head().await, read().await), (now, v1(3, 40)));
        // Unguarded: put with the commit.
        let moved = move_head_on(
            store,
            Arc::clone(&refs),
            &Volume::plain(vol),
            0,
            None,
            None,
            v1(4, 41),
        )
        .await
        .expect("move-head");
        assert!(moved.is_some());
        assert_eq!(read().await, v1(4, 41));
        // The command takes only the forms whose bytes it knows before the
        // commit.
        for r in [format!("{s}:3:40"), "none".to_string()] {
            let a = parse(&args(&format!(
                "move-head --endpoint e --bucket b --volume v --at 0 --group 1 --row {r}"
            )))
            .expect("parse");
            let err = move_head(&a).await.expect_err("refused");
            assert!(err.why.contains("only v1:"), "{err}");
        }
    }

    #[test]
    fn holes_must_be_sector_aligned() {
        assert_eq!(parse_hole("4096:8192"), Ok((4096, 8192)));
        assert!(parse_hole("100:512").is_err());
        assert!(parse_hole("512:0").is_err());
        assert!(parse_hole("512").is_err());
    }

    #[test]
    fn each_command_names_what_it_needs() {
        let base = "--endpoint http://x --bucket b --volume v";
        assert!(parse(&args(&format!(
            "put {base} --image i --snapshot t --hole 0:512"
        )))
        .is_ok());
        assert!(parse(&args(&format!("put {base} --image i"))).is_err());
        assert!(parse(&args(&format!("get {base} --ref snap/t --out o"))).is_ok());
        assert!(parse(&args(&format!("get {base} --out o"))).is_err());
        assert!(parse(&args(&format!("refs {base}"))).is_ok());
        assert!(parse(&args(&format!("row {base}"))).is_ok());
        assert!(parse(&args(&format!("lease {base} --holder h --ttl-s 5"))).is_ok());
        assert!(parse(&args(&format!("lease {base} --holder h"))).is_err());
        assert!(parse(&args(&format!("release {base}"))).is_err());
        assert!(parse(&args(&format!("move-head {base} --at 0 --group none"))).is_ok());
        assert!(parse(&args(&format!("move-head {base} --at 0"))).is_err());
        assert!(parse(&args(&format!("set-row {base} --row none"))).is_ok());
        let a = parse(&args(&format!(
            "set-row {base} --row none --expect-row none"
        )))
        .expect("parse");
        assert_eq!(a.expect_row.as_deref(), Some("none"));
        assert_eq!(
            parse(&args(&format!("set-row {base} --row none")))
                .expect("parse")
                .expect_row,
            None
        );
        assert!(parse(&args("refs --endpoint http://x --bucket b")).is_err());
        assert!(parse(&args(&format!("copy {base}"))).is_err());
        assert!(parse(&args(&format!("refs {base} --nope 1"))).is_err());
    }

    /// The stand-in puts an image with a hole into a store; a second
    /// ref store over the same objects (node B, which has nothing else)
    /// finds `snap/t` and reads back the image with the hole in it.
    #[tokio::test]
    async fn a_put_image_reads_back_through_a_second_ref_store() {
        let dir = std::env::temp_dir().join(format!("skyzfs-nodeb-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir)
            .map_err(|e| e.to_string())
            .expect("tmp dir");
        let image = dir.join("in.img");
        let back = dir.join("out.img");
        let size = 3 << 20;
        let mut want = vec![0u8; size];
        for (k, b) in want.iter_mut().enumerate() {
            // Zero runs and data runs, at block and sub-block offsets.
            if (k / 3000) % 3 != 0 {
                *b = (k % 251) as u8 + 1;
            }
        }
        std::fs::write(&image, &want).expect("write image");
        let store = skynbd_store::MemoryStore::new();
        let refs = Arc::new(ObjectRefStore::new(store.clone()));
        let vol = volume_id("vol-test");
        let hole = (2 * BLOCK as u64, 2 * BLOCK as u64);
        let p = put_image(
            store.clone(),
            refs,
            vol,
            image.to_str().expect("path"),
            &[hole],
            "t",
        )
        .await
        .expect("put");
        assert_eq!(p.size, size as u64);
        for b in &mut want[hole.0 as usize..(hole.0 + hole.1) as usize] {
            *b = 0;
        }
        let node_b = Arc::new(ObjectRefStore::new(store.clone()));
        let names: Vec<String> = node_b
            .list(vol)
            .await
            .expect("list")
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        assert!(
            names.contains(&"snap/t".to_string()) && names.contains(&"head".to_string()),
            "{names:?}"
        );
        let got = get_ref(
            store.clone(),
            Arc::clone(&node_b),
            &Volume::plain(vol),
            "snap/t",
            back.to_str().expect("path"),
        )
        .await
        .expect("get");
        assert_eq!(got, Got::Read(p.snapshot, size as u64));
        assert!(
            std::fs::read(&back).expect("read back") == want,
            "the content read back differs"
        );
        let none = get_ref(
            store.clone(),
            Arc::clone(&node_b),
            &Volume::plain(vol),
            "snap/u",
            back.to_str().expect("path"),
        )
        .await
        .expect("get");
        assert_eq!(none, Got::Absent);

        // The head moves on after the snapshot (review of #97, S6): get
        // of snap/t still reads the snapshot, and get of head the new state.
        let mut eng = Engine::open(
            store.clone(),
            Arc::clone(&node_b),
            vol,
            EngineConfig::default(),
        )
        .await
        .expect("open");
        eng.write(0, &[0xEEu8; BLOCK]).expect("write");
        let head = eng.commit(CommitKind::Flush).await.expect("commit");
        let got = get_ref(
            store.clone(),
            Arc::clone(&node_b),
            &Volume::plain(vol),
            "snap/t",
            back.to_str().expect("path"),
        )
        .await
        .expect("get");
        assert_eq!(got, Got::Read(p.snapshot, size as u64));
        assert!(
            std::fs::read(&back).expect("read back") == want,
            "snap/t read the head"
        );
        let got = get_ref(
            store,
            node_b,
            &Volume::plain(vol),
            "head",
            back.to_str().expect("path"),
        )
        .await
        .expect("get");
        assert_eq!(got, Got::Read(head, size as u64));
        let mut moved = want.clone();
        moved[..BLOCK].fill(0xEE);
        assert!(
            std::fs::read(&back).expect("read back") == moved,
            "head is not the new state"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `pins` lists a ref's holders in order, and `pin none` for a ref
    /// no one pins.
    #[tokio::test]
    async fn pins_lists_the_holders_of_a_ref() {
        let (store, refs, vol, _) = put_small("pins").await;
        assert_eq!(
            pins_lines(&refs, vol, "snap/t").await,
            Ok(vec!["pin\tnone".to_string()])
        );
        for holder in ["clone:b", "clone:a"] {
            let ops = vec![RefOp::Pin {
                name: "snap/t".to_string(),
                holder: holder.to_string(),
            }];
            assert!(matches!(
                refs.transact(vol, ops).await.expect("transact"),
                TxnOutcome::Committed
            ));
        }
        let fresh = ObjectRefStore::new(store.clone());
        assert_eq!(
            pins_lines(&fresh, vol, "snap/t").await,
            Ok(vec!["pin\tclone:a".to_string(), "pin\tclone:b".to_string()])
        );
        assert_eq!(
            pins_lines(&fresh, vol, "head").await,
            Ok(vec!["pin\tnone".to_string()])
        );
    }

    /// `clone-of` reads a volume's superblock and clone base where the
    /// engine keeps them, and says `none` for each that is not there.
    #[tokio::test]
    async fn clone_of_reads_the_superblock_and_the_clone_base() {
        use skynbd_format::{CloneBase, Codec};
        let (store, _, vol, _) = put_small("cloneof").await;
        let lines = clone_of_lines(&store, &Volume::plain(vol))
            .await
            .expect("clone-of");
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert_eq!(lines[0], format!("volume\t{vol}"));
        assert!(
            lines[1].starts_with(&format!("superblock\t{}\t", 1u64 << 20)),
            "{lines:?}"
        );
        assert_eq!(lines[2], "clone_base\tnone");
        let other = volume_id("cloneof-clone");
        let cb = CloneBase {
            base_vol: vol,
            base_commit: [9u8; 32],
            created_at_ms: 1,
        };
        store
            .put(
                &skynbd_engine::keys::clone_base(other),
                cb.encode().expect("encode").into(),
            )
            .await
            .expect("put");
        assert_eq!(
            clone_of_lines(&store, &Volume::plain(other))
                .await
                .expect("clone-of"),
            vec![
                format!("volume\t{other}"),
                "superblock\tnone".to_string(),
                format!("clone_base\t{vol}\t{}", "09".repeat(32)),
            ]
        );
    }

    /// `put-manifest` puts bytes where snap-row reads the manifest of
    /// T's row, and ends 3 where T has no row.
    #[tokio::test]
    async fn put_manifest_puts_where_snap_row_reads() {
        use skyzfs_upload::publish::snap_row_key;
        let (store, refs, vol, _) = put_small("putmanifest").await;
        let m = b"0123  a/file\n".to_vec();
        let mut row = a_snap_row();
        row.manifest_len = m.len() as u32;
        row.manifest_hash = *blake3::hash(&m).as_bytes();
        let ops = vec![RefOp::MetaPut {
            key: snap_row_key("t"),
            value: row.encode(),
        }];
        assert!(matches!(
            refs.transact(vol, ops).await.expect("transact"),
            TxnOutcome::Committed
        ));
        let out =
            std::env::temp_dir().join(format!("skyzfs-nodeb-putmanifest-{}.m", std::process::id()));
        let out = out.to_str().expect("path").to_string();
        for (bytes, ends) in [
            (m.clone(), "\tmatches"),
            ([&m[..], b"x"].concat(), "\tdiffers"),
        ] {
            let (line, code) =
                put_manifest_on(&store, &refs, &Volume::plain(vol), "t", bytes.clone())
                    .await
                    .expect("put-manifest");
            assert_eq!(code, 0);
            assert_eq!(
                line,
                format!(
                    "manifest\tput\t{}\t{}",
                    bytes.len(),
                    blake3::hash(&bytes).to_hex()
                )
            );
            let lines = snap_row_lines(&store, &refs, &Volume::plain(vol), "t", &out)
                .await
                .expect("snap-row");
            assert!(lines[2].ends_with(ends), "{lines:?}");
            assert_eq!(std::fs::read(&out).expect("written out"), bytes);
        }
        let _ = std::fs::remove_file(&out);
        let (line, code) = put_manifest_on(&store, &refs, &Volume::plain(vol), "u", m)
            .await
            .expect("put-manifest");
        assert_eq!((line.as_str(), code), ("snaprow\tnone", 3));
    }

    #[test]
    fn the_clone_commands_take_their_options() {
        let base = [
            "--endpoint",
            "e",
            "--bucket",
            "b",
            "--volume",
            "v",
            "--plain",
        ];
        let with = |cmd: &str, rest: &[&str]| {
            let argv: Vec<String> = std::iter::once(cmd)
                .chain(base.iter().copied())
                .chain(rest.iter().copied())
                .map(String::from)
                .collect();
            parse(&argv)
        };
        assert!(with("pins", &[]).is_err());
        assert_eq!(
            with("pins", &["--ref", "snap/t"]).expect("pins").reference,
            "snap/t"
        );
        assert!(with("clone-of", &[]).is_ok());
        assert!(with("put-manifest", &["--snapshot", "t"]).is_err());
        assert!(with("put-manifest", &["--file", "f"]).is_err());
        let a = with("put-manifest", &["--snapshot", "t", "--file", "f"]).expect("put-manifest");
        assert_eq!((a.snapshot.as_str(), a.file.as_str()), ("t", "f"));
    }

    /// The volume put with an image of 1 MiB, its keys, and the ref
    /// store: for the tests that take objects away.
    async fn put_small(
        name: &str,
    ) -> (
        skynbd_store::MemoryStore,
        Arc<ObjectRefStore<skynbd_store::MemoryStore>>,
        VolumeId,
        Vec<String>,
    ) {
        let dir = std::env::temp_dir().join(format!("skyzfs-nodeb-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let image = dir.join("in.img");
        std::fs::write(&image, vec![7u8; 1 << 20]).expect("write image");
        let store = skynbd_store::MemoryStore::new();
        let refs = Arc::new(ObjectRefStore::new(store.clone()));
        let vol = volume_id(name);
        put_image(
            store.clone(),
            Arc::clone(&refs),
            vol,
            image.to_str().expect("path"),
            &[],
            "t",
        )
        .await
        .expect("put");
        let _ = std::fs::remove_dir_all(&dir);
        let keys = store.list("").await.expect("list");
        (store, refs, vol, keys)
    }

    async fn get_after_removing(name: &str, gone: impl Fn(&str) -> bool) -> Got {
        let (store, refs, vol, keys) = put_small(name).await;
        let mut n = 0;
        for k in keys.iter().filter(|k| gone(k)) {
            store.delete(k).await.expect("delete");
            n += 1;
        }
        assert!(n > 0, "nothing removed among {keys:?}");
        let out =
            std::env::temp_dir().join(format!("skyzfs-nodeb-{name}-{}.out", std::process::id()));
        let got = get_ref(
            store,
            refs,
            &Volume::plain(vol),
            "snap/t",
            out.to_str().expect("path"),
        )
        .await
        .expect("get");
        let _ = std::fs::remove_file(&out);
        got
    }

    /// A listed ref whose commit is gone: the open fails (exit 4).
    #[tokio::test]
    async fn a_ref_whose_objects_are_gone_is_unreadable() {
        let got =
            get_after_removing("gone", |k| !k.ends_with("/refs") && !k.contains("/sb/")).await;
        assert!(
            matches!(got, Got::Unreadable(ref e) if e.starts_with("open ")),
            "{got:?}"
        );
        assert_eq!(exit_code(&got), 4);
    }

    /// A listed ref whose commit opens and whose data is not there, as
    /// a ref swapped before its segments were put would be (review of
    /// #97, N4): the read fails (exit 4), not the rig.
    #[tokio::test]
    async fn a_ref_whose_segments_are_gone_is_unreadable() {
        let got = get_after_removing("noseg", |k| k.contains("/seg/")).await;
        assert!(
            matches!(got, Got::Unreadable(ref e) if e.starts_with("read at ")),
            "{got:?}"
        );
        assert_eq!(exit_code(&got), 4);
    }

    #[test]
    fn exit_codes() {
        assert_eq!(exit_code(&Got::Read([0; 32], 512)), 0);
        assert_eq!(exit_code(&Got::Absent), 3);
        assert_eq!(exit_code(&Got::Unreadable(String::new())), 4);
    }

    #[test]
    fn a_store_that_does_not_answer_is_not_about_content() {
        use skynbd_store::StoreError;
        assert!(about_content(&EngineError::Store(StoreError::NotFound(
            "k".into()
        ))));
        assert!(about_content(&EngineError::Corrupt("x".into())));
        assert!(!about_content(&EngineError::Store(StoreError::Backend(
            "timeout".into()
        ))));
        assert!(!about_content(&EngineError::Conflict));
    }

    /// `rollback`'s line and exit for each outcome: the rig reads 6 (head
    /// moved under the swap) as an answer to retry or report, 3 as no
    /// snapshot, 0 with head's new commit. `Raced` comes from
    /// `Engine::rollback`'s `Conflict`, which a test cannot time.
    #[test]
    fn rollback_said_gives_each_outcome_its_line_and_exit() {
        let head = [0xab; 32];
        assert_eq!(
            rollback_said("t", &RolledBack::To(head)),
            (format!("head\t{}", "ab".repeat(32)), 0)
        );
        assert_eq!(
            rollback_said("t", &RolledBack::Absent),
            ("snap\tnone\tt".to_string(), 3)
        );
        assert_eq!(
            rollback_said("t", &RolledBack::Raced),
            ("head\tmoved".to_string(), 6)
        );
    }

    /// `rollback` (M3.8 Q8, the cache rig's crebase): head goes back to
    /// the commit `snap/T` names, as `Engine::rollback` puts it, and the
    /// row is left naming the cut it named; a snapshot that is not there
    /// is 3 and moves nothing.
    #[tokio::test]
    async fn rollback_moves_head_to_the_snapshot_and_leaves_the_row() {
        let (store, refs, vol, _) = put_small("rollback").await;
        let at_t = refs
            .get(vol, "snap/t")
            .await
            .expect("get")
            .expect("snap/t")
            .commit;
        let s = "cd".repeat(16);
        let moved = move_head_on(
            store.clone(),
            Arc::clone(&refs),
            &Volume::plain(vol),
            0,
            Some(9),
            None,
            None,
        )
        .await
        .expect("move-head")
        .expect("moved");
        let row = row_value(&row_spec(&format!("{s}:3:9")).unwrap(), Some(moved)).unwrap();
        assert_eq!(
            set_row_on(&refs, &Volume::plain(vol), row.clone(), None).await,
            Ok(true)
        );
        assert_ne!(moved, at_t);
        let back = rollback_on(store.clone(), Arc::clone(&refs), &Volume::plain(vol), "t")
            .await
            .expect("rollback");
        assert_eq!(
            rollback_said("t", &back),
            (format!("head\t{}", hex(&at_t)), 0)
        );
        let head = refs
            .get(vol, "head")
            .await
            .expect("get")
            .expect("head")
            .commit;
        assert_eq!(head, at_t);
        assert_eq!(refs.meta_get(vol, ROW_KEY).await.expect("meta_get"), row);
        let none = rollback_on(store, Arc::clone(&refs), &Volume::plain(vol), "absent")
            .await
            .expect("rollback to no snapshot");
        assert_eq!(
            rollback_said("absent", &none),
            ("snap\tnone\tabsent".to_string(), 3)
        );
        let head = refs
            .get(vol, "head")
            .await
            .expect("get")
            .expect("head")
            .commit;
        assert_eq!(head, at_t);
    }

    #[test]
    fn the_id_is_the_provisioners() {
        // skynbd-api's volume_id, the same bytes.
        let h = blake3::hash(b"vol1");
        let want = u128::from_be_bytes(h.as_bytes()[..16].try_into().unwrap_or([0; 16]));
        assert_eq!(volume_id("vol1").0, ulid::Ulid::from(want));
    }

    // ---- M4.T0a: get --commit, log --from, decode-refs (plan §4, §3).

    /// A volume of 1 MiB and three commits, each writing block 0 with
    /// another byte (1, 2, 3): the commits, oldest first.
    async fn three_commits(
        name: &str,
    ) -> (
        skynbd_store::MemoryStore,
        Arc<ObjectRefStore<skynbd_store::MemoryStore>>,
        VolumeId,
        [[u8; 32]; 3],
    ) {
        let store = skynbd_store::MemoryStore::new();
        let refs = Arc::new(ObjectRefStore::new(store.clone()));
        let vol = volume_id(name);
        let mut eng = Engine::create_volume(
            store.clone(),
            Arc::clone(&refs),
            vol,
            1 << 20,
            EngineConfig::default(),
        )
        .await
        .expect("create");
        let mut c = [[0u8; 32]; 3];
        for (i, slot) in c.iter_mut().enumerate() {
            eng.write(0, &[i as u8 + 1; BLOCK]).expect("write");
            *slot = eng.commit(CommitKind::Flush).await.expect("commit");
        }
        (store, refs, vol, c)
    }

    fn out_file(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("skyzfs-nodeb-{name}-{}.img", std::process::id()))
    }

    /// The emap of commit `from` put under the name of commit `onto`, as
    /// a writer of the bucket can (the encryption design, §1: nothing
    /// ties an emap's columns to the tree). `from`'s emap is written
    /// first, by an engine opened at it.
    async fn plant_emap(
        store: &skynbd_store::MemoryStore,
        refs: &Arc<ObjectRefStore<skynbd_store::MemoryStore>>,
        vol: VolumeId,
        from: [u8; 32],
        onto: [u8; 32],
    ) {
        let at = Engine::open_at_commit(
            store.clone(),
            Arc::clone(refs),
            vol,
            from,
            EngineConfig::default(),
        )
        .await
        .expect("open");
        at.write_emap().await.expect("the emap");
        let raw = store
            .get(&skynbd_engine::keys::emap(vol, &from), None)
            .await
            .expect("the emap");
        let header = skynbd_format::decode_emap_header(&raw).expect("its header");
        let body = skynbd_format::emap_header_end(&raw).expect("its header");
        let shards = header
            .shards
            .iter()
            .map(|&(off, len)| {
                (len > 0).then(|| {
                    let at = body + off as usize;
                    skynbd_format::decode_emap_shard(&raw[at..at + len as usize]).expect("a shard")
                })
            })
            .collect();
        let planted = skynbd_format::encode_emap(onto, header.shard_bytes, header.objects, shards)
            .expect("encoded");
        store
            .put(&skynbd_engine::keys::emap(vol, &onto), planted.into())
            .await
            .expect("planted");
    }

    /// The byte the first block of the image `get` wrote at `out` is
    /// made of; None where it is not one byte throughout.
    fn first_block(out: &std::path::Path) -> Option<u8> {
        let image = std::fs::read(out).expect("image");
        let _ = std::fs::remove_file(out);
        let block = &image[..BLOCK];
        block.iter().all(|&b| b == block[0]).then_some(block[0])
    }

    /// M4.5b: `get --commit` and `get` of a ref never take an emap (the
    /// encryption design, §1): one planted under the commit asked for,
    /// holding another commit's map, changes nothing they read. The
    /// control: an open that takes emaps reads the planted map's bytes.
    #[tokio::test]
    async fn get_never_reads_through_an_emap() {
        let (store, refs, vol, c) = three_commits("get-emap").await;
        plant_emap(&store, &refs, vol, c[2], c[1]).await;
        plant_emap(&store, &refs, vol, c[0], c[2]).await;
        let taking = Engine::open_at_commit(
            store.clone(),
            Arc::clone(&refs),
            vol,
            c[1],
            EngineConfig::default(),
        )
        .await
        .expect("open");
        let planted = taking.read(0, BLOCK as u64).await.expect("read");
        assert!(
            planted.iter().all(|&b| b == 3),
            "the control: the planted map is taken"
        );

        let out = out_file("get-emap-commit");
        let got = get_commit(
            store.clone(),
            Arc::clone(&refs),
            &Volume::plain(vol),
            c[1],
            out.to_str().expect("path"),
        )
        .await
        .expect("get");
        assert_eq!(got, Got::Read(c[1], 1 << 20));
        assert_eq!(first_block(&out), Some(2), "commit 1's, not the emap's");

        let out = out_file("get-emap-head");
        let got = get_ref(
            store,
            refs,
            &Volume::plain(vol),
            "head",
            out.to_str().expect("path"),
        )
        .await
        .expect("get");
        assert_eq!(got, Got::Read(c[2], 1 << 20));
        assert_eq!(first_block(&out), Some(3), "head's, not the emap's");
    }

    /// Plan §4, test 1: `--commit` of the middle commit reads the middle
    /// content, not head's, into an image of the volume's size.
    #[tokio::test]
    async fn get_commit_reads_that_commit_and_not_head() {
        let (store, refs, vol, c) = three_commits("getc-middle").await;
        assert_eq!(named(&refs, vol, "head").await, Some(c[2]));
        let out = out_file("getc-middle");
        let path = out.to_str().expect("path");
        let got = get_commit(store, refs, &Volume::plain(vol), c[1], path)
            .await
            .expect("get");
        assert_eq!(got, Got::Read(c[1], 1 << 20));
        let image = std::fs::read(&out).expect("image");
        let _ = std::fs::remove_file(&out);
        assert_eq!(image.len(), 1 << 20);
        assert!(image[..BLOCK].iter().all(|&b| b == 2));
        assert!(image[BLOCK..].iter().all(|&b| b == 0));
        assert_eq!(
            get_commit_said(&c[1], &got),
            (
                Some(format!("read\tcommit\t{}\t{}", hex(&c[1]), 1 << 20)),
                0
            )
        );
    }

    /// Plan §4, test 2: a commit that is not in the bucket gives 3.
    #[tokio::test]
    async fn get_commit_of_an_unknown_hash_is_3() {
        let (store, refs, vol, _) = three_commits("getc-unknown").await;
        let out = out_file("getc-unknown");
        let unknown = [0xabu8; 32];
        let got = get_commit(
            store,
            refs,
            &Volume::plain(vol),
            unknown,
            out.to_str().expect("path"),
        )
        .await
        .expect("get");
        let _ = std::fs::remove_file(&out);
        assert_eq!(got, Got::Absent);
        assert_eq!(
            get_commit_said(&unknown, &got),
            (Some(format!("commit\tnone\t{}", hex(&unknown))), 3)
        );
    }

    /// Plan §4, test 3: a commit object whose bytes were altered gives 4.
    #[tokio::test]
    async fn get_commit_of_altered_bytes_is_4() {
        let (store, refs, vol, c) = three_commits("getc-altered").await;
        let key = skynbd_engine::keys::commit(vol, &c[1]);
        let mut b = store.get(&key, None).await.expect("get").to_vec();
        let last = b.len() - 1;
        b[last] ^= 0x01;
        store.put(&key, b.into()).await.expect("put");
        let out = out_file("getc-altered");
        let got = get_commit(
            store,
            refs,
            &Volume::plain(vol),
            c[1],
            out.to_str().expect("path"),
        )
        .await
        .expect("get");
        let _ = std::fs::remove_file(&out);
        assert!(matches!(got, Got::Unreadable(_)), "{got:?}");
        assert_eq!(get_commit_said(&c[1], &got), (None, 4));
    }

    /// Plan §4, test 4: a segment below the commit that is gone gives 4.
    #[tokio::test]
    async fn get_commit_with_a_segment_gone_is_4() {
        use skynbd_format::{Codec, Commit};
        let (store, refs, vol, c) = three_commits("getc-noseg").await;
        let b = store
            .get(&skynbd_engine::keys::commit(vol, &c[1]), None)
            .await
            .expect("get");
        let commit = Commit::decode(&b).expect("decode");
        assert!(!commit.segments.is_empty());
        for s in &commit.segments {
            store
                .delete(&skynbd_engine::keys::segment(vol, s.id))
                .await
                .expect("delete");
        }
        let out = out_file("getc-noseg");
        let got = get_commit(
            store,
            refs,
            &Volume::plain(vol),
            c[1],
            out.to_str().expect("path"),
        )
        .await
        .expect("get");
        let _ = std::fs::remove_file(&out);
        assert!(
            matches!(got, Got::Unreadable(ref e) if e.starts_with("read at ")),
            "{got:?}"
        );
        assert_eq!(exit_code(&got), 4);
    }

    /// Plan §4, test 5: `get` takes exactly one of `--ref` and
    /// `--commit`, and `--commit` is 64 hex digits; `map` needs
    /// `--commit`, `log` takes `--from` as a hash.
    #[test]
    fn get_commit_map_and_log_from_parse_their_hashes() {
        let base = "--endpoint http://x --bucket b --volume v";
        let h = "0123456789abcdef".repeat(4);
        let a = parse(&args(&format!("get {base} --commit {h} --out o"))).expect("parse");
        assert_eq!(a.commit.map(|c| hex(&c)), Some(h.clone()));
        assert!(parse(&args(&format!(
            "get {base} --ref head --commit {h} --out o"
        )))
        .is_err());
        assert!(parse(&args(&format!("get {base} --out o"))).is_err());
        assert!(parse(&args(&format!("get {base} --commit {h}"))).is_err());
        for bad in [&h[..62], &h[..63], &format!("{h}00")[..], "zz", ""] {
            assert!(
                parse(&args(&format!("get {base} --commit {bad} --out o"))).is_err(),
                "--commit {bad}"
            );
            assert!(
                parse(&args(&format!("log {base} --from {bad}"))).is_err(),
                "--from {bad}"
            );
        }
        let upper = h.to_uppercase();
        assert_eq!(
            parse(&args(&format!("get {base} --commit {upper} --out o")))
                .expect("parse")
                .commit,
            parse(&args(&format!("get {base} --commit {h} --out o")))
                .expect("parse")
                .commit
        );
        assert!(parse(&args(&format!("map {base} --commit {h}"))).is_ok());
        assert!(parse(&args(&format!("map {base}"))).is_err());
        assert!(parse(&args(&format!("map --commit {h}"))).is_err());
        let a = parse(&args(&format!("log {base} --from {h}"))).expect("parse");
        assert_eq!(a.from.map(|c| hex(&c)), Some(h.clone()));
        assert_eq!(
            parse(&args(&format!("log {base}"))).expect("parse").from,
            None
        );
    }

    /// `log --from` reads a commit below head and its ancestors, in the
    /// lines `log` gives for them.
    #[tokio::test]
    async fn log_from_starts_at_the_commit_named() {
        let (store, refs, vol, c) = three_commits("logfrom").await;
        let whole = log_on(&store, &refs, vol).await.expect("log");
        assert_eq!(whole.commits[0].commit, c[2]);
        let got = log_from(&store, vol, Some(c[1])).await.expect("log");
        assert_eq!(got.unreadable, None);
        assert_eq!(got.commits[0].commit, c[1]);
        assert_eq!(got.commits[0].parent, Some(c[0]));
        assert_eq!(got.commits[..], whole.commits[1..]);
        assert_eq!(
            logged_line(&got.commits[0]),
            format!("commit\t{}\t{}\tnone\t0", hex(&c[1]), hex(&c[0]))
        );
    }

    /// The plan's orphan (§3, §7): a commit whose head swap was refused
    /// is never on head's log; `log --from` reads it, with its parent
    /// from its own object.
    #[tokio::test]
    async fn log_from_reads_an_orphan_commit_that_log_does_not() {
        let (store, _, vol, c) = three_commits("logfrom-orphan").await;
        let open = || async {
            Engine::open_ref(
                store.clone(),
                Arc::new(ObjectRefStore::new(store.clone())),
                vol,
                "head",
                EngineConfig::default(),
            )
            .await
            .expect("open")
        };
        let (mut winner, mut loser) = (open().await, open().await);
        winner.write(0, &[8; BLOCK]).expect("write");
        let won = winner.commit(CommitKind::Flush).await.expect("commit");
        let before = store
            .list(&format!(
                "{}commit/",
                skynbd_engine::keys::volume_prefix(vol)
            ))
            .await
            .expect("list");
        loser.write(BLOCK as u64, &[9; BLOCK]).expect("write");
        assert!(loser.commit(CommitKind::Flush).await.is_err());
        let after = store
            .list(&format!(
                "{}commit/",
                skynbd_engine::keys::volume_prefix(vol)
            ))
            .await
            .expect("list");
        let orphans: Vec<&String> = after.iter().filter(|k| !before.contains(k)).collect();
        assert_eq!(orphans.len(), 1, "{orphans:?}");
        let name = orphans[0].rsplit('/').next().expect("hash");
        let orphan: [u8; 32] = unhex(name).expect("hex").try_into().expect("32 bytes");
        let fresh = ObjectRefStore::new(store.clone());
        let head = log_on(&store, &fresh, vol).await.expect("log");
        assert_eq!(head.commits[0].commit, won);
        assert!(head.commits.iter().all(|l| l.commit != orphan));
        let got = log_from(&store, vol, Some(orphan)).await.expect("log");
        assert_eq!(got.unreadable, None);
        assert_eq!(got.commits[0].commit, orphan);
        assert_eq!(got.commits[0].parent, Some(c[2]));
        assert_eq!(got.commits[1..], head.commits[1..]);
    }

    /// `log` reads from head without `--from` and from the commit named
    /// with it; its lines and exit code.
    #[tokio::test]
    async fn log_takes_its_start_from_from() {
        let (store, refs, vol, c) = three_commits("logfrom-of").await;
        let head = log_of(&store, &refs, vol, None).await.expect("log");
        assert_eq!(head.commits[0].commit, c[2]);
        let from = log_of(&store, &refs, vol, Some(c[0])).await.expect("log");
        assert_eq!(from.commits[0].commit, c[0]);
        let (lines, code) = log_said(&from);
        assert_eq!(code, 0);
        assert_eq!(lines[0], logged_line(&from.commits[0]));
        assert_eq!(lines.len(), from.commits.len());
        let gone = log_of(&store, &refs, vol, Some([0xcd; 32]))
            .await
            .expect("log");
        assert_eq!(log_said(&gone), (vec![], 4));
        let empty = Log {
            commits: vec![],
            unreadable: None,
        };
        assert_eq!(log_said(&empty), (vec!["commit\tnone".to_string()], 0));
    }

    /// `log --from` of a hash not in the bucket, or of bytes of another
    /// hash, reads nothing and says why (exit 4).
    #[tokio::test]
    async fn log_from_a_commit_it_cannot_read_is_unreadable() {
        let (store, _, vol, c) = three_commits("logfrom-gone").await;
        let got = log_from(&store, vol, Some([0xcd; 32])).await.expect("log");
        assert!(got.commits.is_empty());
        assert!(got.unreadable.expect("why").contains("is not there"));
        let key = skynbd_engine::keys::commit(vol, &c[1]);
        let theirs = store
            .get(&skynbd_engine::keys::commit(vol, &c[0]), None)
            .await
            .expect("get");
        store.put(&key, theirs).await.expect("put");
        let got = log_from(&store, vol, Some(c[1])).await.expect("log");
        assert!(got.commits.is_empty());
        assert!(got
            .unreadable
            .expect("why")
            .contains("bytes of another hash"));
    }

    fn a_refs_object() -> skynbd_format::RefsObject {
        skynbd_format::RefsObject {
            refs: vec![
                ("head".into(), [0x11; 32], 7),
                ("snap/t".into(), [0x22; 32], 2),
            ],
            pins: vec![("snap/t".into(), "clone:c1".into())],
            meta: vec![
                ("skyzfs/cut".into(), vec![1, 2, 3]),
                ("skyzfs/snap/t".into(), vec![]),
            ],
            owner: Some(("node-a:m1".into(), 4, 1_700_000_000_123)),
        }
    }

    /// `decode-refs` prints every row of the body, in its order, with
    /// each meta row's length and BLAKE3.
    #[test]
    fn decode_refs_prints_every_row() {
        use skynbd_format::Codec;
        let body = a_refs_object().encode().expect("encode");
        let lines = decode_refs_lines(&body, &Volume::plain(volume_id("any"))).expect("decode");
        assert_eq!(
            lines,
            vec![
                format!("ref\thead\t{}\t7", hex(&[0x11; 32])),
                format!("ref\tsnap/t\t{}\t2", hex(&[0x22; 32])),
                "pin\tsnap/t\tclone:c1".to_string(),
                format!("meta\tskyzfs/cut\t3\t{}", blake3::hash(&[1, 2, 3]).to_hex()),
                format!("meta\tskyzfs/snap/t\t0\t{}", blake3::hash(&[]).to_hex()),
                "owner\tnode-a:m1\t4\t1700000000123".to_string(),
            ]
        );
        let none = skynbd_format::RefsObject {
            owner: None,
            ..a_refs_object()
        };
        let lines = decode_refs_lines(
            &none.encode().expect("encode"),
            &Volume::plain(volume_id("any")),
        )
        .expect("decode");
        assert_eq!(lines.last().map(String::as_str), Some("owner\tnone"));
    }

    /// A body that does not decode (cut short, another magic, not a
    /// body at all) is refused, which `decode-refs` ends with 4.
    #[test]
    fn decode_refs_refuses_what_does_not_decode() {
        use skynbd_format::Codec;
        let body = a_refs_object().encode().expect("encode");
        for bad in [
            &body[..body.len() / 2],
            &body[..4],
            &b""[..],
            &b"not a refs object at all"[..],
            &skynbd_format::CloneBase {
                base_vol: volume_id("x"),
                base_commit: [0; 32],
                created_at_ms: 0,
            }
            .encode()
            .expect("encode")[..],
        ] {
            assert!(
                decode_refs_lines(bad, &Volume::plain(volume_id("any"))).is_err(),
                "{bad:?}"
            );
        }
    }

    /// The body the refs store PUTs, read from the bucket as the proxy
    /// keeps it: every ref, pin and meta row, and the lease.
    #[tokio::test]
    async fn decode_refs_reads_the_body_the_refs_store_puts() {
        let (store, refs, vol, _) = put_small("decode-refs").await;
        let ops = vec![
            RefOp::Pin {
                name: "snap/t".into(),
                holder: "clone:c1".into(),
            },
            RefOp::MetaPut {
                key: ROW_KEY.into(),
                value: vec![5; 66],
            },
        ];
        assert_eq!(
            refs.transact(vol, ops).await.expect("transact"),
            TxnOutcome::Committed
        );
        let LeaseOutcome::Acquired(l) = refs
            .lease_acquire(vol, "node-a", 30_000)
            .await
            .expect("lease")
        else {
            panic!("lease held");
        };
        let body = store
            .get(&skynbd_refs::refs_key(vol), None)
            .await
            .expect("refs object");
        let lines = decode_refs_lines(&body, &Volume::plain(volume_id("any"))).expect("decode");
        for (name, v) in refs.list(vol).await.expect("list") {
            let want = format!("ref\t{name}\t{}\t{}", hex(&v.commit), v.generation);
            assert!(lines.contains(&want), "{want} not in {lines:?}");
        }
        assert!(lines.contains(&"pin\tsnap/t\tclone:c1".to_string()));
        assert!(lines.contains(&format!(
            "meta\t{ROW_KEY}\t66\t{}",
            blake3::hash(&[5; 66]).to_hex()
        )));
        assert_eq!(
            lines.last(),
            Some(&format!("owner\tnode-a\t{}\t{}", l.epoch, l.expires_at_ms))
        );
    }

    /// `decode-refs` on a file: 0 for a body, 4 for one that does not
    /// decode, the rig's own error for a file that is not there.
    #[tokio::test]
    async fn decode_refs_ends_with_0_or_4() {
        use skynbd_format::Codec;
        let dir = std::env::temp_dir().join(format!("skyzfs-nodeb-decode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let good = dir.join("good.bin");
        let bad = dir.join("bad.bin");
        std::fs::write(&good, a_refs_object().encode().expect("encode")).expect("write");
        std::fs::write(&bad, b"cut sh").expect("write");
        let with = |f: &std::path::Path| {
            parse(&args(&format!("decode-refs --file {}", f.display()))).expect("parse")
        };
        assert_eq!(decode_refs(&with(&good)).await, Ok(0));
        assert_eq!(decode_refs(&with(&bad)).await, Ok(4));
        assert!(decode_refs(&with(&dir.join("absent.bin"))).await.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A refs body framed with a version this build does not know (the
    /// codec's version is 1) is refused, and `decode-refs` ends with 4,
    /// not with a reading of rows it may misread (the review of #301).
    #[tokio::test]
    async fn decode_refs_refuses_an_unknown_frame_version() {
        use skynbd_format::Codec;
        let mut body = a_refs_object().encode().expect("encode");
        assert_eq!(u16::from_le_bytes([body[4], body[5]]), 1);
        // Version 2 is the sealed refs object's since M4.5e1: a plain
        // read refuses it as encrypted (exit 2, M4.5f8); 3 is unknown.
        let dir =
            std::env::temp_dir().join(format!("skyzfs-nodeb-decode-v2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        for (version, code) in [(3u16, 4u8), (2, 2)] {
            body[4..6].copy_from_slice(&version.to_le_bytes());
            assert!(decode_refs_lines(&body, &Volume::plain(volume_id("any"))).is_err());
            let f = dir.join(format!("v{version}.bin"));
            std::fs::write(&f, &body).expect("write");
            let a = parse(&args(&format!("decode-refs --file {}", f.display()))).expect("parse");
            match decode_refs(&a).await {
                Ok(got) => assert_eq!((version, got), (version, code)),
                Err(e) => {
                    assert_eq!((version, e.code), (version, code), "{e}");
                    assert!(e.why.contains(keyed::ENCRYPTED_WORDS), "{e}");
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An option that the command does not take is a usage error, even
    /// with a valid hash: `--commit` on `log`, `--from` on `get` and
    /// `map` (Codex on #301, P3). Before, each was read and ignored, so
    /// `log --commit H` read head's log and not H's.
    #[test]
    fn a_hash_under_the_wrong_option_is_refused() {
        let base = "--endpoint http://x --bucket b --volume v";
        let h = "0123456789abcdef".repeat(4);
        assert!(parse(&args(&format!("log {base} --commit {h}"))).is_err());
        assert!(parse(&args(&format!("log {base} --from {h} --commit {h}"))).is_err());
        assert!(parse(&args(&format!("get {base} --ref head --from {h} --out o"))).is_err());
        assert!(parse(&args(&format!(
            "get {base} --commit {h} --from {h} --out o"
        )))
        .is_err());
        assert!(parse(&args(&format!("map {base} --commit {h} --from {h}"))).is_err());
        for cmd in ["refs", "row", "pins --ref head", "clone-of"] {
            assert!(
                parse(&args(&format!("{cmd} {base} --commit {h}"))).is_err(),
                "{cmd} --commit"
            );
            assert!(
                parse(&args(&format!("{cmd} {base} --from {h}"))).is_err(),
                "{cmd} --from"
            );
        }
        assert!(parse(&args(&format!("decode-refs --file f --commit {h}"))).is_err());
        assert!(parse(&args(&format!("decode-refs --file f --from {h}"))).is_err());
        // The commands that take them still do.
        assert!(parse(&args(&format!("log {base} --from {h}"))).is_ok());
        assert!(parse(&args(&format!("get {base} --commit {h} --out o"))).is_ok());
        assert!(parse(&args(&format!("map {base} --commit {h}"))).is_ok());
    }

    /// `decode-refs` needs `--file` and no store.
    #[test]
    fn decode_refs_takes_a_file_and_no_store() {
        let a = parse(&args("decode-refs --file body.bin")).expect("parse");
        assert_eq!(a.file, "body.bin");
        assert!(parse(&args("decode-refs")).is_err());
        assert!(parse(&args(
            "decode-refs --endpoint http://x --bucket b --volume v --file f"
        ))
        .is_ok());
    }
}
