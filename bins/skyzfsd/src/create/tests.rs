//! Step f5's tests of `create` (the plan's §1.6): D-T11
//! (`an_encrypted_create`, `a_generated_passphrase`,
//! `no_encryption_is_today_s_create`, whose "neither" row is step f10's
//! and is also held through the binary, `tests/neither_choice.rs`); D-T12
//! (`two_creates_race`, `a_retry_before_the_put`,
//! `a_retry_after_the_put`, `a_retry_after_another_won`,
//! `damaged_files_are_refused_and_left`,
//! `a_foreign_file_at_the_generated_path`,
//! `a_generated_file_of_an_earlier_run`,
//! `a_lost_race_removes_only_its_own_file`); a stale `sb.copy` named
//! (`a_stale_sb_copy_names_its_volume`); D-T14 (g)'s create half
//! (`a_foreign_mark_is_replaced`); D-T9's create half
//! (`secrets_are_nowhere`); the encrypted `--cache-of-head`
//! (`a_cache_of_an_encrypted_head`); and the plants P9, P24, P25, P35
//! (create) and P-D8 (`plants`).
//!
//! Each property a plant must break is a `check_*` function that says
//! what failed; its test calls it with no plant set, and `plants` calls
//! it with one, where it must fail as the plan says.
//!
//! Object storage is a `MemoryStore` behind a `FaultStore`, asked through
//! the same functions of `crate::upload` that [`super::InStorage`] asks
//! a bucket through. A create "cut off" at a step is one whose `reached`
//! panics there, as `--kill-at-create` kills it: what it wrote stays, and
//! nothing after the step runs. The KDF is a stand-in that counts its
//! runs.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use skynbd_format::{UnverifiedSuperblock, SSUP_V3_LEN};
use skynbd_refs::ObjectRefStore;
use skynbd_store::{FaultOp, FaultStore, MemoryStore, ObjectStore};
use skyzfs_crypt::{
    CryptError, Kdf, LineageKey, Passphrase, SlotChoice, SlotParams, SlotPosition, KDF_OUT_LEN,
    SALT_LEN,
};
use skyzfs_keys::{RecoveryFile, Source};
use skyzfs_upload::mark::MarkFile;

use super::{create, CreateStep, PlaceError, Run, Storage};
use crate::cli::{Create, CreateKey, CreatePassphrase, Exit};
use crate::commands::Output;
use crate::remote::Remote;
use crate::upload::Placed;

/// The stand-in KDF: BLAKE3 in XOF mode over the passphrase, the salt
/// and the parameters; its runs counted.
#[derive(Default)]
struct Stub {
    runs: AtomicU32,
}

impl Stub {
    fn runs(&self) -> u32 {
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

/// The test volume's size.
const SIZE: u64 = 64 << 20;

/// The test volume's name in object storage.
const NAME: &str = "pg-data";

/// The operator's passphrase: 4093 bytes, so that its length is a number
/// no line has otherwise (D-T9).
fn passphrase() -> Vec<u8> {
    let mut p: Vec<u8> = b"skyzfs-f5-the-passphrase-"
        .iter()
        .copied()
        .cycle()
        .take(4093)
        .collect();
    p[4092] = b'!';
    p
}

/// Another operator's passphrase.
fn other_passphrase() -> Vec<u8> {
    b"another operator, another passphrase".to_vec()
}

/// The volume's place, plain.
fn place_of(name: &str) -> Remote {
    Remote::new("http://127.0.0.1:9", "volumes", name).expect("a place")
}

/// A future run to its end on a runtime of its own.
fn block<F: std::future::Future>(work: F) -> F::Output {
    crate::upload::runtime()
        .expect("a runtime")
        .block_on(work)
        .expect("the runtime")
}

/// A bucket: clones share its objects and its fault.
#[derive(Clone)]
struct Bucket {
    store: FaultStore<MemoryStore>,
}

impl Default for Bucket {
    fn default() -> Self {
        Bucket {
            store: FaultStore::new(MemoryStore::new()),
        }
    }
}

impl Bucket {
    fn get(&self, key: &str) -> Option<Vec<u8>> {
        block(self.store.inner().get(key, None))
            .ok()
            .map(|b| b.to_vec())
    }

    /// `sb/0` of the volume `name`.
    fn sb(&self, name: &str) -> Option<Vec<u8>> {
        self.get(&skynbd_engine::keys::superblock(place_of(name).id, 0))
    }

    fn keys(&self) -> Vec<String> {
        let mut keys = block(self.store.inner().list("")).expect("a list");
        keys.sort();
        keys
    }

    /// Every request fails from now on, before the store sees it.
    fn fail(&self) {
        block(self.store.arm(FaultOp::Any, "", 0));
    }

    fn heal(&self) {
        block(self.store.disarm());
    }

    /// The refs version of `name` under `key`, as `refs.mark` takes it.
    fn view(&self, name: &str, key: &Arc<LineageKey>) -> skynbd_refs::VersionView {
        let refs = ObjectRefStore::expecting(self.store.clone(), Some(Arc::clone(key)));
        block(refs.version_view(place_of(name).id))
            .expect("the refs")
            .expect("a refs object")
    }
}

/// A call of [`Storage`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Call {
    Reserve,
    Make,
    Superblock,
    Head,
}

/// Run before a call: another create, as it races this one.
type Before = Box<dyn FnOnce()>;

/// [`Storage`] over a [`Bucket`], through `crate::upload`'s functions;
/// its calls recorded, and `before` run before the first of its call.
struct Mem {
    bucket: Bucket,
    calls: Vec<Call>,
    before: Option<(Call, Before)>,
}

impl Mem {
    fn new(bucket: &Bucket) -> Mem {
        Mem {
            bucket: bucket.clone(),
            calls: Vec::new(),
            before: None,
        }
    }

    fn call(&mut self, call: Call) {
        self.calls.push(call);
        if self.before.as_ref().is_some_and(|(at, _)| *at == call) {
            if let Some((_, before)) = self.before.take() {
                before();
            }
        }
    }

    fn refs(&self, key: &Arc<LineageKey>) -> Arc<ObjectRefStore<FaultStore<MemoryStore>>> {
        Arc::new(ObjectRefStore::expecting(
            self.bucket.store.clone(),
            Some(Arc::clone(key)),
        ))
    }
}

impl Storage for Mem {
    fn reserve(
        &mut self,
        remote: &Remote,
        superblock: &[u8],
        key: &Arc<LineageKey>,
    ) -> Result<Vec<u8>, PlaceError> {
        self.call(Call::Reserve);
        let store = self.bucket.store.clone();
        block(crate::upload::reserve_sealed(
            &store, remote.id, superblock, key,
        ))
    }

    fn make(
        &mut self,
        remote: &Remote,
        there: &[u8],
        key: &Arc<LineageKey>,
    ) -> Result<(Placed, MarkFile), PlaceError> {
        self.call(Call::Make);
        let refs = self.refs(key);
        block(crate::upload::make_sealed(
            self.bucket.store.clone(),
            refs,
            remote,
            there,
            key,
        ))
    }

    fn superblock(&mut self, remote: &Remote) -> Result<Option<Vec<u8>>, String> {
        self.call(Call::Superblock);
        Ok(self.bucket.sb(&remote.name))
    }

    fn head(
        &mut self,
        remote: &Remote,
        size: u64,
        key: &Arc<LineageKey>,
    ) -> Result<(Placed, MarkFile), String> {
        self.call(Call::Head);
        let refs = self.refs(key);
        block(crate::upload::head_sealed(
            self.bucket.store.clone(),
            refs,
            remote,
            size,
            key,
        ))
    }
}

/// A node's files: a directory for the volume (not made), beside the
/// operator's passphrase file, the recovery key file's path, a lock
/// directory and a run directory.
struct Node {
    keep: tempfile::TempDir,
}

impl Node {
    fn new() -> Node {
        let node = Node {
            keep: tempfile::tempdir().expect("a directory"),
        };
        std::fs::create_dir(node.run_dir()).expect("a run directory");
        node.passphrase_file(&passphrase());
        node
    }

    fn dir(&self) -> PathBuf {
        self.keep.path().join("volume")
    }

    fn pass_path(&self) -> PathBuf {
        self.keep.path().join("pass")
    }

    fn recovery(&self) -> PathBuf {
        self.keep.path().join("recovery")
    }

    fn generated(&self) -> PathBuf {
        self.keep.path().join("generated")
    }

    fn lock_dir(&self) -> PathBuf {
        self.keep.path().join("lock")
    }

    fn run_dir(&self) -> PathBuf {
        self.keep.path().join("run")
    }

    fn sb_copy(&self) -> Option<Vec<u8>> {
        std::fs::read(self.dir().join(crate::encrypted::SB_COPY)).ok()
    }

    fn mark(&self) -> Option<Vec<u8>> {
        std::fs::read(self.dir().join(skyzfs_upload::mark::MARK_FILE)).ok()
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

    /// `create` of the volume `name` in object storage with `key`.
    fn create_as(&self, name: &str, key: CreateKey) -> Create {
        Create {
            dir: self.dir(),
            size: SIZE,
            run_dir: self.run_dir(),
            base_pattern: None,
            zero_fill: false,
            remote: Some(place_of(name)),
            cache_of_head: false,
            bound: None,
            dirty_data_max: self.keep.path().join("no-zfs-module-here"),
            key: Box::new(key),
        }
    }

    /// The key's options: the passphrase file and the recovery key file.
    fn encrypted(&self) -> CreateKey {
        CreateKey {
            passphrase: Some(CreatePassphrase::Source(Source::File(self.pass_path()))),
            recovery: Some(self.recovery()),
            lock: skyzfs_keys::LockConfig::new(Some(self.lock_dir()), None).expect("a lock"),
            ..CreateKey::default()
        }
    }

    /// The test's encrypted create of [`NAME`].
    fn create(&self) -> Create {
        self.create_as(NAME, self.encrypted())
    }
}

/// What a create did: its output, the steps it reached, its calls of
/// object storage and the KDF's runs; `None` for its output where it was
/// cut off.
struct Ran {
    output: Option<Output>,
    reached: Vec<CreateStep>,
    calls: Vec<Call>,
    kdf: u32,
}

/// `create` run with `storage`, cut off right after `cut` where given.
fn run_with(create_: &Create, storage: &mut Mem, cut: Option<CreateStep>) -> Ran {
    let kdf = Stub::default();
    let reached: Rc<RefCell<Vec<CreateStep>>> = Rc::default();
    let seen = Rc::clone(&reached);
    let on_step = move |step: CreateStep| {
        seen.borrow_mut().push(step);
        if Some(step) == cut {
            std::panic::panic_any(CutOff);
        }
    };
    let not_dumpable = || Ok(());
    let output = {
        let mut run = Run {
            kdf: &kdf,
            storage,
            not_dumpable: &not_dumpable,
            reached: &on_step,
        };
        let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            create(create_, [1; 16], None, &mut run, |_, _| {
                Err("the test's plain place was not to be asked".into())
            })
        }));
        match got {
            Ok(output) => Some(output),
            Err(payload) if payload.is::<CutOff>() => None,
            Err(payload) => std::panic::resume_unwind(payload),
        }
    };
    let reached = reached.borrow().clone();
    Ran {
        output,
        reached,
        calls: storage.calls.clone(),
        kdf: kdf.runs(),
    }
}

/// The payload of a create cut off.
struct CutOff;

/// `create` run against `bucket`.
fn run(create_: &Create, bucket: &Bucket) -> Ran {
    run_with(create_, &mut Mem::new(bucket), None)
}

/// `create` run against `bucket`, cut off right after `cut`.
fn cut_off(create_: &Create, bucket: &Bucket, cut: CreateStep) -> Result<Ran, String> {
    let ran = run_with(create_, &mut Mem::new(bucket), Some(cut));
    match &ran.output {
        None => Ok(ran),
        Some(output) => Err(format!(
            "a create to be cut off after {} ended first: {output:?}",
            cut.name()
        )),
    }
}

/// `Ok` where `cond`, else `Err(why)`.
fn ensure(cond: bool, why: impl FnOnce() -> String) -> Result<(), String> {
    if cond {
        Ok(())
    } else {
        Err(why())
    }
}

/// The output of a create that ended, with `exit`.
fn ended(ran: &Ran, exit: Exit, what: &str) -> Result<Output, String> {
    match &ran.output {
        Some(output) if output.exit == exit => Ok(output.clone()),
        Some(output) => Err(format!(
            "{what}: exit {}, not {} ({:?} {:?})",
            output.exit.status(),
            exit.status(),
            output.out,
            output.err
        )),
        None => Err(format!("{what}: cut off")),
    }
}

/// The key `pass` opens in `superblock` at `at`, for the volume `name`.
fn open(superblock: &[u8], pass: &[u8], at: u8, name: &str) -> Result<LineageKey, String> {
    let parsed = UnverifiedSuperblock::parse(superblock).map_err(|e| format!("S: {e}"))?;
    let at = SlotPosition::new(at).ok_or("a position")?;
    parsed
        .unlock(
            &Stub::default(),
            &Passphrase::new(pass.to_vec()),
            place_of(name).id,
            SlotChoice::At(at),
            None,
        )
        .map(|(_, key)| key)
        .map_err(|e| format!("does not open at {}: {e}", at.get()))
}

/// What the recovery key file at `path` holds, and its passphrase.
fn recovery_of(path: &Path) -> Result<(RecoveryFile, Vec<u8>), String> {
    let (file, unlocking) =
        RecoveryFile::read(path).map_err(|e| format!("the recovery key file: {e}"))?;
    Ok((file, unlocking.passphrase().as_bytes().to_vec()))
}

fn mode_of(path: &Path) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .ok()
        .map(|m| m.permissions().mode() & 0o7777)
}

/// The parameters of the slot at `at` of `superblock`, which `pass`
/// opens there, for the volume `name`.
fn slot_params(superblock: &[u8], pass: &[u8], at: u8, name: &str) -> Result<SlotParams, String> {
    let parsed = UnverifiedSuperblock::parse(superblock).map_err(|e| format!("S: {e}"))?;
    let position = SlotPosition::new(at).ok_or("a position")?;
    let (verified, _) = parsed
        .unlock(
            &Stub::default(),
            &Passphrase::new(pass.to_vec()),
            place_of(name).id,
            SlotChoice::At(position),
            None,
        )
        .map_err(|e| format!("does not open at {at}: {e}"))?;
    verified.key_header().slots[usize::from(at)]
        .as_ref()
        .map(|slot| slot.params)
        .ok_or_else(|| format!("no slot at {at}"))
}

/// A generated passphrase as `--generate-passphrase-file` writes it: 52
/// base32 characters and a newline.
fn generated_text() -> Result<Vec<u8>, String> {
    let pass = skyzfs_keys::generate_passphrase().map_err(|e| e.to_string())?;
    let mut text = pass.as_bytes().to_vec();
    text.push(b'\n');
    Ok(text)
}

/// The file `path` made with `bytes` and `mode`.
fn file_with(path: &Path, bytes: &[u8], mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The create of [`NAME`] by `node` with `--generate-passphrase-file`
/// at the node's path and the recovery key file.
fn generating(node: &Node) -> Create {
    let mut key = node.encrypted();
    key.passphrase = Some(CreatePassphrase::Generate(node.generated()));
    node.create_as(NAME, key)
}

/// Slot 0 of `sb/0` at `SlotParams::DEFAULT`, the operator's however
/// the passphrase came, and the recovery slot at `GENERATED` (the plan's
/// §1.6).
fn slots_as_planned(node: &Node, bucket: &Bucket, pass: &[u8], what: &str) -> Result<(), String> {
    let s = bucket.sb(NAME).ok_or(format!("{what}: no sb/0"))?;
    let operator = slot_params(&s, pass, 0, NAME).map_err(|e| format!("{what}: {e}"))?;
    ensure(operator == SlotParams::DEFAULT, || {
        format!("{what}: slot 0 is made at {operator:?}, not SlotParams::DEFAULT")
    })?;
    let (_, recovery) = recovery_of(&node.recovery())?;
    let recovery = slot_params(&s, &recovery, 1, NAME).map_err(|e| format!("{what}: {e}"))?;
    ensure(recovery == SlotParams::GENERATED, || {
        format!("{what}: slot 1 is made at {recovery:?}, not SlotParams::GENERATED")
    })
}

/// What a finished encrypted create of [`NAME`] by `node` left, as
/// D-T11 asks: `sb/0` an SSUP v3 that the operator's passphrase opens at
/// 0, `sb.copy` equal to it, `remote` of version 2 pinning its key, and
/// `refs.mark` at the bucket's refs version; with a recovery key file,
/// mode 0400, S and position 1, whose passphrase opens S at 1. The key.
fn as_created(node: &Node, bucket: &Bucket, pass: &[u8]) -> Result<Arc<LineageKey>, String> {
    let s = bucket.sb(NAME).ok_or("no sb/0 in the bucket")?;
    ensure(s.len() == SSUP_V3_LEN, || {
        format!("sb/0 is {} bytes, not an SSUP v3", s.len())
    })?;
    ensure(node.sb_copy().as_deref() == Some(&s[..]), || {
        "sb.copy is not sb/0".into()
    })?;
    let key = Arc::new(open(&s, pass, 0, NAME).map_err(|e| format!("the operator's slot {e}"))?);
    ensure(*key.lineage() == place_of(NAME).id.0.to_bytes(), || {
        "the lineage is not the volume's id".into()
    })?;
    let remote = crate::remote::read(&node.dir())?.ok_or("no remote")?;
    let pinned = remote.encryption.ok_or("remote is plain")?;
    let kcv = key.kcv().map_err(|e| e.to_string())?;
    ensure(
        pinned.expect.lineage == *key.lineage()
            && pinned.expect.key_id == key.key_id()
            && pinned.expect.kcv == kcv
            && pinned.suite == key.suite()
            && pinned.frame == key.frame(),
        || format!("remote pins another key: {pinned:?}"),
    )?;
    let text = std::fs::read_to_string(node.dir().join(crate::remote::REMOTE))
        .map_err(|e| e.to_string())?;
    ensure(text.starts_with("skyzfs-remote 2\n"), || {
        format!("remote is not of version 2: {text:?}")
    })?;
    let mark = node.mark().ok_or("no refs.mark")?;
    let mark = MarkFile::decode(&mark).map_err(|e| format!("refs.mark: {e}"))?;
    let identity =
        crate::encrypted::identity_of(place_of(NAME).id, &key).map_err(|e| e.to_string())?;
    ensure(mark.identity == identity, || {
        format!("refs.mark is another volume's: {:?}", mark.identity)
    })?;
    let view = bucket.view(NAME, &key);
    ensure(mark.seq == view.seq && mark.body == view.digest, || {
        format!(
            "refs.mark is at seq {}, the bucket's refs at {}",
            mark.seq, view.seq
        )
    })?;
    ensure(
        node.dir().join(skyzfs_local::volume::VOLUME_NAME).exists(),
        || "no volume file".into(),
    )?;
    Ok(key)
}

/// [`as_created`] with the recovery key file of the plan: mode 0400, S,
/// the volume, position 1, a passphrase that opens S there.
fn recovery_as_created(node: &Node, bucket: &Bucket) -> Result<(), String> {
    let s = bucket.sb(NAME).ok_or("no sb/0 in the bucket")?;
    ensure(mode_of(&node.recovery()) == Some(0o400), || {
        format!(
            "the recovery key file's mode is {:?}, not 0400",
            mode_of(&node.recovery()).map(|m| format!("{m:o}"))
        )
    })?;
    let (file, pass) = recovery_of(&node.recovery())?;
    ensure(file.superblock == s, || {
        "the recovery key file's superblock is not S".into()
    })?;
    ensure(file.position.get() == 1, || {
        format!(
            "the recovery key file names position {}",
            file.position.get()
        )
    })?;
    ensure(file.id == place_of(NAME).id && file.volume == NAME, || {
        format!("the recovery key file names {} ({})", file.volume, file.id)
    })?;
    ensure(pass.len() == skyzfs_keys::GENERATED_LEN, || {
        "the recovery passphrase is not 52 characters".into()
    })?;
    open(&s, &pass, 1, NAME).map_err(|e| format!("the recovery slot {e}"))?;
    Ok(())
}

/// D-T11, a source: the volume encrypted as the plan's §1.6 makes it,
/// each step reached in its order, two slots made (two KDF runs), and
/// `sb/0` put where there was none before the volume was made.
pub(super) fn check_an_encrypted_create() -> Result<(), String> {
    let node = Node::new();
    let bucket = Bucket::default();
    let ran = run(&node.create(), &bucket);
    let out = ended(&ran, Exit::Done, "an encrypted create")?;
    ensure(out.out.starts_with("created "), || {
        format!("its line: {:?}", out.out)
    })?;
    as_created(&node, &bucket, &passphrase())?;
    recovery_as_created(&node, &bucket)?;
    ensure(ran.reached == CreateStep::ALL.to_vec(), || {
        format!("the steps reached: {:?}", ran.reached)
    })?;
    ensure(ran.calls == vec![Call::Reserve, Call::Make], || {
        format!("the calls of object storage: {:?}", ran.calls)
    })?;
    ensure(ran.kdf == 2, || {
        format!("{} KDF runs, not 2 (a slot each)", ran.kdf)
    })?;
    // The recovery key file in the volume's directory: not a stranger.
    let node = Node::new();
    let bucket = Bucket::default();
    let mut key = node.encrypted();
    key.recovery = Some(node.dir().join("recovery.key"));
    let ran = run(&node.create_as(NAME, key), &bucket);
    ended(&ran, Exit::Done, "with the recovery key file in DIR")?;
    // --no-recovery-key: one slot, no file.
    let node = Node::new();
    let bucket = Bucket::default();
    let mut key = node.encrypted();
    key.recovery = None;
    key.no_recovery_key = true;
    let ran = run(&node.create_as(NAME, key), &bucket);
    ended(&ran, Exit::Done, "--no-recovery-key")?;
    as_created(&node, &bucket, &passphrase())?;
    ensure(ran.kdf == 1, || {
        format!("--no-recovery-key: {} KDF runs, not 1", ran.kdf)
    })?;
    ensure(!node.recovery().exists(), || {
        "--no-recovery-key wrote a recovery key file".into()
    })?;
    let s = bucket.sb(NAME).ok_or("no sb/0")?;
    ensure(open(&s, &[b'A'; 52], 1, NAME).is_err(), || {
        "--no-recovery-key: a slot at 1".into()
    })?;
    Ok(())
}

#[test]
fn an_encrypted_create() {
    if let Err(why) = check_an_encrypted_create() {
        panic!("{why}");
    }
}

/// D-T11, `--generate-passphrase-file PATH`: a new file, mode 0400, of
/// 52 base32 characters and a newline, whose passphrase opens slot 0,
/// made at `SlotParams::DEFAULT` as any operator's slot; one there
/// already (an earlier run of the same create, cut off after it wrote
/// it) is read as the passphrase, never replaced.
pub(super) fn check_a_generated_passphrase() -> Result<(), String> {
    let node = Node::new();
    let bucket = Bucket::default();
    let mut key = node.encrypted();
    key.passphrase = Some(CreatePassphrase::Generate(node.generated()));
    let create_ = node.create_as(NAME, key);
    // Cut off right after the recovery key file: the generated file is
    // there, and the retry reads it.
    cut_off(&create_, &bucket, CreateStep::Recovery)?;
    let first = std::fs::read(node.generated()).map_err(|e| format!("the generated file: {e}"))?;
    let ran = run(&create_, &bucket);
    ended(&ran, Exit::Done, "a generated passphrase, retried")?;
    let bytes = std::fs::read(node.generated()).map_err(|e| e.to_string())?;
    ensure(bytes == first, || "the generated file was replaced".into())?;
    ensure(mode_of(&node.generated()) == Some(0o400), || {
        "the generated file's mode is not 0400".into()
    })?;
    let (pass, newline) = bytes.split_at(bytes.len().saturating_sub(1));
    ensure(
        newline == b"\n"
            && pass.len() == skyzfs_keys::GENERATED_LEN
            && pass
                .iter()
                .all(|b| b.is_ascii_uppercase() || (b'2'..=b'7').contains(b)),
        || "the generated file is not 52 base32 characters and a newline".into(),
    )?;
    as_created(&node, &bucket, pass)?;
    recovery_as_created(&node, &bucket)?;
    slots_as_planned(&node, &bucket, pass, "a generated passphrase")?;
    // A first attempt that generates its file: slot 0 at DEFAULT too.
    let node = Node::new();
    let bucket = Bucket::default();
    let ran = run(&generating(&node), &bucket);
    ended(&ran, Exit::Done, "a generated passphrase, first attempt")?;
    let bytes = std::fs::read(node.generated()).map_err(|e| e.to_string())?;
    let pass = bytes
        .get(..skyzfs_keys::GENERATED_LEN)
        .ok_or("the generated file is short")?;
    slots_as_planned(
        &node,
        &bucket,
        pass,
        "a generated passphrase, first attempt",
    )?;
    Ok(())
}

#[test]
fn a_generated_passphrase() {
    if let Err(why) = check_a_generated_passphrase() {
        panic!("{why}");
    }
}

/// D-T11, `--no-encryption`: today's create, through the same `place`
/// and the same objects as a create from before f5, with `remote` of
/// version 2 and `encryption none`; no KDF, no `sb.copy`, no
/// `refs.mark`, nothing of the encrypted create asked, and no warning.
/// With neither choice (step f10, D-T11's "neither" row; the parser
/// refuses it first): exit 2 with the words that name every choice,
/// nothing asked, read or made.
pub(super) fn check_no_encryption_is_today_s_create() -> Result<(), String> {
    let today = Bucket::default();
    let node = Node::new();
    let before = node.create_as(NAME, CreateKey::default());
    let out = crate::commands::create_placed(&before, [1; 16], None, |remote, size| {
        let refs = Arc::new(ObjectRefStore::expecting(today.store.clone(), None));
        block(crate::upload::place(
            today.store.clone(),
            refs,
            remote,
            size,
        ))
    });
    ensure(out.exit == Exit::Done, || {
        format!("today's create: {out:?}")
    })?;
    let shape = |keys: Vec<String>| -> Vec<String> {
        keys.into_iter()
            .map(|k| k.rsplit_once('/').map_or(k.clone(), |(a, _)| a.to_owned()))
            .collect()
    };
    for (what, key, refused) in [
        (
            "--no-encryption",
            CreateKey {
                no_encryption: true,
                ..CreateKey::default()
            },
            false,
        ),
        ("neither choice", CreateKey::default(), true),
    ] {
        let bucket = Bucket::default();
        let node = Node::new();
        let create_ = node.create_as(NAME, key);
        let kdf = Stub::default();
        let mut mem = Mem::new(&bucket);
        let asked = std::cell::Cell::new(0);
        let output = {
            let mut run = Run {
                kdf: &kdf,
                storage: &mut mem,
                not_dumpable: &|| Ok(()),
                reached: &|_| {},
            };
            create(&create_, [1; 16], None, &mut run, |remote, size| {
                asked.set(asked.get() + 1);
                let refs = Arc::new(ObjectRefStore::expecting(bucket.store.clone(), None));
                block(crate::upload::place(
                    bucket.store.clone(),
                    refs,
                    remote,
                    size,
                ))
            })
        };
        ensure(mem.calls.is_empty() && kdf.runs() == 0, || {
            format!("{what}: {:?} and {} KDF runs", mem.calls, kdf.runs())
        })?;
        if refused {
            ensure(
                output.exit == Exit::Usage
                    && output.err == format!("skyzfsd: {}\n", crate::cli::NEITHER)
                    && output.out.is_empty(),
                || format!("{what}: {output:?}"),
            )?;
            ensure(asked.get() == 0 && bucket.keys().is_empty(), || {
                format!(
                    "{what}: the place asked {} times, the bucket holds {:?}",
                    asked.get(),
                    bucket.keys()
                )
            })?;
            ensure(!node.dir().exists(), || {
                format!("{what}: {} was made", node.dir().display())
            })?;
            continue;
        }
        ensure(output.exit == Exit::Done, || format!("{what}: {output:?}"))?;
        ensure(asked.get() == 1, || {
            format!("{what}: today's place asked {} times", asked.get())
        })?;
        ensure(shape(bucket.keys()) == shape(today.keys()), || {
            format!(
                "{what}: the bucket holds {:?}, today's create {:?}",
                bucket.keys(),
                today.keys()
            )
        })?;
        let sb = bucket.sb(NAME).ok_or("no sb/0")?;
        let plain = <skynbd_format::Superblock as skynbd_format::Codec>::decode(&sb);
        ensure(plain.is_ok(), || format!("{what}: sb/0 is not plain"))?;
        let text = std::fs::read_to_string(node.dir().join(crate::remote::REMOTE))
            .map_err(|e| format!("{what}: remote: {e}"))?;
        ensure(
            text.starts_with("skyzfs-remote 2\n") && text.ends_with("\nencryption none\n"),
            || format!("{what}: remote is {text:?}"),
        )?;
        ensure(node.sb_copy().is_none() && node.mark().is_none(), || {
            format!("{what}: sb.copy or refs.mark written")
        })?;
        ensure(!output.err.contains("warning"), || {
            format!("{what}: a warning: {:?}", output.err)
        })?;
    }
    Ok(())
}

#[test]
fn no_encryption_is_today_s_create() {
    if let Err(why) = check_no_encryption_is_today_s_create() {
        panic!("{why}");
    }
}

/// The words of `output` with the node's paths taken out.
fn words(output: &Output, node: &Node) -> String {
    output
        .err
        .replace(&node.keep.path().display().to_string(), "NODE")
}

/// D-T12, the race: two creates of one name, with one passphrase and
/// with two, the second run before the first's put of `sb/0` and between
/// its put and its volume. The first to put `sb/0` wins and is made as
/// D-T11 asks; `sb/0` stays its S, the only volume key; the other is
/// refused (exit 1) with the same words in all four, and its files are
/// removed.
pub(super) fn check_two_creates_race() -> Result<(), String> {
    let mut said: Vec<(String, String)> = Vec::new();
    for (pair, other_pass) in [
        ("one passphrase", passphrase()),
        ("two", other_passphrase()),
    ] {
        for (when, at) in [
            ("before the first's put", Call::Reserve),
            ("between its put and its volume", Call::Make),
        ] {
            let what = format!("{pair}, the second {when}");
            let bucket = Bucket::default();
            let first = Node::new();
            let second = Rc::new(Node::new());
            second.passphrase_file(&other_pass);
            let other = Rc::clone(&second);
            let other_bucket = bucket.clone();
            let second_ran: Rc<RefCell<Option<Ran>>> = Rc::default();
            let into = Rc::clone(&second_ran);
            let mut mem = Mem::new(&bucket);
            mem.before = Some((
                at,
                Box::new(move || {
                    let ran = run(&other.create(), &other_bucket);
                    *into.borrow_mut() = Some(ran);
                }),
            ));
            let ran = run_with(&first.create(), &mut mem, None);
            let second_ran = second_ran
                .borrow_mut()
                .take()
                .ok_or(format!("{what}: the second create did not run"))?;
            // Before the first's put, the second puts first and wins.
            let (winner, loser, won, lost, pass) = if at == Call::Reserve {
                (&*second, &first, &second_ran, &ran, other_pass.clone())
            } else {
                (&first, &*second, &ran, &second_ran, passphrase())
            };
            ended(won, Exit::Done, &format!("{what}: the winner"))?;
            let refused = ended(lost, Exit::Error, &format!("{what}: the loser"))?;
            let s = bucket.sb(NAME).ok_or(format!("{what}: no sb/0"))?;
            ensure(winner.sb_copy().as_deref() == Some(&s[..]), || {
                format!("{what}: sb/0 is not the winner's S")
            })?;
            as_created(winner, &bucket, &pass).map_err(|e| format!("{what}: the winner: {e}"))?;
            ensure(
                loser.sb_copy().is_none() && !loser.recovery().exists(),
                || format!("{what}: the loser's files are left"),
            )?;
            ensure(
                !loser.dir().join(skyzfs_local::volume::VOLUME_NAME).exists()
                    && loser.mark().is_none(),
                || format!("{what}: the loser made a volume or a mark"),
            )?;
            said.push((what, words(&refused, loser)));
        }
    }
    let first = said[0].1.clone();
    ensure(first.contains("taken by another create"), || {
        format!("the loser's words: {first:?}")
    })?;
    for (what, words) in &said {
        ensure(*words == first, || {
            format!("{what}: the loser said {words:?}, not {first:?}")
        })?;
    }
    Ok(())
}

#[test]
fn two_creates_race() {
    if let Err(why) = check_two_creates_race() {
        panic!("{why}");
    }
}

/// D-T12, a create cut off after its local files and before its put:
/// right after the recovery key file, and right after `sb.copy`. The same
/// command again puts the file's S (no second volume key: the KCV the
/// file's) and one KDF run opens it; then the volume is made.
pub(super) fn check_a_retry_before_the_put() -> Result<(), String> {
    for cut in [CreateStep::Recovery, CreateStep::SbCopy] {
        let what = format!("cut off after {}", cut.name());
        let node = Node::new();
        let bucket = Bucket::default();
        cut_off(&node.create(), &bucket, cut)?;
        ensure(bucket.sb(NAME).is_none(), || {
            format!("{what}: sb/0 put before the files were written")
        })?;
        let (file, _) = recovery_of(&node.recovery()).map_err(|e| format!("{what}: {e}"))?;
        let s = file.superblock;
        if cut == CreateStep::SbCopy {
            ensure(node.sb_copy().as_deref() == Some(&s[..]), || {
                format!("{what}: sb.copy is not the recovery key file's S")
            })?;
        }
        let before = open(&s, &passphrase(), 0, NAME)?
            .kcv()
            .map_err(|e| e.to_string())?;
        let ran = run(&node.create(), &bucket);
        ended(&ran, Exit::Done, &format!("{what}, retried"))?;
        ensure(bucket.sb(NAME).as_deref() == Some(&s[..]), || {
            format!("{what}: the retry did not put the file's S")
        })?;
        let key = as_created(&node, &bucket, &passphrase())?;
        ensure(key.kcv().map_err(|e| e.to_string())? == before, || {
            format!("{what}: the retry drew a new volume key")
        })?;
        ensure(ran.kdf == 1, || {
            format!("{what}: the retry ran the KDF {} times, not once", ran.kdf)
        })?;
        recovery_as_created(&node, &bucket)?;
    }
    Ok(())
}

#[test]
fn a_retry_before_the_put() {
    if let Err(why) = check_a_retry_before_the_put() {
        panic!("{why}");
    }
}

/// D-T12, a create cut off after its put (and after its volume in object
/// storage): the same command goes on from its files, and `sb/0` is the
/// first run's.
pub(super) fn check_a_retry_after_the_put() -> Result<(), String> {
    for cut in [CreateStep::Put, CreateStep::Reserved] {
        let what = format!("cut off after the {}", cut.name());
        let node = Node::new();
        let bucket = Bucket::default();
        cut_off(&node.create(), &bucket, cut)?;
        let s = bucket.sb(NAME).ok_or(format!("{what}: no sb/0"))?;
        let ran = run(&node.create(), &bucket);
        ended(&ran, Exit::Done, &format!("{what}: goes on"))
            .map_err(|e| format!("{e}; {}", ran.output.as_ref().map_or("", |o| &o.err)))?;
        ensure(bucket.sb(NAME).as_deref() == Some(&s[..]), || {
            format!("{what}: sb/0 changed")
        })?;
        as_created(&node, &bucket, &passphrase())?;
        recovery_as_created(&node, &bucket)?;
    }
    Ok(())
}

#[test]
fn a_retry_after_the_put() {
    if let Err(why) = check_a_retry_after_the_put() {
        panic!("{why}");
    }
}

/// D-T12, a create cut off before its put, retried after another create
/// of the name won: refused (exit 1) as the race's loser, its files
/// removed; the winner's `sb/0` as it was.
pub(super) fn check_a_retry_after_another_won() -> Result<(), String> {
    let node = Node::new();
    let bucket = Bucket::default();
    cut_off(&node.create(), &bucket, CreateStep::SbCopy)?;
    let winner = Node::new();
    ended(&run(&winner.create(), &bucket), Exit::Done, "the winner")?;
    let s = bucket.sb(NAME).ok_or("no sb/0")?;
    let ran = run(&node.create(), &bucket);
    let out = ended(&ran, Exit::Error, "retried after another won")?;
    ensure(out.err.contains("taken by another create"), || {
        format!("retried after another won: {:?}", out.err)
    })?;
    ensure(node.sb_copy().is_none(), || {
        "a refused create's sb.copy left".into()
    })?;
    ensure(!node.recovery().exists(), || {
        "a refused create's recovery key file left".into()
    })?;
    ensure(bucket.sb(NAME).as_deref() == Some(&s[..]), || {
        "the winner's sb/0 changed".into()
    })?;
    as_created(&winner, &bucket, &passphrase())?;
    Ok(())
}

#[test]
fn a_retry_after_another_won() {
    if let Err(why) = check_a_retry_after_another_won() {
        panic!("{why}");
    }
}

/// D-T12, damaged files and `O_EXCL`: a recovery key file whose S does
/// not open, an `sb.copy` that does not open, and a file at the recovery
/// path that is not a recovery key file or is a link: each refused, left
/// byte for byte, and nothing asked of object storage. A retry with
/// another passphrase than the first run's is refused (exit 19) the same
/// way.
pub(super) fn check_damaged_files_are_refused_and_left() -> Result<(), String> {
    let bucket = Bucket::default();
    // A recovery key file whose S is damaged.
    let node = Node::new();
    cut_off(&node.create(), &bucket, CreateStep::Recovery)?;
    let (file, pass) = recovery_of(&node.recovery())?;
    let mut damaged = file.clone();
    damaged.superblock[300] ^= 1;
    std::fs::remove_file(node.recovery()).map_err(|e| e.to_string())?;
    damaged
        .write(&node.recovery(), &Passphrase::new(pass))
        .map_err(|e| e.to_string())?;
    let bytes = std::fs::read(node.recovery()).map_err(|e| e.to_string())?;
    let ran = run(&node.create(), &bucket);
    ended(&ran, Exit::DoesNotOpen, "a damaged recovery key file")?;
    ensure(std::fs::read(node.recovery()).ok() == Some(bytes), || {
        "a damaged recovery key file was not left".into()
    })?;
    ensure(ran.calls.is_empty(), || {
        format!("a damaged recovery key file: {:?} asked", ran.calls)
    })?;
    // A damaged sb.copy.
    let node = Node::new();
    cut_off(&node.create(), &bucket, CreateStep::SbCopy)?;
    let path = node.dir().join(crate::encrypted::SB_COPY);
    let mut bytes = node.sb_copy().ok_or("no sb.copy")?;
    bytes[300] ^= 1;
    std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
    let ran = run(&node.create(), &bucket);
    ended(&ran, Exit::DoesNotOpen, "a damaged sb.copy")?;
    ensure(node.sb_copy() == Some(bytes), || {
        "a damaged sb.copy was not left".into()
    })?;
    ensure(ran.calls.is_empty(), || {
        format!("a damaged sb.copy: {:?} asked", ran.calls)
    })?;
    // Another passphrase than the first run's.
    let node = Node::new();
    cut_off(&node.create(), &bucket, CreateStep::SbCopy)?;
    let left = node.sb_copy();
    node.passphrase_file(&other_passphrase());
    let ran = run(&node.create(), &bucket);
    ended(&ran, Exit::DoesNotOpen, "a retry with another passphrase")?;
    ensure(node.sb_copy() == left && node.recovery().exists(), || {
        "a retry with another passphrase changed the files".into()
    })?;
    // A file at the recovery path that is not a recovery key file.
    let node = Node::new();
    std::fs::write(node.recovery(), b"an operator's notes\n").map_err(|e| e.to_string())?;
    let ran = run(&node.create(), &bucket);
    ended(&ran, Exit::Usage, "a file at the recovery path")?;
    ensure(
        std::fs::read(node.recovery()).ok().as_deref() == Some(&b"an operator's notes\n"[..]),
        || "the file at the recovery path was changed".into(),
    )?;
    ensure(ran.calls.is_empty() && ran.kdf == 0, || {
        "a file at the recovery path: storage or the KDF asked".into()
    })?;
    // A link at the recovery path: neither followed nor replaced.
    let node = Node::new();
    let target = node.keep.path().join("target");
    std::fs::write(&target, b"kept").map_err(|e| e.to_string())?;
    std::os::unix::fs::symlink(&target, node.recovery()).map_err(|e| e.to_string())?;
    let ran = run(&node.create(), &bucket);
    ensure(
        ran.output.as_ref().is_some_and(|o| o.exit != Exit::Done),
        || "a link at the recovery path: created".into(),
    )?;
    ensure(
        std::fs::read(&target).ok().as_deref() == Some(&b"kept"[..])
            && std::fs::symlink_metadata(node.recovery()).is_ok_and(|m| m.file_type().is_symlink()),
        || "a link at the recovery path was followed or replaced".into(),
    )?;
    ensure(bucket.sb(NAME).is_none(), || {
        "a refused create put sb/0".into()
    })?;
    Ok(())
}

#[test]
fn damaged_files_are_refused_and_left() {
    if let Err(why) = check_damaged_files_are_refused_and_left() {
        panic!("{why}");
    }
}

/// D-T12, a file at `--generate-passphrase-file`'s path on a first
/// attempt that is not in the form this create writes (52 base32
/// characters and a newline, a regular file of mode 0400): an operator's
/// own passphrase, a generated one at another mode, without its newline,
/// with a carriage return, in lower case or a character longer, or a
/// link to a generated file. Each is refused (exit 2) before any slot is
/// made or anything is asked of object storage, and left byte for byte
/// with its mode.
pub(super) fn check_a_foreign_file_at_the_generated_path() -> Result<(), String> {
    let generated = generated_text()?;
    let line = generated
        .get(..skyzfs_keys::GENERATED_LEN)
        .ok_or("a generated passphrase is short")?
        .to_vec();
    let with = |tail: &[u8]| {
        let mut bytes = line.clone();
        bytes.extend_from_slice(tail);
        bytes
    };
    let cases: [(&str, Vec<u8>, u32); 7] = [
        (
            "an operator's own passphrase",
            b"an operator's own passphrase\n".to_vec(),
            0o400,
        ),
        (
            "a generated passphrase at mode 0600",
            generated.clone(),
            0o600,
        ),
        (
            "a generated passphrase at mode 0200",
            generated.clone(),
            0o200,
        ),
        ("no newline", line.clone(), 0o400),
        ("a carriage return", with(b"\r\n"), 0o400),
        ("53 characters", with(b"A\n"), 0o400),
        ("lower case", generated.to_ascii_lowercase(), 0o400),
    ];
    let left = |node: &Node, ran: &Ran, what: &str| {
        ensure(ran.calls.is_empty() && ran.kdf == 0, || {
            format!(
                "{what}: storage asked ({:?}) or the KDF run ({})",
                ran.calls, ran.kdf
            )
        })?;
        ensure(
            node.sb_copy().is_none() && !node.recovery().exists(),
            || format!("{what}: sb.copy or the recovery key file written"),
        )
    };
    for (what, bytes, mode) in cases {
        let what = format!("a first attempt with {what} at the generated path");
        let node = Node::new();
        let bucket = Bucket::default();
        file_with(&node.generated(), &bytes, mode)?;
        let ran = run(&generating(&node), &bucket);
        ended(&ran, Exit::Usage, &what)?;
        // A file of a mode with no read bit cannot be read back by a
        // process that is not root (root ignores modes), so there its
        // length stands for its content.
        let unchanged = if mode & 0o444 == 0 {
            std::fs::symlink_metadata(node.generated())
                .is_ok_and(|m| m.len() == u64::try_from(bytes.len()).unwrap_or(u64::MAX))
        } else {
            std::fs::read(node.generated()).ok() == Some(bytes)
        };
        ensure(
            unchanged && mode_of_link(&node.generated()) == Some(mode),
            || format!("{what}: the file was changed or removed"),
        )?;
        left(&node, &ran, &what)?;
        ensure(bucket.sb(NAME).is_none(), || format!("{what}: sb/0 put"))?;
    }
    // A link to a file in the generated form: neither followed nor
    // removed.
    let what = "a first attempt with a link at the generated path";
    let node = Node::new();
    let bucket = Bucket::default();
    let target = node.keep.path().join("target");
    file_with(&target, &generated, 0o400)?;
    std::os::unix::fs::symlink(&target, node.generated()).map_err(|e| e.to_string())?;
    let ran = run(&generating(&node), &bucket);
    ended(&ran, Exit::Usage, what)?;
    ensure(
        std::fs::read(&target).ok() == Some(generated.clone())
            && std::fs::symlink_metadata(node.generated())
                .is_ok_and(|m| m.file_type().is_symlink()),
        || format!("{what}: the link or its target was changed"),
    )?;
    left(&node, &ran, what)?;
    Ok(())
}

/// The mode of `path` itself, a link not followed.
fn mode_of_link(path: &Path) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::symlink_metadata(path)
        .ok()
        .map(|m| m.permissions().mode() & 0o7777)
}

#[test]
fn a_foreign_file_at_the_generated_path() {
    if let Err(why) = check_a_foreign_file_at_the_generated_path() {
        panic!("{why}");
    }
}

/// D-T12, a generated passphrase file an earlier run wrote, in the form
/// this create writes: before anything else (that run cut off right
/// after it), and with the files of a run cut off after `sb.copy`. The
/// same command takes it as its passphrase, leaves it as it was, and
/// makes the volume; slot 0 is at `SlotParams::DEFAULT`.
pub(super) fn check_a_generated_file_of_an_earlier_run() -> Result<(), String> {
    let what = "a generated file written before a cut";
    let node = Node::new();
    let bucket = Bucket::default();
    let generated = generated_text()?;
    file_with(&node.generated(), &generated, 0o400)?;
    let ran = run(&generating(&node), &bucket);
    ended(&ran, Exit::Done, what)?;
    ensure(
        std::fs::read(node.generated()).ok() == Some(generated.clone())
            && mode_of(&node.generated()) == Some(0o400),
        || format!("{what}: the file was changed"),
    )?;
    let pass = &generated[..skyzfs_keys::GENERATED_LEN];
    as_created(&node, &bucket, pass).map_err(|e| format!("{what}: {e}"))?;
    recovery_as_created(&node, &bucket)?;
    slots_as_planned(&node, &bucket, pass, what)?;
    let what = "a generated file of a run cut off after sbcopy";
    let node = Node::new();
    let bucket = Bucket::default();
    cut_off(&generating(&node), &bucket, CreateStep::SbCopy)?;
    let generated = std::fs::read(node.generated()).map_err(|e| format!("{what}: {e}"))?;
    let ran = run(&generating(&node), &bucket);
    ended(&ran, Exit::Done, what)?;
    ensure(
        std::fs::read(node.generated()).ok() == Some(generated.clone()),
        || format!("{what}: the file was changed"),
    )?;
    let pass = generated
        .get(..skyzfs_keys::GENERATED_LEN)
        .ok_or("the generated file is short")?;
    as_created(&node, &bucket, pass).map_err(|e| format!("{what}: {e}"))?;
    slots_as_planned(&node, &bucket, pass, what)?;
    Ok(())
}

#[test]
fn a_generated_file_of_an_earlier_run() {
    if let Err(why) = check_a_generated_file_of_an_earlier_run() {
        panic!("{why}");
    }
}

/// D-T12, a lost race with `--generate-passphrase-file`: the generated
/// passphrase file is removed with the loser's other files only where
/// this run wrote it. A file an earlier run wrote (found before the run,
/// or left by a run cut off after `sb.copy` and retried after another
/// won) is kept byte for byte, and the refusal names it; `sb.copy` and
/// the recovery key file are removed as ever.
pub(super) fn check_a_lost_race_removes_only_its_own_file() -> Result<(), String> {
    // The loser runs `prepare`, then its create with another create of
    // the name run before its put.
    let lose =
        |prepare: &dyn Fn(&Node, &Bucket) -> Result<(), String>| -> Result<(Node, Ran), String> {
            let bucket = Bucket::default();
            let node = Node::new();
            prepare(&node, &bucket)?;
            let winner = Rc::new(Node::new());
            let other = Rc::clone(&winner);
            let other_bucket = bucket.clone();
            let mut mem = Mem::new(&bucket);
            mem.before = Some((
                Call::Reserve,
                Box::new(move || {
                    let _ = run(&other.create(), &other_bucket);
                }),
            ));
            let ran = run_with(&generating(&node), &mut mem, None);
            ensure(
                bucket.sb(NAME).is_some_and(|s| winner.sb_copy() == Some(s)),
                || "the other create did not win".into(),
            )?;
            Ok((node, ran))
        };
    let files_removed = |node: &Node, what: &str| {
        ensure(
            node.sb_copy().is_none() && !node.recovery().exists(),
            || format!("{what}: the loser's sb.copy or recovery key file left"),
        )
    };
    // This run wrote it: removed.
    let what = "a lost race, the file this run wrote";
    let (node, ran) = lose(&|_, _| Ok(()))?;
    ended(&ran, Exit::Error, what)?;
    files_removed(&node, what)?;
    ensure(std::fs::symlink_metadata(node.generated()).is_err(), || {
        format!("{what}: the generated passphrase file left")
    })?;
    // An earlier run wrote it: kept.
    let kept = |node: &Node, ran: &Ran, bytes: &[u8], what: &str| {
        let out = ended(ran, Exit::Error, what)?;
        files_removed(node, what)?;
        ensure(
            std::fs::read(node.generated()).ok().as_deref() == Some(bytes),
            || format!("{what}: a generated passphrase file this run did not write was removed"),
        )?;
        ensure(
            out.err.contains(&node.generated().display().to_string()),
            || {
                format!(
                    "{what}: the refusal does not name the file it kept: {:?}",
                    out.err
                )
            },
        )
    };
    let what = "a lost race, a file found before the run";
    let generated = generated_text()?;
    let (node, ran) = lose(&|node, _| file_with(&node.generated(), &generated, 0o400))?;
    kept(&node, &ran, &generated, what)?;
    // A run cut off after sb.copy, retried after another won.
    let what = "retried after another won, the file of the run cut off";
    let node = Node::new();
    let bucket = Bucket::default();
    cut_off(&generating(&node), &bucket, CreateStep::SbCopy)?;
    let bytes = std::fs::read(node.generated()).map_err(|e| format!("{what}: {e}"))?;
    ended(
        &run(&Node::new().create(), &bucket),
        Exit::Done,
        "the winner",
    )?;
    let ran = run(&generating(&node), &bucket);
    kept(&node, &ran, &bytes, what)?;
    Ok(())
}

#[test]
fn a_lost_race_removes_only_its_own_file() {
    if let Err(why) = check_a_lost_race_removes_only_its_own_file() {
        panic!("{why}");
    }
}

/// An `sb.copy` of another volume left in the directory: refused (exit
/// 19), left, and the refusal names the volume it is of.
pub(super) fn check_a_stale_sb_copy_names_its_volume() -> Result<(), String> {
    let node = Node::new();
    let bucket = Bucket::default();
    let alone = || {
        let mut key = node.encrypted();
        key.recovery = None;
        key.no_recovery_key = true;
        key
    };
    cut_off(
        &node.create_as("another", alone()),
        &bucket,
        CreateStep::SbCopy,
    )?;
    let left = node.sb_copy();
    let ran = run(&node.create_as(NAME, alone()), &bucket);
    let out = ended(&ran, Exit::DoesNotOpen, "a stale sb.copy")?;
    ensure(node.sb_copy() == left, || {
        "a stale sb.copy was not left".into()
    })?;
    let id = place_of("another").id.to_string();
    ensure(out.err.contains(&id), || {
        format!(
            "a stale sb.copy: the refusal does not name {id}: {:?}",
            out.err
        )
    })
}

#[test]
fn a_stale_sb_copy_names_its_volume() {
    if let Err(why) = check_a_stale_sb_copy_names_its_volume() {
        panic!("{why}");
    }
}

/// Another encrypted volume's `refs.mark`, made by a create of it.
fn foreign_mark() -> Result<Vec<u8>, String> {
    let node = Node::new();
    let bucket = Bucket::default();
    let ran = run(&node.create_as("another", node.encrypted()), &bucket);
    ended(&ran, Exit::Done, "another volume's create")?;
    node.mark()
        .ok_or_else(|| "another volume's create left no refs.mark".into())
}

/// D-T14 (g), `create`'s half: a `refs.mark` of another volume in the
/// directory is replaced by an encrypted create, and said; removed by a
/// plain one, and said; and not left by a create that fails in object
/// storage.
pub(super) fn check_a_foreign_mark_is_replaced() -> Result<(), String> {
    let foreign = foreign_mark()?;
    let plant = |node: &Node| -> Result<(), String> {
        std::fs::create_dir(node.dir()).map_err(|e| e.to_string())?;
        std::fs::write(node.dir().join(skyzfs_upload::mark::MARK_FILE), &foreign)
            .map_err(|e| e.to_string())
    };
    // A create that fails in object storage: the mark is not left.
    let node = Node::new();
    plant(&node)?;
    let bucket = Bucket::default();
    bucket.fail();
    let ran = run(&node.create(), &bucket);
    ended(&ran, Exit::Error, "a create that fails in object storage")?;
    ensure(node.mark().as_deref() != Some(&foreign[..]), || {
        "a foreign refs.mark left after a failed create".into()
    })?;
    bucket.heal();
    // An encrypted create: replaced, and said.
    let node = Node::new();
    plant(&node)?;
    let ran = run(&node.create(), &bucket);
    let out = ended(&ran, Exit::Done, "an encrypted create over a foreign mark")?;
    as_created(&node, &bucket, &passphrase())?;
    ensure(
        out.err.contains("refs.mark") && out.err.contains("replaced"),
        || format!("the replaced mark not said: {:?}", out.err),
    )?;
    // A plain create: removed, and said.
    let node = Node::new();
    plant(&node)?;
    let bucket = Bucket::default();
    let create_ = node.create_as(
        NAME,
        CreateKey {
            no_encryption: true,
            ..CreateKey::default()
        },
    );
    let kdf = Stub::default();
    let mut mem = Mem::new(&bucket);
    let out = {
        let mut run = Run {
            kdf: &kdf,
            storage: &mut mem,
            not_dumpable: &|| Ok(()),
            reached: &|_| {},
        };
        create(&create_, [1; 16], None, &mut run, |remote, size| {
            let refs = Arc::new(ObjectRefStore::expecting(bucket.store.clone(), None));
            block(crate::upload::place(
                bucket.store.clone(),
                refs,
                remote,
                size,
            ))
        })
    };
    ensure(out.exit == Exit::Done, || {
        format!("a plain create: {out:?}")
    })?;
    ensure(node.mark().is_none(), || {
        "a plain create kept a foreign refs.mark".into()
    })?;
    ensure(
        out.err.contains("refs.mark") && out.err.contains("removed"),
        || format!("a plain create: the removed mark not said: {:?}", out.err),
    )?;
    Ok(())
}

#[test]
fn a_foreign_mark_is_replaced() {
    if let Err(why) = check_a_foreign_mark_is_replaced() {
        panic!("{why}");
    }
}

/// `--cache-of-head` of an encrypted volume: the head's `sb/0` opened
/// with the source as node B opens it, `sb.copy` equal to it, `remote`
/// pinning its key, `refs.mark` at the version read, a `cache` volume on
/// the head; another passphrase refused (exit 19) with nothing made.
pub(super) fn check_a_cache_of_an_encrypted_head() -> Result<(), String> {
    let source = Node::new();
    let bucket = Bucket::default();
    ended(
        &run(&source.create(), &bucket),
        Exit::Done,
        "the head's create",
    )?;
    let s = bucket.sb(NAME).ok_or("no sb/0")?;
    let key = Arc::new(open(&s, &passphrase(), 0, NAME)?);
    let cache = Node::new();
    let mut create_ = cache.create_as(
        NAME,
        CreateKey {
            passphrase: Some(CreatePassphrase::Source(Source::File(cache.pass_path()))),
            lock: skyzfs_keys::LockConfig::new(Some(cache.lock_dir()), None)
                .map_err(|e| e.to_string())?,
            ..CreateKey::default()
        },
    );
    create_.cache_of_head = true;
    let ran = run(&create_, &bucket);
    let out = ended(&ran, Exit::Done, "--cache-of-head")?;
    ensure(out.out.contains("its head taken"), || {
        format!("--cache-of-head: {:?}", out.out)
    })?;
    ensure(cache.sb_copy().as_deref() == Some(&s[..]), || {
        "--cache-of-head: sb.copy is not sb/0".into()
    })?;
    let remote = crate::remote::read(&cache.dir())?.ok_or("no remote")?;
    let pinned = remote
        .encryption
        .ok_or("--cache-of-head: remote is plain")?;
    ensure(
        pinned.expect.kcv == key.kcv().map_err(|e| e.to_string())?,
        || "--cache-of-head: remote pins another key".into(),
    )?;
    let mark = MarkFile::decode(&cache.mark().ok_or("--cache-of-head: no refs.mark")?)
        .map_err(|e| e.to_string())?;
    ensure(mark.seq == bucket.view(NAME, &key).seq, || {
        "--cache-of-head: refs.mark is not at the version read".into()
    })?;
    let volume = skyzfs_local::volume::Volume::read(
        &skyzfs_local::fs::FsDir::new(cache.dir()).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    ensure(volume.policy == skyzfs_local::volume::Policy::Cache, || {
        "--cache-of-head: not a cache volume".into()
    })?;
    ensure(ran.calls == vec![Call::Superblock, Call::Head], || {
        format!("--cache-of-head asked {:?}", ran.calls)
    })?;
    // Another passphrase: refused, nothing made.
    let other = Node::new();
    other.passphrase_file(&other_passphrase());
    let mut create_ = other.create_as(
        NAME,
        CreateKey {
            passphrase: Some(CreatePassphrase::Source(Source::File(other.pass_path()))),
            lock: skyzfs_keys::LockConfig::new(Some(other.lock_dir()), None)
                .map_err(|e| e.to_string())?,
            ..CreateKey::default()
        },
    );
    create_.cache_of_head = true;
    let ran = run(&create_, &bucket);
    ended(
        &ran,
        Exit::DoesNotOpen,
        "--cache-of-head, another passphrase",
    )?;
    ensure(!other.dir().exists() || other.sb_copy().is_none(), || {
        "--cache-of-head, another passphrase: sb.copy written".into()
    })?;
    Ok(())
}

#[test]
fn a_cache_of_an_encrypted_head() {
    if let Err(why) = check_a_cache_of_an_encrypted_head() {
        panic!("{why}");
    }
}

/// D-T9, create's half: what a create says on standard output and error
/// (a create that ends, a retry, the race's loser, a retry with another
/// passphrase, a damaged recovery key file, a generated passphrase)
/// holds none of the operator's passphrase, its length, the recovery or
/// the generated passphrase, or a slot's check or wrapped key, as bytes
/// or hexadecimal. (The volume key itself is drawn at random and never
/// handed out: no test can name its bytes.)
pub(super) fn check_secrets_are_nowhere() -> Result<(), String> {
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    let mut texts: Vec<(String, String)> = Vec::new();
    let mut secrets: Vec<(String, String)> = Vec::new();
    let pass = passphrase();
    secrets.push((
        "the passphrase".into(),
        String::from_utf8_lossy(&pass[..32]).into_owned(),
    ));
    let said = |ran: &Ran| {
        ran.output
            .as_ref()
            .map_or_else(String::new, |o| format!("{}\n{}\n{o:?}", o.out, o.err))
    };
    let slots = |secrets: &mut Vec<(String, String)>, s: &[u8]| {
        for at in 0..2usize {
            let start = 99 + at * 125;
            secrets.push((
                format!("slot {at}'s check"),
                hex(&s[start + 1 + 12 + 32..start + 1 + 12 + 32 + 32]),
            ));
            secrets.push((
                format!("slot {at}'s wrapped key"),
                hex(&s[start + 1 + 12 + 32 + 32..start + 125]),
            ));
        }
    };
    // A create that ends.
    let node = Node::new();
    let bucket = Bucket::default();
    texts.push(("a create".into(), said(&run(&node.create(), &bucket))));
    let s = bucket.sb(NAME).ok_or("no sb/0")?;
    slots(&mut secrets, &s);
    let (_, recovery) = recovery_of(&node.recovery())?;
    secrets.push((
        "the recovery passphrase".into(),
        String::from_utf8_lossy(&recovery).into_owned(),
    ));
    // The race's loser, and a retry with another passphrase.
    let loser = Node::new();
    texts.push((
        "the race's loser".into(),
        said(&run(&loser.create(), &bucket)),
    ));
    let node = Node::new();
    let bucket = Bucket::default();
    cut_off(&node.create(), &bucket, CreateStep::SbCopy)?;
    let s = node.sb_copy().ok_or("no sb.copy")?;
    slots(&mut secrets, &s);
    let (_, recovery) = recovery_of(&node.recovery())?;
    secrets.push((
        "a retried create's recovery passphrase".into(),
        String::from_utf8_lossy(&recovery).into_owned(),
    ));
    node.passphrase_file(&other_passphrase());
    texts.push((
        "another passphrase".into(),
        said(&run(&node.create(), &bucket)),
    ));
    node.passphrase_file(&pass);
    texts.push(("a retry".into(), said(&run(&node.create(), &bucket))));
    // A generated passphrase.
    let node = Node::new();
    let bucket = Bucket::default();
    let mut key = node.encrypted();
    key.passphrase = Some(CreatePassphrase::Generate(node.generated()));
    texts.push((
        "a generated passphrase".into(),
        said(&run(&node.create_as(NAME, key), &bucket)),
    ));
    let generated = std::fs::read(node.generated()).map_err(|e| e.to_string())?;
    secrets.push((
        "the generated passphrase".into(),
        String::from_utf8_lossy(&generated[..skyzfs_keys::GENERATED_LEN]).into_owned(),
    ));
    // A damaged recovery key file.
    let node = Node::new();
    let bucket = Bucket::default();
    cut_off(&node.create(), &bucket, CreateStep::Recovery)?;
    let (mut file, recovery) = recovery_of(&node.recovery())?;
    slots(&mut secrets, &file.superblock);
    file.superblock[300] ^= 1;
    std::fs::remove_file(node.recovery()).map_err(|e| e.to_string())?;
    file.write(&node.recovery(), &Passphrase::new(recovery))
        .map_err(|e| e.to_string())?;
    texts.push((
        "a damaged recovery key file".into(),
        said(&run(&node.create(), &bucket)),
    ));
    let length = pass.len().to_string();
    for (what, text) in &texts {
        ensure(!text.is_empty(), || format!("{what}: said nothing"))?;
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
    //! The plants of step f5 (the plan's §5.2): each set in turn, and the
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

    /// P9 `unconditional-sb` (the daemon's half), caught by D-T12: the
    /// loser's unconditional put replaces the winner's `sb/0`.
    #[test]
    fn p9_unconditional_sb_is_caught_by_d_t12() {
        caught(
            Plant::UnconditionalSb,
            check_two_creates_race,
            "sb/0 is not the winner's S",
        );
    }

    /// P24 `create-loser-keeps-file`, caught by D-T12: the refused
    /// create's files are left.
    #[test]
    fn p24_create_loser_keeps_file_is_caught_by_d_t12() {
        caught(
            Plant::LoserKeepsFiles,
            check_a_retry_after_another_won,
            "a refused create's sb.copy left",
        );
    }

    /// P25 `create-retry-new-vk`, caught by D-T12: the retry puts a new
    /// S, not the file's.
    #[test]
    fn p25_create_retry_new_vk_is_caught_by_d_t12() {
        caught(
            Plant::RetryNewVk,
            check_a_retry_before_the_put,
            "cut off after recovery: the retry did not put the file's S",
        );
    }

    /// P35 `mark-foreign-kept`, create's half, caught by D-T14 (g): a
    /// foreign mark is left by a create that fails.
    #[test]
    fn p35_mark_foreign_kept_is_caught_by_d_t14_g() {
        caught(
            Plant::MarkForeignKept,
            check_a_foreign_mark_is_replaced,
            "a foreign refs.mark left after a failed create",
        );
    }

    /// P-D8 `create-place-first`, caught by D-T12: a create cut off after
    /// its put has no file to go on from, and its retry is refused.
    #[test]
    fn p_d8_create_place_first_is_caught_by_d_t12() {
        caught(
            Plant::PlaceFirst,
            check_a_retry_after_the_put,
            "cut off after the put: goes on: exit 1",
        );
    }
}
