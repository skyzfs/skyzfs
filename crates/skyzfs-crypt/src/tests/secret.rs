//! The secret page (M4.5f1; the daemon plan's §1.5, Q2 = (a), and its
//! D-T8, the crate's half): a [`Secret`]'s capacity is fixed and its
//! bytes never move; what it clears it clears; on Linux a volume key's,
//! a passphrase's and a secret's bytes are on a page marked `dd` in
//! `/proc/self/smaps` (left out of a core dump), elsewhere on the heap.

use crate::{Passphrase, Secret, VolumeKey};

use super::ensure;

/// A secret's fixed capacity, its fill, its truncation and its clearing.
fn check_a_secret_holds_what_it_is_given() -> Result<(), String> {
    let mut s = Secret::with_capacity(100);
    ensure(s.capacity() == 100 && s.is_empty(), || {
        format!("{} {}", s.capacity(), s.len())
    })?;
    let at = s.as_bytes().as_ptr();
    ensure(s.spare_mut().len() == 100, || "the spare room".into())?;
    ensure(s.spare_mut().iter().all(|&b| b == 0), || {
        "not zeroed".into()
    })?;
    s.spare_mut()[..5].copy_from_slice(b"hello");
    ensure(s.mark_filled(5), || "five bytes not taken".into())?;
    ensure(!s.mark_filled(96), || "past the capacity taken".into())?;
    ensure(
        s.as_bytes() == b"hello" && s.spare_mut().len() == 95,
        || "after a fill".into(),
    )?;
    s.truncate(2);
    ensure(s.as_bytes() == b"he", || "truncated".into())?;
    ensure(s.spare_mut()[..3].iter().all(|&b| b == 0), || {
        "the bytes cut are not cleared".into()
    })?;
    s.as_mut_bytes()[0] = b'H';
    ensure(s.as_bytes() == b"He", || "changed in place".into())?;
    zeroize::Zeroize::zeroize(&mut s);
    ensure(s.as_bytes() == [0, 0], || "zeroize".into())?;
    ensure(s.as_bytes().as_ptr() == at && s.capacity() == 100, || {
        "the bytes moved".into()
    })?;
    let empty = Secret::with_capacity(0);
    ensure(empty.capacity() == 0 && empty.as_bytes().is_empty(), || {
        "an empty secret".into()
    })?;
    let copy = Secret::from_slice(b"copied");
    ensure(copy.as_bytes() == b"copied" && copy.capacity() == 6, || {
        "from_slice".into()
    })?;
    ensure(format!("{copy:?}") == "Secret(..)", || format!("{copy:?}"))?;
    let moved = Box::new(copy);
    ensure(moved.as_bytes() == b"copied", || "moved".into())?;
    Ok(())
}

/// The `VmFlags` of the mapping that holds `addr`.
#[cfg(target_os = "linux")]
fn vm_flags_of(addr: usize) -> Result<String, String> {
    let smaps = std::fs::read_to_string("/proc/self/smaps")
        .map_err(|e| format!("/proc/self/smaps: {e}"))?;
    let mut inside = false;
    for line in smaps.lines() {
        let head = line.split(' ').next().and_then(|r| r.split_once('-'));
        if let Some((a, b)) = head {
            if let (Ok(a), Ok(b)) = (usize::from_str_radix(a, 16), usize::from_str_radix(b, 16)) {
                inside = a <= addr && addr < b;
                continue;
            }
        }
        if inside {
            if let Some(flags) = line.strip_prefix("VmFlags:") {
                return Ok(flags.trim().to_owned());
            }
        }
    }
    Err(format!("no mapping holds {addr:#x}"))
}

/// On Linux, a secret, a volume key (made or given) and a passphrase are
/// each on a page marked `dd`.
#[cfg(target_os = "linux")]
fn check_secrets_are_left_out_of_a_dump() -> Result<(), String> {
    let s = Secret::with_capacity(32);
    ensure(s.dont_dump(), || "a secret not marked".into())?;
    let made = VolumeKey::generate().map_err(|e| e.to_string())?;
    let given = VolumeKey::from_bytes(&[7; 32]);
    let pass = Passphrase::new(b"a passphrase".to_vec());
    let places = [
        ("a secret", s.as_bytes().as_ptr() as usize),
        ("a volume key made", made.expose().as_ptr() as usize),
        ("a volume key given", given.expose().as_ptr() as usize),
        ("a passphrase", pass.as_bytes().as_ptr() as usize),
    ];
    for (what, at) in places {
        let flags = vm_flags_of(at)?;
        ensure(flags.split(' ').any(|f| f == "dd"), || {
            format!("{what}: VmFlags {flags:?}, without dd")
        })?;
    }
    Ok(())
}

/// Elsewhere the bytes are on the heap, and say so.
#[cfg(not(target_os = "linux"))]
fn check_secrets_are_left_out_of_a_dump() -> Result<(), String> {
    ensure(!Secret::with_capacity(32).dont_dump(), || "marked".into())?;
    let _ = (VolumeKey::from_bytes(&[7; 32]), Passphrase::new(vec![1]));
    Ok(())
}

/// A secret is sent and shared across threads as a key is.
fn check_a_secret_crosses_threads() -> Result<(), String> {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<Secret>();
    send_sync::<crate::LineageKey>();
    let s = std::sync::Arc::new(Secret::from_slice(b"shared"));
    let t = {
        let s = s.clone();
        std::thread::spawn(move || s.as_bytes().to_vec())
    };
    let got = t.join().map_err(|_| "panicked".to_string())?;
    ensure(got == b"shared", || {
        "another thread read other bytes".into()
    })
}

#[test]
fn secrets_are_on_pages_left_out_of_a_dump() {
    let checks: [(&str, Check); 3] = [
        ("holds", check_a_secret_holds_what_it_is_given),
        ("dd", check_secrets_are_left_out_of_a_dump),
        ("threads", check_a_secret_crosses_threads),
    ];
    let failed: Vec<String> = checks
        .iter()
        .filter_map(|(what, check)| check().err().map(|why| format!("{what}: {why}")))
        .collect();
    assert!(failed.is_empty(), "D-T8 (skyzfs-crypt): {failed:#?}");
}

/// A property, which says what failed.
type Check = fn() -> Result<(), String>;
