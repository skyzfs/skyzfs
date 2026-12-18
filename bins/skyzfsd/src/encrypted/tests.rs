//! Tests of `crate::encrypted` (M4.5f step f3): step 8 (D-T6), the
//! status's keys of the encryption (D-T17's daemon half, D-T9's uploads
//! half), the expectation of a volume's refs, and the plants P26 and P28.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use bytes::Bytes;
use skynbd_format::{Codec as _, NewSuperblock, Superblock};
use skynbd_refs::RefExpectation;
use skynbd_store::{FaultOp, FaultStore, MemoryStore, ObjectStore};
use skynbd_types::VolumeId;
use skyzfs_crypt::{
    make_passphrase_slot, CryptError, Expectation, FrameSize, Kdf, KeyId, LineageKey, Passphrase,
    Slot, SlotParams, SlotPosition, Suite, VolumeKey, KDF_OUT_LEN, SALT_LEN, SLOT_POSITIONS,
};
use skyzfs_upload::{AuthFailures, Figures, StartChecked};

use super::{shown_without_key, Crypto, SbCheck, SB_COPY};
use crate::remote::{Encryption, Remote};

const LINEAGE: [u8; 16] = [
    0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x5b, 0x5c, 0x5d, 0x5e, 0x5f,
];
const SIZE: u64 = 1 << 30;

/// The stand-in KDF, counting its runs.
#[derive(Default)]
struct Counting {
    runs: AtomicU64,
}

impl Kdf for Counting {
    fn derive(
        &self,
        passphrase: &Passphrase,
        salt: &[u8; SALT_LEN],
        _: SlotParams,
        out: &mut [u8; KDF_OUT_LEN],
    ) -> Result<(), CryptError> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        let mut h = blake3::Hasher::new();
        h.update(passphrase.as_bytes());
        h.update(salt);
        h.finalize_xof().fill(out);
        Ok(())
    }
}

fn key_of(vk: u8) -> LineageKey {
    LineageKey::new(
        VolumeKey::from_bytes(&[vk; 32]),
        LINEAGE,
        KeyId(1),
        Suite::One,
        FrameSize::K64,
    )
}

fn remote(vk: u8) -> Remote {
    Remote::new("http://127.0.0.1:9", "volumes", "pg-data")
        .expect("a place")
        .encrypted(Encryption {
            suite: Suite::One,
            frame: FrameSize::K64,
            expect: Expectation {
                lineage: LINEAGE,
                key_id: KeyId(1),
                kcv: key_of(vk).kcv().expect("a KCV"),
            },
        })
}

fn vol() -> VolumeId {
    remote(7).id
}

/// A superblock of the key `vk` of `generation`, with a slot at each of
/// `positions`, of `params`.
fn superblock(vk: u8, generation: u64, positions: &[u8], params: SlotParams) -> Vec<u8> {
    let mut slots: [Option<Slot>; SLOT_POSITIONS] = Default::default();
    for &at in positions {
        slots[usize::from(at)] = Some(
            make_passphrase_slot(
                &Counting::default(),
                &Passphrase::new(format!("passphrase {at}").into_bytes()),
                &key_of(vk),
                SlotPosition::new(at).expect("a position"),
                params,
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

/// Step 8 of a volume whose `sb.copy` is `copy` (generation `had`), and
/// `sb/0` as `store` holds it.
struct Step8 {
    dir: tempfile::TempDir,
    store: FaultStore<MemoryStore>,
    crypto: Arc<Crypto>,
    kdf: Arc<Counting>,
    check: SbCheck<FaultStore<MemoryStore>>,
}

impl Step8 {
    fn new(copy: &[u8], had: u64, sb0: Option<&[u8]>) -> Step8 {
        let dir = tempfile::tempdir().expect("a directory");
        std::fs::write(dir.path().join(SB_COPY), copy).expect("sb.copy");
        let store = FaultStore::new(MemoryStore::new());
        if let Some(sb0) = sb0 {
            block_on(store.put(
                &skynbd_engine::keys::superblock(vol(), 0),
                Bytes::from(sb0.to_vec()),
            ))
            .expect("sb/0");
        }
        let crypto = Crypto::new(Arc::new(key_of(7)), had, false);
        let kdf = Arc::new(Counting::default());
        let check = SbCheck::new(
            store.clone(),
            vol(),
            dir.path().to_path_buf(),
            remote(7).encryption.expect("encrypted").expect,
            copy.to_vec(),
            Arc::clone(&crypto),
            Arc::clone(&kdf) as Arc<dyn Kdf + Send + Sync>,
        );
        Step8 {
            dir,
            store,
            crypto,
            kdf,
            check,
        }
    }

    fn run(&mut self) -> StartChecked {
        block_on(self.check.run())
    }

    fn sb_copy(&self) -> Vec<u8> {
        std::fs::read(self.dir.path().join(SB_COPY)).expect("sb.copy")
    }

    fn runs(&self) -> u64 {
        self.kdf.runs.load(Ordering::SeqCst)
    }

    fn shown(&self, key: &str) -> u64 {
        self.crypto.shown(None, 0).get(key)
    }
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime")
        .block_on(future)
}

fn ensure(cond: bool, why: impl FnOnce() -> String) -> Result<(), String> {
    if cond {
        Ok(())
    } else {
        Err(why())
    }
}

/// D-T6, the cases that take `sb/0` or leave it be: the same bytes,
/// nothing; a slot added elsewhere (generation + 1), taken, `sb.copy`
/// replaced and `sb_generation` following; a slot of the ceiling's
/// parameters planted, taken by its MAC. No KDF runs in any.
fn check_step_8_takes_what_verifies() -> Result<(), String> {
    let copy = superblock(7, 1, &[0], SlotParams::FLOOR);
    let mut s = Step8::new(&copy, 1, Some(&copy));
    ensure(s.run() == StartChecked::Passed, || {
        "equal: not passed".into()
    })?;
    ensure(s.sb_copy() == copy && s.shown("sb_generation") == 1, || {
        "equal: sb.copy or its generation changed".into()
    })?;
    ensure(s.runs() == 0, || format!("equal: {} KDF runs", s.runs()))?;

    for (what, newer) in [
        (
            "a slot added elsewhere",
            superblock(7, 2, &[0, 1], SlotParams::FLOOR),
        ),
        (
            "a ceiling slot planted",
            superblock(7, 2, &[0, 3], SlotParams::CEILING),
        ),
    ] {
        let mut s = Step8::new(&copy, 1, Some(&newer));
        let got = s.run();
        ensure(got == StartChecked::Passed, || format!("{what}: {got:?}"))?;
        ensure(s.sb_copy() == newer, || {
            format!("{what}: sb.copy not replaced")
        })?;
        ensure(s.shown("sb_generation") == 2, || {
            format!("{what}: sb_generation {}", s.shown("sb_generation"))
        })?;
        ensure(s.shown("sb_refused") == 0, || format!("{what}: refused"))?;
        ensure(s.runs() == 0, || {
            format!("{what}: {} KDF runs in step 8", s.runs())
        })?;
        // Taken once: the next start's step 8 finds them equal.
        ensure(s.run() == StartChecked::Passed && s.runs() == 0, || {
            format!("{what}: not equal the second time")
        })?;
    }
    Ok(())
}

/// D-T6, the cases refused: a lower generation, the same generation with
/// other bytes, another volume key's, a superblock of the plain format
/// (v2), none at all: `sb_refused` 1, `sb.copy` as it was, and the
/// words. Another key's fails its MAC: `auth_failures_superblock` 1.
fn check_step_8_refuses_the_rest() -> Result<(), String> {
    let copy = superblock(7, 3, &[0], SlotParams::FLOOR);
    let plain = Superblock {
        vol_id: vol(),
        size: SIZE,
        format_major: 1,
        created_at_ms: 1_753_000_000_000,
        shard_bytes: 64 << 20,
    }
    .encode()
    .map_err(|e| e.to_string())?;
    for (what, sb0, words, auth) in [
        (
            "a lower generation",
            Some(superblock(7, 2, &[0, 1], SlotParams::FLOOR)),
            "of generation 2, not above sb.copy's 3",
            0,
        ),
        (
            "the same generation, other bytes",
            Some(superblock(7, 3, &[0, 1], SlotParams::FLOOR)),
            "of generation 3, not above sb.copy's 3",
            0,
        ),
        (
            "another volume key's",
            Some(superblock(9, 4, &[0], SlotParams::FLOOR)),
            "does not verify under the volume's key",
            1,
        ),
        (
            "a plain superblock (v2)",
            Some(plain.to_vec()),
            "does not verify under the volume's key",
            0,
        ),
        ("no sb/0", None, "holds no superblock (sb/0)", 0),
    ] {
        let mut s = Step8::new(&copy, 3, sb0.as_deref());
        match s.run() {
            StartChecked::Refused(why) => ensure(why.contains(words), || {
                format!("{what}: refused as {why:?}, not {words:?}")
            })?,
            other => return Err(format!("{what}: {other:?}")),
        }
        ensure(s.shown("sb_refused") == 1, || {
            format!("{what}: sb_refused 0")
        })?;
        ensure(s.sb_copy() == copy && s.shown("sb_generation") == 3, || {
            format!("{what}: sb.copy changed")
        })?;
        ensure(s.shown("auth_failures_superblock") == auth, || {
            format!(
                "{what}: auth_failures_superblock {}",
                s.shown("auth_failures_superblock")
            )
        })?;
        ensure(s.runs() == 0, || format!("{what}: {} KDF runs", s.runs()))?;
    }
    Ok(())
}

/// D-T6 `step_8_runs_no_kdf`: what verifies with a higher generation is
/// taken, the rest refused, with no KDF ever run.
#[test]
fn step_8_runs_no_kdf() {
    check_step_8_takes_what_verifies().expect("taken");
    check_step_8_refuses_the_rest().expect("refused");
}

/// D-T6: a store that errs records nothing, and the check is made again:
/// then it passes.
#[test]
fn step_8_records_nothing_at_an_error_of_the_store() {
    let copy = superblock(7, 1, &[0], SlotParams::FLOOR);
    let newer = superblock(7, 2, &[0, 1], SlotParams::FLOOR);
    let mut s = Step8::new(&copy, 1, Some(&newer));
    block_on(s.store.arm(FaultOp::Any, "", 0));
    match s.run() {
        StartChecked::Retry(why) => assert!(why.contains("sb/0 could not be read"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(s.sb_copy(), copy);
    assert_eq!((s.shown("sb_generation"), s.shown("sb_refused")), (1, 0));
    block_on(s.store.disarm());
    assert_eq!(s.run(), StartChecked::Passed);
    assert_eq!(s.sb_copy(), newer);
    assert_eq!(s.shown("sb_generation"), 2);
}

/// D-T17, the daemon's half: an encrypted volume's keys from the key,
/// step 8 and the uploader's figures; one whose key could not be had says
/// only that it is encrypted; a plain volume says 0 for every key. The
/// `refs_*` keys are 0 until step f4.
#[test]
fn the_status_says_the_encryption() {
    let crypto = Crypto::new(Arc::new(key_of(7)), 5, true);
    let figures = Figures {
        auth_failures: AuthFailures {
            frame: 1,
            object: 2,
            superblock: 3,
            hash: 4,
        },
        segment_id_reused: 6,
        ..Figures::default()
    };
    crypto.auth_superblock.store(10, Ordering::SeqCst);
    let shown = crypto.shown(Some(&figures), 777);
    for (key, want) in [
        ("encryption", 1),
        ("key_id", 1),
        ("put_bytes_crypto", 777),
        ("auth_failures_frame", 1),
        ("auth_failures_object", 2),
        ("auth_failures_superblock", 13),
        ("auth_failures_hash", 4),
        ("sb_generation", 5),
        ("sb_refused", 0),
        ("kdf_unlocked", 1),
        ("segment_id_reused", 6),
    ] {
        assert_eq!(shown.get(key), want, "{key}");
    }
    for key in skyzfs_ublk::status::ENCRYPTION_KEYS
        .iter()
        .filter(|k| k.starts_with("refs_") || **k == "accept_refs_refused")
    {
        assert_eq!(shown.get(key), 0, "{key}");
    }
    let before = crypto.shown(None, 0);
    assert_eq!(before.get("auth_failures_superblock"), 10);
    assert_eq!(before.get("segment_id_reused"), 0);

    assert!(shown_without_key(false).fields.iter().all(|v| *v == 0));
    let unavailable = shown_without_key(true);
    assert_eq!(unavailable.get("encryption"), 1);
    assert_eq!(unavailable.fields.iter().sum::<u64>(), 1);
}

/// What a volume's refs are, as every store used without an engine
/// compares its own with: the lineage and key id of the file `remote`,
/// or plain.
#[test]
fn the_volumes_refs_are_what_its_remote_says() {
    assert_eq!(
        super::ref_expectation(&remote(7)),
        RefExpectation::of_key(&key_of(7))
    );
    let plain = Remote::new("http://127.0.0.1:9", "volumes", "pg-data").expect("a place");
    assert_eq!(super::ref_expectation(&plain), RefExpectation::Plain);
}

/// D-T9, the uploads' half: no secret of the key is in what the status
/// and the metrics say of an encrypted volume (the twenty keys, each a
/// number), what step 8 hands on (`Crypto`'s `Debug`), nor in step 8's
/// words of a refusal: not the volume key, as bytes or hex, nor a slot's
/// check or wrapped key.
#[test]
fn the_uploads_say_no_secret() {
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let copy = superblock(7, 3, &[0], SlotParams::FLOOR);
    let mut words = Vec::new();
    for sb0 in [
        superblock(7, 2, &[0], SlotParams::FLOOR),
        superblock(9, 4, &[0], SlotParams::FLOOR),
        superblock(7, 4, &[0, 1], SlotParams::FLOOR),
    ] {
        let mut s = Step8::new(&copy, 3, Some(&sb0));
        words.push(format!("{:?}", s.run()));
        words.push(format!("{:?}", s.crypto));
        let shown = s.crypto.shown(Some(&Figures::default()), 99);
        for key in skyzfs_ublk::status::ENCRYPTION_KEYS {
            words.push(format!("{key} {}", shown.get(key)));
        }
    }
    let text = words.join("\n");
    // A slot position is its kind, its parameters (12 bytes), its salt
    // (32), its check (32) and its wrapped key (48): position 0 begins at
    // byte 99 (as `crate::start`'s D-T9).
    let check = &copy[99 + 1 + 12 + 32..99 + 1 + 12 + 32 + 32];
    let wrapped = &copy[99 + 1 + 12 + 32 + 32..99 + 125];
    for (what, form) in [
        ("the volume key", hex(&[7u8; 32])),
        ("the other volume key", hex(&[9u8; 32])),
        (
            "the volume key's bytes",
            String::from_utf8_lossy(&[7u8; 32]).into_owned(),
        ),
        ("a slot's check", hex(check)),
        ("a slot's wrapped key", hex(wrapped)),
    ] {
        assert!(!text.contains(&form), "{what} in {text}");
    }
}

mod plants {
    //! The plants of step f3 in this module (the plan's §5.2): each set
    //! in turn, and the check the plan names must fail under it, with
    //! the failure named here.

    use super::super::plant::{plant, Plant};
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

    /// P26 `kdf-in-step-8`, caught by D-T6: a KDF run in step 8.
    #[test]
    fn p26_kdf_in_step_8_is_caught_by_d_t6() {
        caught(
            Plant::KdfInStep8,
            check_step_8_takes_what_verifies,
            "a slot added elsewhere: 1 KDF runs in step 8",
        );
    }

    /// P28 `sb-older-accepted`, caught by D-T6: a lower generation taken.
    #[test]
    fn p28_sb_older_accepted_is_caught_by_d_t6() {
        caught(
            Plant::SbOlderAccepted,
            check_step_8_refuses_the_rest,
            "a lower generation: Passed",
        );
    }
}

/// The non-test calls of `recover_head`, `recover_head_with` and
/// `rebuild_refs` in the Rust files under `root`: (file, function), a
/// pair a call. Not counted: their definitions (`maintenance.rs`, and the
/// engine's re-export), a comment, every file under a `tests` directory
/// (an integration test, or a `src/tests/` module), a module of tests in
/// a file of its own (`tests.rs`, `*_tests.rs`), and what follows a
/// file's `#[cfg(test)]` module of tests inline.
fn adopters(root: &std::path::Path) -> Vec<(String, &'static str)> {
    fn walk(dir: &std::path::Path, files: &mut Vec<std::path::PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            if path.is_dir() {
                if name != "tests" && name != "target" {
                    walk(&path, files);
                }
            } else if path.extension().is_some_and(|e| e == "rs") {
                let name = name.to_string_lossy();
                if name != "tests.rs" && !name.ends_with("_tests.rs") {
                    files.push(path);
                }
            }
        }
    }
    let mut files = Vec::new();
    for top in ["crates", "bins"] {
        walk(&root.join(top), &mut files);
    }
    let mut calls = Vec::new();
    for file in files {
        let shown = file
            .strip_prefix(root)
            .unwrap_or(&file)
            .display()
            .to_string();
        if shown.ends_with("skynbd-engine/src/maintenance.rs") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let text = match text.find("#[cfg(test)]\nmod tests {") {
            Some(at) => &text[..at],
            None => &text[..],
        };
        for line in text.lines() {
            let code = line.split("//").next().unwrap_or("");
            if code.trim_start().starts_with("pub use") || code.contains("fn ") {
                continue;
            }
            for name in ["recover_head_with", "recover_head", "rebuild_refs"] {
                let call = format!("{name}(");
                let mut rest = code;
                while let Some(at) = rest.find(&call) {
                    let before = rest[..at].chars().last();
                    if !before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                        calls.push((shown.clone(), name));
                    }
                    rest = &rest[at + call.len()..];
                }
            }
        }
    }
    calls.sort();
    calls
}

/// D-T20 of the daemon's encryption plan (§1.14):
/// `no_skyzfs_program_adopts_commits_by_listing`. The workspace's
/// non-test callers of the engine's adoption by listing are SkyNBD's
/// three; a new one fails here.
#[test]
fn no_skyzfs_program_adopts_commits_by_listing() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root = root.canonicalize().expect("the workspace");
    assert_eq!(
        adopters(&root),
        [
            ("bins/skynbdctl/src/main.rs".to_string(), "rebuild_refs"),
            ("bins/skynbdctl/src/main.rs".to_string(), "rebuild_refs"),
            (
                "crates/skynbd-api/src/provision.rs".to_string(),
                "recover_head_with"
            ),
        ]
    );
    // The counting itself: a call in a program's source is seen, one in
    // a test is not.
    let dir = tempfile::tempdir().expect("a directory");
    let src = dir.path().join("bins/skyzfs-x/src");
    std::fs::create_dir_all(src.join("tests")).expect("dirs");
    std::fs::write(
        src.join("main.rs"),
        "fn main() {\n    let _ = skynbd_engine::recover_head(&s, &r, v, 1); // here\n}\n\
         #[cfg(test)]\nmod tests {\n    fn t() { rebuild_refs(&s, &r, v); }\n}\n",
    )
    .expect("main.rs");
    std::fs::write(src.join("tests/a.rs"), "rebuild_refs(&s, &r, v);\n").expect("a test");
    std::fs::write(src.join("x_tests.rs"), "rebuild_refs(&s, &r, v);\n").expect("a test");
    assert_eq!(
        adopters(dir.path()),
        [("bins/skyzfs-x/src/main.rs".to_string(), "recover_head")]
    );
}
