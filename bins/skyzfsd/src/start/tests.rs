//! Step f2's tests of `serve`'s start (the plan's §5.1): D-T3's serve
//! half (`one_kdf_at_a_time_on_a_node`), D-T5
//! (`serve_unlocks_before_it_locks_memory`), D-T7's node A half
//! (`downgrades_are_refused`), D-T8's serve half
//! (`not_dumpable_not_dumped`) and D-T9's serve half
//! (`secrets_are_nowhere`); and the plants P5, P8, P29 and P-D3
//! (`plants`). D-T4 is `crate::remote`'s.
//!
//! Each property a plant must break is a `check_*` function that says
//! what failed; its test calls it with no plant set, and `plants` calls
//! it with one, where it must fail as the plan says.
//!
//! The start runs here with a recording [`Steps`]: the process is not
//! made not dumpable (but in D-T8), memory is not locked, and object
//! storage is a value. The KDF is a stand-in that records its runs in the
//! same log, so that the order of the KDF and the lock of memory is seen.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use skynbd_format::{Codec as _, NewSuperblock, Superblock, SSUP_V3_LEN};
use skyzfs_crypt::{
    make_passphrase_slot, CryptError, Expectation, FrameSize, Kdf, KeyId, LineageKey, Passphrase,
    Slot, SlotParams, SlotPosition, Suite, VolumeKey, KDF_OUT_LEN, SALT_LEN, SLOT_POSITIONS,
};
use skyzfs_keys::{Holder, LockConfig};
use skyzfs_local::fs::FsDir;
use skyzfs_local::volume::{Policy, Volume};

use super::{prepare, Key, Refused, Started, Step, Steps, SB_COPY};
use crate::cli::{Exit, Serve};
use crate::remote::{Encryption, Remote};

mod accept;
mod key;

/// What the start did, in order: its steps, the KDF's runs, its
/// requests of object storage and what it said.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Event {
    Step(Step),
    Kdf,
    Request,
    Said(String),
}

type Log = Rc<RefCell<Vec<Event>>>;

/// The stand-in KDF: BLAKE3 in XOF mode over the passphrase, the salt
/// and the parameters; each run recorded where it has a log.
#[derive(Default)]
struct Stub {
    log: Option<Log>,
}

impl Kdf for Stub {
    fn derive(
        &self,
        passphrase: &Passphrase,
        salt: &[u8; SALT_LEN],
        params: SlotParams,
        out: &mut [u8; KDF_OUT_LEN],
    ) -> Result<(), CryptError> {
        if let Some(log) = &self.log {
            log.borrow_mut().push(Event::Kdf);
        }
        let mut h = blake3::Hasher::new();
        h.update(passphrase.as_bytes());
        h.update(salt);
        h.update(&params.m_kib.to_be_bytes());
        h.update(&params.t.to_be_bytes());
        h.update(&params.p.to_be_bytes());
        h.finalize_xof().fill(out);
        Ok(())
    }
}

/// The steps of a test's start: recorded; `sb/0` as `store` says; at
/// the lock of memory, whether the KDF lock in `lock` is free; the
/// process made not dumpable only where `real_dumpable`.
struct Recorded {
    log: Log,
    store: Result<Option<Vec<u8>>, String>,
    lock: Option<LockConfig>,
    real_dumpable: bool,
    /// `PR_GET_DUMPABLE` as the step after step 1 saw it.
    dumpable_after_step_1: Option<Option<bool>>,
}

impl Recorded {
    fn new(log: &Log) -> Recorded {
        Recorded {
            log: Rc::clone(log),
            store: Err("no store in this test".into()),
            lock: None,
            real_dumpable: false,
            dumpable_after_step_1: None,
        }
    }
}

impl Steps for Recorded {
    fn not_dumpable(&mut self) -> std::io::Result<()> {
        if self.real_dumpable {
            skyzfs_keys::not_dumpable()?;
        }
        Ok(())
    }

    fn superblock(&mut self, _: &Remote) -> Result<Option<Vec<u8>>, String> {
        self.log.borrow_mut().push(Event::Request);
        self.store.clone()
    }

    fn lock_all_memory(&mut self) -> std::io::Result<()> {
        if let Some(lock) = &self.lock {
            let free = LockConfig {
                wait: Duration::from_millis(50),
                ..lock.clone()
            };
            let holder = Holder {
                command: "test",
                volume: "at the lock of memory",
            };
            if skyzfs_keys::acquire(&free, &holder, &mut |_| {}).is_err() {
                self.say("the KDF lock is held at the lock of memory");
            }
        }
        Ok(())
    }

    fn done(&mut self, step: Step) {
        if step == Step::Remote && self.real_dumpable {
            self.dumpable_after_step_1 = Some(skyzfs_keys::is_dumpable().ok().flatten());
        }
        self.log.borrow_mut().push(Event::Step(step));
    }

    fn say(&mut self, line: &str) {
        self.log.borrow_mut().push(Event::Said(line.to_owned()));
    }
}

/// The test's lineage id.
const LINEAGE: [u8; 16] = [
    0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x4b, 0x4c, 0x4d, 0x4e, 0x4f,
];

/// The test volume's size.
const SIZE: u64 = 1 << 30;

/// The test volume's name in object storage.
const NAME: &str = "pg-data";

/// The passphrase the tests' volumes are made with: 4093 bytes, so that
/// its length is a number no line has otherwise (D-T9).
fn passphrase() -> Vec<u8> {
    let mut p: Vec<u8> = b"skyzfs-f2-the-passphrase-"
        .iter()
        .copied()
        .cycle()
        .take(4093)
        .collect();
    p[4092] = b'!';
    p
}

/// The test key, with volume key bytes `vk`.
fn key_of(vk: u8) -> LineageKey {
    LineageKey::new(
        VolumeKey::from_bytes(&[vk; 32]),
        LINEAGE,
        KeyId(1),
        Suite::One,
        FrameSize::K64,
    )
}

/// What `remote` pins of the key with bytes `vk`.
fn encryption_of(vk: u8) -> Encryption {
    Encryption {
        suite: Suite::One,
        frame: FrameSize::K64,
        expect: Expectation {
            lineage: LINEAGE,
            key_id: KeyId(1),
            kcv: key_of(vk).kcv().expect("a KCV"),
        },
    }
}

/// The volume's place, encrypted with the key `vk`, or plain.
fn remote(vk: Option<u8>) -> Remote {
    let plain = Remote::new("http://127.0.0.1:9", "volumes", NAME).expect("a place");
    match vk {
        Some(vk) => plain.encrypted(encryption_of(vk)),
        None => plain,
    }
}

fn at(n: u8) -> SlotPosition {
    SlotPosition::new(n).expect("a position")
}

/// The volume's superblock under the key `vk`, of `size` bytes, with a
/// slot for `pass` at position 0 (floor parameters, the stand-in KDF).
fn superblock_of(vk: u8, size: u64, pass: &[u8]) -> Vec<u8> {
    let slot = make_passphrase_slot(
        &Stub::default(),
        &Passphrase::new(pass.to_vec()),
        &key_of(vk),
        at(0),
        SlotParams::FLOOR,
    )
    .expect("a slot");
    let mut slots: [Option<Slot>; SLOT_POSITIONS] = Default::default();
    slots[0] = Some(slot);
    NewSuperblock {
        plain: Superblock {
            vol_id: remote(None).id,
            size,
            format_major: 1,
            created_at_ms: 1_753_000_000_000,
            shard_bytes: 64 << 20,
        },
        generation: 1,
        slots,
    }
    .encode(&key_of(vk), remote(None).id)
    .expect("a superblock")
}

/// The test volume's superblock: key 7, the volume's size, the test's
/// passphrase. Made once: a slot's salt is drawn fresh each time.
fn superblock() -> Vec<u8> {
    static MADE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    MADE.get_or_init(|| superblock_of(7, SIZE, &passphrase()))
        .clone()
}

/// A volume's directory: the volume file (`policy`), `remote`, and
/// `sb.copy` where given, in a directory beside a passphrase file and a
/// lock directory not yet made.
struct Volumed {
    keep: tempfile::TempDir,
}

impl Volumed {
    fn new(policy: Policy, remote: Option<&Remote>, sb_copy: Option<&[u8]>) -> Volumed {
        let keep = tempfile::tempdir().expect("a directory");
        let dir = keep.path().join("volume");
        std::fs::create_dir(&dir).expect("the volume's directory");
        let volume = Volume {
            id: [1; 16],
            size: SIZE,
            block_size: 4096,
            write_unit: 4096,
            identity: [2; 16],
            policy,
            bound: None,
        };
        volume
            .create(&FsDir::new(&dir).expect("a directory"))
            .expect("a volume file");
        if let Some(remote) = remote {
            crate::remote::write(&dir, remote).expect("remote");
        }
        if let Some(bytes) = sb_copy {
            std::fs::write(dir.join(SB_COPY), bytes).expect("sb.copy");
        }
        let made = Volumed { keep };
        made.passphrase_file(&passphrase());
        made
    }

    fn dir(&self) -> PathBuf {
        self.keep.path().join("volume")
    }

    fn lock_dir(&self) -> PathBuf {
        self.keep.path().join("lock")
    }

    fn pass_path(&self) -> PathBuf {
        self.keep.path().join("pass")
    }

    /// The passphrase file, mode 0600, holding `pass` and a newline.
    fn passphrase_file(&self, pass: &[u8]) {
        use std::os::unix::fs::PermissionsExt;
        let mut bytes = pass.to_vec();
        bytes.push(b'\n');
        std::fs::write(self.pass_path(), bytes).expect("the passphrase file");
        std::fs::set_permissions(self.pass_path(), std::fs::Permissions::from_mode(0o600))
            .expect("its mode");
    }

    /// `serve --dir DIR` with `extra`, the passphrase file as its source
    /// where `source`, and the lock in [`Volumed::lock_dir`].
    fn serve(&self, source: bool, extra: &str) -> Serve {
        let key = if source {
            format!(
                "--passphrase-file {} --kdf-lock-dir {}",
                self.pass_path().display(),
                self.lock_dir().display()
            )
        } else {
            String::new()
        };
        let line = format!("serve --dir {} {key} {extra}", self.dir().display());
        match crate::cli::parse(line.split_whitespace().map(String::from)) {
            Ok(crate::cli::Command::Serve(serve)) => serve,
            other => panic!("{line}: {other:?}"),
        }
    }
}

/// A start of `serve` with `steps`, the stand-in KDF recording into the
/// steps' log.
fn start(serve: &Serve, steps: &mut Recorded) -> Result<Started, Refused> {
    let kdf = Stub {
        log: Some(Rc::clone(&steps.log)),
    };
    prepare(serve, steps, &kdf)
}

/// A start of `serve`, with object storage as `store`, and its log.
fn started(
    serve: &Serve,
    store: Result<Option<Vec<u8>>, String>,
) -> (Result<Started, Refused>, Vec<Event>) {
    let log = Log::default();
    let mut steps = Recorded::new(&log);
    steps.store = store;
    steps.lock = serve.key.source.as_ref().map(|_| serve.key.lock.clone());
    let got = start(serve, &mut steps);
    let events = log.borrow().clone();
    (got, events)
}

/// The steps and runs of `events`, without what was said.
fn order(events: &[Event]) -> Vec<Event> {
    events
        .iter()
        .filter(|e| !matches!(e, Event::Said(_)))
        .cloned()
        .collect()
}

fn count(events: &[Event], what: &Event) -> usize {
    events.iter().filter(|e| *e == what).count()
}

fn said(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Said(line) => Some(line.clone()),
            _ => None,
        })
        .collect()
}

/// `Ok` where `cond`, else `Err(why)`.
fn ensure(cond: bool, why: impl FnOnce() -> String) -> Result<(), String> {
    if cond {
        Ok(())
    } else {
        Err(why())
    }
}

/// The start refused with `exit`, and its words.
fn refused_with(got: Result<Started, Refused>, exit: Exit, what: &str) -> Result<String, String> {
    match got {
        Err(r) if r.exit == exit => Ok(r.why),
        Err(r) => Err(format!(
            "{what}: exit {} ({}), not {}",
            r.exit.status(),
            r.why,
            exit.status()
        )),
        Ok(s) => Err(format!(
            "{what}: started ({:?}), not exit {}",
            s.key,
            exit.status()
        )),
    }
}

/// The words of every failure of steps 3 to 5.
const DOES_NOT_OPEN: &str = "the passphrase does not open this volume, or its header is damaged";

use Event::{Kdf as K, Request as R};
use Step::{
    MemoryLocked as Locked, NotDumpable as Nd, Passphrase as Pass, Remote as Rem, SbAsked, SbCopy,
    SbCopyWritten, Unlocked as Unl,
};

fn steps(list: &[Event]) -> Vec<Event> {
    list.to_vec()
}

fn s(step: Step) -> Event {
    Event::Step(step)
}

/// D-T5: the order of §1.4 with `sb.copy` in the directory: not
/// dumpable, `remote`, the passphrase, `sb.copy`, the KDF, the unlock
/// (the passphrase cleared and the KDF lock released: it is free at the
/// lock of memory), memory locked; no KDF after it, no request. A plain
/// volume: not dumpable, `remote`, memory locked.
pub(super) fn check_the_start_order() -> Result<(), String> {
    let v = Volumed::new(
        Policy::Complete,
        Some(&remote(Some(7))),
        Some(&superblock()),
    );
    let (got, events) = started(&v.serve(true, ""), Err("not asked".into()));
    let want = steps(&[s(Nd), s(Rem), s(Pass), s(SbCopy), K, s(Unl), s(Locked)]);
    let seen = order(&events);
    if let (Some(lock), Some(kdf)) = (
        seen.iter().position(|e| *e == s(Locked)),
        seen.iter().rposition(|e| *e == K),
    ) {
        ensure(kdf < lock, || {
            format!("memory locked before the KDF: {seen:?}")
        })?;
    }
    ensure(seen == want, || format!("the order {seen:?}, not {want:?}"))?;
    let lines = said(&events);
    ensure(lines.is_empty(), || format!("said {lines:?}"))?;
    match got {
        Ok(Started {
            key:
                Key::Unlocked {
                    kdf_unlocked,
                    superblock,
                    key,
                    mark: None,
                    ..
                },
            remote: Some(r),
        }) => {
            ensure(!kdf_unlocked, || "kdf_unlocked with a lock".into())?;
            ensure(superblock.bytes() == superblock_bytes(), || {
                "the superblock is not sb.copy's".into()
            })?;
            ensure(key.kcv().ok() == Some(encryption_of(7).expect.kcv), || {
                "another key".into()
            })?;
            ensure(r == remote(Some(7)), || format!("remote {r:?}"))?;
        }
        other => return Err(format!("{other:?}")),
    }
    let record = std::fs::read(v.lock_dir().join("kdf.lock")).map_err(|e| e.to_string())?;
    ensure(record.is_empty(), || "the lock's record left".into())?;

    let plain = Volumed::new(Policy::Complete, Some(&remote(None)), None);
    let (got, events) = started(&plain.serve(false, ""), Err("not asked".into()));
    let seen = order(&events);
    ensure(seen == steps(&[s(Nd), s(Rem), s(Locked)]), || {
        format!("a plain volume: {seen:?}")
    })?;
    ensure(
        matches!(
            got,
            Ok(Started {
                key: Key::Plain,
                remote: Some(_)
            })
        ),
        || "a plain volume: not plain".into(),
    )?;
    let none = Volumed::new(Policy::Complete, None, None);
    let (got, events) = started(&none.serve(false, ""), Err("not asked".into()));
    ensure(order(&events) == steps(&[s(Nd), s(Rem), s(Locked)]), || {
        format!("no place: {events:?}")
    })?;
    ensure(
        matches!(
            got,
            Ok(Started {
                key: Key::Plain,
                remote: None
            })
        ),
        || "no place: not plain".into(),
    )
}

fn superblock_bytes() -> Vec<u8> {
    superblock()
}

/// D-T5: an `sb.copy` that does not open is exit 19 with the one
/// message, memory not locked, nothing asked: another passphrase (one
/// KDF), one byte of the size changed (the MAC fails after the KDF: the
/// size is not acted on before it), one byte short (no KDF).
pub(super) fn check_a_sb_copy_that_does_not_open() -> Result<(), String> {
    let pass = passphrase();
    let mut sized = superblock();
    sized[31] ^= 1;
    let cases: [(&str, Vec<u8>, &[u8], usize); 4] = [
        ("another passphrase", superblock(), b"not the passphrase", 1),
        ("a sb.copy with its size changed", sized, &pass, 1),
        (
            "a sb.copy one byte short",
            superblock()[..SSUP_V3_LEN - 1].to_vec(),
            &pass,
            0,
        ),
        (
            "another volume's size, MACed",
            superblock_of(7, SIZE * 2, &pass),
            &pass,
            1,
        ),
    ];
    for (what, bytes, pass, kdfs) in cases {
        let v = Volumed::new(Policy::Complete, Some(&remote(Some(7))), Some(&bytes));
        v.passphrase_file(pass);
        let (got, events) = started(&v.serve(true, ""), Err("not asked".into()));
        if what == "another volume's size, MACed" {
            let why = refused_with(got, Exit::Error, what)?;
            ensure(why.contains("of a volume of 2147483648 bytes"), || {
                format!("{what}: {why}")
            })?;
        } else {
            let why = refused_with(got, Exit::DoesNotOpen, what)?;
            ensure(why == DOES_NOT_OPEN, || format!("{what}: {why}"))?;
        }
        ensure(count(&events, &s(Locked)) == 0, || {
            format!("{what}: memory locked")
        })?;
        ensure(count(&events, &R) == 0, || {
            format!("{what}: asked of storage")
        })?;
        ensure(count(&events, &K) == kdfs, || {
            format!("{what}: {} KDF runs, not {kdfs}", count(&events, &K))
        })?;
    }
    Ok(())
}

/// D-T5: no `sb.copy`. Object storage gives `sb/0`: it is unlocked and
/// written as `sb.copy` (mode 0600, the bytes read), all before memory
/// is locked; one that does not open is 19, and no `sb.copy` written.
/// Storage that does not answer, or holds none: refused (exit 1, naming
/// `sb.copy` and `key restore-header`), no KDF; with
/// `--serve-without-upload` served with no key and a warning; a `cache`
/// volume refused all the same.
pub(super) fn check_a_start_with_no_sb_copy() -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let v = Volumed::new(Policy::Complete, Some(&remote(Some(7))), None);
    let (got, events) = started(&v.serve(true, ""), Ok(Some(superblock())));
    let want = steps(&[
        s(Nd),
        s(Rem),
        s(Pass),
        s(SbAsked),
        R,
        K,
        s(Unl),
        s(SbCopyWritten),
        s(Locked),
    ]);
    ensure(order(&events) == want, || {
        format!("sb/0 read: {:?}", order(&events))
    })?;
    ensure(
        matches!(
            got,
            Ok(Started {
                key: Key::Unlocked { .. },
                ..
            })
        ),
        || format!("sb/0 read: {got:?}"),
    )?;
    let copy = std::fs::read(v.dir().join(SB_COPY)).map_err(|e| e.to_string())?;
    ensure(copy == superblock(), || "sb.copy is not sb/0".into())?;
    let mode = std::fs::metadata(v.dir().join(SB_COPY))
        .map_err(|e| e.to_string())?
        .mode()
        & 0o7777;
    ensure(mode == 0o600, || format!("sb.copy has mode {mode:o}"))?;

    let v = Volumed::new(Policy::Complete, Some(&remote(Some(7))), None);
    v.passphrase_file(b"not the passphrase");
    let (got, events) = started(&v.serve(true, ""), Ok(Some(superblock())));
    refused_with(got, Exit::DoesNotOpen, "sb/0 that does not open")?;
    ensure(!v.dir().join(SB_COPY).exists(), || {
        "sb.copy written from a sb/0 that does not open".into()
    })?;
    ensure(count(&events, &s(Locked)) == 0, || "memory locked".into())?;

    for (what, store) in [
        ("no answer", Err("timed out".to_owned())),
        ("no sb/0", Ok(None)),
    ] {
        let v = Volumed::new(Policy::Complete, Some(&remote(Some(7))), None);
        let (got, events) = started(&v.serve(true, ""), store.clone());
        let why = refused_with(got, Exit::Error, what)?;
        ensure(
            why.contains(SB_COPY) && why.contains("key restore-header"),
            || format!("{what}: {why}"),
        )?;
        ensure(count(&events, &K) == 0, || format!("{what}: a KDF ran"))?;
        ensure(count(&events, &s(Locked)) == 0, || {
            format!("{what}: memory locked")
        })?;
        let (got, events) = started(&v.serve(true, "--serve-without-upload"), store.clone());
        ensure(
            matches!(
                got,
                Ok(Started {
                    key: Key::Unavailable,
                    ..
                })
            ),
            || format!("{what}, --serve-without-upload: {got:?}"),
        )?;
        ensure(count(&events, &s(Locked)) == 1, || {
            format!("{what}, --serve-without-upload: memory not locked")
        })?;
        ensure(
            said(&events)
                .iter()
                .any(|l| l.contains("served with no upload")),
            || format!("{what}, --serve-without-upload: said {:?}", said(&events)),
        )?;
        let cache = Volumed::new(Policy::Cache, Some(&remote(Some(7))), None);
        let (got, _) = started(&cache.serve(true, "--serve-without-upload"), store);
        let why = refused_with(got, Exit::Error, &format!("{what}, a cache volume"))?;
        ensure(why.contains("cache volume"), || format!("{what}: {why}"))?;
    }
    Ok(())
}

#[test]
fn serve_unlocks_before_it_locks_memory() {
    let failed: Vec<String> = [
        (
            "the order",
            check_the_start_order as fn() -> Result<(), String>,
        ),
        ("does not open", check_a_sb_copy_that_does_not_open),
        ("no sb.copy", check_a_start_with_no_sb_copy),
    ]
    .iter()
    .filter_map(|(what, check)| check().err().map(|why| format!("{what}: {why}")))
    .collect();
    assert!(failed.is_empty(), "{failed:#?}");
}

/// D-T7, node A: with an encrypted `remote`, an `sb.copy` that is a plain
/// superblock (SSUP v2) or another key's (the same passphrase, lineage
/// and key id; another VK and so another KCV) does not open (19); a
/// plain `remote` (version 1) beside an `sb.copy` is refused (exit 2)
/// with nothing read, and so is a source given to a plain volume; an
/// encrypted `remote` with no source given is refused (exit 2) before
/// anything is read. (SREF v1 under an encrypted `remote` is the
/// uploader's, step f3.)
pub(super) fn check_downgrades_are_refused() -> Result<(), String> {
    let v2 = Superblock {
        vol_id: remote(None).id,
        size: SIZE,
        format_major: 1,
        created_at_ms: 1_753_000_000_000,
        shard_bytes: 64 << 20,
    }
    .encode()
    .map_err(|e| e.to_string())?;
    let another = superblock_of(9, SIZE, &passphrase());
    for (what, bytes, kdfs) in [
        ("a plain superblock (SSUP v2) as sb.copy", v2, 0),
        ("another key's sb.copy", another, 1),
    ] {
        let v = Volumed::new(Policy::Complete, Some(&remote(Some(7))), Some(&bytes));
        let (got, events) = started(&v.serve(true, ""), Err("not asked".into()));
        let why = refused_with(got, Exit::DoesNotOpen, what).map_err(|e| format!("{e}; opened"))?;
        ensure(why == DOES_NOT_OPEN, || format!("{what}: {why}"))?;
        ensure(count(&events, &K) == kdfs, || {
            format!("{what}: {} KDF runs", count(&events, &K))
        })?;
    }
    let v = Volumed::new(Policy::Complete, Some(&remote(None)), Some(&superblock()));
    let (got, events) = started(&v.serve(false, ""), Err("not asked".into()));
    let why = refused_with(got, Exit::Usage, "a plain remote beside sb.copy")?;
    ensure(why.contains(SB_COPY), || why.clone())?;
    ensure(order(&events) == steps(&[s(Nd), s(Rem)]), || {
        format!("a plain remote beside sb.copy: {events:?}")
    })?;
    let v = Volumed::new(Policy::Complete, Some(&remote(None)), None);
    let (got, _) = started(&v.serve(true, ""), Err("not asked".into()));
    let why = refused_with(got, Exit::Usage, "a source for a plain volume")?;
    ensure(why.contains("names no encryption"), || why.clone())?;
    let v = Volumed::new(
        Policy::Complete,
        Some(&remote(Some(7))),
        Some(&superblock()),
    );
    let (got, events) = started(&v.serve(false, ""), Err("not asked".into()));
    let why = refused_with(got, Exit::Usage, "no source")?;
    ensure(why.contains("--passphrase-file"), || why.clone())?;
    ensure(order(&events) == steps(&[s(Nd), s(Rem)]), || {
        format!("no source: {events:?}")
    })
}

#[test]
fn downgrades_are_refused() {
    if let Err(why) = check_downgrades_are_refused() {
        panic!("{why}");
    }
}

/// D-T3, serve's half: the lock directory made 0700 and its file 0600,
/// the record cleared after; held by another, a start waits and is
/// refused at its limit (exit 2) naming the holder, with no KDF; it
/// gets the lock once the holder lets go; a lock directory that is a
/// link is refused (exit 2), no KDF; one that cannot be made runs the
/// KDF unlocked, says why, and the start says `kdf_unlocked`.
pub(super) fn check_the_serves_kdf_lock() -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let v = Volumed::new(
        Policy::Complete,
        Some(&remote(Some(7))),
        Some(&superblock()),
    );
    let serve = v.serve(true, "");
    let (got, _) = started(&serve, Err("not asked".into()));
    ensure(got.is_ok(), || format!("{got:?}"))?;
    let mode = |p: &Path| std::fs::metadata(p).map(|m| m.mode() & 0o7777);
    ensure(mode(&v.lock_dir()).ok() == Some(0o700), || {
        format!("the lock directory's mode {:?}", mode(&v.lock_dir()))
    })?;
    let file = v.lock_dir().join("kdf.lock");
    ensure(mode(&file).ok() == Some(0o600), || {
        format!("the lock file's mode {:?}", mode(&file))
    })?;

    let other = Holder {
        command: "clone",
        volume: "other",
    };
    let held = skyzfs_keys::acquire(&serve.key.lock, &other, &mut |_| {})
        .map_err(|e| format!("the test's lock: {e}"))?;
    let mut waiting = serve.clone();
    waiting.key.lock.wait = Duration::from_millis(300);
    waiting.key.lock.say_after = Duration::from_millis(100);
    let (got, events) = started(&waiting, Err("not asked".into()));
    let why = refused_with(got, Exit::Usage, "a lock held")?;
    ensure(why.contains("command clone volume other"), || {
        format!("the holder not named: {why}")
    })?;
    ensure(count(&events, &K) == 0, || {
        "a KDF ran without the lock".into()
    })?;
    ensure(
        said(&events)
            .iter()
            .any(|l| l.contains("waiting for the KDF lock")),
        || format!("the waiter said {:?}", said(&events)),
    )?;
    let letting_go = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        drop(held);
    });
    let mut patient = serve.clone();
    patient.key.lock.wait = Duration::from_secs(10);
    let began = std::time::Instant::now();
    let (got, _) = started(&patient, Err("not asked".into()));
    let waited = began.elapsed();
    letting_go
        .join()
        .map_err(|_| "the holder's thread".to_owned())?;
    ensure(got.is_ok(), || format!("after the holder let go: {got:?}"))?;
    ensure(waited >= Duration::from_millis(150), || {
        format!("did not wait for the holder: {waited:?}")
    })?;

    let linked = Volumed::new(
        Policy::Complete,
        Some(&remote(Some(7))),
        Some(&superblock()),
    );
    std::os::unix::fs::symlink(v.lock_dir(), linked.lock_dir()).map_err(|e| e.to_string())?;
    let (got, events) = started(&linked.serve(true, ""), Err("not asked".into()));
    let why = refused_with(got, Exit::Usage, "a lock directory that is a link")?;
    ensure(why.contains("is a link"), || why.clone())?;
    ensure(count(&events, &K) == 0, || "a KDF ran".into())?;

    let unmade = Volumed::new(
        Policy::Complete,
        Some(&remote(Some(7))),
        Some(&superblock()),
    );
    let mut serve = unmade.serve(true, "");
    serve.key.lock.dir = unmade.lock_dir().join("missing").join("skyzfs");
    let (got, events) = started(&serve, Err("not asked".into()));
    ensure(
        matches!(
            got,
            Ok(Started {
                key: Key::Unlocked {
                    kdf_unlocked: true,
                    ..
                },
                ..
            })
        ),
        || format!("no lock directory to be made: {got:?}"),
    )?;
    ensure(
        said(&events).iter().any(|l| l.contains("cannot be made")),
        || format!("no warning: {:?}", said(&events)),
    )
}

/// Since f3 the key reaches the uploads, the fetcher and the channel
/// (`Key::lineage_key`): an unlocked volume's key is the one unlocked,
/// and a plain volume, or one whose key could not be had, gives none (no
/// service of the latter is built: `serve` serves it with no upload).
/// Before f3 this test pinned that no plain service started for an
/// unlocked key (the review of #355); the services now take the key
/// instead (`crate::encrypted`'s tests, D-T16).
#[test]
fn an_unlocked_key_reaches_the_services() {
    let v = Volumed::new(
        Policy::Complete,
        Some(&remote(Some(7))),
        Some(&superblock()),
    );
    let (got, _) = started(&v.serve(true, ""), Err("not asked".into()));
    let unlocked = got.expect("the start").key;
    let Key::Unlocked { key, .. } = &unlocked else {
        panic!("{unlocked:?}");
    };
    let given = unlocked.lineage_key().expect("the key");
    assert!(Arc::ptr_eq(&given, key));
    assert_eq!(given.kcv(), key_of(7).kcv());
    assert!(Key::Plain.lineage_key().is_none());
    assert!(Key::Unavailable.lineage_key().is_none());
}

#[test]
fn one_kdf_at_a_time_on_a_node() {
    if let Err(why) = check_the_serves_kdf_lock() {
        panic!("{why}");
    }
}

/// Held by every test that makes this process not dumpable and reads
/// it back (`PR_SET_DUMPABLE` is the process's, and tests run on
/// threads of one process).
static DUMPABLE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Sets this process dumpable again when dropped, so that the rest of
/// the tests run as before.
struct DumpableAgain;

impl Drop for DumpableAgain {
    fn drop(&mut self) {
        let _ = rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::Dumpable);
    }
}

/// D-T8, serve's half: every serve, encrypted or plain, is not dumpable
/// from its first step on (`PR_GET_DUMPABLE` 0 at the step after it).
/// The test-hooks build paused after its read, seen from another user,
/// is the rig's (M4.5T1).
#[test]
fn not_dumpable_not_dumped() {
    let _one = DUMPABLE.lock().unwrap_or_else(|e| e.into_inner());
    let _again = DumpableAgain;
    for (what, vk, sb) in [
        ("encrypted", Some(7), Some(superblock())),
        ("plain", None, None),
    ] {
        let v = Volumed::new(Policy::Complete, Some(&remote(vk)), sb.as_deref());
        let log = Log::default();
        let mut steps = Recorded::new(&log);
        steps.real_dumpable = true;
        let got = start(&v.serve(vk.is_some(), ""), &mut steps);
        assert!(got.is_ok(), "{what}: {got:?}");
        assert_eq!(
            steps.dumpable_after_step_1,
            Some(Some(false)),
            "{what}: PR_GET_DUMPABLE after step 1"
        );
        assert_eq!(log.borrow().first(), Some(&s(Nd)), "{what}");
        let _ = rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::Dumpable);
    }
}

/// D-T9, serve's half: what a start says, the words of each refusal and
/// what it hands on (`Started`'s `Debug`) hold none of the passphrase,
/// its length, the volume key or a slot's check or wrapped key, as bytes
/// or hexadecimal: for a start that opens, one with no `sb.copy`, and
/// each refusal of steps 3 to 5, of the lock and of storage.
pub(super) fn check_secrets_are_nowhere() -> Result<(), String> {
    let sb = superblock();
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    // A slot position is its kind, its parameters (12 bytes), its salt
    // (32), its check (32) and its wrapped key (48): position 0 begins
    // at byte 99.
    let check = &sb[99 + 1 + 12 + 32..99 + 1 + 12 + 32 + 32];
    let wrapped = &sb[99 + 1 + 12 + 32 + 32..99 + 125];
    let pass = passphrase();
    let secrets: Vec<(&str, String)> = vec![
        (
            "the passphrase",
            String::from_utf8_lossy(&pass[..32]).into_owned(),
        ),
        ("the volume key", hex(&[7u8; 32])),
        (
            "the volume key's bytes",
            String::from_utf8_lossy(&[7u8; 32]).into_owned(),
        ),
        ("a slot's check", hex(check)),
        ("a slot's wrapped key", hex(wrapped)),
    ];
    let mut texts: Vec<(String, String)> = Vec::new();
    let mut run = |what: &str, serve: &Serve, store: Result<Option<Vec<u8>>, String>| {
        let (got, events) = started(serve, store);
        let mut text = said(&events).join("\n");
        match &got {
            Ok(s) => text.push_str(&format!("\n{s:?}")),
            Err(r) => text.push_str(&format!("\n{}\n{r:?}", r.why)),
        }
        texts.push((what.to_owned(), text));
    };
    let v = Volumed::new(Policy::Complete, Some(&remote(Some(7))), Some(&sb));
    run(
        "a start that opens",
        &v.serve(true, ""),
        Err("not asked".into()),
    );
    let v = Volumed::new(Policy::Complete, Some(&remote(Some(7))), None);
    run(
        "a start from sb/0",
        &v.serve(true, ""),
        Ok(Some(sb.clone())),
    );
    let v = Volumed::new(Policy::Complete, Some(&remote(Some(7))), None);
    run("no answer", &v.serve(true, ""), Err("timed out".into()));
    let v = Volumed::new(Policy::Complete, Some(&remote(Some(7))), Some(&sb));
    v.passphrase_file(&pass[..4092]);
    run(
        "another passphrase",
        &v.serve(true, ""),
        Err("not asked".into()),
    );
    let mut damaged = sb.clone();
    damaged[200] ^= 1;
    let v = Volumed::new(Policy::Complete, Some(&remote(Some(7))), Some(&damaged));
    run(
        "a damaged slot",
        &v.serve(true, ""),
        Err("not asked".into()),
    );
    let v = Volumed::new(Policy::Complete, Some(&remote(Some(9))), Some(&sb));
    run(
        "another key's remote",
        &v.serve(true, ""),
        Err("not asked".into()),
    );
    let v = Volumed::new(Policy::Complete, Some(&remote(Some(7))), Some(&sb));
    run(
        "--slot 1",
        &v.serve(true, "--slot 1"),
        Err("not asked".into()),
    );
    let v = Volumed::new(Policy::Complete, Some(&remote(Some(7))), Some(&sb));
    std::os::unix::fs::symlink("/", v.lock_dir()).map_err(|e| e.to_string())?;
    run(
        "the lock refused",
        &v.serve(true, ""),
        Err("not asked".into()),
    );
    let length = pass.len().to_string();
    for (what, text) in &texts {
        for (secret, form) in &secrets {
            ensure(!text.contains(form.as_str()), || {
                format!("{what}: {secret} in {text:?}")
            })?;
        }
        let said_length = text
            .split(|c: char| !c.is_ascii_digit())
            .any(|w| w == length);
        ensure(!said_length, || {
            format!("{what}: the passphrase's length ({length}) said: {text:?}")
        })?;
    }
    Ok(())
}

#[test]
fn secrets_are_nowhere() {
    if let Err(why) = check_secrets_are_nowhere() {
        panic!("{why}");
    }
}

mod plants {
    //! The plants of step f2 (the plan's §5.2): each set in turn, and the
    //! check the plan names must fail under it, with the failure named
    //! here. The same checks pass with no plant set (their own tests), so
    //! each failure here is the plant's.

    use super::super::plant::{plant, Plant};
    use super::*;

    /// Run `check` with `which` planted: it must fail, and with the
    /// failure named by `expect` (a part of its message).
    fn caught(which: Plant, check: fn() -> Result<(), String>, expect: &str) {
        let planted = plant(which);
        let got = check();
        drop(planted);
        match got {
            Err(why) => {
                assert!(
                    why.contains(expect),
                    "{which:?} failed, but not as expected ({expect:?}): {why}"
                );
                eprintln!("{which:?} caught: {why}");
            }
            Ok(()) => panic!("{which:?} was not caught"),
        }
    }

    /// P5 `act-before-mac`, caught by D-T5: an `sb.copy` whose size was
    /// changed is refused for its size (exit 1) before its MAC is
    /// checked, not as one that does not open.
    #[test]
    fn p5_act_before_mac_is_caught_by_d_t5() {
        caught(
            Plant::ActBeforeMac,
            check_a_sb_copy_that_does_not_open,
            "a sb.copy with its size changed: exit 1",
        );
    }

    /// P8 `trust-bucket-scheme`, caught by D-T7: with no expectation
    /// from `remote`, another key's `sb.copy` opens.
    #[test]
    fn p8_trust_bucket_scheme_is_caught_by_d_t7() {
        caught(
            Plant::TrustBucketScheme,
            check_downgrades_are_refused,
            "another key's sb.copy: started",
        );
    }

    /// P29 `secret-in-log`, caught by D-T9: the passphrase's length said.
    #[test]
    fn p29_secret_in_log_is_caught_by_d_t9() {
        caught(
            Plant::SecretInLog,
            check_secrets_are_nowhere,
            "a start that opens: the passphrase's length (4093) said",
        );
    }

    /// P-D3 `kdf-after-lock`, caught by D-T5: memory is locked before the
    /// KDF runs.
    #[test]
    fn p_d3_kdf_after_lock_is_caught_by_d_t5() {
        caught(
            Plant::KdfAfterLock,
            check_the_start_order,
            "memory locked before the KDF",
        );
    }
}
