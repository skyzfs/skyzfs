//! `skyzfs-agent rebase` on the engine's fakes: the pool on the fake
//! world ([`FakeZfs`], [`Zfs::imported`]), the record in memory
//! ([`MemKeep`]), and `skyzfsd` on the fake host, whose runs are
//! recorded. Each check has a planted defect ([`Mutants`]) that a test
//! here catches. Open items (b) and (c) of the plan are pinned after the
//! discard's tests: `recover` during the stop, and `run` with no daemon.
//! `--keep-local` (M3.10) and its abort are pinned at the end.

use std::cell::RefCell;
use std::io;
use std::rc::Rc;
use std::time::Duration;

use skyzfs_control::{Reply, Request};

use super::*;
use crate::engine::fake::{
    FakeClock, FakeDaemon, FakeZfs, MemKeep, Mode, World, FAKE_DEVICE_PATH, POOL, VOLUME,
};
use crate::engine::{Agent, Choice, Daemon, Noted};
use crate::host::fake::{output, Fake};
use crate::program::{execute, schedule, Kept, Task};
use crate::record::{Enrolled, Publish, Record};
use crate::zfs::{VdevSeen, ZfsError};

/// The world's pool GUID and leaf GUID ([`World::new`]).
const POOL_GUID: u64 = 0x9001;
const LEAF_GUID: u64 = 0x1eaf;
const HEAD: [u8; 32] = [0xab; 32];

/// A writer whose bytes a test reads.
#[derive(Clone, Default)]
struct Shared(Rc<RefCell<Vec<u8>>>);

impl Shared {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.borrow()).into_owned()
    }
}

impl io::Write for Shared {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn asked(onto: Option<[u8; 32]>, yes: bool) -> Rebase {
    Rebase {
        volume: "/v".into(),
        run: "/r".into(),
        device: FAKE_DEVICE_PATH.into(),
        pool: POOL.into(),
        dir: "/d".into(),
        kind: Kind::Discard,
        abort: false,
        onto,
        yes,
        skyzfsd: "skyzfsd".into(),
        keys: Default::default(),
    }
}

/// `--keep-local`, as [`asked`].
fn asked_keep(onto: Option<[u8; 32]>, yes: bool) -> Rebase {
    Rebase {
        kind: Kind::Keep,
        ..asked(onto, yes)
    }
}

/// `--keep-local --abort --yes`.
fn asked_abort() -> Rebase {
    Rebase {
        kind: Kind::Keep,
        abort: true,
        ..asked(None, true)
    }
}

/// The words the fake host is asked for `skyzfsd rebase`.
fn words(asked: &Rebase) -> String {
    format!("skyzfsd {}", skyzfsd_args(asked).join(" "))
}

/// A record of the volume, enrolled on the world's pool and leaf.
fn enrolled() -> Record {
    let mut record = Record::new(VOLUME);
    record.enrolled = Some(Enrolled {
        pool: POOL.into(),
        pool_guid: POOL_GUID,
        leaf_guid: LEAF_GUID,
    });
    record
}

fn keep_of(record: Option<&Record>) -> MemKeep {
    let keep = MemKeep::default();
    if let Some(record) = record {
        crate::record::Keep::save(&keep, record).expect("saved");
    }
    keep
}

/// The world with its pool exported.
fn exported() -> Rc<RefCell<World>> {
    let world = World::new(Mode::Idle);
    world.borrow_mut().pool = None;
    world
}

/// What one run gave: its exit, standard output and error, and the
/// commands the fake host ran.
struct Ran {
    code: i32,
    out: String,
    err: String,
    host: Vec<String>,
}

fn run_with(
    world: &Rc<RefCell<World>>,
    keep: &MemKeep,
    host: Fake,
    asked: &Rebase,
    mutants: Mutants,
) -> Ran {
    let (out, err) = (Shared::default(), Shared::default());
    let mut host = host;
    let code = rebase_with(
        asked,
        || Ok(VOLUME),
        |_: &Path| Ok(keep.clone()),
        &mut FakeZfs(world.clone()),
        &mut host,
        &mut out.clone(),
        &mut err.clone(),
        mutants,
    );
    Ran {
        code,
        out: out.text(),
        err: err.text(),
        host: host.words().iter().map(ToString::to_string).collect(),
    }
}

/// `skyzfsd rebase` answers `code` with `stdout`.
fn answering(asked: &Rebase, code: i32, stdout: &str) -> Fake {
    let mut host = Fake::default();
    host.give(
        &words(asked),
        Ok(output(code, stdout, "skyzfsd: rebase: said\n")),
    );
    host
}

fn run(world: &Rc<RefCell<World>>, keep: &MemKeep, host: Fake, asked: &Rebase) -> Ran {
    run_with(world, keep, host, asked, Mutants::default())
}

/// A refusal before `skyzfsd`: its exit and words, and no `skyzfsd` run.
fn refused(world: &Rc<RefCell<World>>, keep: &MemKeep, code: i32, says: &str) -> Ran {
    refused_as(&asked(Some(HEAD), true), world, keep, code, says)
}

/// [`refused`] for `asked`: and nothing done, the record's bytes as they
/// were.
fn refused_as(
    asked: &Rebase,
    world: &Rc<RefCell<World>>,
    keep: &MemKeep,
    code: i32,
    says: &str,
) -> Ran {
    let before = keep.0.borrow().record.clone();
    let ran = run(world, keep, answering(asked, 0, ""), asked);
    assert_eq!(ran.code, code, "{}", ran.err);
    assert!(ran.err.contains(says), "{says}: {}", ran.err);
    assert!(ran.err.contains("Nothing was done"), "{}", ran.err);
    assert!(ran.host.is_empty(), "skyzfsd ran: {:?}", ran.host);
    assert!(ran.out.is_empty(), "{}", ran.out);
    assert_eq!(keep.0.borrow().record, before, "the record changed");
    ran
}

/// The agent's arguments reach `skyzfsd`: `--dir`, `--run-dir`, the
/// agent's statement `--pool-exported=agent`, and `--onto` and `--yes`
/// as given. Mutant: the bare `--pool-exported` (the operator's).
#[test]
fn skyzfsd_is_asked_with_the_agent_s_statement() {
    assert_eq!(
        skyzfsd_args(&asked(Some(HEAD), true)),
        [
            "rebase",
            "--dir",
            "/v",
            "--run-dir",
            "/r",
            "--discard-local",
            "--pool-exported=agent",
            "--onto",
            &hex(&HEAD),
            "--yes"
        ]
    );
    assert_eq!(
        skyzfsd_args(&asked(None, false)),
        [
            "rebase",
            "--dir",
            "/v",
            "--run-dir",
            "/r",
            "--discard-local",
            "--pool-exported=agent"
        ]
    );
}

/// The plan's table: 0, 1 and 2 stay, 5 is 15, 12 is 16, any other
/// status or a signal is 1; `skyzfsd`'s status is printed in a line.
/// Mutant: the status passed through.
#[test]
fn skyzfsd_s_status_is_mapped_onto_the_agent_s() {
    let cases = [
        (Some(0), exit::PUBLISHED),
        (Some(1), exit::ERROR),
        (Some(2), exit::USAGE),
        (Some(5), exit::DAEMON_HELD),
        (Some(12), exit::NO_STOP),
        (Some(13), exit::ERROR),
        (Some(3), exit::ERROR),
        (Some(14), exit::ERROR),
        (Some(19), exit::DOES_NOT_OPEN),
        (Some(20), exit::REFS_REFUSED),
        (Some(21), exit::ERROR),
        (None, exit::ERROR),
    ];
    for (status, code) in cases {
        assert_eq!(exit_of_skyzfsd(status), code, "{status:?}");
        let asked = asked(Some(HEAD), true);
        let mut answer = output(status.unwrap_or(0), "rebased\n", "skyzfsd: rebase: why\n");
        answer.code = status;
        let mut host = Fake::default();
        host.give(&words(&asked), Ok(answer));
        let ran = run(&exported(), &keep_of(Some(&enrolled())), host, &asked);
        assert_eq!(ran.code, code, "{status:?}: {}", ran.err);
        assert_eq!(ran.host, [words(&asked)]);
        assert_eq!(ran.out, "rebased\n");
        let said = status.map_or("a signal".to_string(), |s| format!("status {s}"));
        assert!(
            ran.err.ends_with(&format!(
                "skyzfsd: rebase: why\nskyzfs-agent: rebase: skyzfsd rebase exited with {said} \
                 (agent exit {code})\n"
            )),
            "{}",
            ran.err
        );
    }
    // The new codes collide with none of the agent's, nor with
    // `skyzfsd`'s that are mapped.
    let agent = [
        exit::PUBLISHED,
        exit::ERROR,
        exit::USAGE,
        exit::ABANDONED,
        exit::STOPPED,
        exit::PREMISE,
        exit::RECORD,
        exit::UNSETTLED,
        exit::HELD,
        exit::LOST,
        exit::MOVED,
        exit::BARRED,
    ];
    for new in [
        exit::IMPORTED,
        exit::DAEMON_HELD,
        exit::NO_STOP,
        exit::OLD_BASE,
        exit::NO_SPACE,
    ] {
        assert!(!agent.contains(&new), "{new}");
    }
    assert_eq!(
        (
            exit::IMPORTED,
            exit::DAEMON_HELD,
            exit::NO_STOP,
            exit::OLD_BASE,
            exit::NO_SPACE
        ),
        (14, 15, 16, 17, 18)
    );

    let asked = asked(Some(HEAD), true);
    for (status, through) in [(5, 5), (12, 12)] {
        let ran = run_with(
            &exported(),
            &keep_of(Some(&enrolled())),
            answering(&asked, status, ""),
            &asked,
            Mutants(Mutants::STATUS_PASSED_THROUGH),
        );
        assert_eq!(
            ran.code, through,
            "the mutant is caught by the mapping above"
        );
        assert_ne!(ran.code, exit_of_skyzfsd(Some(status)));
    }
}

/// A `skyzfsd` that cannot be run, or that passes its limit, is an
/// error, and the words say a re-run ends it.
#[test]
fn a_skyzfsd_not_run_is_an_error() {
    let asked = asked(Some(HEAD), true);
    let mut host = Fake::default();
    host.give(&words(&asked), Err(io::ErrorKind::TimedOut));
    let ran = run(&exported(), &keep_of(Some(&enrolled())), host, &asked);
    assert_eq!(ran.code, exit::ERROR);
    assert!(ran.err.contains("running it again"), "{}", ran.err);
    let ran = run(
        &exported(),
        &keep_of(Some(&enrolled())),
        Fake::default(),
        &asked,
    );
    assert_eq!(ran.code, exit::ERROR, "{}", ran.err);
}

/// The world's pool still imported: 14, and `skyzfsd` never run. Mutant:
/// the pool's check skipped.
#[test]
fn an_imported_pool_is_refused_and_skyzfsd_not_run() {
    let world = World::new(Mode::Idle);
    let keep = keep_of(Some(&enrolled()));
    let ran = refused(
        &world,
        &keep,
        exit::IMPORTED,
        "the volume's pool is imported",
    );
    assert!(
        ran.err.contains(&format!(
            "pool tank (GUID {POOL_GUID}): it is named tank, it has the enrolled pool GUID \
             {POOL_GUID}, it has the enrolled leaf GUID {LEAF_GUID}, it has /dev/ublkb0 as a vdev"
        )),
        "{}",
        ran.err
    );
    assert_eq!(world.borrow().imported_reads, 1);

    let asked = asked(Some(HEAD), true);
    let ran = run_with(
        &world,
        &keep,
        answering(&asked, 0, ""),
        &asked,
        Mutants(Mutants::POOL_NOT_CHECKED),
    );
    assert_eq!(ran.code, exit::PUBLISHED);
    assert_eq!(ran.host, [words(&asked)], "the mutant ran skyzfsd");
}

/// The imported pools that cannot be read, a `zpool` past its limit
/// included, refuse as an imported pool does.
#[test]
fn pools_that_cannot_be_read_are_refused() {
    for e in [
        ZfsError::NotRun("zpool list -H -p -o name,guid: timed out".into()),
        ZfsError::Other("zpool status -P tank: exit 1: what".into()),
    ] {
        let world = exported();
        world.borrow_mut().imported_fails = Some(e.clone());
        let ran = refused(
            &world,
            &keep_of(Some(&enrolled())),
            exit::IMPORTED,
            "the imported pools could not be read",
        );
        assert!(ran.err.contains(&e.to_string()), "{}", ran.err);
    }
}

/// An imported pool beside the world's (exported) one.
fn other(name: &str, guid: u64, vdevs: &[(&str, u64)]) -> Imported {
    Imported {
        name: name.into(),
        guid,
        vdevs: vdevs
            .iter()
            .map(|(name, guid)| VdevSeen {
                name: (*name).into(),
                guid: *guid,
            })
            .collect(),
    }
}

/// The pool is found by its GUIDs under any name: the enrolled pool GUID
/// (a pool imported under another name), the enrolled leaf GUID (a leaf
/// whose path shows as a `by-id` path, or as its GUID), the device's
/// path; and by its name (the plan's rule, whatever its GUID). A pool of
/// another name, GUIDs and devices is not the volume's. Mutant: the
/// GUIDs not matched.
#[test]
fn the_pool_is_found_by_its_guids_under_any_name() {
    let found = [
        (
            other("renamed", POOL_GUID, &[("/dev/disk/by-id/x", 77)]),
            "it has the enrolled pool GUID",
            true,
        ),
        (
            other("elsewhere", 5, &[("/dev/disk/by-id/ublk-0", LEAF_GUID)]),
            "it has the enrolled leaf GUID",
            true,
        ),
        (
            other("elsewhere", 5, &[(&LEAF_GUID.to_string(), LEAF_GUID)]),
            "it has the enrolled leaf GUID",
            true,
        ),
        (
            other("elsewhere", 5, &[("mirror-0", 6), (FAKE_DEVICE_PATH, 7)]),
            "it has /dev/ublkb0 as a vdev",
            false,
        ),
        (
            other(POOL, 5, &[("/dev/sdz", 6)]),
            "it is named tank",
            false,
        ),
    ];
    for (pool, says, by_guid) in found {
        let world = exported();
        world.borrow_mut().others = vec![other("unrelated", 1, &[("/dev/sda", 2)]), pool.clone()];
        let keep = keep_of(Some(&enrolled()));
        let ran = refused(&world, &keep, exit::IMPORTED, says);
        assert!(!ran.err.contains("unrelated"), "{}", ran.err);
        let asked = asked(Some(HEAD), true);
        let mutant = run_with(
            &world,
            &keep,
            answering(&asked, 0, ""),
            &asked,
            Mutants(Mutants::GUIDS_NOT_MATCHED),
        );
        if by_guid {
            assert_eq!(mutant.code, exit::PUBLISHED, "{pool:?}");
            assert_eq!(mutant.host, [words(&asked)]);
        } else {
            assert_eq!(mutant.code, exit::IMPORTED, "{pool:?}");
        }
    }

    let world = exported();
    world.borrow_mut().others = vec![other("unrelated", 1, &[("/dev/sda", 2)])];
    let asked = asked(Some(HEAD), true);
    let ran = run(
        &world,
        &keep_of(Some(&enrolled())),
        answering(&asked, 0, "rebased\n"),
        &asked,
    );
    assert_eq!(ran.code, exit::PUBLISHED, "{}", ran.err);
    assert_eq!(ran.host, [words(&asked)]);
}

/// A record with no enrollment, or none at all: matched by name and
/// path only, and standard error says so.
#[test]
fn with_no_enrollment_the_pool_is_matched_by_name_and_path_only() {
    for record in [None, Some(Record::new(VOLUME))] {
        let keep = keep_of(record.as_ref());
        let world = exported();
        world.borrow_mut().others = vec![other("renamed", POOL_GUID, &[("/dev/sdz", LEAF_GUID)])];
        let asked = asked(Some(HEAD), true);
        let ran = run(&world, &keep, answering(&asked, 0, ""), &asked);
        assert_eq!(ran.code, exit::PUBLISHED, "{}", ran.err);
        assert!(
            ran.err.contains(
                "the record names no enrolled pool (no first publish): the pool is matched by \
                 its name tank and the device's path /dev/ublkb0 only"
            ),
            "{}",
            ran.err
        );
        let world = World::new(Mode::Idle);
        refused(&world, &keep, exit::IMPORTED, "it is named tank");
    }
}

/// A publish under way in the record: 1, naming it, with no pool read
/// and no `skyzfsd` run. Mutant: not refused.
#[test]
fn a_publish_under_way_is_refused() {
    let mut record = enrolled();
    for name in ["skz-a", "skz-b"] {
        record.under_way.push(Publish {
            name: name.into(),
            count: crate::record::Count {
                attachment: [2; 16],
                state: [1; 16],
                after: 1,
                load_guid: 3,
            },
            phase: crate::record::Phase::Intent,
            held: false,
            attempts: 0,
            stalls: 0,
            begun_ms: 1,
            person: None,
        });
    }
    let world = exported();
    let keep = keep_of(Some(&record));
    let ran = refused(
        &world,
        &keep,
        exit::ERROR,
        "publishes under way: skz-a, skz-b",
    );
    assert!(
        ran.err.contains("recover --name T --give-up"),
        "{}",
        ran.err
    );
    assert_eq!(world.borrow().imported_reads, 0);

    let asked = asked(Some(HEAD), true);
    let ran = run_with(
        &world,
        &keep,
        answering(&asked, 0, ""),
        &asked,
        Mutants(Mutants::UNDER_WAY_TAKEN),
    );
    assert_eq!(ran.code, exit::PUBLISHED);
}

/// The record's directory held (by `run`): 8; a record corrupt or of
/// another volume: 6; the volume's id unread: 1. None runs anything.
#[test]
fn the_record_s_directory_is_held_and_judged_first() {
    let world = exported();
    let asked = asked(Some(HEAD), true);
    let (out, err) = (Shared::default(), Shared::default());
    let mut host = Fake::default();
    let code = rebase::<MemKeep, _, _>(
        &asked,
        || Ok(VOLUME),
        |dir: &Path| Err(OpenError::Held(dir.to_path_buf())),
        &mut FakeZfs(world.clone()),
        &mut host,
        &mut out.clone(),
        &mut err.clone(),
    );
    assert_eq!(code, exit::HELD, "{}", err.text());
    assert!(host.ran.is_empty());
    assert_eq!(world.borrow().imported_reads, 0);

    let keep = MemKeep::default();
    keep.0.borrow_mut().record = Some(b"not a record".to_vec());
    refused(&world, &keep, exit::RECORD, "corrupt");

    let keep = keep_of(Some(&Record::new([7; 16])));
    refused(&world, &keep, exit::RECORD, "the record is of the volume");

    let keep = keep_of(Some(&enrolled()));
    let code = rebase(
        &asked,
        || Err("/v/remote: no such file".to_string()),
        |_: &Path| Ok(keep.clone()),
        &mut FakeZfs(world.clone()),
        &mut host,
        &mut out.clone(),
        &mut err.clone(),
    );
    assert_eq!(code, exit::ERROR);
    assert!(host.ran.is_empty());
}

/// Without `--yes`, a dry run: `skyzfsd`'s dry run as it printed it (what
/// a discard would lose), its `approve` line naming the agent's command,
/// and exit 2 as `skyzfsd`'s.
#[test]
fn a_dry_run_prints_what_would_be_lost_and_exits_2() {
    let head = hex(&HEAD);
    let dry = format!(
        "head {head}\nhead_parent none\nbase {}\npending none\nrow absent\nlease none\n\
         held_copies_bytes 4096\npresent_bytes 8192\napprove skyzfsd rebase --dir /v \
         --run-dir /r --discard-local --pool-exported=agent --onto {head} --yes\n",
        hex(&[1; 32])
    );
    for onto in [None, Some(HEAD)] {
        let asked = asked(onto, false);
        let ran = run(
            &exported(),
            &keep_of(Some(&enrolled())),
            answering(&asked, 2, &dry),
            &asked,
        );
        assert_eq!(ran.code, exit::USAGE, "{}", ran.err);
        assert!(!words(&asked).contains("--yes"));
        let (before, _) = dry.split_once("approve").expect("approve");
        assert_eq!(
            ran.out,
            format!(
                "{before}approve skyzfs-agent rebase --volume /v --run /r --device /dev/ublkb0 \
                 --pool tank --dir /d --discard-local --onto {head} --yes\n"
            )
        );
        assert!(
            ran.err.contains("exited with status 2 (agent exit 2)"),
            "{}",
            ran.err
        );
    }
}

// Open item (b): `recover` during the stop.

fn agent_on(
    world: &Rc<RefCell<World>>,
    keep: &MemKeep,
) -> Agent<FakeZfs, FakeDaemon, MemKeep, FakeClock> {
    Agent::new(
        FakeZfs(world.clone()),
        FakeDaemon(world.clone()),
        keep.clone(),
        FakeClock(world.clone()),
        VOLUME,
        POOL,
    )
    .expect("the agent")
}

fn executed(
    agent: &mut Agent<FakeZfs, FakeDaemon, MemKeep, FakeClock>,
    task: &Task,
    limit: Duration,
) -> i32 {
    execute(
        agent,
        task,
        limit,
        &mut Shared::default(),
        &mut Shared::default(),
    )
}

/// A publish under way while the volume stops for want of a descent:
/// `rebase` refuses it; `recover --give-up`, while the volume serves and
/// its pool is imported, gives it up at once (the stop refuses every
/// request `stopped`: nothing may pend); `rebase` then goes on to the
/// pool's check, and once the pool is exported, to `skyzfsd`.
#[test]
fn recover_gives_a_publish_up_during_the_stop_and_rebase_goes_on() {
    let world = World::new(Mode::Busy);
    world.borrow_mut().lag_ms = 365 * 24 * 3_600_000;
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, &keep);
    let code = executed(&mut agent, &Task::Publish, Duration::from_secs(60));
    assert_eq!(code, exit::UNSETTLED);
    let t = agent.record().under_way[0].name.clone();
    drop(agent);
    refused(
        &world,
        &keep,
        exit::ERROR,
        &format!("publishes under way: {t}"),
    );

    world.borrow_mut().stop_uploader();
    let mut agent = agent_on(&world, &keep);
    let start = world.borrow().now_ms;
    let code = executed(
        &mut agent,
        &Task::Recover(t.clone(), Choice::GiveUp),
        crate::program::LIMIT_DEFAULT,
    );
    assert_eq!(code, exit::ABANDONED);
    assert!(
        world.borrow().now_ms - start < 60_000,
        "given up at once, not at its hold's time"
    );
    drop(agent);
    assert!(crate::engine::fake::holds(&world.borrow()).is_empty());

    refused(
        &world,
        &keep,
        exit::IMPORTED,
        "the volume's pool is imported",
    );
    world.borrow_mut().pool = None;
    let asked = asked(Some(HEAD), true);
    let ran = run(&world, &keep, answering(&asked, 0, "rebased\n"), &asked);
    assert_eq!(ran.code, exit::PUBLISHED, "{}", ran.err);
}

/// Once the pool is exported, a give-up has nothing to read: the publish
/// stays under way (recover exits 7 at its limit) and `rebase` still
/// refuses it. Nothing is dropped silently.
#[test]
fn a_give_up_with_the_pool_exported_leaves_the_publish_and_rebase_refuses() {
    let world = World::new(Mode::Busy);
    world.borrow_mut().lag_ms = 365 * 24 * 3_600_000;
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, &keep);
    assert_eq!(
        executed(&mut agent, &Task::Publish, Duration::from_secs(60)),
        exit::UNSETTLED
    );
    let t = agent.record().under_way[0].name.clone();
    drop(agent);
    world.borrow_mut().stop_uploader();
    world.borrow_mut().pool = None;
    let mut agent = agent_on(&world, &keep);
    let code = executed(
        &mut agent,
        &Task::Recover(t.clone(), Choice::GiveUp),
        Duration::from_secs(600),
    );
    assert_eq!(code, exit::UNSETTLED);
    drop(agent);
    refused(
        &world,
        &keep,
        exit::ERROR,
        &format!("publishes under way: {t}"),
    );
}

// Open item (c): `run` with no daemon.

/// A daemon that is not there: no socket, no device, no failure note
/// (a `serve` refused with 13 leaves none).
struct Missing;

impl Daemon for Missing {
    fn ask(&mut self, _: &Request, _: &[u8]) -> io::Result<Reply> {
        Err(io::Error::new(io::ErrorKind::NotFound, "no socket"))
    }
    fn device(&mut self) -> io::Result<u64> {
        Err(io::Error::new(io::ErrorKind::NotFound, "no device"))
    }
    fn failure(&mut self) -> io::Result<Option<Noted>> {
        Ok(None)
    }
}

/// `run` with no daemon, as during and after a rebase: each round is
/// failed with the daemon's error, begins no publish and takes no
/// snapshot, and `run` goes on at its ticks until it is told to end.
#[test]
fn run_with_no_daemon_fails_each_round_and_takes_nothing() {
    let world = World::new(Mode::Idle);
    let keep = keep_of(Some(&enrolled()));
    let snaps = |w: &Rc<RefCell<World>>| {
        w.borrow()
            .pool
            .as_ref()
            .map(|p| p.snaps.len())
            .unwrap_or_default()
    };
    let before = snaps(&world);
    let mut agent = Agent::new(
        FakeZfs(world.clone()),
        Missing,
        keep.clone(),
        FakeClock(world.clone()),
        VOLUME,
        POOL,
    )
    .expect("the agent");
    let (out, err) = (Shared::default(), Shared::default());
    let clock = world.clone();
    let start = clock.borrow().now_ms;
    let mut go = move || clock.borrow().now_ms < start + 200_000;
    let code = schedule(
        &mut agent,
        Duration::from_secs(60),
        Kept::default(),
        &mut go,
        &mut out.clone(),
        &mut err.clone(),
    );
    assert_eq!(code, exit::PUBLISHED, "{}", err.text());
    let out = out.text();
    let rounds: Vec<&str> = out.lines().filter(|l| l.starts_with("round ")).collect();
    assert!(rounds.len() >= 3, "{out}");
    for line in &rounds {
        assert!(line.contains(" failed "), "{line}");
        assert!(line.contains(" begun=- "), "{line}");
        assert!(line.contains(" under_way=0 "), "{line}");
    }
    assert!(err.text().contains("no device"), "{}", err.text());
    assert_eq!(snaps(&world), before, "no snapshot taken");
    drop(agent);
    let record = crate::record::Keep::load(&keep).expect("read");
    let crate::record::Loaded::Present(record) = record else {
        panic!("{record:?}");
    };
    assert!(record.under_way.is_empty());
}

// `--keep-local` (M3.10) and its abort.

/// A record of the volume, enrolled, with a publish under way named
/// `name`.
fn with_under_way(name: &str) -> Record {
    let mut record = enrolled();
    record.under_way.push(Publish {
        name: name.into(),
        count: crate::record::Count {
            attachment: [2; 16],
            state: [1; 16],
            after: 1,
            load_guid: 3,
        },
        phase: crate::record::Phase::Intent,
        held: false,
        attempts: 0,
        stalls: 0,
        begun_ms: 1,
        person: None,
    });
    record
}

/// A keep asks `skyzfsd rebase --keep-local` with the agent's statement,
/// `--onto` and `--yes` as given; an abort asks `--keep-local --abort
/// --yes`, as `skyzfsd`'s usage names it, with no statement and no
/// `--onto`. Mutant: the kind not passed (a keep asked as a discard,
/// which would drop what the keep keeps).
#[test]
fn a_keep_and_its_abort_ask_skyzfsd_for_a_keep() {
    let base = ["rebase", "--dir", "/v", "--run-dir", "/r", "--keep-local"];
    let head = hex(&HEAD);
    let mut full: Vec<&str> = base.to_vec();
    full.extend(["--pool-exported=agent", "--onto", &head, "--yes"]);
    assert_eq!(skyzfsd_args(&asked_keep(Some(HEAD), true)), full);
    let mut dry: Vec<&str> = base.to_vec();
    dry.push("--pool-exported=agent");
    assert_eq!(skyzfsd_args(&asked_keep(None, false)), dry);
    let mut abort: Vec<&str> = base.to_vec();
    abort.extend(["--abort", "--yes"]);
    assert_eq!(skyzfsd_args(&asked_abort()), abort);

    let asked = asked_keep(Some(HEAD), true);
    let ran = run(
        &exported(),
        &keep_of(Some(&enrolled())),
        answering(&asked, 0, "rebased\n"),
        &asked,
    );
    assert_eq!(ran.code, exit::PUBLISHED, "{}", ran.err);
    assert_eq!(ran.host, [words(&asked)]);
    assert!(ran.host[0].contains(" --keep-local "), "{:?}", ran.host);
    assert!(!ran.host[0].contains("--discard-local"), "{:?}", ran.host);

    for asked in [asked_keep(Some(HEAD), true), asked_abort()] {
        let mutant = run_with(
            &exported(),
            &keep_of(Some(&enrolled())),
            answering(&asked, 0, ""),
            &asked,
            Mutants(Mutants::KIND_NOT_PASSED),
        );
        assert!(
            mutant.host[0].contains("--discard-local"),
            "{:?}",
            mutant.host
        );
        assert_ne!(mutant.host, [words(&asked)], "the mutant is caught");
    }
}

/// Every status of `skyzfsd rebase` for a keep and for its abort, mapped
/// as the discard's are (Q8's table) and 17 and 18 passed through with
/// the same meaning, for a discard too (`skyzfsd`'s one table). Mutant:
/// 17 and 18 mapped to 1, as any other status.
#[test]
fn a_keep_s_statuses_are_mapped_and_17_and_18_passed_through() {
    let cases = [
        (Some(0), exit::PUBLISHED),
        (Some(1), exit::ERROR),
        (Some(2), exit::USAGE),
        (Some(5), exit::DAEMON_HELD),
        (Some(12), exit::NO_STOP),
        (Some(17), exit::OLD_BASE),
        (Some(18), exit::NO_SPACE),
        (Some(3), exit::ERROR),
        (Some(13), exit::ERROR),
        (Some(14), exit::ERROR),
        (Some(16), exit::ERROR),
        (Some(19), exit::DOES_NOT_OPEN),
        (Some(20), exit::REFS_REFUSED),
        (Some(21), exit::ERROR),
        (None, exit::ERROR),
    ];
    for asked in [
        asked_keep(Some(HEAD), true),
        asked_keep(None, false),
        asked_abort(),
        asked(Some(HEAD), true),
    ] {
        for (status, code) in cases {
            assert_eq!(exit_of_skyzfsd(status), code, "{status:?}");
            let mut answer = output(status.unwrap_or(0), "rebased\n", "skyzfsd: rebase: why\n");
            answer.code = status;
            let mut host = Fake::default();
            host.give(&words(&asked), Ok(answer));
            let ran = run(&exported(), &keep_of(Some(&enrolled())), host, &asked);
            assert_eq!(ran.code, code, "{asked:?} {status:?}: {}", ran.err);
            assert_eq!(ran.host, [words(&asked)]);
            assert_eq!(ran.out, "rebased\n");
            let said = status.map_or("a signal".to_string(), |s| format!("status {s}"));
            assert!(
                ran.err.ends_with(&format!(
                    "skyzfsd: rebase: why\nskyzfs-agent: rebase: skyzfsd rebase exited with \
                     {said} (agent exit {code})\n"
                )),
                "{}",
                ran.err
            );
        }
    }
    let asked = asked_keep(Some(HEAD), true);
    for status in [17, 18] {
        let ran = run_with(
            &exported(),
            &keep_of(Some(&enrolled())),
            answering(&asked, status, ""),
            &asked,
            Mutants(Mutants::KEEP_STATUSES_AS_ERROR),
        );
        assert_eq!(ran.code, exit::ERROR, "the mutant maps {status} to 1");
        assert_ne!(ran.code, exit_of_skyzfsd(Some(status)), "and is caught");
    }
}

/// A keep, and its abort, with the volume's pool imported, or the pools
/// unread: 14, `skyzfsd` never run, the record as it was. Mutant: the
/// pool's check skipped for a keep (a discard still refuses).
#[test]
fn a_keep_with_the_pool_imported_is_refused_and_skyzfsd_not_run() {
    for asked in [asked_keep(Some(HEAD), true), asked_abort()] {
        let world = World::new(Mode::Idle);
        let keep = keep_of(Some(&enrolled()));
        refused_as(
            &asked,
            &world,
            &keep,
            exit::IMPORTED,
            "the volume's pool is imported",
        );
        assert_eq!(world.borrow().imported_reads, 1);

        let world = exported();
        world.borrow_mut().others = vec![other("renamed", POOL_GUID, &[("/dev/sdz", 9)])];
        refused_as(
            &asked,
            &world,
            &keep,
            exit::IMPORTED,
            "it has the enrolled pool GUID",
        );
        let world = exported();
        world.borrow_mut().others =
            vec![other("elsewhere", 5, &[("/dev/disk/by-id/u", LEAF_GUID)])];
        refused_as(
            &asked,
            &world,
            &keep,
            exit::IMPORTED,
            "it has the enrolled leaf GUID",
        );

        let world = exported();
        world.borrow_mut().imported_fails = Some(ZfsError::NotRun("zpool list: timed out".into()));
        refused_as(
            &asked,
            &world,
            &keep,
            exit::IMPORTED,
            "the imported pools could not be read",
        );

        let world = World::new(Mode::Idle);
        let mutant = run_with(
            &world,
            &keep,
            answering(&asked, 0, ""),
            &asked,
            Mutants(Mutants::KEEP_POOL_NOT_CHECKED),
        );
        assert_eq!(mutant.code, exit::PUBLISHED);
        assert_eq!(mutant.host, [words(&asked)], "the mutant ran skyzfsd");
    }
    let discard = asked(Some(HEAD), true);
    let ran = run_with(
        &World::new(Mode::Idle),
        &keep_of(Some(&enrolled())),
        answering(&discard, 0, ""),
        &discard,
        Mutants(Mutants::KEEP_POOL_NOT_CHECKED),
    );
    assert_eq!(ran.code, exit::IMPORTED, "the mutant is the keep's only");
}

/// A keep with a publish under way in the record: 1, naming it and why,
/// no pool read, no `skyzfsd` run, the record as it was. Mutant: not
/// refused for a keep (a discard still refuses).
#[test]
fn a_keep_with_a_publish_under_way_is_refused() {
    let world = exported();
    let keep = keep_of(Some(&with_under_way("skz-a")));
    let kept = asked_keep(Some(HEAD), true);
    let ran = refused_as(
        &kept,
        &world,
        &keep,
        exit::ERROR,
        "publishes under way: skz-a. A keep gives up the held cuts",
    );
    assert!(
        ran.err.contains("recover --name T --give-up"),
        "{}",
        ran.err
    );
    assert_eq!(world.borrow().imported_reads, 0);
    let dry = asked_keep(None, false);
    refused_as(&dry, &world, &keep, exit::ERROR, "publishes under way");

    let ran = run_with(
        &world,
        &keep,
        answering(&kept, 0, ""),
        &kept,
        Mutants(Mutants::KEEP_UNDER_WAY_TAKEN),
    );
    assert_eq!(ran.code, exit::PUBLISHED);
    assert_eq!(ran.host, [words(&kept)], "the mutant ran skyzfsd");
    let discard = asked(Some(HEAD), true);
    let ran = run_with(
        &world,
        &keep,
        answering(&discard, 0, ""),
        &discard,
        Mutants(Mutants::KEEP_UNDER_WAY_TAKEN),
    );
    assert_eq!(ran.code, exit::ERROR, "the mutant is the keep's only");
    assert!(ran.host.is_empty());
}

/// An abort is not refused for a publish under way: it loses nothing,
/// and it is the way back to a volume that serves, where the publish can
/// be given up. `skyzfsd` is asked the abort; the record is left as it
/// was, the publish in it.
#[test]
fn an_abort_is_not_refused_for_a_publish_under_way() {
    let world = exported();
    let keep = keep_of(Some(&with_under_way("skz-a")));
    let before = keep.0.borrow().record.clone();
    let asked = asked_abort();
    let ran = run(&world, &keep, answering(&asked, 0, "aborted\n"), &asked);
    assert_eq!(ran.code, exit::PUBLISHED, "{}", ran.err);
    assert_eq!(ran.host, [words(&asked)]);
    assert_eq!(world.borrow().imported_reads, 1, "the pool was checked");
    assert_eq!(keep.0.borrow().record, before);
}

/// A keep's directory held: 8; a record corrupt or another volume's: 6;
/// none runs anything.
#[test]
fn a_keep_s_record_directory_is_held_and_judged_first() {
    for asked in [asked_keep(Some(HEAD), true), asked_abort()] {
        let world = exported();
        let (out, err) = (Shared::default(), Shared::default());
        let mut host = Fake::default();
        let code = rebase::<MemKeep, _, _>(
            &asked,
            || Ok(VOLUME),
            |dir: &Path| Err(OpenError::Held(dir.to_path_buf())),
            &mut FakeZfs(world.clone()),
            &mut host,
            &mut out.clone(),
            &mut err.clone(),
        );
        assert_eq!(code, exit::HELD, "{}", err.text());
        assert!(host.ran.is_empty());
        assert_eq!(world.borrow().imported_reads, 0);

        let keep = MemKeep::default();
        keep.0.borrow_mut().record = Some(b"not a record".to_vec());
        refused_as(&asked, &world, &keep, exit::RECORD, "corrupt");
        let keep = keep_of(Some(&Record::new([7; 16])));
        refused_as(
            &asked,
            &world,
            &keep,
            exit::RECORD,
            "the record is of the volume",
        );
    }
}

/// A keep's dry run: `skyzfsd`'s lines as it printed them, the keep's
/// own among them, its `approve` line naming the agent's command with
/// `--keep-local`, exit 2. Mutant: the approval names `--discard-local`.
#[test]
fn a_keep_s_dry_run_passes_through_and_approves_a_keep() {
    let head = hex(&HEAD);
    let dry = format!(
        "head {head}\nhead_parent none\nbase {}\npending none\nrow absent\nlease none\n\
         held_copies_bytes 4096\npresent_bytes 8192\nabsent_bytes 1048576\n\
         first_cut_upload_bytes 1056768\nfree_needed_bytes 9000000\nfree_found_bytes unknown\n\
         chain_to_ancestor none within 1024 commits of each\nhistory head does not descend\n\
         liveness_warning the first cut is whole\nother_writer stop it first\n\
         approve skyzfsd rebase --dir /v --run-dir /r --keep-local --pool-exported=agent \
         --onto {head} --yes\n",
        hex(&[1; 32])
    );
    let (before, _) = dry.split_once("approve").expect("approve");
    let approve = format!(
        "approve skyzfs-agent rebase --volume /v --run /r --device /dev/ublkb0 --pool tank \
         --dir /d --keep-local --onto {head} --yes\n"
    );
    for onto in [None, Some(HEAD)] {
        let asked = asked_keep(onto, false);
        let ran = run(
            &exported(),
            &keep_of(Some(&enrolled())),
            answering(&asked, 2, &dry),
            &asked,
        );
        assert_eq!(ran.code, exit::USAGE, "{}", ran.err);
        assert_eq!(ran.out, format!("{before}{approve}"));
        assert!(
            ran.err.contains("exited with status 2 (agent exit 2)"),
            "{}",
            ran.err
        );
    }
    let asked = asked_keep(None, false);
    let mutant = run_with(
        &exported(),
        &keep_of(Some(&enrolled())),
        answering(&asked, 2, &dry),
        &asked,
        Mutants(Mutants::APPROVE_NAMES_DISCARD),
    );
    assert_ne!(
        mutant.out,
        format!("{before}{approve}"),
        "the mutant is caught"
    );
}

/// A keep's real run (`--yes`) is let run [`KEEP_LIMIT`]; a discard, an
/// abort and a keep's dry run [`SKYZFSD_LIMIT`]. Mutants: a keep within
/// the discard's limit (`KEEP_SHORT_LIMIT`), and a keep's dry run within
/// the keep's (`DRY_RUN_LONG_LIMIT`).
#[test]
fn a_keep_is_let_run_longer_than_a_discard() {
    let limit = |asked: &Rebase, mutants: Mutants| {
        let mut host = answering(asked, 0, "");
        let (out, err) = (Shared::default(), Shared::default());
        let keep = keep_of(Some(&enrolled()));
        rebase_with(
            asked,
            || Ok(VOLUME),
            |_: &Path| Ok(keep.clone()),
            &mut FakeZfs(exported()),
            &mut host,
            &mut out.clone(),
            &mut err.clone(),
            mutants,
        );
        host.ran.iter().map(|r| r.limit).collect::<Vec<_>>()
    };
    let none = Mutants::default();
    assert_eq!(limit(&asked_keep(Some(HEAD), true), none), [KEEP_LIMIT]);
    // A keep's dry run keeps the discard's limit: a hung one must not hold
    // the agent's directory lock for a day.
    assert_eq!(limit(&asked_keep(None, false), none), [SKYZFSD_LIMIT]);
    assert_eq!(
        limit(
            &asked_keep(None, false),
            Mutants(Mutants::DRY_RUN_LONG_LIMIT)
        ),
        [KEEP_LIMIT],
        "the dry-run mutant is caught"
    );
    assert_eq!(limit(&asked_abort(), none), [SKYZFSD_LIMIT]);
    assert_eq!(limit(&asked(Some(HEAD), true), none), [SKYZFSD_LIMIT]);
    assert!(KEEP_LIMIT > SKYZFSD_LIMIT);
    assert_eq!(
        limit(
            &asked_keep(Some(HEAD), true),
            Mutants(Mutants::KEEP_SHORT_LIMIT)
        ),
        [SKYZFSD_LIMIT],
        "the mutant is caught"
    );
}

/// M4.5f9 (the daemon plan's §1.9): `skyzfsd rebase` is given the key's
/// words after its own, for a discard, a keep and an abort; with a
/// source on standard input or in the environment, `--passphrase-stdin`,
/// the passphrase piped and the variable withheld; and the dry run's
/// `approve` line names the agent's own key options, never a passphrase.
#[test]
fn the_key_is_handed_to_skyzfsd_rebase_and_named_in_the_approve_line() {
    use crate::keys::{KeySource, Keys};
    let file = Keys {
        source: Some(KeySource::File("/k/pass".into())),
        slot: Some(4),
        ..Keys::default()
    };
    let with = |mut asked: Rebase, keys: &Keys| {
        asked.keys = keys.clone();
        asked
    };
    for asked in [
        with(asked(Some(HEAD), true), &file),
        with(asked_keep(None, false), &file),
        with(asked_abort(), &file),
    ] {
        let args = skyzfsd_args(&asked);
        assert_eq!(
            args[args.len() - 4..],
            ["--passphrase-file", "/k/pass", "--slot", "4"],
            "{args:?}"
        );
    }
    let plain = Keys {
        plain: true,
        ..Keys::default()
    };
    assert_eq!(
        skyzfsd_args(&with(asked(Some(HEAD), true), &plain)),
        skyzfsd_args(&asked(Some(HEAD), true)),
        "--plain gives skyzfsd nothing"
    );

    let name = "SKYZFS_AGENT_REBASE_FAKE";
    std::env::set_var(name, "rebase fake passphrase\n");
    let env = Keys {
        source: Some(KeySource::Env(name.into())),
        ..Keys::default()
    };
    let piped = with(asked(Some(HEAD), true), &env);
    let host = answering(&piped, 0, "rebased\n");
    let (out, err) = (Shared::default(), Shared::default());
    let mut host = host;
    let code = rebase_with(
        &piped,
        || Ok(VOLUME),
        |_: &Path| Ok(keep_of(Some(&enrolled()))),
        &mut FakeZfs(exported()),
        &mut host,
        &mut out.clone(),
        &mut err.clone(),
        Mutants::default(),
    );
    std::env::remove_var(name);
    assert_eq!(code, exit::PUBLISHED, "{}", err.text());
    assert!(words(&piped).ends_with(" --passphrase-stdin"));
    assert_eq!(host.ran.len(), 1);
    assert_eq!(host.ran[0].stdin, b"rebase fake passphrase");
    assert_eq!(
        host.withheld,
        [(words(&piped), Some(std::ffi::OsString::from(name)))]
    );

    let dry = with(asked_keep(None, false), &env);
    let shown = super::said_out(&dry, "head ab\napprove x\n", Mutants::default());
    assert!(
        shown.ends_with(&format!(
            "--keep-local --onto ab --yes --passphrase-env {name}\n"
        )),
        "{shown}"
    );
    let shown = super::said_out(
        &with(asked(None, false), &file),
        "head ab\napprove x\n",
        Mutants::default(),
    );
    assert!(
        shown.ends_with("--onto ab --yes --passphrase-file /k/pass --slot 4\n"),
        "{shown}"
    );
}
