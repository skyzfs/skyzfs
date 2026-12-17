//! Segment ids from the operating system (M4.5b; the encryption design's
//! §3.3, "uniqueness of (key, nonce)"). A segment id is never used for
//! two segments: its random part is drawn from the kernel at each id,
//! and not from a generator in the process's memory, which a copy of the
//! process (a fork, a virtual machine's snapshot restored) carries on
//! from the same state and so draws the same ids again.
//!
//! In a file of its own: the test forks, and the fewer threads the test
//! binary runs beside it the better. The fork test is Unix's alone
//! (fork(2), pipe(2)), and so is `libc` as a dev-dependency; the rest
//! builds and runs on every target, Windows included (a client target,
//! design goal; the first non-blocking item of #321's review).

use skynbd_engine::new_segment_id;

/// Reads `buf.len()` bytes from `fd`, or panics.
#[cfg(unix)]
fn read_exact(fd: i32, buf: &mut [u8]) {
    let mut at = 0;
    while at < buf.len() {
        // SAFETY: `buf[at..]` is valid for writes of its length.
        let n = unsafe { libc::read(fd, buf[at..].as_mut_ptr().cast(), buf.len() - at) };
        assert!(n > 0, "the child's id: read gave {n}");
        at += n as usize;
    }
}

/// A forked child is a copy of this process at the fork, generators
/// included: its next segment id and this process's next must still
/// differ in their random part.
#[cfg(unix)]
#[test]
fn a_copy_of_the_process_draws_other_segment_ids() {
    // Whatever generator the ids come from is set going in this thread,
    // the one that forks.
    for _ in 0..4 {
        new_segment_id().expect("an id");
    }
    let mut fds = [0i32; 2];
    // SAFETY: `fds` holds the two descriptors pipe(2) writes.
    assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0, "pipe");
    // SAFETY: the child calls only `new_segment_id`, write(2) and
    // _exit(2), in the thread that forked.
    let pid = unsafe { libc::fork() };
    assert!(pid >= 0, "fork");
    if pid == 0 {
        let bytes = match new_segment_id() {
            Ok(id) => id.0.to_bytes(),
            Err(_) => [0u8; 16],
        };
        // SAFETY: `bytes` is valid for reads of 16 bytes; the child ends
        // here without running the parent's destructors.
        unsafe {
            libc::write(fds[1], bytes.as_ptr().cast(), bytes.len());
            libc::_exit(0);
        }
    }
    // SAFETY: the write end is the child's now.
    unsafe { libc::close(fds[1]) };
    let ours = new_segment_id().expect("an id");
    let mut theirs = [0u8; 16];
    read_exact(fds[0], &mut theirs);
    let mut status = 0;
    // SAFETY: `pid` is this process's child.
    assert_eq!(unsafe { libc::waitpid(pid, &mut status, 0) }, pid);
    // SAFETY: the read end is ours.
    unsafe { libc::close(fds[0]) };
    let theirs = ulid::Ulid::from_bytes(theirs);
    assert_ne!(theirs.0, 0, "the child drew no id");
    // The times may be a millisecond apart; the random parts must not be
    // equal.
    assert_ne!(
        ours.0.random(),
        theirs.random(),
        "the fork drew the same random part: {} and {theirs}",
        ours.0
    );
}

/// Ids are the time now and random bits: no two of many are equal, and
/// each one's time is now.
#[test]
fn segment_ids_are_the_time_now_and_random() {
    let before = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let ids: Vec<_> = (0..1000)
        .map(|_| new_segment_id().expect("an id").0)
        .collect();
    let after = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let mut random: Vec<u128> = ids.iter().map(|id| id.random()).collect();
    random.sort_unstable();
    random.dedup();
    assert_eq!(random.len(), ids.len(), "a random part drawn twice");
    for id in &ids {
        assert!((before..=after).contains(&id.timestamp_ms()), "{id}");
    }
}
