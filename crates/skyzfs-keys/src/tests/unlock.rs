//! D-T2 `the_unlock_tries_the_slots_it_is_told`, the crate's half (the
//! plan's §1.2, the note's §3.1 and test 6's daemon half): `Each` over
//! ceiling slots at 0 to 6 and the passphrase's at 7 runs eight KDFs;
//! `--slot 7` one; a recovery key file its own position only; `--slot`
//! and the file disagreeing refused before anything runs; every failure
//! of steps 3 to 5 the same words and exit 19; a KDF that cannot run is
//! not that refusal. skyzfsd's and skyzfs-nodeb's halves are f2's and
//! f8's.

use skyzfs_crypt::{Passphrase, Slot, SlotParams, SLOT_POSITIONS};

use super::{
    at, ensure, expectation, holder, key_of, lock_in, other_volume, run_all, slot_with, superblock,
    tempdir, volume, Counting, NoMemory, Said,
};
use crate::{
    exit, generate_passphrase, read, slot_choice, Opening, RecoveryFile, Source, UnlockError,
    Unlocking,
};

const RIGHT: &[u8] = b"the passphrase at position 7";
const WRONG: &[u8] = b"no slot's passphrase";

/// The words of every failure of steps 3 to 5.
const DOES_NOT_OPEN: &str = "the passphrase does not open this volume, or its header is damaged";

fn unlocking(p: &[u8]) -> Unlocking {
    Unlocking::new(Passphrase::new(p.to_vec()), None)
}

/// Ceiling slots of other passphrases at 0 to 6, `RIGHT`'s at 7.
fn ceiling_then_seven(kdf: &Counting) -> Vec<u8> {
    let mut slots: [Option<Slot>; SLOT_POSITIONS] = Default::default();
    for n in 0..7u8 {
        let p = format!("a planted slot {n}");
        slots[usize::from(n)] = Some(slot_with(kdf, p.as_bytes(), n, SlotParams::CEILING));
    }
    slots[7] = Some(slot_with(kdf, RIGHT, 7, SlotParams::DEFAULT));
    superblock(slots)
}

/// What an unlock did: its outcome and the KDF runs it took.
fn attempt(
    kdf: &Counting,
    lock_dir: &std::path::Path,
    slot: Option<u8>,
    u: Unlocking,
    sb: &[u8],
) -> (Result<(), UnlockError>, u32) {
    let lock = lock_in(lock_dir, 2000);
    let expect = expectation();
    let opening = Opening {
        kdf,
        lock: &lock,
        holder: holder(),
        volume: volume(),
        slot: slot.map(at),
        expect: Some(&expect),
    };
    kdf.runs.set(0);
    let said = Said::default();
    let got = opening.unlock(u, sb, &mut said.say()).map(|_| ());
    (got, kdf.runs.get())
}

/// Each slot in position order: eight KDFs to reach position 7.
/// `--slot 7`: one.
pub(super) fn check_the_slots_tried() -> Result<(), String> {
    let dir = tempdir()?;
    let kdf = Counting::default();
    let sb = ceiling_then_seven(&kdf);
    let (got, runs) = attempt(&kdf, &dir.path().join("lock"), None, unlocking(RIGHT), &sb);
    ensure(got.is_ok() && runs == 8, || {
        format!("each slot: {got:?} with {runs} KDF runs, not opened with 8")
    })?;
    let (got, runs) = attempt(
        &kdf,
        &dir.path().join("lock"),
        Some(7),
        unlocking(RIGHT),
        &sb,
    );
    ensure(got.is_ok() && runs == 1, || {
        format!("--slot 7: {runs} KDF runs, {got:?}; not opened with 1")
    })?;
    let (got, runs) = attempt(
        &kdf,
        &dir.path().join("lock"),
        Some(3),
        unlocking(RIGHT),
        &sb,
    );
    ensure(
        matches!(got, Err(UnlockError::DoesNotOpen)) && runs == 1,
        || format!("--slot 3: {runs} KDF runs, {got:?}; not refused with 1"),
    )?;
    Ok(())
}

/// A recovery key file's passphrase is tried on its position only, one
/// KDF; `--slot` with it must name the same position, or the unlock is
/// refused (exit 2) before any KDF, lock or parse.
pub(super) fn check_the_recovery_file_names_its_position() -> Result<(), String> {
    let dir = tempdir()?;
    let kdf = Counting::default();
    let recovery = generate_passphrase().map_err(|e| format!("a passphrase: {e}"))?;
    let mut slots: [Option<Slot>; SLOT_POSITIONS] = Default::default();
    slots[0] = Some(slot_with(&kdf, b"the operator's", 0, SlotParams::DEFAULT));
    slots[1] = Some(slot_with(
        &kdf,
        recovery.as_bytes(),
        1,
        SlotParams::GENERATED,
    ));
    for n in 2..8u8 {
        let p = format!("a planted slot {n}");
        slots[usize::from(n)] = Some(slot_with(&kdf, p.as_bytes(), n, SlotParams::CEILING));
    }
    let sb = superblock(slots);
    let path = dir.path().join("recovery");
    RecoveryFile {
        volume: "pg-data".into(),
        id: volume(),
        position: at(1),
        superblock: sb.clone(),
    }
    .write(&path, &recovery)
    .map_err(|e| format!("the recovery key file: {e}"))?;
    let from_file = || read(&Source::Recovery(path.clone())).map_err(|e| e.to_string());
    let u = from_file()?;
    ensure(u.position() == Some(at(1)), || {
        format!("the file's position read as {:?}", u.position())
    })?;
    let choice = slot_choice(None, &u).map_err(|e| e.to_string())?;
    ensure(choice == skyzfs_crypt::SlotChoice::At(at(1)), || {
        format!("the file alone: {choice:?}")
    })?;
    let lock_dir = dir.path().join("lock");
    let (got, runs) = attempt(&kdf, &lock_dir, None, u, &sb);
    ensure(got.is_ok() && runs == 1, || {
        format!("the recovery key file: {got:?} with {runs} KDF runs, not opened with 1")
    })?;
    let (got, runs) = attempt(&kdf, &lock_dir, Some(1), from_file()?, &sb);
    ensure(got.is_ok() && runs == 1, || {
        format!("the file and --slot 1: {got:?} with {runs} KDF runs")
    })?;
    std::fs::remove_dir_all(&lock_dir).map_err(|e| format!("rm: {e}"))?;
    let (got, runs) = attempt(&kdf, &lock_dir, Some(0), from_file()?, &sb);
    match &got {
        Err(e @ UnlockError::SlotDisagrees { file: 1, slot: 0 }) => {
            ensure(e.exit_status() == exit::USAGE, || {
                format!("disagreeing: exit {}", e.exit_status())
            })?;
        }
        _ => return Err(format!("the file and --slot 0: {got:?}, not refused")),
    }
    ensure(runs == 0 && !lock_dir.exists(), || {
        format!(
            "disagreeing: {runs} KDF runs, the lock directory made: {}",
            lock_dir.exists()
        )
    })?;
    Ok(())
}

/// One way for steps 3 to 5 to fail.
struct Case {
    what: &'static str,
    pass: &'static [u8],
    slot: Option<u8>,
    bytes: Vec<u8>,
    volume: skynbd_types::VolumeId,
    expect: skyzfs_crypt::Expectation,
}

/// Every failure of steps 3 to 5 is one error, with one message and exit
/// 19: no slot opens (each, or the one named), another volume key's
/// superblock, another volume, another expectation, a flipped byte in a
/// slot or the MAC, a superblock cut short or of garbage. A KDF that
/// cannot run is exit 1 with its own words.
pub(super) fn check_every_failure_says_the_same() -> Result<(), String> {
    let dir = tempdir()?;
    let kdf = Counting::default();
    let sb = ceiling_then_seven(&kdf);
    let lock = lock_in(&dir.path().join("lock"), 2000);
    let expect = expectation();
    let mut other_expect = expect;
    other_expect.kcv[0] ^= 1;
    let other_key_sb = {
        let mut slots: [Option<Slot>; SLOT_POSITIONS] = Default::default();
        slots[7] = Some(
            skyzfs_crypt::make_passphrase_slot(
                &kdf,
                &Passphrase::new(RIGHT.to_vec()),
                &key_of(9),
                at(7),
                SlotParams::DEFAULT,
            )
            .map_err(|e| e.to_string())?,
        );
        skynbd_format::NewSuperblock {
            plain: skynbd_format::Superblock {
                vol_id: volume(),
                size: 1 << 40,
                format_major: 1,
                created_at_ms: 1_753_000_000_000,
                shard_bytes: 64 << 20,
            },
            generation: 1,
            slots,
        }
        .encode(&key_of(9), volume())
        .map_err(|e| e.to_string())?
    };
    let flipped = |at: usize| {
        let mut b = sb.clone();
        b[at] ^= 0x10;
        b
    };
    let empty_seven = {
        let mut slots: [Option<Slot>; SLOT_POSITIONS] = Default::default();
        slots[0] = Some(slot_with(&kdf, RIGHT, 0, SlotParams::DEFAULT));
        super::superblock(slots)
    };
    let case = |what, pass, slot, bytes| Case {
        what,
        pass,
        slot,
        bytes,
        volume: volume(),
        expect,
    };
    let cases = vec![
        case("no slot opens, each", WRONG, None, sb.clone()),
        case("no slot opens, --slot 7", WRONG, Some(7), sb.clone()),
        case("an empty position named", RIGHT, Some(7), empty_seven),
        case("another volume key", RIGHT, None, other_key_sb),
        Case {
            volume: other_volume(),
            ..case("another volume", RIGHT, None, sb.clone())
        },
        Case {
            expect: other_expect,
            ..case("another expectation", RIGHT, None, sb.clone())
        },
        case("a byte of slot 7's wrap", RIGHT, None, flipped(1099 - 40)),
        case("a byte of the MAC", RIGHT, None, flipped(1120)),
        case("a byte of the size", RIGHT, None, flipped(25)),
        case("cut short", RIGHT, None, sb[..1130].to_vec()),
        case("garbage", RIGHT, None, vec![0x5a; 1131]),
        case("nothing", RIGHT, None, Vec::new()),
    ];
    for c in cases {
        let what = c.what;
        let opening = Opening {
            kdf: &kdf,
            lock: &lock,
            holder: holder(),
            volume: c.volume,
            slot: c.slot.map(at),
            expect: Some(&c.expect),
        };
        let said = Said::default();
        let got = opening.unlock(unlocking(c.pass), &c.bytes, &mut said.say());
        match got {
            Err(e) => {
                ensure(e.to_string() == DOES_NOT_OPEN, || {
                    format!("{what}: {e:?} says {e}")
                })?;
                ensure(
                    e.exit_status() == exit::DOES_NOT_OPEN && e.exit_status() == 19,
                    || format!("{what}: exit {}", e.exit_status()),
                )?;
            }
            Ok(_) => return Err(format!("{what}: opened")),
        }
    }
    let opening = Opening {
        kdf: &NoMemory,
        lock: &lock,
        holder: holder(),
        volume: volume(),
        slot: Some(at(7)),
        expect: Some(&expect),
    };
    let said = Said::default();
    match opening.unlock(unlocking(RIGHT), &sb, &mut said.say()) {
        Err(e @ UnlockError::Kdf(_)) => {
            ensure(e.exit_status() == exit::ERROR, || {
                format!("no memory: exit {}", e.exit_status())
            })?;
            ensure(e.to_string().contains("no memory"), || {
                format!("no memory: {e}")
            })?;
        }
        other => return Err(format!("a KDF that cannot run: {:?}", other.map(|_| ()))),
    }
    Ok(())
}

/// The unlock returns the key and the verified superblock; the lock is
/// released and its record cleared when it returns.
pub(super) fn check_the_lock_is_released() -> Result<(), String> {
    let dir = tempdir()?;
    let kdf = Counting::default();
    let sb = ceiling_then_seven(&kdf);
    let lock = lock_in(&dir.path().join("lock"), 2000);
    let expect = expectation();
    let opening = Opening {
        kdf: &kdf,
        lock: &lock,
        holder: holder(),
        volume: volume(),
        slot: Some(at(7)),
        expect: Some(&expect),
    };
    let said = Said::default();
    let got = opening
        .unlock(unlocking(RIGHT), &sb, &mut said.say())
        .map_err(|e| e.to_string())?;
    ensure(!got.kdf_unlocked, || {
        "unlocked, with a directory to lock in".into()
    })?;
    ensure(got.superblock.bytes() == sb.as_slice(), || {
        "another superblock".into()
    })?;
    ensure(
        got.key.kcv().map_err(|e| e.to_string())? == expect.kcv,
        || "another key".into(),
    )?;
    let record = std::fs::read(lock.file()).map_err(|e| format!("the lock file: {e}"))?;
    ensure(record.is_empty(), || {
        format!(
            "the lock file holds {:?} after the unlock",
            String::from_utf8_lossy(&record)
        )
    })?;
    let again = crate::acquire(&lock, &holder(), &mut |_| {}).map_err(|e| e.to_string())?;
    ensure(!again.unlocked(), || "not taken again".into())?;
    Ok(())
}

#[test]
fn the_unlock_tries_the_slots_it_is_told() {
    run_all(
        "D-T2",
        &[
            ("the slots tried", check_the_slots_tried),
            (
                "the recovery file",
                check_the_recovery_file_names_its_position,
            ),
            ("one refusal", check_every_failure_says_the_same),
            ("the lock released", check_the_lock_is_released),
        ],
    );
}
