//! Step f6's tests of the key commands (`crate::key`; the plan's §1.7):
//! D-T13 `slot_changes` (`key_add`, `key_remove`, `key_change`,
//! `restore_header`), D-T8's half of the key commands
//! (`key_commands_are_not_dumpable`), D-T9's slot change half
//! (`slot_changes_say_no_secret`), and the plants P10, P23, P36 and P-D10
//! (`plants`). After the review of #360: a PUT's reply lost after it
//! landed (`lost_replies_are_read_back`), and a removal of a slot another
//! node replaced (`remove_refuses_a_slot_replaced_since`).
//!
//! The unlock is the start's own (`unlock_by`, the stand-in KDF, whose
//! runs the log counts), the volume's directory the start tests' own, and
//! object storage a `MemoryStore` asked as the daemon asks a bucket
//! (`get_versioned`, `put_if`). Each property a plant must break is a
//! `check_*` function that says what failed; its test calls it with no
//! plant set, and `plants` calls it with one.

use std::cell::Cell;

use skynbd_format::{UnverifiedSuperblock, VerifiedSuperblock};
use skynbd_store::{MemoryStore, ObjectStore as _, Precondition, StoreError};
use skyzfs_crypt::SlotChoice;
use skyzfs_keys::RecoveryFile;

use super::*;
use crate::cli::KeyCommand;
use crate::commands::Output;
use crate::key::{key, PutError, Run, Storage};

/// The recovery passphrase of the test volume: 52 base32 characters.
const RECOVERY: &[u8; 52] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567ABCDEFGHIJKLMNOPQRSQ";

/// A new operator's passphrase: 4091 bytes, a length no line has
/// otherwise (D-T9).
fn new_passphrase() -> Vec<u8> {
    let mut p: Vec<u8> = b"skyzfs-f6-a-new-passphrase-"
        .iter()
        .copied()
        .cycle()
        .take(4091)
        .collect();
    p[4090] = b'#';
    p
}

/// A future run to its end on a runtime of its own.
fn block<F: std::future::Future>(work: F) -> F::Output {
    crate::upload::runtime()
        .expect("a runtime")
        .block_on(work)
        .expect("the runtime")
}

/// The test volume's id.
fn vol() -> skynbd_types::VolumeId {
    remote(None).id
}

/// `sb/0`'s key in object storage.
fn sb_key() -> String {
    skynbd_engine::keys::superblock(vol(), 0)
}

/// A superblock of the key 7 at `generation`, a slot of each
/// `(position, passphrase)` at the floor's parameters (the stand-in KDF).
fn made_with(vk: u8, slots_of: &[(u8, &[u8])], generation: u64) -> Vec<u8> {
    let mut slots: [Option<Slot>; SLOT_POSITIONS] = Default::default();
    for (k, pass) in slots_of {
        slots[usize::from(*k)] = Some(
            make_passphrase_slot(
                &Stub::default(),
                &Passphrase::new(pass.to_vec()),
                &key_of(vk),
                at(*k),
                SlotParams::FLOOR,
            )
            .expect("a slot"),
        );
    }
    NewSuperblock {
        plain: Superblock {
            vol_id: vol(),
            size: SIZE,
            format_major: 1,
            created_at_ms: 1_753_000_000_000,
            shard_bytes: 64 << 20,
        },
        generation,
        slots,
    }
    .encode(&key_of(vk), vol())
    .expect("a superblock")
}

/// S: the operator's slot at 0 and the recovery slot at 1, generation 1,
/// as `create` makes it. Made once: a slot's salt is drawn each time.
fn s() -> Vec<u8> {
    static MADE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    MADE.get_or_init(|| made_with(7, &[(0, &passphrase()), (1, RECOVERY)], 1))
        .clone()
}

/// `bytes` verified under the key 7.
fn verified(bytes: &[u8]) -> Result<VerifiedSuperblock, String> {
    UnverifiedSuperblock::parse(bytes)
        .and_then(|sb| sb.verify(&key_of(7), vol(), None))
        .map_err(|e| format!("a superblock that does not verify: {e}"))
}

/// The generation of `bytes`, or 0 where they do not verify.
fn generation(bytes: &[u8]) -> u64 {
    verified(bytes).map_or(0, |sb| sb.generation())
}

/// Position `k`'s 125 bytes.
fn position(bytes: &[u8], k: usize) -> Vec<u8> {
    bytes[99 + 125 * k..99 + 125 * (k + 1)].to_vec()
}

/// Whether `pass` opens `bytes` at `k` to the key `remote` pins.
fn opens(bytes: &[u8], pass: &[u8], k: u8) -> bool {
    UnverifiedSuperblock::parse(bytes)
        .and_then(|sb| {
            sb.unlock(
                &Stub::default(),
                &Passphrase::new(pass.to_vec()),
                vol(),
                SlotChoice::At(at(k)),
                Some(&encryption_of(7).expect),
            )
        })
        .is_ok()
}

/// S at generation 3, every position as S's (two slot changes since).
fn s3() -> Vec<u8> {
    let key = key_of(7);
    let added = verified(&s())
        .and_then(|sb| {
            sb.change_slot(
                &key,
                vol(),
                at(2),
                Some(
                    make_passphrase_slot(
                        &Stub::default(),
                        &Passphrase::new(b"for a while".to_vec()),
                        &key,
                        at(2),
                        SlotParams::FLOOR,
                    )
                    .map_err(|e| e.to_string())?,
                ),
            )
            .map_err(|e| e.to_string())
        })
        .expect("generation 2");
    verified(&added)
        .and_then(|sb| {
            sb.change_slot(&key, vol(), at(2), None)
                .map_err(|e| e.to_string())
        })
        .expect("generation 3")
}

/// A call of [`Storage`].
#[derive(Debug, Clone, PartialEq, Eq)]
enum Call {
    Get,
    Put(&'static str),
}

/// Run before the PUT: another slot change, as it races this one.
type Before = Box<dyn FnOnce(&MemoryStore)>;

/// [`Storage`] over a `MemoryStore`: its calls recorded, `sb.copy` as
/// it was at the PUT, and `PR_GET_DUMPABLE` at the first call.
/// `lost_reply`: the PUT is applied and answered as lost (412), as the
/// SDK's retry of a PUT that landed and whose reply was a 500 is;
/// `after_put` runs after such a PUT (another node's change that
/// follows it); `fail_readback`: a read after a PUT fails.
struct Mem {
    store: MemoryStore,
    sb_copy: PathBuf,
    calls: Vec<Call>,
    before_put: Option<Before>,
    after_put: Option<Before>,
    copy_at_put: Option<Option<Vec<u8>>>,
    fail_put: bool,
    lost_reply: bool,
    fail_readback: bool,
    dumpable_at_first: Option<Option<bool>>,
}

impl Mem {
    fn new(store: &MemoryStore, v: &Volumed) -> Mem {
        Mem {
            store: store.clone(),
            sb_copy: v.dir().join(SB_COPY),
            calls: Vec::new(),
            before_put: None,
            after_put: None,
            copy_at_put: None,
            fail_put: false,
            lost_reply: false,
            fail_readback: false,
            dumpable_at_first: None,
        }
    }

    fn first(&mut self) {
        if self.calls.is_empty() {
            self.dumpable_at_first = Some(skyzfs_keys::is_dumpable().ok().flatten());
        }
    }

    fn puts(&self) -> usize {
        self.calls
            .iter()
            .filter(|c| matches!(c, Call::Put(_)))
            .count()
    }
}

impl Storage for Mem {
    fn superblock(&mut self, _: &Remote) -> Result<Option<(Vec<u8>, String)>, String> {
        self.first();
        if self.fail_readback && self.puts() > 0 {
            self.calls.push(Call::Get);
            return Err("reading sb/0: the store failed".into());
        }
        self.calls.push(Call::Get);
        match block(self.store.get_versioned(&sb_key())) {
            Ok((bytes, version)) => Ok(Some((bytes.to_vec(), version))),
            Err(StoreError::NotFound(_)) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn put(&mut self, _: &Remote, bytes: &[u8], pre: Precondition) -> Result<(), PutError> {
        self.first();
        self.calls.push(Call::Put(match pre {
            Precondition::IfMatch(_) => "if-match",
            Precondition::IfNoneMatch => "if-none-match",
        }));
        if let Some(before) = self.before_put.take() {
            before(&self.store);
        }
        self.copy_at_put = Some(std::fs::read(&self.sb_copy).ok());
        if self.fail_put {
            return Err(PutError::Failed("the store failed".into()));
        }
        let put = block(self.store.put_if(&sb_key(), bytes.to_vec().into(), pre));
        if let Some(after) = self.after_put.take() {
            after(&self.store);
        }
        match put {
            Ok(_) if self.lost_reply => Err(PutError::Lost),
            Ok(_) => Ok(()),
            Err(StoreError::PreconditionFailed(_)) => Err(PutError::Lost),
            Err(e) => Err(PutError::Failed(e.to_string())),
        }
    }
}

/// A bucket holding `sb0` as `sb/0` (none where `None`).
fn bucket(sb0: Option<&[u8]>) -> MemoryStore {
    let store = MemoryStore::new();
    if let Some(bytes) = sb0 {
        block(store.put_if(&sb_key(), bytes.to_vec().into(), Precondition::IfNoneMatch))
            .expect("sb/0");
    }
    store
}

/// `sb/0` in `store`.
fn sb0(store: &MemoryStore) -> Option<Vec<u8>> {
    block(store.get(&sb_key(), None)).ok().map(|b| b.to_vec())
}

/// An encrypted volume of the key 7 whose `sb.copy` holds `copy`, with
/// the recovery key file of S beside it (`Volumed::keep`'s `recovery`).
fn volume_with(copy: Option<&[u8]>) -> Volumed {
    let v = Volumed::new(Policy::Complete, Some(&remote(Some(7))), copy);
    RecoveryFile {
        volume: NAME.into(),
        id: vol(),
        position: at(1),
        superblock: s(),
    }
    .write(&recovery_path(&v), &Passphrase::new(RECOVERY.to_vec()))
    .expect("the recovery key file");
    v
}

fn recovery_path(v: &Volumed) -> PathBuf {
    v.keep.path().join("recovery")
}

/// A file of `pass` and a newline at `name` beside the volume, mode 0600.
fn file_of(v: &Volumed, name: &str, pass: &[u8]) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = v.keep.path().join(name);
    let mut bytes = pass.to_vec();
    bytes.push(b'\n');
    std::fs::write(&path, bytes).expect("a passphrase file");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("its mode");
    path
}

/// `skyzfsd key LINE --dir DIR --kdf-lock-dir LOCK`, `SOURCE` named
/// `pass` (the passphrase file), `recovery` (the recovery key file) or
/// none.
fn command(v: &Volumed, line: &str, source: &str) -> KeyCommand {
    let source = match source {
        "pass" => format!("--passphrase-file {}", v.pass_path().display()),
        "recovery" => format!("--recovery-key-file {}", recovery_path(v).display()),
        _ => String::new(),
    };
    let line = format!(
        "key {line} --dir {} --kdf-lock-dir {} {source}",
        v.dir().display(),
        v.lock_dir().display()
    );
    match crate::cli::parse(line.split_whitespace().map(String::from)) {
        Ok(crate::cli::Command::Key(command)) => *command,
        other => panic!("{line}: {other:?}"),
    }
}

/// A key command run with `kdf`, object storage `mem`, and a process
/// left as it is.
fn run_with(command: &KeyCommand, mem: &mut Mem, kdf: &dyn Kdf) -> Output {
    let not_dumpable = || Ok(());
    key(
        command,
        &mut Run {
            kdf,
            storage: mem,
            not_dumpable: &not_dumpable,
        },
    )
}

/// A key command run with the stand-in KDF counting into `log`.
fn run_logged(command: &KeyCommand, mem: &mut Mem, log: &Log) -> Output {
    let kdf = Stub {
        log: Some(Rc::clone(log)),
    };
    run_with(command, mem, &kdf)
}

/// What `got` exited with and said, for a failure's words.
fn shown(got: &Output) -> String {
    format!(
        "exit {} out {:?} err {:?}",
        got.exit.status(),
        got.out,
        got.err
    )
}

fn sb_copy_of(v: &Volumed) -> Option<Vec<u8>> {
    std::fs::read(v.dir().join(SB_COPY)).ok()
}

/// A KDF whose output for the passphrase `drifting` differs at each run
/// (as a memory fault would make it): a slot made of it does not open
/// again. Other passphrases as the stand-in.
struct Drift {
    drifting: Vec<u8>,
    runs: Cell<u32>,
}

impl Kdf for Drift {
    fn derive(
        &self,
        passphrase: &Passphrase,
        salt: &[u8; SALT_LEN],
        params: SlotParams,
        out: &mut [u8; KDF_OUT_LEN],
    ) -> Result<(), CryptError> {
        Stub::default().derive(passphrase, salt, params, out)?;
        if passphrase.as_bytes() == self.drifting.as_slice() {
            self.runs.set(self.runs.get() + 1);
            out[0] ^= u8::try_from(self.runs.get() & 0xff).unwrap_or(1);
        }
        Ok(())
    }
}

/// D-T13, `key add`: the KCV compared before the PUT (a new slot that
/// does not open again is not PUT); a slot at the lowest empty position
/// of `SlotParams::DEFAULT` (`GENERATED` for a recovery key) with a fresh
/// salt; every other position byte for byte; generation + 1; `IfMatch`;
/// `sb.copy` only after the PUT; a concurrent change loses; a successor
/// in `sb/0` is the base; refusals before any request.
pub(super) fn check_key_add() -> Result<(), String> {
    // The KCV compared before the PUT: a slot that does not open again.
    let v = volume_with(Some(&s()));
    let store = bucket(Some(&s()));
    let mut mem = Mem::new(&store, &v);
    let drifting = b"a passphrase whose KDF drifts".to_vec();
    let new = file_of(&v, "new", &drifting);
    let kdf = Drift {
        drifting,
        runs: Cell::new(0),
    };
    let got = run_with(
        &command(
            &v,
            &format!("add --new-passphrase-file {}", new.display()),
            "pass",
        ),
        &mut mem,
        &kdf,
    );
    ensure(got.exit == Exit::Error && mem.puts() == 0, || {
        format!(
            "a new slot that does not open again: {} PUT(s), {}",
            mem.puts(),
            shown(&got)
        )
    })?;
    ensure(
        got.err.contains("does not open to the volume's key"),
        || format!("a new slot that does not open again: {}", shown(&got)),
    )?;
    ensure(
        sb0(&store) == Some(s()) && sb_copy_of(&v) == Some(s()),
        || "a new slot that does not open again: sb/0 or sb.copy changed".into(),
    )?;

    // An operator's passphrase added.
    let v = volume_with(Some(&s()));
    let store = bucket(Some(&s()));
    let mut mem = Mem::new(&store, &v);
    let log = Log::default();
    let new = file_of(&v, "new", &new_passphrase());
    let got = run_logged(
        &command(
            &v,
            &format!("add --new-passphrase-file {}", new.display()),
            "pass",
        ),
        &mut mem,
        &log,
    );
    ensure(got.exit == Exit::Done, || {
        format!("key add: {}", shown(&got))
    })?;
    for words in [
        "added a slot at position 2",
        "sb/0 is generation 2",
        "revokes nothing",
    ] {
        ensure(got.out.contains(words), || {
            format!("key add: {words:?} not said: {}", shown(&got))
        })?;
    }
    let after = sb0(&store).ok_or("key add: no sb/0")?;
    ensure(sb_copy_of(&v).as_ref() == Some(&after), || {
        "key add: sb.copy is not sb/0".into()
    })?;
    ensure(generation(&after) == 2, || {
        format!("key add: generation {}, not 2", generation(&after))
    })?;
    for k in (0..SLOT_POSITIONS).filter(|k| *k != 2) {
        ensure(position(&after, k) == position(&s(), k), || {
            format!("key add: position {k} changed")
        })?;
    }
    let slot = verified(&after)?.key_header().slots[2]
        .clone()
        .ok_or("key add: no slot at position 2")?;
    ensure(slot.params == SlotParams::DEFAULT, || {
        format!("key add: the new slot's parameters {:?}", slot.params)
    })?;
    let salts: Vec<[u8; SALT_LEN]> = (verified(&s())?.key_header().slots.iter())
        .flatten()
        .map(|s| s.salt)
        .collect();
    ensure(!salts.contains(&slot.salt), || {
        "key add: the new slot's salt is an old one".into()
    })?;
    ensure(opens(&after, &new_passphrase(), 2), || {
        "key add: the new passphrase does not open position 2".into()
    })?;
    ensure(
        opens(&after, &passphrase(), 0) && opens(&after, RECOVERY, 1),
        || "key add: an old slot no longer opens".into(),
    )?;
    ensure(mem.calls == vec![Call::Get, Call::Put("if-match")], || {
        format!("key add: the calls {:?}", mem.calls)
    })?;
    ensure(mem.copy_at_put == Some(Some(s())), || {
        "key add: sb.copy was not S at the PUT".into()
    })?;
    let runs = count(&log.borrow(), &Event::Kdf);
    ensure(runs == 3, || {
        format!("key add: {runs} KDF runs, not 3 (the unlock, the slot, the slot again)")
    })?;

    // A recovery key added: the next empty position, GENERATED, its file.
    let path = v.keep.path().join("new-recovery");
    let got = run_logged(
        &command(
            &v,
            &format!("add --new-recovery-key-file {}", path.display()),
            "pass",
        ),
        &mut Mem::new(&store, &v),
        &log,
    );
    ensure(got.exit == Exit::Done, || {
        format!("key add of a recovery key: {}", shown(&got))
    })?;
    let after_recovery = sb0(&store).ok_or("no sb/0")?;
    let header = verified(&after_recovery)?;
    let params = header.key_header().slots[3].as_ref().map(|s| s.params);
    ensure(params == Some(SlotParams::GENERATED), || {
        format!("key add of a recovery key: position 3 {params:?}")
    })?;
    let (file, unlocking) = RecoveryFile::read(&path).map_err(|e| e.to_string())?;
    ensure(
        file.position == at(3) && file.superblock == after_recovery && file.id == vol(),
        || "key add of a recovery key: the file does not name position 3 and sb/0".into(),
    )?;
    ensure(
        opens(&after_recovery, unlocking.passphrase().as_bytes(), 3),
        || "key add of a recovery key: its passphrase does not open position 3".into(),
    )?;
    ensure(got.out.contains(&path.display().to_string()), || {
        format!(
            "key add of a recovery key: the file not named: {}",
            shown(&got)
        )
    })?;

    // A concurrent change loses IfMatch: nothing written, sb.copy kept.
    let v = volume_with(Some(&s()));
    let store = bucket(Some(&s()));
    let mut mem = Mem::new(&store, &v);
    let raced = s3();
    let theirs = raced.clone();
    mem.before_put = Some(Box::new(move |store: &MemoryStore| {
        let (_, version) = block(store.get_versioned(&sb_key())).expect("sb/0");
        block(store.put_if(&sb_key(), theirs.into(), Precondition::IfMatch(version)))
            .expect("the other change");
    }));
    let new = file_of(&v, "new", &new_passphrase());
    let got = run_logged(
        &command(
            &v,
            &format!("add --new-passphrase-file {}", new.display()),
            "pass",
        ),
        &mut mem,
        &Log::default(),
    );
    ensure(
        got.exit == Exit::Error && got.err.contains("changed since it was read"),
        || format!("a concurrent change: {}", shown(&got)),
    )?;
    ensure(
        sb0(&store) == Some(raced) && sb_copy_of(&v) == Some(s()),
        || "a concurrent change: sb/0 is not the other's, or sb.copy changed".into(),
    )?;

    // A PUT that fails: sb.copy kept.
    let v = volume_with(Some(&s()));
    let store = bucket(Some(&s()));
    let mut mem = Mem::new(&store, &v);
    mem.fail_put = true;
    let new = file_of(&v, "new", &new_passphrase());
    let got = run_logged(
        &command(
            &v,
            &format!("add --new-passphrase-file {}", new.display()),
            "pass",
        ),
        &mut mem,
        &Log::default(),
    );
    ensure(
        got.exit == Exit::Error && sb_copy_of(&v) == Some(s()),
        || format!("a PUT that fails: sb.copy changed, or {}", shown(&got)),
    )?;

    // A successor in sb/0 (another node's slot change) is the base.
    let v = volume_with(Some(&s()));
    let successor = verified(&s())?
        .change_slot(
            &key_of(7),
            vol(),
            at(4),
            Some(
                make_passphrase_slot(
                    &Stub::default(),
                    &Passphrase::new(b"node B's".to_vec()),
                    &key_of(7),
                    at(4),
                    SlotParams::FLOOR,
                )
                .map_err(|e| e.to_string())?,
            ),
        )
        .map_err(|e| e.to_string())?;
    let store = bucket(Some(&successor));
    let new = file_of(&v, "new", &new_passphrase());
    let got = run_logged(
        &command(
            &v,
            &format!("add --new-passphrase-file {}", new.display()),
            "pass",
        ),
        &mut Mem::new(&store, &v),
        &Log::default(),
    );
    let after = sb0(&store).ok_or("no sb/0")?;
    ensure(got.exit == Exit::Done && generation(&after) == 3, || {
        format!(
            "a successor in sb/0: generation {}, {}",
            generation(&after),
            shown(&got)
        )
    })?;
    ensure(position(&after, 4) == position(&successor, 4), || {
        "a successor in sb/0: its slot at position 4 not kept".into()
    })?;

    // sb/0 of another key, and an older one: refused, nothing written.
    for (what, there) in [
        ("another key's sb/0", made_with(9, &[(0, &passphrase())], 2)),
        ("an older sb/0", s()),
    ] {
        let v = volume_with(Some(&s3()));
        let store = bucket(Some(&there));
        let mut mem = Mem::new(&store, &v);
        let new = file_of(&v, "new", &new_passphrase());
        let got = run_logged(
            &command(
                &v,
                &format!("add --new-passphrase-file {}", new.display()),
                "pass",
            ),
            &mut mem,
            &Log::default(),
        );
        ensure(got.exit == Exit::Error && mem.puts() == 0, || {
            format!("{what}: {} PUT(s), {}", mem.puts(), shown(&got))
        })?;
    }

    // Refused before any request: the passphrase that does not open
    // (19), an empty new passphrase (2, no KDF), a recovery key file's
    // path taken (2, no KDF), no empty position (2).
    let v = volume_with(Some(&s()));
    let store = bucket(Some(&s()));
    let new = file_of(&v, "new", &new_passphrase());
    v.passphrase_file(b"not the passphrase");
    let mut mem = Mem::new(&store, &v);
    let got = run_logged(
        &command(
            &v,
            &format!("add --new-passphrase-file {}", new.display()),
            "pass",
        ),
        &mut mem,
        &Log::default(),
    );
    ensure(
        got.exit == Exit::DoesNotOpen && got.err.contains(DOES_NOT_OPEN) && mem.calls.is_empty(),
        || {
            format!(
                "a passphrase that does not open: {:?}, {}",
                mem.calls,
                shown(&got)
            )
        },
    )?;
    let v = volume_with(Some(&s()));
    for (what, line) in [
        ("an empty new passphrase", {
            let empty = file_of(&v, "empty", b"");
            format!("add --new-passphrase-file {}", empty.display())
        }),
        (
            "a recovery key file's path taken",
            format!(
                "add --new-recovery-key-file {}",
                recovery_path(&v).display()
            ),
        ),
    ] {
        let log = Log::default();
        let mut mem = Mem::new(&store, &v);
        let got = run_logged(&command(&v, &line, "pass"), &mut mem, &log);
        let runs = count(&log.borrow(), &Event::Kdf);
        ensure(
            got.exit == Exit::Usage && runs == 0 && mem.calls.is_empty(),
            || format!("{what}: {runs} KDF runs, {:?}, {}", mem.calls, shown(&got)),
        )?;
    }
    let full: Vec<(u8, Vec<u8>)> = (0..8u8)
        .map(|k| {
            (
                k,
                if k == 0 {
                    passphrase()
                } else {
                    vec![b'a' + k; 8]
                },
            )
        })
        .collect();
    let full: Vec<(u8, &[u8])> = full.iter().map(|(k, p)| (*k, p.as_slice())).collect();
    let eight = made_with(7, &full, 1);
    let v = volume_with(Some(&eight));
    let store = bucket(Some(&eight));
    let new = file_of(&v, "new", &new_passphrase());
    let mut mem = Mem::new(&store, &v);
    let got = run_logged(
        &command(
            &v,
            &format!("add --new-passphrase-file {}", new.display()),
            "pass",
        ),
        &mut mem,
        &Log::default(),
    );
    ensure(
        got.exit == Exit::Usage && got.err.contains("no empty position") && mem.puts() == 0,
        || format!("no empty position: {}", shown(&got)),
    )?;
    Ok(())
}

/// D-T13, `key remove`: every other position byte for byte (after a
/// removal of position 0, the recovery slot at 1 still opens VK, and a
/// `key add` then takes position 0); generation + 1; the last slot, an
/// empty position and the slot SOURCE opened without `--yes` refused.
pub(super) fn check_key_remove() -> Result<(), String> {
    let v = volume_with(Some(&s()));
    let store = bucket(Some(&s()));
    let mut mem = Mem::new(&store, &v);
    let got = run_logged(
        &command(&v, "remove --position 0", "recovery"),
        &mut mem,
        &Log::default(),
    );
    ensure(got.exit == Exit::Done, || {
        format!("key remove: {}", shown(&got))
    })?;
    let after = sb0(&store).ok_or("key remove: no sb/0")?;
    ensure(generation(&after) == 2, || {
        format!("key remove: generation {}, not 2", generation(&after))
    })?;
    for k in 1..SLOT_POSITIONS {
        ensure(position(&after, k) == position(&s(), k), || {
            format!("after removing position 0: position {k} changed")
        })?;
    }
    ensure(position(&after, 0) == vec![0u8; 125], || {
        "after removing position 0: position 0 is not empty".into()
    })?;
    ensure(opens(&after, RECOVERY, 1), || {
        "after removing position 0: the recovery slot at position 1 does not open".into()
    })?;
    ensure(sb_copy_of(&v).as_ref() == Some(&after), || {
        "key remove: sb.copy is not sb/0".into()
    })?;
    ensure(mem.copy_at_put == Some(Some(s())), || {
        "key remove: sb.copy was not S at the PUT".into()
    })?;
    ensure(got.out.contains("revokes nothing"), || shown(&got))?;

    // A key add then takes position 0, the rest byte for byte.
    let new = file_of(&v, "new", &new_passphrase());
    let got = run_logged(
        &command(
            &v,
            &format!("add --new-passphrase-file {}", new.display()),
            "recovery",
        ),
        &mut Mem::new(&store, &v),
        &Log::default(),
    );
    let again = sb0(&store).ok_or("no sb/0")?;
    ensure(
        got.exit == Exit::Done && opens(&again, &new_passphrase(), 0),
        || {
            format!(
                "a key add after the removal: not at position 0: {}",
                shown(&got)
            )
        },
    )?;
    for k in 1..SLOT_POSITIONS {
        ensure(position(&again, k) == position(&s(), k), || {
            format!("a key add after the removal: position {k} changed")
        })?;
    }

    // The slot the passphrase opened: only with --yes.
    let v = volume_with(Some(&s()));
    let store = bucket(Some(&s()));
    let mut mem = Mem::new(&store, &v);
    let got = run_logged(
        &command(&v, "remove --position 1", "recovery"),
        &mut mem,
        &Log::default(),
    );
    ensure(
        got.exit == Exit::Usage && mem.puts() == 0 && got.err.contains("--yes"),
        || format!("removing the slot opened, without --yes: {}", shown(&got)),
    )?;
    let got = run_logged(
        &command(&v, "remove --position 1 --yes", "recovery"),
        &mut Mem::new(&store, &v),
        &Log::default(),
    );
    let after = sb0(&store).ok_or("no sb/0")?;
    ensure(
        got.exit == Exit::Done && !opens(&after, RECOVERY, 1),
        || format!("removing the slot opened, with --yes: {}", shown(&got)),
    )?;

    // An empty position; the last slot.
    for (what, copy, line) in [
        ("an empty position", s(), "remove --position 5 --yes"),
        ("the last slot", superblock(), "remove --position 0 --yes"),
    ] {
        let v = volume_with(Some(&copy));
        let store = bucket(Some(&copy));
        let mut mem = Mem::new(&store, &v);
        let got = run_logged(&command(&v, line, "pass"), &mut mem, &Log::default());
        ensure(got.exit == Exit::Usage && mem.puts() == 0, || {
            format!("{what}: {}", shown(&got))
        })?;
        ensure(sb0(&store) == Some(copy), || {
            format!("{what}: sb/0 changed")
        })?;
    }
    Ok(())
}

/// D-T13, `key change`: the slot the passphrase opened replaced in
/// place, with a fresh salt and today's parameters (S's are the floor's),
/// never the old slot's; the old passphrase opens nothing; every other
/// position byte for byte; generation + 1.
pub(super) fn check_key_change() -> Result<(), String> {
    let v = volume_with(Some(&s()));
    let store = bucket(Some(&s()));
    let mut mem = Mem::new(&store, &v);
    let new = file_of(&v, "new", &new_passphrase());
    let got = run_logged(
        &command(
            &v,
            &format!("change --new-passphrase-file {}", new.display()),
            "pass",
        ),
        &mut mem,
        &Log::default(),
    );
    ensure(got.exit == Exit::Done, || {
        format!("key change: {}", shown(&got))
    })?;
    ensure(got.out.contains("position 0"), || shown(&got))?;
    let after = sb0(&store).ok_or("key change: no sb/0")?;
    ensure(generation(&after) == 2, || {
        format!("key change: generation {}", generation(&after))
    })?;
    let old = verified(&s())?.key_header().slots[0]
        .clone()
        .ok_or("no slot 0 in S")?;
    let slot = verified(&after)?.key_header().slots[0]
        .clone()
        .ok_or("key change: no slot at position 0")?;
    ensure(slot.params == SlotParams::DEFAULT, || {
        format!("key change: parameters {:?}, not today's", slot.params)
    })?;
    ensure(slot.salt != old.salt, || {
        "key change: the old slot's salt".into()
    })?;
    ensure(opens(&after, &new_passphrase(), 0), || {
        "key change: the new passphrase does not open position 0".into()
    })?;
    let old_opens = (0..8u8).any(|k| opens(&after, &passphrase(), k));
    ensure(!old_opens, || {
        "key change: the old passphrase still opens".into()
    })?;
    for k in 1..SLOT_POSITIONS {
        ensure(position(&after, k) == position(&s(), k), || {
            format!("key change: position {k} changed")
        })?;
    }
    ensure(sb_copy_of(&v).as_ref() == Some(&after), || {
        "key change: sb.copy is not sb/0".into()
    })?;
    Ok(())
}

/// Step 8 of node A, whose `sb.copy` is `copy` of `generation`, on the
/// `sb/0` of `store`.
fn step_8(store: &MemoryStore, copy: &[u8], generation: u64) -> skyzfs_upload::StartChecked {
    let elsewhere = tempfile::tempdir().expect("node A's directory");
    let mut check = crate::encrypted::SbCheck::new(
        store.clone(),
        vol(),
        elsewhere.path().to_path_buf(),
        encryption_of(7).expect,
        copy.to_vec(),
        crate::encrypted::Crypto::new(Arc::new(key_of(7)), generation, false),
        Arc::new(skyzfs_crypt::Argon2id),
    );
    block(check.run())
}

/// D-T13, `key restore-header`: `sb.copy` taken over the recovery key
/// file, and said; from the recovery key file alone, generation 4 with
/// `--generation 3`, node A's step 8 accepting it, the slots said to
/// revert; `IfNoneMatch` where `sb/0` is gone, `IfMatch` where it is
/// damaged; a file that does not open, or of another key than
/// `remote`'s, refused (19).
pub(super) fn check_restore_header() -> Result<(), String> {
    let line = |v: &Volumed, more: &str| {
        command(
            v,
            &format!(
                "restore-header --from {} {more}",
                recovery_path(v).display()
            ),
            "",
        )
    };
    // From the recovery key file alone, sb/0 gone, --generation 3.
    let v = volume_with(None);
    let store = bucket(None);
    let mut mem = Mem::new(&store, &v);
    let got = run_logged(&line(&v, "--generation 3"), &mut mem, &Log::default());
    ensure(got.exit == Exit::Done, || {
        format!("restore-header from the file: {}", shown(&got))
    })?;
    let after = sb0(&store).ok_or("restore-header: no sb/0")?;
    ensure(generation(&after) == 4, || {
        format!(
            "restore-header from the recovery file: generation {}, not 4",
            generation(&after)
        )
    })?;
    for k in 0..SLOT_POSITIONS {
        ensure(position(&after, k) == position(&s(), k), || {
            format!("restore-header from the file: position {k} is not the file's")
        })?;
    }
    ensure(
        got.out.contains("generation 4") && got.out.contains("the slots revert"),
        || format!("restore-header from the file: not said: {}", shown(&got)),
    )?;
    ensure(
        mem.calls == vec![Call::Get, Call::Put("if-none-match")],
        || format!("restore-header where sb/0 is gone: {:?}", mem.calls),
    )?;
    ensure(sb_copy_of(&v).as_ref() == Some(&after), || {
        "restore-header from the file: sb.copy is not sb/0".into()
    })?;
    let checked = step_8(&store, &s3(), 3);
    ensure(
        matches!(checked, skyzfs_upload::StartChecked::Passed),
        || format!("node A's step 8 on the restored sb/0: {checked:?}"),
    )?;

    // From the recovery key file where sb/0 verifies: refused with
    // nothing written, unless --yes; where it is damaged: written
    // without --yes.
    let v = volume_with(None);
    let store = bucket(Some(&s()));
    let mut mem = Mem::new(&store, &v);
    let got = run_logged(&line(&v, ""), &mut mem, &Log::default());
    ensure(
        got.exit == Exit::Usage
            && mem.puts() == 0
            && sb0(&store) == Some(s())
            && sb_copy_of(&v).is_none()
            && got.err.contains("--yes")
            && got.err.contains("revert"),
        || format!("restore-header over a sb/0 that verifies: {}", shown(&got)),
    )?;
    let got = run_logged(&line(&v, "--yes"), &mut mem, &Log::default());
    ensure(
        got.exit == Exit::Done && sb0(&store).as_deref().map(generation) == Some(2),
        || {
            format!(
                "restore-header --yes over a sb/0 that verifies: {}",
                shown(&got)
            )
        },
    )?;
    let v = volume_with(None);
    let mut damaged = s();
    damaged[150] ^= 1;
    let store = bucket(Some(&damaged));
    let mut mem = Mem::new(&store, &v);
    let got = run_logged(&line(&v, ""), &mut mem, &Log::default());
    ensure(
        got.exit == Exit::Done && sb0(&store).as_deref().map(generation) == Some(2),
        || format!("restore-header over a damaged sb/0: {}", shown(&got)),
    )?;

    // sb.copy over the recovery key file, sb/0 damaged: IfMatch.
    let v = volume_with(Some(&s3()));
    let mut damaged = s3();
    damaged[150] ^= 1;
    let store = bucket(Some(&damaged));
    let mut mem = Mem::new(&store, &v);
    let got = run_logged(&line(&v, ""), &mut mem, &Log::default());
    ensure(got.exit == Exit::Done && sb0(&store) == Some(s3()), || {
        format!(
            "restore-header with sb.copy: sb/0 is not sb.copy: {}",
            shown(&got)
        )
    })?;
    ensure(
        got.out.contains("took sb.copy, not the recovery key file"),
        || format!("restore-header with sb.copy: not said: {}", shown(&got)),
    )?;
    ensure(mem.calls == vec![Call::Get, Call::Put("if-match")], || {
        format!("restore-header where sb/0 is damaged: {:?}", mem.calls)
    })?;
    ensure(sb_copy_of(&v) == Some(s3()), || "sb.copy changed".into())?;
    // Again: sb/0 is sb.copy, nothing to put.
    let mut mem = Mem::new(&store, &v);
    let got = run_logged(&line(&v, ""), &mut mem, &Log::default());
    ensure(got.exit == Exit::Done && mem.puts() == 0, || {
        format!("restore-header over sb.copy itself: {}", shown(&got))
    })?;

    // A file that does not open (another key's slot), and a remote of
    // another key: 19, nothing asked.
    let v = Volumed::new(Policy::Complete, Some(&remote(Some(7))), None);
    RecoveryFile {
        volume: NAME.into(),
        id: vol(),
        position: at(1),
        superblock: made_with(9, &[(1, RECOVERY)], 1),
    }
    .write(&recovery_path(&v), &Passphrase::new(RECOVERY.to_vec()))
    .map_err(|e| e.to_string())?;
    let v2 = Volumed::new(Policy::Complete, Some(&remote(Some(9))), None);
    RecoveryFile {
        volume: NAME.into(),
        id: vol(),
        position: at(1),
        superblock: s(),
    }
    .write(&recovery_path(&v2), &Passphrase::new(RECOVERY.to_vec()))
    .map_err(|e| e.to_string())?;
    for (what, v) in [("another key's file", &v), ("a remote of another key", &v2)] {
        let store = bucket(None);
        let mut mem = Mem::new(&store, v);
        let got = run_logged(&line(v, ""), &mut mem, &Log::default());
        ensure(
            got.exit == Exit::DoesNotOpen && mem.calls.is_empty(),
            || format!("{what}: {:?}, {}", mem.calls, shown(&got)),
        )?;
        ensure(sb0(&store).is_none(), || format!("{what}: sb/0 written"))?;
    }
    Ok(())
}

/// `base` with a slot of `pass` at `k` (added or replacing), generation
/// + 1: another node's slot change.
fn with_slot(base: &[u8], k: u8, pass: &[u8]) -> Result<Vec<u8>, String> {
    let slot = make_passphrase_slot(
        &Stub::default(),
        &Passphrase::new(pass.to_vec()),
        &key_of(7),
        at(k),
        SlotParams::FLOOR,
    )
    .map_err(|e| e.to_string())?;
    verified(base)?
        .change_slot(&key_of(7), vol(), at(k), Some(slot))
        .map_err(|e| e.to_string())
}

/// After the review of #360: a conditional PUT of `sb/0` that is
/// answered as lost (412) after it landed (the SDK retries a PUT whose
/// reply was a 500, and the retry meets the PUT's own write) is read
/// back before anything is taken as not written. `key add
/// --new-recovery-key-file` keeps its file where `sb/0` holds the new
/// slot, or where the readback is not conclusive, and removes it only
/// where `sb/0` was read and does not hold it; `change`, `remove` and
/// `restore-header` whose PUT landed are done.
pub(super) fn check_lost_replies() -> Result<(), String> {
    let recovery_line = |path: &Path| format!("add --new-recovery-key-file {}", path.display());

    // key add --new-recovery-key-file, the PUT landed: done, file kept.
    let v = volume_with(Some(&s()));
    let store = bucket(Some(&s()));
    let mut mem = Mem::new(&store, &v);
    mem.lost_reply = true;
    let path = v.keep.path().join("new-recovery");
    let got = run_logged(
        &command(&v, &recovery_line(&path), "pass"),
        &mut mem,
        &Log::default(),
    );
    let after = sb0(&store).ok_or("no sb/0")?;
    ensure(got.exit == Exit::Done && generation(&after) == 2, || {
        format!(
            "a recovery key whose PUT landed, its reply lost: generation {}, {}",
            generation(&after),
            shown(&got)
        )
    })?;
    let kept = RecoveryFile::read(&path).map(|(f, _)| f.superblock == after);
    ensure(matches!(kept, Ok(true)), || {
        format!(
            "a recovery key whose PUT landed, its reply lost: the file is not kept with sb/0's \
             header ({:?}), {}",
            kept.map_err(|e| e.to_string()),
            shown(&got)
        )
    })?;
    ensure(sb_copy_of(&v).as_ref() == Some(&after), || {
        "a recovery key whose PUT landed, its reply lost: sb.copy is not sb/0".into()
    })?;
    ensure(
        mem.calls == vec![Call::Get, Call::Put("if-match"), Call::Get],
        || format!("a PUT's reply lost: the calls {:?}", mem.calls),
    )?;

    // The same, the readback failing: not known, the file kept.
    let v = volume_with(Some(&s()));
    let store = bucket(Some(&s()));
    let mut mem = Mem::new(&store, &v);
    mem.lost_reply = true;
    mem.fail_readback = true;
    let path = v.keep.path().join("new-recovery");
    let got = run_logged(
        &command(&v, &recovery_line(&path), "pass"),
        &mut mem,
        &Log::default(),
    );
    ensure(
        got.exit == Exit::Error
            && got.err.contains("is kept")
            && RecoveryFile::read(&path).is_ok()
            && sb_copy_of(&v) == Some(s()),
        || {
            format!(
                "a PUT's reply lost, the readback failing: the file not kept, or sb.copy \
                 changed: {}",
                shown(&got)
            )
        },
    )?;

    // The same, another node's change after it that keeps its slot:
    // done, the file kept, its passphrase opening sb/0.
    let v = volume_with(Some(&s()));
    let store = bucket(Some(&s()));
    let mut mem = Mem::new(&store, &v);
    mem.lost_reply = true;
    mem.after_put = Some(Box::new(|store: &MemoryStore| {
        let (ours, version) = block(store.get_versioned(&sb_key())).expect("sb/0");
        let theirs = with_slot(&ours, 4, b"node B's").expect("node B's change");
        block(store.put_if(&sb_key(), theirs.into(), Precondition::IfMatch(version)))
            .expect("node B's change");
    }));
    let path = v.keep.path().join("new-recovery");
    let got = run_logged(
        &command(&v, &recovery_line(&path), "pass"),
        &mut mem,
        &Log::default(),
    );
    let after = sb0(&store).ok_or("no sb/0")?;
    let read = RecoveryFile::read(&path);
    let opened = read
        .as_ref()
        .is_ok_and(|(_, u)| opens(&after, u.passphrase().as_bytes(), 2));
    ensure(got.exit == Exit::Done && opened, || {
        format!(
            "a PUT's reply lost, a later change keeping its slot: the file not kept or its \
             slot not in sb/0: {}",
            shown(&got)
        )
    })?;

    // The same, another node replacing the new slot after it, at a
    // later generation: the readback cannot say whether the PUT landed
    // first, so it is not known: exit 1, the file kept.
    let v = volume_with(Some(&s()));
    let store = bucket(Some(&s()));
    let mut mem = Mem::new(&store, &v);
    mem.lost_reply = true;
    mem.after_put = Some(Box::new(|store: &MemoryStore| {
        let (ours, version) = block(store.get_versioned(&sb_key())).expect("sb/0");
        let theirs = with_slot(&ours, 2, b"node B's replacement").expect("node B's change");
        block(store.put_if(&sb_key(), theirs.into(), Precondition::IfMatch(version)))
            .expect("node B's change");
    }));
    let path = v.keep.path().join("new-recovery");
    let got = run_logged(
        &command(&v, &recovery_line(&path), "pass"),
        &mut mem,
        &Log::default(),
    );
    ensure(
        got.exit == Exit::Error
            && got.err.contains("not known")
            && RecoveryFile::read(&path).is_ok()
            && sb_copy_of(&v) == Some(s()),
        || {
            format!(
                "a PUT's reply lost, its slot replaced by a later change: the file removed, or \
                 sb.copy changed: {}",
                shown(&got)
            )
        },
    )?;

    // A PUT that did lose (another change first, to the same generation
    // as ours, holding another slot): known lost, the file removed. One
    // that left a later generation with another slot there cannot be
    // told from the case above, and is not known (the file kept).
    let v = volume_with(Some(&s()));
    let store = bucket(Some(&s()));
    let mut mem = Mem::new(&store, &v);
    mem.before_put = Some(Box::new(|store: &MemoryStore| {
        let (ours, version) = block(store.get_versioned(&sb_key())).expect("sb/0");
        let theirs = with_slot(&ours, 4, b"node B's").expect("the other change");
        block(store.put_if(&sb_key(), theirs.into(), Precondition::IfMatch(version)))
            .expect("the other change");
    }));
    let path = v.keep.path().join("new-recovery");
    let got = run_logged(
        &command(&v, &recovery_line(&path), "pass"),
        &mut mem,
        &Log::default(),
    );
    ensure(
        got.exit == Exit::Error
            && got.err.contains("changed since it was read")
            && std::fs::symlink_metadata(&path).is_err()
            && sb_copy_of(&v) == Some(s()),
        || {
            format!(
                "a PUT that lost: the file kept, or sb.copy wrong: {}",
                shown(&got)
            )
        },
    )?;

    // change, remove and restore-header whose PUT landed, its reply lost.
    let v = volume_with(Some(&s()));
    let new = file_of(&v, "new", &new_passphrase());
    let changing = format!("change --new-passphrase-file {}", new.display());
    for (what, line, source) in [
        ("key change", changing.as_str(), "pass"),
        ("key remove", "remove --position 1", "pass"),
    ] {
        let v = volume_with(Some(&s()));
        let store = bucket(Some(&s()));
        let mut mem = Mem::new(&store, &v);
        mem.lost_reply = true;
        let got = run_logged(&command(&v, line, source), &mut mem, &Log::default());
        let after = sb0(&store).ok_or("no sb/0")?;
        ensure(
            got.exit == Exit::Done
                && generation(&after) == 2
                && sb_copy_of(&v).as_ref() == Some(&after),
            || format!("{what}, its PUT's reply lost: {}", shown(&got)),
        )?;
    }
    let v = volume_with(None);
    let store = bucket(None);
    let mut mem = Mem::new(&store, &v);
    mem.lost_reply = true;
    let got = run_logged(
        &command(
            &v,
            &format!(
                "restore-header --from {} --generation 3",
                recovery_path(&v).display()
            ),
            "",
        ),
        &mut mem,
        &Log::default(),
    );
    let after = sb0(&store).ok_or("no sb/0")?;
    ensure(
        got.exit == Exit::Done
            && generation(&after) == 4
            && sb_copy_of(&v).as_ref() == Some(&after),
        || format!("key restore-header, its PUT's reply lost: {}", shown(&got)),
    )?;
    Ok(())
}

/// After the review of #360: where `sb/0` is a successor of `sb.copy`,
/// `remove` (as `change`) refuses a position whose slot in `sb/0` is not
/// the one `sb.copy` holds there (another node replaced it), with nothing
/// written; a position another node left alone is removed.
pub(super) fn check_replaced_since() -> Result<(), String> {
    for (what, k, line) in [
        ("key remove", 1u8, "remove --position 1".to_owned()),
        (
            "key remove --yes",
            1,
            "remove --position 1 --yes".to_owned(),
        ),
        ("key change", 0, String::new()),
    ] {
        let v = volume_with(Some(&s()));
        let line = if line.is_empty() {
            let new = file_of(&v, "new", &new_passphrase());
            format!("change --new-passphrase-file {}", new.display())
        } else {
            line
        };
        let theirs = with_slot(&s(), k, b"node B's replacement")?;
        let store = bucket(Some(&theirs));
        let mut mem = Mem::new(&store, &v);
        let got = run_logged(&command(&v, &line, "pass"), &mut mem, &Log::default());
        ensure(
            got.exit == Exit::Error
                && mem.puts() == 0
                && got.err.contains("another slot change")
                && sb0(&store) == Some(theirs)
                && sb_copy_of(&v) == Some(s()),
            || {
                format!(
                    "{what} of position {k}, replaced by another node since sb.copy: {} PUT(s), \
                     {}",
                    mem.puts(),
                    shown(&got)
                )
            },
        )?;
    }
    // Another node's slot elsewhere: position 1 removed, its slot kept.
    let v = volume_with(Some(&s()));
    let theirs = with_slot(&s(), 4, b"node B's")?;
    let store = bucket(Some(&theirs));
    let got = run_logged(
        &command(&v, "remove --position 1", "pass"),
        &mut Mem::new(&store, &v),
        &Log::default(),
    );
    let after = sb0(&store).ok_or("no sb/0")?;
    ensure(
        got.exit == Exit::Done
            && position(&after, 1) == vec![0u8; 125]
            && position(&after, 4) == position(&theirs, 4),
        || format!("key remove beside another node's slot: {}", shown(&got)),
    )?;
    Ok(())
}

#[test]
fn lost_replies_are_read_back() {
    if let Err(why) = check_lost_replies() {
        panic!("{why}");
    }
}

#[test]
fn remove_refuses_a_slot_replaced_since() {
    if let Err(why) = check_replaced_since() {
        panic!("{why}");
    }
}

#[test]
fn key_add() {
    if let Err(why) = check_key_add() {
        panic!("{why}");
    }
}

#[test]
fn key_remove() {
    if let Err(why) = check_key_remove() {
        panic!("{why}");
    }
}

#[test]
fn key_change() {
    if let Err(why) = check_key_change() {
        panic!("{why}");
    }
}

#[test]
fn restore_header() {
    if let Err(why) = check_restore_header() {
        panic!("{why}");
    }
}

/// D-T8, the key commands' half: each makes the process not dumpable
/// first (`PR_GET_DUMPABLE` 0 at its first request).
pub(super) fn check_not_dumpable() -> Result<(), String> {
    let _one = DUMPABLE.lock().unwrap_or_else(|e| e.into_inner());
    let _again = DumpableAgain;
    for (what, line, source) in [
        ("key add", "add --new-passphrase-file NEW", "pass"),
        ("key remove", "remove --position 1", "pass"),
        ("key change", "change --new-passphrase-file NEW", "pass"),
        ("key restore-header", "restore-header --from RECOVERY", ""),
    ] {
        rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::Dumpable)
            .map_err(|e| e.to_string())?;
        let v = volume_with(Some(&s()));
        let new = file_of(&v, "new", &new_passphrase());
        let line = line
            .replace("NEW", &new.display().to_string())
            .replace("RECOVERY", &recovery_path(&v).display().to_string());
        let store = bucket(Some(&s()));
        let mut mem = Mem::new(&store, &v);
        let kdf = Stub::default();
        let got = key(
            &command(&v, &line, source),
            &mut Run {
                kdf: &kdf,
                storage: &mut mem,
                not_dumpable: &skyzfs_keys::not_dumpable,
            },
        );
        ensure(mem.dumpable_at_first == Some(Some(false)), || {
            format!(
                "{what}: dumpable at its first request ({:?}), {}",
                mem.dumpable_at_first,
                shown(&got)
            )
        })?;
    }
    Ok(())
}

#[test]
fn key_commands_are_not_dumpable() {
    if let Err(why) = check_not_dumpable() {
        panic!("{why}");
    }
}

/// D-T9, the slot change half: what each key command says, done and
/// refused, holds none of the passphrases (the operator's, the new one,
/// the recovery key's, a generated one), their lengths, the volume key
/// as bytes or hex, or a slot's check or wrapped key in hex.
pub(super) fn check_secrets_say_nothing() -> Result<(), String> {
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    let mut texts: Vec<(String, String)> = Vec::new();
    let mut said = |what: &str, got: &Output| {
        texts.push((
            what.to_owned(),
            format!("{}\n{}\n{got:?}", got.out, got.err),
        ));
    };
    let mut superblocks = vec![s(), s3()];
    let mut generated = Vec::new();

    let v = volume_with(Some(&s()));
    let store = bucket(Some(&s()));
    let new = file_of(&v, "new", &new_passphrase());
    let add = format!("add --new-passphrase-file {}", new.display());
    said(
        "add",
        &run_logged(
            &command(&v, &add, "pass"),
            &mut Mem::new(&store, &v),
            &Log::default(),
        ),
    );
    let path = v.keep.path().join("generated");
    said(
        "add a recovery key",
        &run_logged(
            &command(
                &v,
                &format!("add --new-recovery-key-file {}", path.display()),
                "pass",
            ),
            &mut Mem::new(&store, &v),
            &Log::default(),
        ),
    );
    if let Ok((_, unlocking)) = RecoveryFile::read(&path) {
        generated.push(unlocking.passphrase().as_bytes().to_vec());
    }
    said(
        "change",
        &run_logged(
            &command(
                &v,
                &format!("change --new-passphrase-file {}", new.display()),
                "pass",
            ),
            &mut Mem::new(&store, &v),
            &Log::default(),
        ),
    );
    said(
        "remove",
        &run_logged(
            &command(&v, "remove --position 2 --yes", "recovery"),
            &mut Mem::new(&store, &v),
            &Log::default(),
        ),
    );
    superblocks.extend(sb0(&store));
    v.passphrase_file(b"not the passphrase");
    said(
        "a passphrase that does not open",
        &run_logged(
            &command(&v, &add, "pass"),
            &mut Mem::new(&store, &v),
            &Log::default(),
        ),
    );
    let mut mem = Mem::new(&store, &v);
    mem.before_put = Some(Box::new(|store: &MemoryStore| {
        let _ = block(store.delete(&sb_key()));
    }));
    said(
        "a concurrent change",
        &run_logged(&command(&v, &add, "recovery"), &mut mem, &Log::default()),
    );
    let restore = format!("restore-header --from {}", recovery_path(&v).display());
    said(
        "restore-header from sb.copy",
        &run_logged(
            &command(&v, &restore, ""),
            &mut Mem::new(&store, &v),
            &Log::default(),
        ),
    );
    let v = volume_with(None);
    let restore = format!(
        "restore-header --from {} --generation 3",
        recovery_path(&v).display()
    );
    said(
        "restore-header from the file",
        &run_logged(
            &command(&v, &restore, ""),
            &mut Mem::new(&bucket(None), &v),
            &Log::default(),
        ),
    );
    let v = volume_with(Some(&s()));
    let drifting = new_passphrase();
    let new = file_of(&v, "new", &drifting);
    let kdf = Drift {
        drifting,
        runs: Cell::new(0),
    };
    said(
        "a new slot that does not open again",
        &run_with(
            &command(
                &v,
                &format!("add --new-passphrase-file {}", new.display()),
                "pass",
            ),
            &mut Mem::new(&bucket(Some(&s())), &v),
            &kdf,
        ),
    );

    let mut secrets: Vec<(String, String)> = vec![
        (
            "the passphrase".into(),
            String::from_utf8_lossy(&passphrase()[..32]).into_owned(),
        ),
        (
            "the new passphrase".into(),
            String::from_utf8_lossy(&new_passphrase()[..32]).into_owned(),
        ),
        (
            "the recovery passphrase".into(),
            String::from_utf8_lossy(RECOVERY).into_owned(),
        ),
        ("the volume key".into(), hex(&[7u8; 32])),
        (
            "the volume key's bytes".into(),
            String::from_utf8_lossy(&[7u8; 32]).into_owned(),
        ),
    ];
    for pass in &generated {
        secrets.push((
            "a generated passphrase".into(),
            String::from_utf8_lossy(pass).into_owned(),
        ));
    }
    for sb in &superblocks {
        for k in 0..SLOT_POSITIONS {
            let p = position(sb, k);
            if p[0] == 1 {
                secrets.push((format!("position {k}'s check"), hex(&p[45..77])));
                secrets.push((format!("position {k}'s wrapped key"), hex(&p[77..])));
            }
        }
    }
    ensure(!generated.is_empty(), || {
        "no generated passphrase to look for".into()
    })?;
    let lengths = [
        passphrase().len().to_string(),
        new_passphrase().len().to_string(),
    ];
    for (what, text) in &texts {
        for (secret, form) in &secrets {
            ensure(!text.contains(form.as_str()), || {
                format!("{what}: {secret} in {text:?}")
            })?;
        }
        for length in &lengths {
            let said_length = text
                .split(|c: char| !c.is_ascii_digit())
                .any(|w| w == length);
            ensure(!said_length, || {
                format!("{what}: a passphrase's length ({length}) said: {text:?}")
            })?;
        }
    }
    Ok(())
}

#[test]
fn slot_changes_say_no_secret() {
    if let Err(why) = check_secrets_say_nothing() {
        panic!("{why}");
    }
}

mod plants {
    //! The plants of step f6 (the plan's §5.2): each set in turn, and the
    //! check the plan names must fail under it, with the failure named
    //! here. The same checks pass with no plant set (their own tests).

    use super::*;
    use crate::key::plant::{plant, Plant};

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

    /// P10 `no-kcv-check`, caught by D-T13: `key add` PUTs a superblock
    /// whose new slot does not open again.
    #[test]
    fn p10_no_kcv_check_is_caught_by_d_t13() {
        caught(
            Plant::NoKcvCheck,
            check_key_add,
            "a new slot that does not open again: 1 PUT(s)",
        );
    }

    /// P23 `slot-renumber` (the daemon's half), caught by D-T13: `key
    /// remove` moves the positions after the removed one.
    #[test]
    fn p23_slot_renumber_is_caught_by_d_t13() {
        caught(
            Plant::SlotRenumber,
            check_key_remove,
            "after removing position 0: position 1 changed",
        );
    }

    /// P36 `restore-header-gen-1`, caught by D-T13: the recovery key
    /// file's superblock put back as it is.
    #[test]
    fn p36_restore_header_gen_1_is_caught_by_d_t13() {
        caught(
            Plant::RestoreHeaderGen1,
            check_restore_header,
            "restore-header from the recovery file: generation 1, not 4",
        );
    }

    /// P-D10 `dumpable-left`, caught by D-T8: `key add` leaves the
    /// process dumpable.
    #[test]
    fn p_d10_dumpable_left_is_caught_by_d_t8() {
        caught(
            Plant::DumpableLeft,
            check_not_dumpable,
            "key add: dumpable at its first request (Some(Some(true)))",
        );
    }
}
