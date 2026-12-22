//! Step f8's tests (the daemon plan's §5.1): D-T2, D-T7 and D-T16's node
//! B halves, and D-T19, each a `check_*` function that the test and the
//! plants' meta-tests share. Object storage is a store in memory, the KDF
//! a counting stand-in, the passphrase a file of the test's own.

use std::future::Future;
use std::ops::Range;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use bytes::Bytes;
use skynbd_format::{NewSuperblock, Superblock};
use skynbd_refs::{ObjectRefStore, RefOp, RefStore, TxnOutcome};
use skynbd_store::{MemoryStore, ObjectStore, Precondition};
use skynbd_types::VolumeId;
use skyzfs_crypt::{
    make_passphrase_slot, CryptError, FrameSize, Kdf, KeyId, LineageKey, Passphrase, Slot,
    SlotParams, SlotPosition, Suite, VolumeKey, KDF_OUT_LEN, SALT_LEN, SLOT_POSITIONS,
};

use skyzfs_keys::exit::DOES_NOT_OPEN;

use super::plant::{plant, Plant};
use super::*;
use crate::map::{map_said, map_with, MapGot};
use crate::pin::{NoPause, Pause, Reading, Stage};
use crate::{
    copy_ref_on, decode_refs_lines, expected_row, get_commit, get_ref, get_ref_with, hex, lease_on,
    making, manifest_line, move_head_on, move_snap_on, open_on, parse, put_made, release_on,
    rollback_on, set_row_on, snap_row_line, snap_row_lines, volume_id, Args, Got, Opened,
};

/// The passphrase of the tests' volumes.
const PASSPHRASE: &[u8] = b"skyzfs-f8-node-b-passphrase";

/// The words of every failure of steps 3 to 5.
fn does_not_open() -> String {
    skyzfs_keys::UnlockError::DoesNotOpen.to_string()
}

/// `future` on a runtime of its own, on this thread (the plants are
/// thread-local).
fn block<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime")
        .block_on(future)
}

/// The stand-in KDF: BLAKE3 in XOF mode over the passphrase, the salt and
/// the parameters; its runs counted; one that cannot run where `fails`.
#[derive(Default)]
struct Stub {
    runs: AtomicU64,
    fails: bool,
}

impl Stub {
    fn ran(&self) -> u64 {
        self.runs.load(Ordering::SeqCst)
    }
}

impl Kdf for Stub {
    fn derive(
        &self,
        passphrase: &Passphrase,
        salt: &[u8; SALT_LEN],
        params: SlotParams,
        out: &mut [u8; KDF_OUT_LEN],
    ) -> Result<(), CryptError> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        if self.fails {
            return Err(CryptError::Kdf(
                "no memory for the KDF (the stand-in)".into(),
            ));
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

/// A store that counts every request made of it.
#[derive(Clone)]
struct Counting<S> {
    inner: S,
    requests: Arc<AtomicU64>,
}

impl<S> Counting<S> {
    fn new(inner: S) -> Self {
        Self {
            inner,
            requests: Arc::new(AtomicU64::new(0)),
        }
    }

    fn asked(&self) -> u64 {
        self.requests.load(Ordering::SeqCst)
    }

    fn count(&self) {
        self.requests.fetch_add(1, Ordering::SeqCst);
    }
}

#[async_trait::async_trait]
impl<S: ObjectStore> ObjectStore for Counting<S> {
    async fn put(&self, key: &str, data: Bytes) -> skynbd_store::Result<()> {
        self.count();
        self.inner.put(key, data).await
    }

    async fn get(&self, key: &str, range: Option<Range<u64>>) -> skynbd_store::Result<Bytes> {
        self.count();
        self.inner.get(key, range).await
    }

    async fn exists(&self, key: &str) -> skynbd_store::Result<bool> {
        self.count();
        self.inner.exists(key).await
    }

    async fn list(&self, prefix: &str) -> skynbd_store::Result<Vec<String>> {
        self.count();
        self.inner.list(prefix).await
    }

    async fn delete(&self, key: &str) -> skynbd_store::Result<()> {
        self.count();
        self.inner.delete(key).await
    }

    async fn get_versioned(&self, key: &str) -> skynbd_store::Result<(Bytes, String)> {
        self.count();
        self.inner.get_versioned(key).await
    }

    async fn put_if(
        &self,
        key: &str,
        data: Bytes,
        pre: Precondition,
    ) -> skynbd_store::Result<String> {
        self.count();
        self.inner.put_if(key, data, pre).await
    }
}

/// A test's directory: passphrase files, the KDF lock, images, outputs.
struct Dir {
    dir: tempfile::TempDir,
}

impl Dir {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().expect("a directory"),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn text(&self, name: &str) -> String {
        self.path(name).to_str().expect("a path").to_owned()
    }

    /// A passphrase file `name` (mode 0600) holding `bytes`.
    fn passphrase(&self, name: &str, bytes: &[u8]) -> String {
        let path = self.path(name);
        std::fs::write(&path, bytes).expect("the passphrase file");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("its mode");
        self.text(name)
    }

    /// The tests' passphrase, with a newline, as an editor writes it.
    fn ours(&self) -> String {
        let mut bytes = PASSPHRASE.to_vec();
        bytes.push(b'\n');
        self.passphrase("pass", &bytes)
    }

    /// The KDF lock's directory.
    fn lock(&self) -> String {
        self.text("lock")
    }

    /// An image of 1 MiB: 256 KiB of 0x5a, 256 KiB of zeros, 512 KiB of
    /// 0x33.
    fn image(&self) -> (String, Vec<u8>) {
        let mut bytes = vec![0x5a_u8; 256 << 10];
        bytes.extend(vec![0u8; 256 << 10]);
        bytes.extend(vec![0x33_u8; 512 << 10]);
        std::fs::write(self.path("in.img"), &bytes).expect("the image");
        (self.text("in.img"), bytes)
    }
}

/// `words` as node B's command line, parsed.
fn args(words: &[&str]) -> Result<Args, String> {
    let argv: Vec<String> = words.iter().map(|w| (*w).to_owned()).collect();
    parse(&argv)
}

/// The place of every command line here.
const PLACE: [&str; 6] = [
    "--endpoint",
    "http://127.0.0.1:9000",
    "--bucket",
    "volumes",
    "--volume",
    "pg-data",
];

/// `cmd` on the volume `pg-data` with `more`.
fn command(cmd: &str, more: &[&str]) -> Args {
    let mut words = vec![cmd];
    words.extend(PLACE);
    words.extend(more);
    args(&words).expect("a command line")
}

/// `cmd` on `pg-data` with the passphrase file `pass` and the lock in
/// `dir`, and `more`.
fn keyed(dir: &Dir, cmd: &str, pass: &str, more: &[&str]) -> Args {
    let lock = dir.lock();
    let mut words = vec!["--passphrase-file", pass, "--kdf-lock-dir", &lock];
    words.extend(more);
    command(cmd, &words)
}

/// The id of the tests' volume.
fn id() -> VolumeId {
    volume_id("pg-data")
}

/// A volume opened with `a`, its lines said kept.
fn opened<S: ObjectStore + Clone>(store: S, a: &Args, kdf: &Stub) -> Result<Opened<S>, Failure> {
    block(open_on(store, a, kdf, &mut |_| {}))
}

/// An encrypted volume made by node B's `put` in `store`, with a recovery
/// key file in `dir`: its key, and the image's bytes.
fn put_encrypted(store: &MemoryStore, dir: &Dir) -> Result<(Arc<LineageKey>, Vec<u8>), String> {
    let (image, bytes) = dir.image();
    let pass = dir.ours();
    let recovery = dir.text("recovery");
    let a = keyed(
        dir,
        "put",
        &pass,
        &[
            "--recovery-key-file",
            &recovery,
            "--image",
            &image,
            "--snapshot",
            "t",
        ],
    );
    let kdf = Stub::default();
    let made = making(&a, &kdf, &mut |_| {}).map_err(|f| format!("put: {}", f.why))?;
    let crate::Making::Sealed(new) = &made else {
        return Err("put with a passphrase made a plain volume".into());
    };
    let key = new.vol.key.clone().ok_or("put made no key")?;
    block(put_made(store.clone(), &a, &made)).map_err(|f| format!("put: {}", f.why))?;
    if kdf.ran() != 2 {
        return Err(format!(
            "put: {} KDF runs, not 2 (the operator's and the recovery key's slots)",
            kdf.ran()
        ));
    }
    Ok((key, bytes))
}

/// A plain volume put by node B (`--plain`) in `store`.
fn put_plain(store: &MemoryStore, dir: &Dir) -> Result<Vec<u8>, String> {
    let (image, bytes) = dir.image();
    let a = command("put", &["--plain", "--image", &image, "--snapshot", "t"]);
    let made = making(&a, &Stub::default(), &mut |_| {}).map_err(|f| f.why)?;
    block(put_made(store.clone(), &a, &made)).map_err(|f| format!("put: {}", f.why))?;
    Ok(bytes)
}

/// A superblock of `vol` under `key` whose slots 0 to 6 open with other
/// passphrases at the ceiling's parameters and slot 7 with ours.
fn eight_slots(key: &LineageKey, vol: VolumeId) -> Vec<u8> {
    let mut slots: [Option<Slot>; SLOT_POSITIONS] = Default::default();
    for (n, slot) in slots.iter_mut().enumerate() {
        let n = u8::try_from(n).expect("a position");
        let pass = if n == 7 {
            PASSPHRASE.to_vec()
        } else {
            format!("another passphrase {n}").into_bytes()
        };
        *slot = Some(
            make_passphrase_slot(
                &Stub::default(),
                &Passphrase::new(pass),
                key,
                SlotPosition::new(n).expect("a position"),
                SlotParams::CEILING,
            )
            .expect("a slot"),
        );
    }
    NewSuperblock {
        plain: Superblock {
            vol_id: vol,
            size: 1 << 20,
            format_major: 1,
            created_at_ms: 1_766_000_000_000,
            shard_bytes: 1 << 30,
        },
        generation: 1,
        slots,
    }
    .encode(key, vol)
    .expect("a superblock")
}

/// The key of the lineage `vol` with volume key bytes `vk`.
fn key_of(vk: u8, vol: VolumeId) -> LineageKey {
    LineageKey::new(
        VolumeKey::from_bytes(&[vk; 32]),
        vol.0.to_bytes(),
        KeyId::FIRST,
        Suite::One,
        FrameSize::K64,
    )
}

/// `sb/0` of the tests' volume put as `bytes` in a new store.
fn bucket_with(bytes: &[u8]) -> MemoryStore {
    let store = MemoryStore::new();
    block(store.put(
        &skynbd_engine::keys::superblock(id(), 0),
        Bytes::from(bytes.to_vec()),
    ))
    .expect("sb/0 put");
    store
}

/// An open refused: its exit status and words, its KDF runs, its
/// requests.
struct Refusal {
    code: u8,
    why: String,
    runs: u64,
    asked: u64,
}

/// `a` opened over `store` counted, with `kdf`.
fn refusal(store: &MemoryStore, a: &Args, kdf: &Stub) -> Result<Refusal, String> {
    let counting = Counting::new(store.clone());
    match opened(counting.clone(), a, kdf) {
        Ok(_) => Err("opened, not refused".into()),
        Err(f) => Ok(Refusal {
            code: f.code,
            why: f.why,
            runs: kdf.ran(),
            asked: counting.asked(),
        }),
    }
}

/// D-T2, node B's half: the unlock tries the slots it is told.
fn check_the_unlock_tries_the_slots() -> Result<(), String> {
    let dir = Dir::new();
    let key = key_of(7, id());
    let sb = eight_slots(&key, id());
    let store = bucket_with(&sb);
    let pass = dir.ours();
    // Each: the passphrase's slot is the last, eight KDFs; one request.
    let kdf = Stub::default();
    let counting = Counting::new(store.clone());
    let o = opened(counting.clone(), &keyed(&dir, "refs", &pass, &[]), &kdf)
        .map_err(|f| format!("each slot: refused: {}", f.why))?;
    if kdf.ran() != 8 {
        return Err(format!("each slot: {} KDF runs, not 8", kdf.ran()));
    }
    if counting.asked() != 1 {
        return Err(format!("each slot: {} requests, not 1", counting.asked()));
    }
    if o.vol.expectation() != skynbd_refs::RefExpectation::of_key(&key) {
        return Err(format!("each slot: {:?} opened", o.vol));
    }
    // --slot 7: one.
    let kdf = Stub::default();
    opened(
        store.clone(),
        &keyed(&dir, "refs", &pass, &["--slot", "7"]),
        &kdf,
    )
    .map_err(|f| format!("--slot 7: refused: {}", f.why))?;
    if kdf.ran() != 1 {
        return Err(format!("--slot 7: {} KDF runs", kdf.ran()));
    }
    // Every failure of steps 3 to 5: the same words, exit 19.
    let words = does_not_open();
    let other = dir.passphrase("other", b"not the passphrase\n");
    let mut damaged = sb.clone();
    let last = damaged.len() - 1;
    damaged[last] ^= 1;
    let mut fails = vec![
        (
            "--slot 3",
            refusal(
                &store,
                &keyed(&dir, "refs", &pass, &["--slot", "3"]),
                &Stub::default(),
            )?,
            Some(1),
        ),
        (
            "another passphrase",
            refusal(&store, &keyed(&dir, "refs", &other, &[]), &Stub::default())?,
            Some(8),
        ),
        (
            "a damaged sb/0",
            refusal(
                &bucket_with(&damaged),
                &keyed(&dir, "refs", &pass, &[]),
                &Stub::default(),
            )?,
            None,
        ),
        (
            "an sb/0 cut short",
            refusal(
                &bucket_with(&sb[..sb.len() - 9]),
                &keyed(&dir, "refs", &pass, &[]),
                &Stub::default(),
            )?,
            Some(0),
        ),
    ];
    for (what, got, runs) in fails.drain(..) {
        if (got.code, got.why.as_str()) != (DOES_NOT_OPEN, words.as_str()) {
            return Err(format!(
                "{what}: exit {} ({}), not 19 ({words})",
                got.code, got.why
            ));
        }
        if runs.is_some_and(|runs| runs != got.runs) {
            return Err(format!("{what}: {} KDF runs, not {runs:?}", got.runs));
        }
        if got.asked != 1 {
            return Err(format!("{what}: {} requests, not 1", got.asked));
        }
    }
    // A passphrase file holding only a newline: exit 2 before any
    // request, KDF or lock.
    let fresh = Dir::new();
    let empty = fresh.passphrase("empty", b"\n");
    let got = refusal(
        &store,
        &keyed(&fresh, "refs", &empty, &[]),
        &Stub::default(),
    )?;
    if (got.code, got.runs, got.asked) != (2, 0, 0) || fresh.path("lock").exists() {
        return Err(format!(
            "an empty passphrase: exit {}, {} KDF runs, {} requests, the lock directory {}",
            got.code,
            got.runs,
            got.asked,
            if fresh.path("lock").exists() {
                "made"
            } else {
                "not made"
            }
        ));
    }
    // A KDF that could not run is not "does not open": exit 1.
    let got = refusal(
        &store,
        &keyed(&dir, "refs", &pass, &[]),
        &Stub {
            fails: true,
            ..Stub::default()
        },
    )?;
    if got.code != 1 {
        return Err(format!(
            "a KDF that cannot run: exit {} ({})",
            got.code, got.why
        ));
    }
    // No sb/0: nothing to open, exit 2, no KDF.
    let got = refusal(
        &MemoryStore::new(),
        &keyed(&dir, "refs", &pass, &[]),
        &Stub::default(),
    )?;
    if (got.code, got.runs) != (2, 0) {
        return Err(format!("no sb/0: exit {}, {} KDF runs", got.code, got.runs));
    }
    Ok(())
}

#[test]
fn the_unlock_tries_the_slots_it_is_told() {
    check_the_unlock_tries_the_slots().expect("D-T2, node B");
}

/// `words` (a command and its choice) on `pg-data`, with what the
/// command needs besides: `get` a ref and a file, `put` an image and a
/// snapshot.
fn whole<'a>(words: &[&'a str], out: &'a str) -> Vec<&'a str> {
    let mut all = words.to_vec();
    all.extend(PLACE);
    if words.first() == Some(&"put") {
        all.extend(["--image", out, "--snapshot", "t"]);
    } else {
        all.extend(["--ref", "head", "--out", out]);
    }
    all
}

/// D-T7, node B's half: a passphrase given for a plain volume is refused
/// before any KDF, `--plain` reads, and neither is refused (step f10).
fn check_downgrades_are_refused() -> Result<(), String> {
    let dir = Dir::new();
    let store = MemoryStore::new();
    let bytes = put_plain(&store, &dir)?;
    let pass = dir.ours();
    let got = refusal(&store, &keyed(&dir, "refs", &pass, &[]), &Stub::default())?;
    if got.code != 2 {
        return Err(format!(
            "a passphrase on a plain volume: exit {}, not 2 ({})",
            got.code, got.why
        ));
    }
    if !got.why.contains("is plain") || got.runs != 0 || got.asked != 1 {
        return Err(format!(
            "a passphrase on a plain volume: {} KDF runs, {} requests: {}",
            got.runs, got.asked, got.why
        ));
    }
    if dir.path("lock").exists() {
        return Err("a passphrase on a plain volume: the KDF lock was taken".into());
    }
    let out = dir.text("out.img");
    let more = ["--plain", "--ref", "snap/t", "--out", &out];
    let o = opened(store.clone(), &command("get", &more), &Stub::default())
        .map_err(|f| format!("--plain: refused: {}", f.why))?;
    let read = block(get_ref(o.store, o.refs, &o.vol, "snap/t", &out))?;
    if !matches!(read, Got::Read(..)) || std::fs::read(&out).map_err(|e| e.to_string())? != bytes {
        return Err(format!("--plain: {read:?}"));
    }
    check_neither_is_refused(&dir)?;
    // The choice on the command line.
    let lock = dir.lock();
    for (refused, words) in [
        ("both", vec!["get", "--plain", "--passphrase-file", &pass]),
        ("--slot plain", vec!["get", "--plain", "--slot", "1"]),
        ("--slot alone", vec!["get", "--slot", "1"]),
        (
            "--slot 8",
            vec!["get", "--passphrase-file", &pass, "--slot", "8"],
        ),
        ("--kdf-lock-dir plain", vec!["get", "--kdf-lock-dir", &lock]),
        (
            "--kdf-lock-wait-s 0",
            vec!["get", "--passphrase-file", &pass, "--kdf-lock-wait-s", "0"],
        ),
        (
            "a recovery key on get",
            vec!["get", "--passphrase-file", &pass, "--no-recovery-key"],
        ),
        (
            "a recovery key plain",
            vec!["put", "--plain", "--no-recovery-key"],
        ),
        (
            "put with no recovery choice",
            vec!["put", "--passphrase-file", &pass],
        ),
        (
            "put with both recovery choices",
            vec![
                "put",
                "--passphrase-file",
                &pass,
                "--no-recovery-key",
                "--recovery-key-file",
                &lock,
            ],
        ),
        (
            "--slot on put",
            vec![
                "put",
                "--passphrase-file",
                &pass,
                "--no-recovery-key",
                "--slot",
                "0",
            ],
        ),
    ] {
        if args(&whole(&words, &out)).is_ok() {
            return Err(format!("{refused}: the command line was taken"));
        }
    }
    // The controls: each choice taken where it belongs.
    let recovery = dir.text("recovery");
    for words in [
        vec!["get", "--plain"],
        vec![
            "get",
            "--passphrase-file",
            &pass,
            "--slot",
            "7",
            "--kdf-lock-dir",
            &lock,
            "--kdf-lock-wait-s",
            "5",
        ],
        vec!["put", "--plain"],
        vec!["put", "--passphrase-file", &pass, "--no-recovery-key"],
        vec![
            "put",
            "--passphrase-file",
            &pass,
            "--recovery-key-file",
            &recovery,
            "--kdf-lock-dir",
            &lock,
        ],
    ] {
        if let Err(e) = args(&whole(&words, &out)) {
            return Err(format!("{words:?}: refused: {e}"));
        }
    }
    // decode-refs: plain needs no bucket; with a passphrase it does.
    if args(&["decode-refs", "--file", &out, "--plain"]).is_err() {
        return Err("decode-refs --plain --file: refused".into());
    }
    if args(&["decode-refs", "--file", &out, "--passphrase-file", &pass]).is_ok() {
        return Err("decode-refs with a passphrase and no bucket: taken".into());
    }
    Ok(())
}

/// D-T7's "neither" row (step f10): every command with neither `--plain`
/// nor `--passphrase-file` is a usage error whose words name both, before
/// anything is read (the binary's exit 2 and the absence of any request
/// are `tests/neither_choice.rs`'s); the key's options alone are refused
/// too, under their own words.
fn check_neither_is_refused(dir: &Dir) -> Result<(), String> {
    let image = dir.text("in.img");
    let out = dir.text("neither.img");
    let hash = "01".repeat(32);
    let lines: Vec<Vec<&str>> = vec![
        vec!["put", "--image", &image, "--snapshot", "t"],
        vec!["refs"],
        vec!["get", "--ref", "snap/t", "--out", &out],
        vec!["get", "--commit", &hash, "--out", &out],
        vec!["row"],
        vec!["bucket"],
        vec!["lease", "--holder", "h", "--ttl-s", "5"],
        vec!["release", "--holder", "h"],
        vec!["move-head", "--at", "0", "--group", "none"],
        vec!["set-row", "--row", "none"],
        vec!["snap-row", "--snapshot", "t", "--out", &out],
        vec!["move-snap", "--snapshot", "t", "--to", "u"],
        vec!["rollback", "--snapshot", "t"],
        vec!["log"],
        vec!["copy-ref", "--ref", "snap/t", "--to", "other"],
        vec!["pins", "--ref", "snap/t"],
        vec!["clone-of"],
        vec!["put-manifest", "--snapshot", "t", "--file", &out],
        vec!["map", "--commit", &hash],
        vec!["objects"],
        vec!["fsck", "--exact"],
        vec!["rows", "--prefix", "p"],
    ];
    for words in lines {
        let mut all = words.clone();
        all.extend(PLACE);
        match args(&all) {
            Err(why) if why == NEITHER => {}
            got => return Err(format!("{words:?} with neither: {:?}", got.map(|a| a.cmd))),
        }
        // The control: the same line with --plain is taken.
        all.push("--plain");
        if let Err(why) = args(&all) {
            return Err(format!("{words:?} --plain: refused: {why}"));
        }
    }
    // decode-refs reads a file and no bucket: it takes the choice too.
    match args(&["decode-refs", "--file", &out]) {
        Err(why) if why == NEITHER => {}
        got => {
            return Err(format!(
                "decode-refs with neither: {:?}",
                got.map(|a| a.cmd)
            ))
        }
    }
    let lock = dir.lock();
    for (words, says) in [
        (
            vec!["get", "--slot", "1"],
            "--slot is given only with --passphrase-file",
        ),
        (
            vec!["get", "--kdf-lock-dir", &lock],
            "--kdf-lock-dir is given only with --passphrase-file",
        ),
        (
            vec!["put", "--no-recovery-key"],
            "--no-recovery-key are given only with --passphrase-file",
        ),
    ] {
        match args(&whole(&words, &out)) {
            Err(why) if why.contains(says) => {}
            got => return Err(format!("{words:?}: {:?}", got.map(|a| a.cmd))),
        }
    }
    if dir.path("neither.img").exists() || dir.path("lock").exists() {
        return Err("neither: a file was written".into());
    }
    Ok(())
}

#[test]
fn downgrades_are_refused() {
    check_downgrades_are_refused().expect("D-T7, node B");
}

/// The tools and the reads that take a reader's pin, each given `refs`
/// for `vol`: each refused before any request of `counting`.
fn each_refused(
    what: &str,
    counting: &Counting<MemoryStore>,
    refs: &Arc<ObjectRefStore<Counting<MemoryStore>>>,
    vol: &Volume,
    out: &str,
) -> Result<(), String> {
    let store = counting.clone();
    let tools: Vec<(&str, Result<(), String>)> = vec![
        (
            "move-head",
            block(move_head_on(
                store.clone(),
                Arc::clone(refs),
                vol,
                0,
                None,
                None,
                None,
            ))
            .map(drop),
        ),
        (
            "rollback",
            block(rollback_on(store.clone(), Arc::clone(refs), vol, "t")).map(drop),
        ),
        (
            "set-row",
            block(set_row_on(refs, vol, Some(vec![1]), None)).map(drop),
        ),
        (
            "move-snap",
            block(move_snap_on(refs, vol, "t", "head")).map(drop),
        ),
        (
            "copy-ref",
            block(copy_ref_on(refs, vol, "head", "rig-base")).map(drop),
        ),
        (
            "--expect-row",
            block(expected_row(refs, vol, &crate::RowSpec::Absent)).map(drop),
        ),
        (
            "lease",
            block(lease_on(&**refs, vol, "nodeb", 30_000)).map(drop),
        ),
        (
            "release",
            block(release_on(&**refs, vol, "nodeb")).map(drop),
        ),
        (
            "get --ref",
            block(get_ref(store.clone(), Arc::clone(refs), vol, "head", out)).map(drop),
        ),
        (
            "get --commit",
            block(get_commit(
                store.clone(),
                Arc::clone(refs),
                vol,
                [1; 32],
                out,
            ))
            .map(drop),
        ),
        (
            "map",
            block(map_with(
                &store,
                refs,
                vol,
                [1; 32],
                &Reading::default(),
                &mut NoPause,
            ))
            .map(drop),
        ),
    ];
    for (tool, got) in tools {
        let asked = counting.asked();
        match got {
            Err(why) if why.contains("no request made") && asked == 0 => {}
            got => {
                return Err(format!(
                    "{what}: {tool}: not refused before any request: {asked} request(s), {got:?}"
                ))
            }
        }
    }
    Ok(())
}

/// D-T16, node B's half: the rig tools and the reader pins, each given a
/// refs store of the other expectation, refused before any request; and
/// `open`'s refs store agrees with the volume it opened.
fn check_every_store_agrees() -> Result<(), String> {
    let dir = Dir::new();
    let store = MemoryStore::new();
    let (key, _) = put_encrypted(&store, &dir)?;
    let out = dir.text("out.img");
    let counting = Counting::new(store.clone());
    let plain_refs = Arc::new(ObjectRefStore::new(counting.clone()));
    let sealed_refs = Arc::new(ObjectRefStore::sealed(counting.clone(), Arc::clone(&key)));
    each_refused(
        "an encrypted volume with a plain store",
        &counting,
        &plain_refs,
        &Volume::sealed(id(), Arc::clone(&key)),
        &out,
    )?;
    each_refused(
        "a plain volume with a sealed store",
        &counting,
        &sealed_refs,
        &Volume::plain(id()),
        &out,
    )?;
    for (what, a) in [
        ("--passphrase-file", keyed(&dir, "refs", &dir.ours(), &[])),
        ("--plain", command("refs", &["--plain"])),
    ] {
        let o = opened(store.clone(), &a, &Stub::default())
            .map_err(|f| format!("{what}: refused: {}", f.why))?;
        if o.refs.expectation() != o.vol.expectation() {
            return Err(format!(
                "{what}: open's refs store expects {:?} for {:?}",
                o.refs.expectation(),
                o.vol
            ));
        }
    }
    Ok(())
}

#[test]
fn every_store_agrees_with_its_volume() {
    check_every_store_agrees().expect("D-T16, node B");
}

/// The reader rows of `vol`'s refs at a pause.
struct Readers {
    refs: Arc<ObjectRefStore<MemoryStore>>,
    seen: Vec<usize>,
}

impl Pause for Readers {
    async fn at(&mut self, stage: Stage) {
        if stage != Stage::Pinned {
            return;
        }
        let rows = self
            .refs
            .version_view(id())
            .await
            .ok()
            .flatten()
            .map(|v| v.rows.meta)
            .unwrap_or_default();
        self.seen.push(
            rows.keys()
                .filter(|k| k.starts_with(skyzfs_upload::gc::READER_PREFIX))
                .count(),
        );
    }
}

/// D-T19: node B reads an encrypted volume it put, in process on a
/// store in memory; `--plain` on it is refused.
fn check_node_b_reads_an_encrypted_volume() -> Result<(), String> {
    use skyzfs_upload::publish::{manifest_key, snap_row_key, SnapRow};
    let dir = Dir::new();
    let store = MemoryStore::new();
    let (key, bytes) = put_encrypted(&store, &dir)?;
    // put: an SSUP v3, a sealed refs object, no emap, the recovery key
    // file of position 1 that opens the volume.
    let sb0 = block(store.get(&skynbd_engine::keys::superblock(id(), 0), None))
        .map_err(|e| format!("put: sb/0: {e}"))?;
    skynbd_format::UnverifiedSuperblock::parse(&sb0)
        .and_then(|p| p.verify(&key, id(), None))
        .map_err(|e| format!("put: sb/0 is not an encrypted superblock of the key: {e}"))?;
    let keys = block(store.list("")).map_err(|e| e.to_string())?;
    if keys.iter().any(|k| k.contains("/emap/")) {
        return Err(format!("put: an emap among {keys:?}"));
    }
    let recovery = dir.path("recovery");
    let mode = std::fs::metadata(&recovery)
        .map_err(|e| format!("put: the recovery key file: {e}"))?
        .permissions()
        .mode();
    let (file, unlocking) = skyzfs_keys::RecoveryFile::read(&recovery)
        .map_err(|e| format!("put: the recovery key file: {e}"))?;
    let lock =
        skyzfs_keys::LockConfig::new(Some(dir.path("lock")), None).map_err(|e| e.to_string())?;
    let back = skyzfs_keys::Opening {
        kdf: &Stub::default(),
        lock: &lock,
        holder: skyzfs_keys::Holder {
            command: "test",
            volume: "pg-data",
        },
        volume: id(),
        slot: None,
        expect: None,
    }
    .unlock(unlocking, &sb0, &mut |_| {})
    .map_err(|e| format!("put: the recovery key does not open sb/0: {e}"))?;
    if mode & 0o777 != 0o400 || file.position.get() != 1 || file.superblock != sb0[..] {
        return Err(format!(
            "put: the recovery key file: mode {mode:o}, position {}",
            file.position.get()
        ));
    }
    if back.key.kcv().ok() != key.kcv().ok() || back.position.get() != 1 {
        return Err("put: the recovery key opens another key".into());
    }
    // Opened with the passphrase: the refs sealed.
    let pass = dir.ours();
    let o = opened(
        store.clone(),
        &keyed(&dir, "refs", &pass, &[]),
        &Stub::default(),
    )
    .map_err(|f| format!("open: refused: {}", f.why))?;
    if o.vol.expectation() != skynbd_refs::RefExpectation::of_key(&key) {
        return Err(format!("open: {:?}", o.vol));
    }
    // get, under a reader's pin.
    let out = dir.text("out.img");
    let mut readers = Readers {
        refs: Arc::new(ObjectRefStore::sealed(store.clone(), Arc::clone(&key))),
        seen: Vec::new(),
    };
    let got = block(get_ref_with(
        o.store.clone(),
        Arc::clone(&o.refs),
        &o.vol,
        "snap/t",
        &out,
        &Reading::default(),
        &mut readers,
    ))
    .map_err(|e| format!("get snap/t: {e}"))?;
    let Got::Read(commit, size) = got else {
        return Err(format!("get snap/t: {got:?}"));
    };
    if size != bytes.len() as u64 || std::fs::read(&out).map_err(|e| e.to_string())? != bytes {
        return Err("get snap/t: not the image put".into());
    }
    if readers.seen != [1] {
        return Err(format!(
            "get snap/t: reader rows while pinned: {:?}",
            readers.seen
        ));
    }
    let left = block(readers.refs.version_view(id()))
        .map_err(|e| e.to_string())?
        .map(|v| v.rows.meta)
        .unwrap_or_default();
    if left
        .keys()
        .any(|k| k.starts_with(skyzfs_upload::gc::READER_PREFIX))
    {
        return Err("get snap/t: the reader's pin was not let go".into());
    }
    let head = block(o.refs.get(id(), "head"))
        .map_err(|e| e.to_string())?
        .ok_or("no head")?
        .commit;
    let got = block(get_commit(
        o.store.clone(),
        Arc::clone(&o.refs),
        &o.vol,
        head,
        &out,
    ))
    .map_err(|e| format!("get --commit: {e}"))?;
    if got != Got::Read(head, bytes.len() as u64) || commit != head {
        return Err(format!("get --commit: {got:?}"));
    }
    // map of head: the data runs in plaintext, the segments as stored.
    let mapped = block(map_with(
        &o.store,
        &o.refs,
        &o.vol,
        head,
        &Reading::default(),
        &mut NoPause,
    ))
    .map_err(|e| format!("map: {e}"))?;
    let MapGot::Map(m) = &mapped else {
        return Err(format!("map: {mapped:?}"));
    };
    let data = bytes.iter().filter(|b| **b != 0).count() as u64;
    if m.data_bytes() != data || m.segment_bytes <= data {
        return Err(format!(
            "map: {} data bytes and {} segment bytes, for {data} bytes written",
            m.data_bytes(),
            m.segment_bytes
        ));
    }
    let (lines, _, code) = map_said(&head, &mapped);
    if code != 0 || lines.last().map(String::as_str) != Some("segment_bytes\tstored") {
        return Err(format!("map: its lines end {:?}", lines.last()));
    }
    // A snapshot's row and its sealed manifest, as a publish writes them.
    let manifest = b"0123  a/file\n4567  b/file\n".to_vec();
    let row = SnapRow {
        cut: skyzfs_local::inplace::CommittedCut {
            state: [0xab; 16],
            number: 7,
            group: 4242,
        },
        commit: head,
        snap: skynbd_types::SnapId(ulid::Ulid::from_parts(1_766_000_000_000, 8)),
        manifest_len: manifest.len() as u32,
        manifest_hash: *blake3::hash(&manifest).as_bytes(),
    };
    let ops = vec![RefOp::MetaPut {
        key: snap_row_key("t"),
        value: row.encode(),
    }];
    if !matches!(
        block(o.refs.transact(id(), ops)).map_err(|e| e.to_string())?,
        TxnOutcome::Committed
    ) {
        return Err("the snapshot's row: not committed".into());
    }
    let mkey = manifest_key(id(), row.snap);
    let sealed =
        skynbd_format::seal_zfs_manifest(&manifest, &key, id()).map_err(|e| e.to_string())?;
    block(store.put(&mkey, Bytes::from(sealed.clone()))).map_err(|e| e.to_string())?;
    let mout = dir.text("manifest");
    let lines = block(snap_row_lines(&o.store, &o.refs, &o.vol, "t", &mout))
        .map_err(|e| format!("snap-row: {e}"))?;
    let read = snap_row_line(Some(&row.encode()))
        .1
        .ok_or("the row does not read")?;
    let want = manifest_line(&manifest, &read);
    if lines.get(2) != Some(&want) || !want.ends_with("\tmatches") {
        return Err(format!(
            "snap-row's manifest line: {:?}, not {want:?}",
            lines.get(2)
        ));
    }
    if std::fs::read(&mout).map_err(|e| e.to_string())? != manifest {
        return Err("snap-row --out: not the manifest's plaintext".into());
    }
    // A sealed manifest spoiled: unreadable, nothing written out.
    let mut spoiled = sealed.clone();
    let at = spoiled.len() - 1;
    spoiled[at] ^= 1;
    block(store.put(&mkey, Bytes::from(spoiled.clone()))).map_err(|e| e.to_string())?;
    std::fs::remove_file(&mout).map_err(|e| e.to_string())?;
    let lines = block(snap_row_lines(&o.store, &o.refs, &o.vol, "t", &mout))
        .map_err(|e| format!("snap-row: {e}"))?;
    if lines.get(2) != Some(&format!("manifest\tunreadable\t{}", spoiled.len()))
        || dir.path("manifest").exists()
    {
        return Err(format!(
            "snap-row of a spoiled manifest: {:?}",
            lines.get(2)
        ));
    }
    // put-manifest seals what it is given: another plaintext differs,
    // the published one put back matches.
    let other = b"another manifest\n".to_vec();
    block(crate::put_manifest_on(
        &o.store, &o.refs, &o.vol, "t", other,
    ))
    .map_err(|e| format!("put-manifest: {e}"))?;
    let lines = block(snap_row_lines(&o.store, &o.refs, &o.vol, "t", &mout))
        .map_err(|e| format!("snap-row: {e}"))?;
    if !lines.get(2).is_some_and(|l| l.ends_with("\tdiffers")) {
        return Err(format!(
            "snap-row after put-manifest of another: {:?}",
            lines.get(2)
        ));
    }
    block(crate::put_manifest_on(
        &o.store,
        &o.refs,
        &o.vol,
        "t",
        manifest.clone(),
    ))
    .map_err(|e| format!("put-manifest: {e}"))?;
    let lines = block(snap_row_lines(&o.store, &o.refs, &o.vol, "t", &mout))
        .map_err(|e| format!("snap-row: {e}"))?;
    if lines.get(2) != Some(&want) {
        return Err(format!(
            "snap-row after put-manifest back: {:?}",
            lines.get(2)
        ));
    }
    // rows and decode-refs: the sealed refs object opened under the key.
    let rows = block(crate::audit::rows_on(&o.store, &o.vol, "skyzfs/snap/"))
        .map_err(|e| format!("rows: {e}"))?;
    let row_line = crate::audit::meta_line(&snap_row_key("t"), &row.encode());
    if rows != [row_line.clone()] {
        return Err(format!("rows: {rows:?}"));
    }
    let body = block(store.get(&skynbd_refs::refs_key(id()), None)).map_err(|e| e.to_string())?;
    let decoded = decode_refs_lines(&body, &o.vol).map_err(|e| format!("decode-refs: {e}"))?;
    let snap = block(o.refs.get(id(), "snap/t"))
        .map_err(|e| e.to_string())?
        .ok_or("no snap/t")?;
    for want in [
        format!("ref\tsnap/t\t{}\t{}", hex(&snap.commit), snap.generation),
        row_line.clone(),
    ] {
        if !decoded.contains(&want) {
            return Err(format!("decode-refs: {want:?} not among {decoded:?}"));
        }
    }
    // clone-of: the volume, and a clone of it (one lineage, one key).
    let lines =
        block(crate::clone_of_lines(&o.store, &o.vol)).map_err(|e| format!("clone-of: {e}"))?;
    let want = vec![
        format!("volume\t{}", id()),
        format!("superblock\t{}\t{}", bytes.len(), 1u64 << 30),
        "clone_base\tnone".to_string(),
    ];
    if lines != want {
        return Err(format!("clone-of: {lines:?}"));
    }
    let clone = volume_id("pg-clone");
    let clone_sb = eight_slots(&key, clone);
    block(store.put(
        &skynbd_engine::keys::superblock(clone, 0),
        Bytes::from(clone_sb),
    ))
    .map_err(|e| e.to_string())?;
    let base = skynbd_format::CloneBase {
        base_vol: id(),
        base_commit: head,
        created_at_ms: 1_766_000_000_000,
    }
    .seal(&key, clone)
    .map_err(|e| e.to_string())?;
    block(store.put(&skynbd_engine::keys::clone_base(clone), Bytes::from(base)))
        .map_err(|e| e.to_string())?;
    let lines = block(crate::clone_of_lines(
        &o.store,
        &Volume::sealed(clone, Arc::clone(&key)),
    ))
    .map_err(|e| format!("clone-of a clone: {e}"))?;
    if lines.get(2) != Some(&format!("clone_base\t{}\t{}", id(), hex(&head))) {
        return Err(format!("clone-of a clone: {lines:?}"));
    }
    // --plain on it: refused (neither is refused on any volume, before
    // anything is read: `check_neither_is_refused`).
    {
        let what = "--plain";
        let a = command("refs", &[what]);
        let p = opened(store.clone(), &a, &Stub::default())
            .map_err(|f| format!("{what}: open refused: {}", f.why))?;
        let refused: Vec<(&str, Result<(), String>)> = vec![
            (
                "get",
                block(get_ref(
                    p.store.clone(),
                    Arc::clone(&p.refs),
                    &p.vol,
                    "snap/t",
                    &out,
                ))
                .map(drop),
            ),
            (
                "map",
                block(map_with(
                    &p.store,
                    &p.refs,
                    &p.vol,
                    head,
                    &Reading::default(),
                    &mut NoPause,
                ))
                .map(drop),
            ),
            (
                "rows",
                block(crate::audit::rows_on(&p.store, &p.vol, "")).map(drop),
            ),
            (
                "snap-row",
                block(snap_row_lines(&p.store, &p.refs, &p.vol, "t", "")).map(drop),
            ),
            (
                "clone-of",
                block(crate::clone_of_lines(&p.store, &p.vol)).map(drop),
            ),
            (
                "decode-refs",
                decode_refs_lines(&body, &p.vol)
                    .map(drop)
                    .map_err(|e| e.to_string()),
            ),
        ];
        for (tool, got) in refused {
            if got.is_ok() {
                return Err(format!("{what}: {tool} read an encrypted volume"));
            }
        }
    }
    Ok(())
}

#[test]
fn node_b_reads_an_encrypted_volume() {
    check_node_b_reads_an_encrypted_volume().expect("D-T19");
}

/// How [`Faulty`] answers a conditional put.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PutIf {
    /// As the store under it.
    Pass,
    /// 412 whatever is there (the reply to a put that landed was lost,
    /// or another put got there first).
    Lost,
    /// Another store error.
    Fails,
}

/// A store in memory whose conditional put and read can fail on demand.
#[derive(Clone)]
struct Faulty {
    inner: MemoryStore,
    put_if: PutIf,
    get_fails: bool,
}

#[async_trait::async_trait]
impl ObjectStore for Faulty {
    async fn put(&self, key: &str, data: Bytes) -> skynbd_store::Result<()> {
        self.inner.put(key, data).await
    }

    async fn get(&self, key: &str, range: Option<Range<u64>>) -> skynbd_store::Result<Bytes> {
        if self.get_fails {
            return Err(skynbd_store::StoreError::Backend(
                "the read back does not answer".into(),
            ));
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

    async fn get_versioned(&self, key: &str) -> skynbd_store::Result<(Bytes, String)> {
        self.inner.get_versioned(key).await
    }

    async fn put_if(
        &self,
        key: &str,
        data: Bytes,
        pre: Precondition,
    ) -> skynbd_store::Result<String> {
        match self.put_if {
            PutIf::Pass => self.inner.put_if(key, data, pre).await,
            PutIf::Lost => Err(skynbd_store::StoreError::PreconditionFailed(key.into())),
            PutIf::Fails => Err(skynbd_store::StoreError::Backend(
                "the put does not answer".into(),
            )),
        }
    }
}

/// An encrypted volume `put` made in `dir` before any request, with its
/// recovery key file (or none with `--no-recovery-key`), and its
/// command line.
fn made_in(dir: &Dir, recovery: bool) -> Result<(Args, crate::Making), String> {
    let (image, _) = dir.image();
    let pass = dir.ours();
    let file = dir.text("recovery");
    let choice: &[&str] = if recovery {
        &["--recovery-key-file", &file]
    } else {
        &["--no-recovery-key"]
    };
    let mut more = choice.to_vec();
    more.extend(["--image", &image, "--snapshot", "t"]);
    let a = keyed(dir, "put", &pass, &more);
    let made = making(&a, &Stub::default(), &mut |_| {}).map_err(|f| f.why)?;
    Ok((a, made))
}

/// The review of #362, item 1: `reserve`'s outcomes. Only a 412 whose
/// `sb/0` is another's removes a file, and only the one this run wrote.
fn check_reserve_keeps_or_removes_the_recovery_file() -> Result<(), String> {
    let other = eight_slots(&key_of(9, id()), id());
    // (what, the store's answer, sb/0 there before, read back fails,
    // with a recovery key file, Ok, the file left)
    let cases = [
        ("put", PutIf::Pass, None, false, true, true, true),
        (
            "412, sb/0 ours",
            PutIf::Lost,
            Some(true),
            false,
            true,
            true,
            true,
        ),
        (
            "412, sb/0 another's",
            PutIf::Lost,
            Some(false),
            false,
            true,
            false,
            false,
        ),
        (
            "412, no recovery file, sb/0 another's",
            PutIf::Lost,
            Some(false),
            false,
            false,
            false,
            true,
        ),
        (
            "412, the read back fails",
            PutIf::Lost,
            Some(true),
            true,
            true,
            false,
            true,
        ),
        (
            "the put fails",
            PutIf::Fails,
            None,
            false,
            true,
            false,
            true,
        ),
    ];
    for (what, put_if, there, get_fails, recovery, ok, left) in cases {
        let dir = Dir::new();
        let (_, made) = made_in(&dir, recovery)?;
        let crate::Making::Sealed(new) = &made else {
            return Err(format!("{what}: put made a plain volume"));
        };
        if new.recovery.is_some() != recovery {
            return Err(format!("{what}: recovery file {:?}", new.recovery));
        }
        let file = dir.path("recovery");
        // A file this run did not write, beside it: never removed.
        let beside = dir.path("pass");
        let store = MemoryStore::new();
        let at = skynbd_engine::keys::superblock(id(), 0);
        if let Some(ours) = there {
            let bytes = if ours {
                new.superblock.clone()
            } else {
                other.clone()
            };
            block(store.put(&at, Bytes::from(bytes))).map_err(|e| e.to_string())?;
        }
        let faulty = Faulty {
            inner: store.clone(),
            put_if,
            get_fails,
        };
        let got = block(reserve(&faulty, "pg-data", new));
        match (&got, ok) {
            (Ok(()), true) => {
                let sb0 = block(store.get(&at, None)).map_err(|e| e.to_string())?;
                if sb0[..] != new.superblock[..] {
                    return Err(format!("{what}: sb/0 is not S"));
                }
            }
            (Err(f), false) => {
                let words = if there == Some(false) {
                    "exists already".to_string()
                } else {
                    format!("The recovery key file {} is kept", file.display())
                };
                if f.code != 2 || !f.why.contains(&words) {
                    return Err(format!(
                        "{what}: exit {} ({}), not 2 ({words})",
                        f.code, f.why
                    ));
                }
            }
            _ => return Err(format!("{what}: {got:?}")),
        }
        if recovery && file.exists() != left {
            return Err(format!(
                "{what}: the recovery key file {}",
                if left { "removed" } else { "left" }
            ));
        }
        if !beside.exists() {
            return Err(format!("{what}: a file this run did not write was removed"));
        }
    }
    Ok(())
}

#[test]
fn reserve_keeps_or_removes_the_recovery_file() {
    check_reserve_keeps_or_removes_the_recovery_file().expect("reserve's outcomes");
}

/// The review of #362, item 2: a `put` that fails after the volume's key
/// was made, at the keys or at the bucket, says it left the recovery key
/// file; a plain one's words are as before.
fn check_a_failed_put_says_what_it_left() -> Result<(), String> {
    let dir = Dir::new();
    let (a, made) = made_in(&dir, true)?;
    let file = dir.path("recovery");
    let kept = format!(". The recovery key file {} is kept", file.display());
    let unreachable = || {
        block(skynbd_store::S3Store::new(
            "http://127.0.0.1:1",
            "volumes",
            "access",
            "secret",
            "us-east-1",
            true,
        ))
    };
    let no_keys = || Err("AWS_ACCESS_KEY_ID is not set".to_string());
    let got = block(crate::put_in(&a, &made, no_keys()));
    match got {
        Err(f) if f.code == 2 && f.why == format!("AWS_ACCESS_KEY_ID is not set{kept}") => {}
        got => return Err(format!("no keys: {:?}", got.map(drop))),
    }
    let got = block(crate::put_in(&a, &made, Ok(Arc::new(unreachable()))));
    match got {
        Err(f) if f.code == 2 && f.why.starts_with("bucket: ") && f.why.ends_with(&kept) => {}
        got => return Err(format!("the bucket: {:?}", got.map(drop))),
    }
    if !file.exists() {
        return Err("the recovery key file was removed".into());
    }
    let (image, _) = dir.image();
    let plain = command("put", &["--plain", "--image", &image, "--snapshot", "t"]);
    let got = block(crate::put_in(&plain, &crate::Making::Plain, no_keys()));
    match got {
        Err(f) if f.code == 2 && f.why == "AWS_ACCESS_KEY_ID is not set" => {}
        got => return Err(format!("plain, no keys: {:?}", got.map(drop))),
    }
    Ok(())
}

#[test]
fn a_failed_put_says_what_it_left() {
    check_a_failed_put_says_what_it_left().expect("put's failures");
}

/// The review of #362, thread 1: a plain `put` (`--plain`; neither is
/// refused since step f10) onto a name that holds a volume, encrypted or
/// plain, is refused as "exists already" and writes nothing: `sb/0` is
/// left byte for byte, and the encrypted volume still reads. Over a
/// plain volume of the same size the words say that a plain put cut off
/// after its reservation leaves such a superblock, and how a retry goes
/// on; over an encrypted one they do not.
fn check_a_plain_put_never_takes_a_name() -> Result<(), String> {
    let at = skynbd_engine::keys::superblock(id(), 0);
    {
        let (what, choice) = ("--plain", Some("--plain"));
        // Over an encrypted volume.
        let dir = Dir::new();
        let store = MemoryStore::new();
        let (_, bytes) = put_encrypted(&store, &dir)?;
        let sb0 = block(store.get(&at, None)).map_err(|e| e.to_string())?;
        let keys = block(store.list("")).map_err(|e| e.to_string())?;
        let (image, _) = dir.image();
        let mut more: Vec<&str> = choice.into_iter().collect();
        more.extend(["--image", &image, "--snapshot", "t"]);
        let a = command("put", &more);
        let made = making(&a, &Stub::default(), &mut |_| {}).map_err(|f| f.why)?;
        match block(put_made(store.clone(), &a, &made)) {
            Err(f)
                if f.code == 2
                    && f.why.contains("exists already")
                    && !f.why.contains(CUT_OFF_PUT) => {}
            got => {
                return Err(format!(
                    "{what} over an encrypted volume: {:?}",
                    got.map(|_| ())
                ))
            }
        }
        let after = block(store.get(&at, None)).map_err(|e| e.to_string())?;
        if after != sb0 {
            return Err(format!("{what} over an encrypted volume: sb/0 overwritten"));
        }
        if block(store.list("")).map_err(|e| e.to_string())? != keys {
            return Err(format!("{what} over an encrypted volume: objects written"));
        }
        let o = opened(
            store.clone(),
            &keyed(&dir, "refs", &dir.ours(), &[]),
            &Stub::default(),
        )
        .map_err(|f| format!("{what}: the encrypted volume no longer opens: {}", f.why))?;
        let out = dir.text("out.img");
        block(get_ref(o.store, o.refs, &o.vol, "snap/t", &out))
            .map_err(|e| format!("{what}: the encrypted volume no longer reads: {e}"))?;
        if std::fs::read(&out).map_err(|e| e.to_string())? != bytes {
            return Err(format!("{what}: the encrypted volume reads other bytes"));
        }
        // Over a plain volume.
        let dir = Dir::new();
        let store = MemoryStore::new();
        put_plain(&store, &dir)?;
        let sb0 = block(store.get(&at, None)).map_err(|e| e.to_string())?;
        let (image, _) = dir.image();
        let mut more: Vec<&str> = choice.into_iter().collect();
        more.extend(["--image", &image, "--snapshot", "t"]);
        let a = command("put", &more);
        // The superblock holds its creation time in milliseconds: a retry
        // made in the same millisecond writes the same bytes and is taken
        // for the put's own reply lost (a flake on a fast runner).
        std::thread::sleep(std::time::Duration::from_millis(5));
        match block(put_made(store.clone(), &a, &crate::Making::Plain)) {
            Err(f)
                if f.code == 2
                    && f.why.contains("exists already")
                    && f.why.contains(CUT_OFF_PUT)
                    && f.why.contains(&format!("delete {at} and put again")) => {}
            got => return Err(format!("{what} over a plain volume: {:?}", got.map(|_| ()))),
        }
        if block(store.get(&at, None)).map_err(|e| e.to_string())? != sb0 {
            return Err(format!("{what} over a plain volume: sb/0 overwritten"));
        }
    }
    Ok(())
}

#[test]
fn a_plain_put_never_takes_a_name() {
    check_a_plain_put_never_takes_a_name().expect("a plain put over a volume");
}

/// What the refusal of a plain put says where the name's `sb/0` is a
/// plain superblock of the same volume and size (M4.5f10, the carry-over
/// of the review of #362).
const CUT_OFF_PUT: &str = "a plain put cut off after it reserved the name also leaves";

/// The carry-over of the review of #362 (M4.5f10): a plain `put` cut off
/// after its reservation of `sb/0` and before its refs leaves a plain
/// `sb/0` of the volume's size under the name. A retry is refused "exists
/// already" (exit 2), nothing written, with words that say what the
/// superblock may be and that the retry goes on once it is deleted; with
/// `sb/0` deleted, the same put makes the volume, which reads.
fn check_a_plain_put_cut_off_after_its_reservation() -> Result<(), String> {
    let dir = Dir::new();
    let store = MemoryStore::new();
    let at = skynbd_engine::keys::superblock(id(), 0);
    let (image, bytes) = dir.image();
    let size = u64::try_from(bytes.len()).map_err(|e| e.to_string())?;
    block(reserve_plain(&store, "pg-data", id(), size)).map_err(|f| f.why)?;
    let left = block(store.list("")).map_err(|e| e.to_string())?;
    if left != [at.clone()] {
        return Err(format!("the reservation left {left:?}"));
    }
    // The superblock's creation time differs from the retry's, so the
    // bytes are not the retry's own.
    std::thread::sleep(std::time::Duration::from_millis(5));
    let a = command("put", &["--plain", "--image", &image, "--snapshot", "t"]);
    let made = making(&a, &Stub::default(), &mut |_| {}).map_err(|f| f.why)?;
    match block(put_made(store.clone(), &a, &made)) {
        Err(f)
            if f.code == 2 && f.why.contains("exists already") && f.why.contains(CUT_OFF_PUT) => {}
        got => return Err(format!("the retry: {:?}", got.map(|_| ()))),
    }
    if block(store.list("")).map_err(|e| e.to_string())? != left {
        return Err("the refused retry wrote objects".into());
    }
    block(store.delete(&at)).map_err(|e| e.to_string())?;
    block(put_made(store.clone(), &a, &made))
        .map_err(|f| format!("after the delete: {}", f.why))?;
    let o = opened(
        store.clone(),
        &command("refs", &["--plain"]),
        &Stub::default(),
    )
    .map_err(|f| format!("the volume made: {}", f.why))?;
    let out = dir.text("out.img");
    block(get_ref(o.store, o.refs, &o.vol, "snap/t", &out))?;
    if std::fs::read(&out).map_err(|e| e.to_string())? != bytes {
        return Err("the volume made reads other bytes".into());
    }
    Ok(())
}

#[test]
fn a_plain_put_cut_off_after_its_reservation() {
    check_a_plain_put_cut_off_after_its_reservation().expect("the retry of a plain put");
}

/// The review of #362, thread 2: an image whose length is not a volume's
/// (empty, or not a multiple of 512) is refused by `making`, before any
/// request and before a recovery key file is made; the same put with a
/// corrected image then makes the volume.
fn check_an_image_of_a_bad_size_makes_nothing() -> Result<(), String> {
    for (what, recovery) in [("encrypted", Some(true)), ("plain", None)] {
        for len in [0usize, 1000, (1 << 20) + 1] {
            let dir = Dir::new();
            let image = dir.text("in.img");
            std::fs::write(&image, vec![0x5a_u8; len]).map_err(|e| e.to_string())?;
            let pass = dir.ours();
            let file = dir.text("recovery");
            let a = match recovery {
                Some(_) => keyed(
                    &dir,
                    "put",
                    &pass,
                    &[
                        "--recovery-key-file",
                        &file,
                        "--image",
                        &image,
                        "--snapshot",
                        "t",
                    ],
                ),
                None => command("put", &["--plain", "--image", &image, "--snapshot", "t"]),
            };
            let kdf = Stub::default();
            match making(&a, &kdf, &mut |_| {}) {
                Err(f) if f.code == 2 && f.why.contains("not a volume's size") => {}
                got => {
                    return Err(format!(
                        "{what}, an image of {len} bytes: {:?}",
                        got.map(|_| ()).map_err(|f| f.why)
                    ))
                }
            }
            if dir.path("recovery").exists() || kdf.ran() != 0 {
                return Err(format!(
                    "{what}, an image of {len} bytes: a recovery key file or a KDF run"
                ));
            }
            // Corrected, the same put makes the volume.
            let (fixed, bytes) = dir.image();
            let a = match recovery {
                Some(_) => keyed(
                    &dir,
                    "put",
                    &pass,
                    &[
                        "--recovery-key-file",
                        &file,
                        "--image",
                        &fixed,
                        "--snapshot",
                        "t",
                    ],
                ),
                None => command("put", &["--plain", "--image", &fixed, "--snapshot", "t"]),
            };
            let store = MemoryStore::new();
            let made = making(&a, &Stub::default(), &mut |_| {})
                .map_err(|f| format!("{what}, corrected: {}", f.why))?;
            block(put_made(store.clone(), &a, &made))
                .map_err(|f| format!("{what}, corrected: {}", f.why))?;
            let o = match recovery {
                Some(_) => opened(
                    store.clone(),
                    &keyed(&dir, "refs", &pass, &[]),
                    &Stub::default(),
                ),
                None => opened(
                    store.clone(),
                    &command("refs", &["--plain"]),
                    &Stub::default(),
                ),
            }
            .map_err(|f| format!("{what}, corrected: {}", f.why))?;
            let out = dir.text("out.img");
            block(get_ref(o.store, o.refs, &o.vol, "snap/t", &out))
                .map_err(|e| format!("{what}, corrected: {e}"))?;
            if std::fs::read(&out).map_err(|e| e.to_string())? != bytes {
                return Err(format!("{what}, corrected: other bytes"));
            }
        }
    }
    Ok(())
}

#[test]
fn an_image_of_a_bad_size_makes_nothing() {
    check_an_image_of_a_bad_size_makes_nothing().expect("an image of a bad size");
}

mod plants {
    use super::*;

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

    /// P-B1 `nodeb-plain-store`, caught by D-T19: `open` builds a plain
    /// refs store whatever the key, and the read through it is refused.
    #[test]
    fn p_b1_plain_store_is_caught_by_d_t19() {
        caught(
            Plant::PlainStore,
            check_node_b_reads_an_encrypted_volume,
            "get snap/t: the refs store expects Plain",
        );
    }

    /// P-B2 `nodeb-no-agreement`, caught by D-T16: a tool or a reader's
    /// pin uses a refs store of the other kind.
    #[test]
    fn p_b2_no_agreement_is_caught_by_d_t16() {
        caught(
            Plant::NoAgreement,
            check_every_store_agrees,
            "not refused before any request",
        );
    }

    /// P-B3 `nodeb-slot-dropped`, caught by D-T2: `--slot 7` tries every
    /// slot.
    #[test]
    fn p_b3_slot_dropped_is_caught_by_d_t2() {
        caught(
            Plant::SlotDropped,
            check_the_unlock_tries_the_slots,
            "--slot 7: 8 KDF runs",
        );
    }

    /// P-B4 `nodeb-passphrase-on-plain`, caught by D-T7: a plain volume
    /// given a passphrase reads as "does not open".
    #[test]
    fn p_b4_passphrase_on_plain_is_caught_by_d_t7() {
        caught(
            Plant::PlainNotChecked,
            check_downgrades_are_refused,
            "a passphrase on a plain volume: exit 19, not 2",
        );
    }

    /// P-B5 `nodeb-manifest-as-stored`, caught by D-T19: `snap-row`
    /// holds the stored `SZMN` to its row.
    #[test]
    fn p_b5_manifest_as_stored_is_caught_by_d_t19() {
        caught(
            Plant::ManifestAsStored,
            check_node_b_reads_an_encrypted_volume,
            "snap-row's manifest line",
        );
    }
}
