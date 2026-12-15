//! The cleanup record and its undo (M3.5b): the record's bytes and
//! their writes under power cuts, and the undo on a model of the
//! machine, cut off at each of its points and run again (the lead's
//! ruling: safe to run twice), with pools, devices and mounts that the
//! record does not name planted beside the ones it does.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::run::Error;
use super::undo::{
    self, after, before, cleanup_of, load, remove, save, undo, After, Found, Kind, Record, State,
    Undo, POINTS,
};
use crate::fs::model::{Cut, Model};

const WORK: &str = "/var/lib/skyzfs-agent/restore-1";

/// Every state, in order.
const STATES: [State; 4] = [State::Begun, State::Cloned, State::LogAdd, State::Done];

fn record(state: State) -> Record {
    Record {
        kind: Kind::Restore,
        state,
        snapshot: "t".into(),
        clone: "pg-restore".into(),
        source: "pg".into(),
        endpoint: "http://e".into(),
        bucket: "b".into(),
        pool: "new".into(),
        guid: 4242,
        log: Some("/dev/nvme0n1p3".into()),
    }
}

#[test]
fn a_record_reads_back_and_anything_else_is_refused() {
    for state in STATES {
        let r = record(state);
        let bytes = r.encode().expect("encode");
        assert_eq!(Record::decode(&bytes), Ok(r));
    }
    let good = record(State::LogAdd).encode().expect("encode");
    let corrupt = |at: usize| {
        let mut b = good.clone();
        b[at] ^= 1;
        Record::decode(&b)
    };
    assert!(corrupt(0).expect_err("magic").contains("magic"));
    assert!(corrupt(4).expect_err("version").contains("version"));
    assert!(corrupt(6).expect_err("flags").contains("flags"));
    assert!(corrupt(8).expect_err("length").contains("head says"));
    assert!(corrupt(14).expect_err("body").contains("hash"));
    assert!(corrupt(good.len() - 1).expect_err("sum").contains("hash"));
    assert!(Record::decode(&good[..20]).is_err());
    assert!(Record::decode(&good[..good.len() - 1]).is_err());
    // A GUID of 0, a browse with a log, and bytes after the body: each
    // refused although the hash holds.
    let sealed = |r: &Record, extra: &[u8]| {
        let mut body = postcard::to_allocvec(r).expect("body");
        body.extend_from_slice(extra);
        let mut b = Vec::new();
        b.extend_from_slice(&undo::MAGIC);
        b.extend_from_slice(&undo::VERSION.to_le_bytes());
        b.extend_from_slice(&0u16.to_le_bytes());
        b.extend_from_slice(&u32::try_from(body.len()).expect("len").to_le_bytes());
        b.extend_from_slice(&body);
        let sum = blake3::hash(&b);
        b.extend_from_slice(sum.as_bytes());
        b
    };
    let zero = Record {
        guid: 0,
        ..record(State::Begun)
    };
    assert!(Record::decode(&sealed(&zero, &[]))
        .expect_err("zero")
        .contains("GUID of 0"));
    let browse = Record {
        kind: Kind::Browse,
        ..record(State::Begun)
    };
    assert!(Record::decode(&sealed(&browse, &[]))
        .expect_err("browse")
        .contains("browse"));
    assert!(Record::decode(&sealed(&record(State::Done), &[0]))
        .expect_err("trailing")
        .contains("after the body"));
    assert!(Record::decode(&sealed(&record(State::Done), &[])).is_ok());
}

/// The record is written beside itself, synced, renamed and the
/// directory synced: a power cut after any call of the file system, with
/// what was not synced lost, kept or torn, leaves the record before the
/// save or after it, never one that does not read; once a save returned
/// it is there, and once a remove returned it is not.
#[test]
fn a_power_cut_leaves_the_record_before_or_after_each_save() {
    let work = Path::new(WORK);
    let fs = Model::default();
    fs.base(work);
    let states = STATES;
    let mut was: Option<Record> = None;
    let mut wrong = Vec::new();
    let found = |m: &Model| match load(m, work) {
        Ok(Found::Absent) => Ok(None),
        Ok(Found::Present(r)) => Ok(Some(r)),
        Ok(Found::Corrupt(why)) => Err(format!("corrupt: {why}")),
        Err(e) => Err(format!("load: {e}")),
    };
    for (i, state) in states.iter().enumerate() {
        fs.keep_each();
        let next = record(*state);
        save(&fs, work, &next).expect("save");
        for (call, cut, m) in fs.cuts() {
            match found(&m) {
                Ok(r) if r == was || r.as_ref() == Some(&next) => {}
                Ok(r) => wrong.push(format!("save {i} after {call} ({cut:?}): {r:?}")),
                Err(e) => wrong.push(format!("save {i} after {call} ({cut:?}): {e}")),
            }
        }
        for cut in Cut::ALL {
            if found(&fs.cut(cut)) != Ok(Some(next.clone())) {
                wrong.push(format!("save {i} returned, then {cut:?}: not there"));
            }
        }
        was = Some(next);
    }
    fs.keep_each();
    remove(&fs, work).expect("remove");
    for cut in Cut::ALL {
        if found(&fs.cut(cut)) != Ok(None) {
            wrong.push(format!("remove returned, then {cut:?}: still there"));
        }
    }
    // A remove of none is no error.
    remove(&fs, work).expect("remove again");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Each call of a save made to fail in turn: the save is an error, the
/// record is the old one or the new one, and the save asked again
/// lands.
#[test]
fn a_failed_save_leaves_the_old_record_or_the_new_and_lands_when_asked_again() {
    let work = Path::new(WORK);
    for n in 0..8 {
        let fs = Model::default();
        fs.base(work);
        save(&fs, work, &record(State::Begun)).expect("first");
        fs.fail_at(Some(fs.calls() + n));
        let next = record(State::LogAdd);
        if save(&fs, work, &next).is_ok() {
            continue;
        }
        match load(&fs, work).expect("load") {
            Found::Present(r) if r == record(State::Begun) || r == next => {}
            other => panic!("call {n}: {other:?}"),
        }
        fs.fail_at(None);
        save(&fs, work, &next).expect("again");
        assert_eq!(load(&fs, work).expect("load"), Found::Present(next));
    }
}

/// The machine, as the undo sees it ([`Undo`]).
#[derive(Debug, Default, Clone)]
struct Machine {
    /// Imported pools: name -> GUID.
    pools: BTreeMap<String, u64>,
    /// Mounts by pool: (source, place).
    mounts: BTreeMap<String, Vec<(String, String)>>,
    /// The pool GUIDs each device's labels name.
    labels: BTreeMap<String, BTreeSet<u64>>,
    /// Whether the work directory's serve runs, and its pid.
    serve: Option<u32>,
    /// Another process holds the volume's lock after the serve ends.
    held: bool,
    /// The work directory's entries but the record and the lock.
    work: BTreeSet<String>,
    /// Whether the clone is in object storage.
    bucket: bool,
    /// The record in the work directory.
    record: Option<Found>,
    out: Vec<String>,
    /// Every call that changes something, in order.
    calls: Vec<String>,
    reached: Vec<String>,
    /// The point at which the process is killed: nothing after it runs.
    kill_at: Option<String>,
    dead: bool,
    /// The call that fails, by its first words.
    fail: Option<String>,
}

impl Machine {
    fn act(&mut self, words: &str) -> Result<(), Error> {
        if self.dead {
            return Err(Error::Failed("killed".into()));
        }
        if self.fail.as_deref().is_some_and(|f| words.starts_with(f)) {
            return Err(Error::Failed(format!("{words}: failed")));
        }
        self.calls.push(words.to_string());
        Ok(())
    }
}

impl Undo for Machine {
    fn emit(&mut self, line: &str) {
        if !self.dead {
            self.out.push(line.to_string());
        }
    }

    fn reached(&mut self, point: &str) {
        if self.dead {
            return;
        }
        self.reached.push(point.to_string());
        if self.kill_at.as_deref() == Some(point) {
            self.dead = true;
        }
    }

    fn pools(&mut self) -> Result<Vec<(String, u64)>, Error> {
        if self.dead {
            return Err(Error::Failed("killed".into()));
        }
        Ok(self.pools.iter().map(|(n, g)| (n.clone(), *g)).collect())
    }

    fn mounted(&mut self, pool: &str) -> Result<Vec<(String, String)>, Error> {
        Ok(self.mounts.get(pool).cloned().unwrap_or_default())
    }

    fn unmount(&mut self, source: &str, place: &str) -> Result<(), Error> {
        self.act(&format!("unmount {source} {place}"))?;
        for m in self.mounts.values_mut() {
            m.retain(|(s, p)| !(s == source && p == place));
        }
        Ok(())
    }

    fn export(&mut self, pool: &str) -> Result<(), Error> {
        self.act(&format!("export {pool}"))?;
        if self.mounts.get(pool).is_some_and(|m| !m.is_empty()) {
            return Err(Error::Failed(format!("{pool}: busy")));
        }
        self.pools.remove(pool);
        Ok(())
    }

    fn labelled(&mut self, device: &str, guid: u64) -> Result<bool, Error> {
        Ok(self.labels.get(device).is_some_and(|g| g.contains(&guid)))
    }

    fn labelclear(&mut self, device: &str) -> Result<(), Error> {
        self.act(&format!("labelclear {device}"))?;
        self.labels.remove(device);
        Ok(())
    }

    fn stop_serve(&mut self) -> Result<Vec<u32>, Error> {
        self.act("stop-serve")?;
        let pids: Vec<u32> = self.serve.take().into_iter().collect();
        if self.held {
            return Err(Error::Failed("a process still holds the lock".into()));
        }
        Ok(pids)
    }

    fn clear_work(&mut self) -> Result<Vec<String>, Error> {
        self.act("clear-work")?;
        Ok(std::mem::take(&mut self.work).into_iter().collect())
    }

    fn delete_clone(&mut self, record: &Record) -> Result<bool, Error> {
        self.act(&format!("delete {} {}", record.clone, record.source))?;
        Ok(std::mem::replace(&mut self.bucket, false))
    }

    fn remove_record(&mut self) -> Result<(), Error> {
        self.act("remove-record")?;
        self.record = Some(Found::Absent);
        Ok(())
    }

    fn load_record(&mut self) -> Result<Found, Error> {
        if self.dead {
            return Err(Error::Failed("killed".into()));
        }
        if self.fail.as_deref() == Some("load-record") {
            return Err(Error::Failed("load-record: failed".into()));
        }
        Ok(self.record.clone().unwrap_or(Found::Absent))
    }
}

/// What a restore cut off at its mount step leaves, with what the
/// record does not name planted beside it: a pool of the same name and
/// another GUID (on another device), another pool with mounts, the log
/// device of another pool, and the record's pool imported under a name
/// other than the record's.
fn machine(state: State) -> Machine {
    let mut m = Machine::default();
    m.pools.insert("renamed".into(), 4242);
    m.pools.insert("tank".into(), 7);
    m.mounts.insert(
        "renamed".into(),
        vec![
            ("renamed/a/b".into(), "/alt/srv/a/b".into()),
            ("renamed/a".into(), "/alt/srv/a".into()),
            ("renamed/a@t".into(), "/alt/snap".into()),
        ],
    );
    m.mounts.insert(
        "tank".into(),
        vec![("tank/data".into(), "/srv/data".into())],
    );
    m.labels
        .insert("/dev/nvme0n1p3".into(), [4242].into_iter().collect());
    m.labels
        .insert("/dev/sdb".into(), [7, 4242].into_iter().collect());
    m.serve = Some(31);
    m.work = [
        "dev",
        "manifest",
        "serve.err",
        "serve.out",
        "serve.pid",
        "vol",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    m.bucket = true;
    m.record = Some(Found::Present(record(state)));
    m
}

/// A pool of the record's name with another GUID: the record names a
/// pool by its GUID, not its name.
fn with_a_twin(mut m: Machine) -> Machine {
    m.pools.insert("new".into(), 99);
    m.mounts
        .insert("new".into(), vec![("new/x".into(), "/new/x".into())]);
    m
}

/// What the record names is gone; what it does not name is as planted.
fn undone(m: &Machine, state: State) {
    let planted = with_a_twin(machine(state));
    assert!(!m.pools.contains_key("renamed"), "{:?}", m.pools);
    assert_eq!(m.pools.get("tank"), Some(&7));
    assert_eq!(m.pools.get("new"), Some(&99));
    assert_eq!(m.mounts.get("tank"), planted.mounts.get("tank"));
    assert_eq!(m.mounts.get("new"), planted.mounts.get("new"));
    assert_eq!(m.mounts.get("renamed").map(Vec::len), Some(0));
    assert_eq!(m.labels.get("/dev/sdb"), planted.labels.get("/dev/sdb"));
    if state >= State::LogAdd {
        assert!(!m.labels.contains_key("/dev/nvme0n1p3"), "{:?}", m.labels);
    } else {
        assert_eq!(
            m.labels.get("/dev/nvme0n1p3"),
            planted.labels.get("/dev/nvme0n1p3"),
            "begun: the log was never added, its labels are not touched"
        );
    }
    assert_eq!(m.serve, None);
    assert!(m.work.is_empty());
    if state >= State::Cloned {
        assert!(!m.bucket, "{state:?}: the run's clone is left");
    } else {
        assert!(
            m.bucket,
            "begun: the record does not say the run made the clone, which is not touched"
        );
        assert!(
            !m.calls.iter().any(|c| c.starts_with("delete")),
            "{:?}",
            m.calls
        );
    }
    assert_eq!(m.record, Some(Found::Absent));
    for c in &m.calls {
        for other in ["tank", "/dev/sdb", " new", "/new/x"] {
            assert!(!c.contains(other), "{c} touches {other}: {:?}", m.calls);
        }
    }
}

#[test]
fn the_undo_takes_away_what_the_record_names_and_nothing_else() {
    for state in STATES {
        let mut m = with_a_twin(machine(state));
        undo(&mut m, &record(state)).expect("undone");
        undone(&m, state);
        let lines: Vec<&str> = m.out.iter().map(String::as_str).collect();
        let mut want = vec![
            "undo unmount renamed/a/b /alt/srv/a/b",
            "undo unmount renamed/a /alt/srv/a",
            "undo unmount renamed/a@t /alt/snap",
            "undo export renamed",
        ];
        if state >= State::LogAdd {
            want.push("undo labelclear /dev/nvme0n1p3");
        }
        want.extend([
            "undo serve 1 31",
            "undo work 6 dev manifest serve.err serve.out serve.pid vol",
        ]);
        if state >= State::Cloned {
            want.push("undo clone deleted");
        }
        want.push("undo record");
        assert_eq!(lines, want, "{state:?}");
        assert_eq!(m.reached, POINTS, "{state:?}");
        // Unmounts before the export, the export before the labels, the
        // serve stopped after both and before its files go, the clone
        // deleted after, the record last.
        let at = |p: &str| {
            m.calls
                .iter()
                .position(|c| c.starts_with(p))
                .unwrap_or(usize::MAX)
        };
        assert!(at("unmount") < at("export"));
        assert!(at("export") < at("stop-serve"));
        assert!(at("stop-serve") < at("clear-work"));
        if state >= State::Cloned {
            assert!(at("clear-work") < at("delete"));
            assert!(at("delete") < at("remove-record"));
        }
        assert!(at("clear-work") < at("remove-record"));
        if state >= State::LogAdd {
            assert!(at("export") < at("labelclear") && at("labelclear") < at("stop-serve"));
        }
    }
}

/// The lead's ruling: an undo killed at any of its points is finished by
/// the next, which finds what is left and does only that; and an undo
/// run again once done finds nothing to do.
#[test]
fn an_undo_cut_off_at_each_point_is_finished_by_the_next() {
    for state in STATES {
        for point in POINTS {
            let mut m = with_a_twin(machine(state));
            m.kill_at = Some(point.to_string());
            assert!(undo(&mut m, &record(state)).is_ok() || m.dead);
            assert!(m.dead, "{point}: never reached");
            let before = m.calls.len();
            m.dead = false;
            m.kill_at = None;
            undo(&mut m, &record(state)).expect("finished");
            undone(&m, state);
            // What the first did is not done again.
            let again = &m.calls[before..];
            let twice = |p: &str| {
                m.calls[..before].iter().any(|c| c.starts_with(p))
                    && again.iter().any(|c| c.starts_with(p))
            };
            for p in ["unmount", "export", "labelclear"] {
                assert!(!twice(p), "{state:?} {point}: {p} twice: {:?}", m.calls);
            }
        }
        let mut m = with_a_twin(machine(state));
        undo(&mut m, &record(state)).expect("first");
        m.out.clear();
        undo(&mut m, &record(state)).expect("second");
        let mut want = vec!["undo serve 0", "undo work 0"];
        if state >= State::Cloned {
            want.push("undo clone gone");
        }
        want.push("undo record");
        assert_eq!(m.out, want, "{state:?}");
        undone(&m, state);
    }
}

/// A step that fails ends the undo there: what comes after is not done,
/// so that the record still names what is left. A serve that will not
/// let the volume go keeps its files and the clone.
#[test]
fn a_failed_step_ends_the_undo_with_the_record_kept() {
    for fail in [
        "unmount",
        "export",
        "labelclear",
        "stop-serve",
        "clear-work",
        "delete",
        "remove-record",
    ] {
        let mut m = with_a_twin(machine(State::LogAdd));
        m.fail = Some(fail.into());
        assert!(undo(&mut m, &record(State::LogAdd)).is_err(), "{fail}");
        assert!(
            matches!(m.record, Some(Found::Present(_))),
            "{fail}: the record went"
        );
        if ["unmount", "export", "labelclear", "stop-serve"].contains(&fail) {
            assert!(!m.work.is_empty(), "{fail}: the files went");
        }
        assert_eq!(m.bucket, fail != "remove-record", "{fail}");
        m.fail = None;
        undo(&mut m, &record(State::LogAdd)).expect("again");
        undone(&m, State::LogAdd);
    }
    let mut m = machine(State::LogAdd);
    m.held = true;
    assert!(undo(&mut m, &record(State::LogAdd)).is_err());
    assert_eq!(m.work.len(), 6);
    assert!(m.bucket);
}

/// At the start: no record, nothing; a record of a run cut off before
/// its mount step is undone and the run starts anew; one that reached
/// it, or one that does not read, is refused with nothing touched.
#[test]
fn a_record_found_at_the_start_is_undone_or_refused_by_its_state() {
    let work = Path::new(WORK);
    let mut m = Machine::default();
    before(&mut m, "skyzfsd", work, false).expect("none");
    assert!(m.calls.is_empty() && m.out.is_empty());

    for state in [State::Begun, State::Cloned, State::LogAdd] {
        let mut m = with_a_twin(machine(state));
        before(&mut m, "skyzfsd", work, false).expect("undone");
        undone(&m, state);
        let word = undo::state_word(state);
        assert_eq!(m.out[0], format!("undo found restore {word}"));
    }

    let mut m = with_a_twin(machine(State::Done));
    let e = before(&mut m, "/usr/bin/skyzfsd", work, false).expect_err("refused");
    let Error::Refused(why) = &e else {
        panic!("{e:?}")
    };
    assert!(why.contains("reached its mount step"), "{why}");
    assert!(
        why.contains(
            "/usr/bin/skyzfsd delete --clone --endpoint http://e --bucket b --volume \
             pg-restore --from pg"
        ),
        "{why}"
    );
    assert!(why.contains("GUID is 4242"), "{why}");
    assert!(why.contains("zpool labelclear -f /dev/nvme0n1p3"), "{why}");
    assert!(m.calls.is_empty(), "{:?}", m.calls);

    // The test hook --undo-done: a done record is undone as the others
    // are; the hook changes nothing for the others or for a corrupt one.
    let mut m = with_a_twin(machine(State::Done));
    before(&mut m, "skyzfsd", work, true).expect("undone");
    undone(&m, State::Done);
    assert_eq!(m.out[0], "undo found restore done");
    let mut m = with_a_twin(machine(State::LogAdd));
    before(&mut m, "skyzfsd", work, true).expect("undone");
    undone(&m, State::LogAdd);
    let mut m = machine(State::Done);
    m.record = Some(Found::Corrupt("its hash does not match".into()));
    assert!(matches!(
        before(&mut m, "skyzfsd", work, true),
        Err(Error::Refused(_))
    ));
    assert!(m.calls.is_empty(), "{:?}", m.calls);

    let mut m = machine(State::Begun);
    m.record = Some(Found::Corrupt("its hash does not match".into()));
    let e = before(&mut m, "skyzfsd", work, false).expect_err("refused");
    assert!(
        matches!(&e, Error::Refused(w) if w.contains("does not read: its hash")),
        "{e:?}"
    );
    assert!(m.calls.is_empty(), "{:?}", m.calls);

    // An undo that fails is an error, with what is left.
    let mut m = machine(State::Begun);
    m.held = true;
    let e = before(&mut m, "skyzfsd", work, false).expect_err("failed");
    assert!(
        matches!(&e, Error::Failed(w) if w.contains("its undo failed") && w.contains("To clean up by hand")),
        "{e:?}"
    );
}

/// After a run that failed: in any state, the mount step's too (the
/// lead's ruling on Q2), what the record names is undone; none, nothing;
/// under `--keep-on-failure`, nothing is touched.
#[test]
fn a_failed_run_is_undone_whatever_its_state() {
    let work = Path::new(WORK);
    for state in STATES {
        let mut m = with_a_twin(machine(state));
        assert_eq!(after(&mut m, false, "skyzfsd", work), After::Undone);
        undone(&m, state);

        let mut m = machine(state);
        let kept = after(&mut m, true, "skyzfsd", work);
        assert!(
            matches!(&kept, After::Left(w) if w.contains("--keep-on-failure")),
            "{kept:?}"
        );
        assert!(m.calls.is_empty(), "{:?}", m.calls);
        assert_eq!(m.out, ["undo kept"]);
    }
    let mut m = Machine::default();
    assert_eq!(after(&mut m, false, "skyzfsd", work), After::Nothing);
    let mut m = machine(State::LogAdd);
    m.fail = Some("export".into());
    let left = after(&mut m, false, "skyzfsd", work);
    assert!(
        matches!(&left, After::Left(w) if w.contains("its undo failed") && w.contains("zpool export new")),
        "{left:?}"
    );
    let mut m = machine(State::LogAdd);
    m.record = Some(Found::Corrupt("flags 0x1, not 0".into()));
    let left = after(&mut m, false, "skyzfsd", work);
    assert!(
        matches!(&left, After::Left(w) if w.contains("does not read")),
        "{left:?}"
    );
    assert!(m.calls.is_empty());
    // A record that cannot be read at all: nothing is touched, and the
    // words say so.
    let mut m = machine(State::LogAdd);
    m.fail = Some("load-record".into());
    let left = after(&mut m, false, "skyzfsd", work);
    assert!(
        matches!(&left, After::Left(w) if w.contains("its record could not be read: ") && w.contains("load-record: failed")
            && w.contains("To clean up after a restore that did not end done")),
        "{left:?}"
    );
    assert!(m.calls.is_empty() && m.out.is_empty(), "{:?}", m.calls);
}

/// Review of #234: a record that says begun does not say the run made
/// the clone (`skyzfsd clone` may have failed, for a name another
/// restore's clone holds), so no undo deletes it and no text tells a
/// person to: a run that failed, one found at the start, and the text
/// of an undo that failed. One that says cloned or later does.
#[test]
fn a_clone_the_record_does_not_say_the_run_made_is_never_deleted() {
    let work = Path::new(WORK);
    // Another's clone of the record's name is in object storage.
    let others = |m: &Machine| {
        assert!(m.bucket, "the other's clone was deleted: {:?}", m.calls);
        assert!(
            !m.calls.iter().any(|c| c.starts_with("delete")),
            "{:?}",
            m.calls
        );
        assert!(
            !m.out.iter().any(|l| l.starts_with("undo clone")),
            "{:?}",
            m.out
        );
    };
    let mut m = with_a_twin(machine(State::Begun));
    assert_eq!(after(&mut m, false, "skyzfsd", work), After::Undone);
    others(&m);
    assert_eq!(m.reached, POINTS);
    let mut m = with_a_twin(machine(State::Begun));
    before(&mut m, "skyzfsd", work, false).expect("undone");
    others(&m);
    let mut m = machine(State::Begun);
    m.held = true;
    let left = after(&mut m, false, "/usr/bin/skyzfsd", work);
    let After::Left(why) = &left else {
        panic!("{left:?}")
    };
    assert!(!why.contains("delete --clone"), "{why}");
    assert!(
        why.contains("does not say that this restore made the clone pg-restore"),
        "{why}"
    );
    others(&m);
    let mut m = machine(State::Begun);
    m.held = true;
    let e = before(&mut m, "/usr/bin/skyzfsd", work, false).expect_err("failed");
    assert!(
        matches!(&e, Error::Failed(w) if !w.contains("delete --clone") && w.contains("not deleted from here")),
        "{e:?}"
    );
    others(&m);

    // Cloned: the run's own, deleted, and the text says to.
    let mut m = with_a_twin(machine(State::Cloned));
    assert_eq!(after(&mut m, false, "skyzfsd", work), After::Undone);
    assert!(!m.bucket && m.out.contains(&"undo clone deleted".to_string()));
    let mut m = machine(State::Cloned);
    m.held = true;
    let left = after(&mut m, false, "/usr/bin/skyzfsd", work);
    assert!(
        matches!(&left, After::Left(w) if w.contains("/usr/bin/skyzfsd delete --clone")),
        "{left:?}"
    );
}

/// The text by hand names the undo's steps in its order, the log
/// device's labels only once the log could have been added.
#[test]
fn the_text_by_hand_follows_the_undo() {
    let work = Path::new(WORK);
    let t = cleanup_of(&record(State::LogAdd), "skyzfsd", work);
    let at = |s: &str| t.find(s).unwrap_or_else(|| panic!("{s}: {t}"));
    assert!(at("zpool export new") < at("zpool labelclear -f /dev/nvme0n1p3"));
    assert!(at("zpool labelclear") < at("serve.pid"));
    assert!(at("serve.pid") < at("delete --clone"));
    assert!(at("delete --clone") < at("Remove /var/lib/skyzfs-agent/restore-1/restore last"));
    assert!(t.contains("only where a label of /dev/nvme0n1p3 names the pool GUID 4242"));
    let begun = cleanup_of(&record(State::Begun), "skyzfsd", work);
    assert!(!begun.contains("labelclear"), "{begun}");
    assert!(!begun.contains("delete --clone"), "{begun}");
    assert!(
        begun.contains("a clone of that name may be another's, so it is not deleted"),
        "{begun}"
    );
    assert!(begun.ends_with("Remove /var/lib/skyzfs-agent/restore-1/restore last"));
    let cloned = cleanup_of(&record(State::Cloned), "skyzfsd", work);
    assert!(!cloned.contains("labelclear"), "{cloned}");
    assert!(
        cloned.contains(
            "skyzfsd delete --clone --endpoint http://e --bucket b --volume pg-restore --from pg"
        ),
        "{cloned}"
    );
}

/// Review of #234 (as 730a6a1b for a record that reads): a record that
/// does not read, corrupt or of an older version, does not say that the
/// run made the clone, so the text that a person is given with it names
/// `delete --clone` only with the warning that a clone of that name may
/// be another's, and nothing is touched.
#[test]
fn a_record_that_does_not_read_warns_that_the_clone_may_be_anothers() {
    let work = Path::new(WORK);
    let mut old = record(State::Cloned).encode().expect("encode");
    old[4..6].copy_from_slice(&1u16.to_le_bytes());
    let old = Record::decode(&old).expect_err("version 1");
    assert_eq!(old, "a record of version 1, not 2");
    let warned = |what: &str, text: &str| {
        let at = |s: &str| {
            text.find(s)
                .unwrap_or_else(|| panic!("{what}: {s}: {text}"))
        };
        assert!(
            at("a clone of that name may be another's") < at("delete --clone"),
            "{what}: {text}"
        );
        assert!(
            at("only where you know that this restore made it") < at("delete --clone"),
            "{what}: {text}"
        );
    };
    for why in [old, "its hash does not match".to_string()] {
        let mut m = machine(State::Cloned);
        m.record = Some(Found::Corrupt(why.clone()));
        let e = before(&mut m, "skyzfsd", work, false).expect_err("refused");
        let Error::Refused(text) = &e else {
            panic!("{e:?}")
        };
        assert!(text.contains(&why), "{text}");
        warned("before", text);
        assert!(m.calls.is_empty() && m.out.is_empty(), "{:?}", m.calls);

        let mut m = machine(State::Cloned);
        m.record = Some(Found::Corrupt(why.clone()));
        let left = after(&mut m, false, "skyzfsd", work);
        let After::Left(text) = &left else {
            panic!("{left:?}")
        };
        assert!(text.contains(&why), "{text}");
        warned("after", text);
        assert!(m.calls.is_empty() && m.out.is_empty(), "{:?}", m.calls);
        assert!(m.bucket, "the clone is kept");
    }
}

/// Review of #234: the record's remove, the undo's last step, fails.
/// The error reaches the caller of `after` and of `before`, with the
/// text by hand; all that the record names is undone but the record,
/// which is kept (no `undo record` line, no `undo:record` point), so
/// that the next run finds it and finishes the undo, which finds the
/// clone gone.
#[test]
fn a_failed_remove_of_the_record_reaches_the_caller_and_keeps_the_record() {
    let work = Path::new(WORK);
    let kept = |m: &Machine| {
        assert_eq!(m.record, Some(Found::Present(record(State::Cloned))));
        assert!(!m.bucket, "the clone was deleted before");
        assert!(m.work.is_empty() && m.serve.is_none(), "{m:?}");
        assert!(!m.pools.contains_key("renamed"), "{:?}", m.pools);
        assert_eq!(m.out.last().map(String::as_str), Some("undo clone deleted"));
        assert_eq!(m.reached.last().map(String::as_str), Some("undo:delete"));
        assert!(
            !m.calls.iter().any(|c| c == "remove-record"),
            "{:?}",
            m.calls
        );
    };
    let mut m = with_a_twin(machine(State::Cloned));
    m.fail = Some("remove-record".into());
    let left = after(&mut m, false, "skyzfsd", work);
    assert!(
        matches!(&left, After::Left(w)
            if w.starts_with("its undo failed: error: remove-record: failed. To clean up by hand")),
        "{left:?}"
    );
    kept(&m);
    // The next run finds the record and finishes the undo.
    m.fail = None;
    m.out.clear();
    before(&mut m, "skyzfsd", work, false).expect("finished");
    assert_eq!(
        m.out,
        [
            "undo found restore cloned",
            "undo serve 0",
            "undo work 0",
            "undo clone gone",
            "undo record"
        ]
    );
    undone(&m, State::Cloned);

    let mut m = with_a_twin(machine(State::Cloned));
    m.fail = Some("remove-record".into());
    let e = before(&mut m, "skyzfsd", work, false).expect_err("failed");
    assert!(
        matches!(&e, Error::Failed(w)
            if w.contains("(cloned), and its undo failed: error: remove-record: failed. To clean up by hand")),
        "{e:?}"
    );
    kept(&m);
}

/// Review of #234: the record cannot be read at all (`load_record`
/// fails). `after`, with `--keep-on-failure` or not, touches nothing and
/// says so, with the text by hand of a run whose record is not known;
/// `before` ends with that error, touching nothing.
#[test]
fn a_record_that_cannot_be_read_reaches_the_caller_with_nothing_touched() {
    let work = Path::new(WORK);
    for keep in [false, true] {
        let mut m = with_a_twin(machine(State::Cloned));
        m.fail = Some("load-record".into());
        let planted = format!("{m:?}");
        let left = after(&mut m, keep, "skyzfsd", work);
        assert!(
            matches!(&left, After::Left(w)
                if w.starts_with("its record could not be read: error: load-record: failed. To clean up \
                                  after a restore that did not end done")),
            "{left:?}"
        );
        assert_eq!(format!("{m:?}"), planted, "touched");
    }
    let mut m = with_a_twin(machine(State::Cloned));
    m.fail = Some("load-record".into());
    let planted = format!("{m:?}");
    let e = before(&mut m, "skyzfsd", work, false).expect_err("failed");
    assert!(
        matches!(&e, Error::Failed(w) if w == "load-record: failed"),
        "{e:?}"
    );
    assert_eq!(format!("{m:?}"), planted, "touched");
}

/// The record's remove made to fail at each call of the file system
/// (the unlink, the directory's sync): an error, and the remove asked
/// again lands.
#[test]
fn a_failed_remove_of_the_record_is_an_error_and_lands_when_asked_again() {
    let work = Path::new(WORK);
    let mut failed = 0;
    for n in 0..4 {
        let fs = Model::default();
        fs.base(work);
        save(&fs, work, &record(State::Cloned)).expect("saved");
        fs.fail_at(Some(fs.calls() + n));
        if remove(&fs, work).is_ok() {
            continue;
        }
        failed += 1;
        fs.fail_at(None);
        remove(&fs, work).expect("again");
        assert_eq!(load(&fs, work).expect("load"), Found::Absent, "call {n}");
    }
    assert_eq!(failed, 2, "the unlink and the sync each failed once");
}
