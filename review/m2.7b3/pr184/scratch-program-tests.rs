
/// Review of #184 (scratch tests, appended to
/// `crates/skyzfs-agent/src/program/tests.rs`; not product code).
mod review184 {
    use std::path::Path;

    use super::*;
    use crate::record::{Retire, Store};

    fn published(name: &str, retire: Option<Retire>) -> Published {
        Published {
            name: name.into(),
            commit: [0xc1; 32],
            group: 30,
            members: vec![member("tank", 1), member("tank/db", 2)],
            at_ms: 1_700_000_100_000,
            retire,
        }
    }

    fn forgotten(dir: &Path, name: &str) -> (i32, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = super::forget(dir, name, &mut out, &mut err);
        let text = |b: Vec<u8>| String::from_utf8(b).expect("text");
        (code, text(out), text(err))
    }

    /// Two names stopped `other` and one being retired: forgetting one
    /// leaves the other two exactly as they were (kills R1, R11).
    #[test]
    fn review184_one_name_stopped_other_leaves_and_no_other() {
        let record = Record {
            published: vec![
                published("skz-20261125T005100Z", Some(Retire::Ref)),
                published("skz-20261125T005200Z", Some(Retire::Other)),
                published("skz-20261125T005300Z", Some(Retire::Other)),
            ],
            ..Record::new(VOLUME)
        };
        let root = tempfile::tempdir().expect("a directory");
        let dir = root.path().join("vol");
        Store::open(&dir).expect("opened").save(&record).expect("saved");
        let (code, _, err) = forgotten(&dir, "skz-20261125T005300Z");
        assert_eq!(code, exit::PUBLISHED, "{err}");
        let mut want = record.clone();
        want.published.pop();
        assert_eq!(
            Store::open(&dir).expect("opened").load().expect("loaded"),
            Loaded::Present(want)
        );
    }

    /// A record of version 2 (no name published): a refusal leaves its
    /// bytes as version 2 wrote them, so a refusal saves nothing (kills
    /// R2, which a record of version 3 cannot show: its save writes the
    /// same bytes).
    #[test]
    fn review184_a_refusal_writes_nothing_to_a_version_2_record() {
        let v2 = postcard::to_allocvec(&(
            VOLUME,
            None::<crate::record::Enrolled>,
            Vec::<crate::record::Publish>::new(),
            vec![("skz-20261125T005900Z".to_string(), Why::Person, 5u64)],
        ))
        .expect("a body");
        let mut bytes = crate::record::frame(&v2);
        bytes[4..6].copy_from_slice(&crate::record::VERSION_2.to_le_bytes());
        let end = bytes.len() - 32;
        let sum = blake3::hash(&bytes[..end]);
        bytes[end..].copy_from_slice(sum.as_bytes());
        let root = tempfile::tempdir().expect("a directory");
        let dir = root.path().join("vol");
        std::fs::create_dir(&dir).expect("made");
        std::fs::write(dir.join("record"), &bytes).expect("written");
        let (code, out, err) = forgotten(&dir, "skz-20261125T005900Z");
        assert_eq!((code, out.as_str()), (exit::ERROR, ""));
        assert!(err.contains("given up"), "{err}");
        assert_eq!(std::fs::read(dir.join("record")).expect("read"), bytes);
        assert!(!dir.join("agent").exists(), "a marker was written");
    }

    /// Observation: `forget` on a directory that is not an agent's
    /// (here an empty one) leaves the file `lock` there, though it
    /// refuses with "no record". `record` leaves nothing. Passes at the
    /// head: it shows the behaviour, it does not ask for it.
    #[test]
    fn review184_forget_on_a_directory_with_no_record_leaves_a_lock_file() {
        let root = tempfile::tempdir().expect("a directory");
        let empty = root.path().join("empty");
        std::fs::create_dir(&empty).expect("made");
        let (code, _, err) = forgotten(&empty, "skz-20261125T005300Z");
        assert_eq!(code, exit::ERROR, "{err}");
        assert!(empty.join("lock").exists());
    }

    /// Observation: a record whose marker a person removed gets the
    /// marker back from `forget`'s save (as from `recover`'s), so the
    /// command writes more than the record there. Passes at the head.
    #[test]
    fn review184_forget_writes_a_missing_marker() {
        let record = Record {
            published: vec![published("skz-20261125T005300Z", Some(Retire::Other))],
            ..Record::new(VOLUME)
        };
        let root = tempfile::tempdir().expect("a directory");
        let dir = root.path().join("vol");
        Store::open(&dir).expect("opened").save(&record).expect("saved");
        std::fs::remove_file(dir.join("agent")).expect("the marker removed");
        let (code, _, err) = forgotten(&dir, "skz-20261125T005300Z");
        assert_eq!(code, exit::PUBLISHED, "{err}");
        assert!(dir.join("agent").exists());
    }
}

/// Review of #184 (scratch): the mechanism of the flake seen once in
/// the plant runs (`opened: Held` right after a `forget` returned). A
/// child spawned by another thread holds a copy of the lock's file
/// until it execs, so a store opened just after another was dropped can
/// read as held. Counts how often in 3000 tries with a thread spawning
/// `sh -c true` meanwhile; prints the count, asserts nothing.
#[test]
fn review184_a_lock_held_by_a_child_between_spawn_and_exec() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let root = tempfile::tempdir().expect("a directory");
    let dir = root.path().join("vol");
    drop(crate::record::Store::open(&dir).expect("opened"));
    let stop = Arc::new(AtomicBool::new(false));
    let spawners: Vec<_> = (0..3)
        .map(|_| {
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    use std::os::unix::process::CommandExt as _;
                    let _ = std::process::Command::new("sh")
                        .args(["-c", "true"])
                        .process_group(0)
                        .status();
                }
            })
        })
        .collect();
    let mut held = 0;
    for _ in 0..3000 {
        match crate::record::Store::open(&dir) {
            Ok(store) => drop(store),
            Err(crate::record::OpenError::Held(_)) => held += 1,
            Err(e) => panic!("{e}"),
        }
    }
    stop.store(true, Ordering::SeqCst);
    for s in spawners {
        let _ = s.join();
    }
    eprintln!("review184: held {held} of 3000 opens");
}
