//! The bar, the periodic scrub, the pass-through and the agent's own
//! scrub on the fake world (M3.8, step 6).

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use super::super::fake::{
    FakeClock, FakeDaemon, FakeZfs, MemKeep, Mode, World, EPOCH_MS, POOL, VOLUME,
};
use super::*;
use crate::hold::{Held, Hold};

type FakeAgent = Agent<FakeZfs, FakeDaemon, MemKeep, FakeClock>;

fn agent(world: &Rc<RefCell<World>>) -> FakeAgent {
    Agent::new(
        FakeZfs(world.clone()),
        FakeDaemon(world.clone()),
        MemKeep::default(),
        FakeClock(world.clone()),
        VOLUME,
        POOL,
    )
    .expect("the agent")
}

const HELD: Held = Held {
    writes: 3,
    oldest_ms: 4_000,
    hold: Hold::FreeSpace,
};

/// A world whose daemon shows a status: a `cache` volume or not, with
/// writes held or not.
fn world(cache: bool, held: bool) -> Rc<RefCell<World>> {
    let world = World::new(Mode::Idle);
    world.borrow_mut().status = Some(Shown {
        cache,
        held: held.then_some(HELD),
    });
    world
}

fn args(command: Barred) -> Vec<String> {
    match command {
        Barred::Scrub | Barred::Reopen => vec![POOL.into()],
        Barred::Split => vec![POOL.into(), "tank2".into()],
        Barred::Attach => vec![POOL.into(), "/dev/sdb".into(), "/dev/sdc".into()],
        _ => vec![POOL.into(), "/dev/sdb".into()],
    }
}

fn person_asks(world: &Rc<RefCell<World>>, command: Barred) -> Result<Option<String>, Error> {
    person(
        &mut FakeZfs(world.clone()),
        &mut FakeDaemon(world.clone()),
        POOL,
        command,
        &args(command),
    )
}

/// Each barred command a person asks through the agent is refused while
/// the daemon holds a write, with the reason, and nothing runs; once the
/// hold has ended it runs as asked. Mutants: the bar dropped for any
/// command; a command run and then refused; the reason without the
/// command or the hold.
#[test]
fn a_persons_barred_command_is_refused_during_a_hold() {
    for command in Barred::ALL {
        let world = world(true, true);
        match person_asks(&world, command) {
            Err(Error::Held(why)) => {
                assert!(
                    why.starts_with(&format!("`zpool {command}` on {POOL} is barred: ")),
                    "{why}"
                );
                assert!(why.contains("holds 3 writes (hold free_space"), "{why}");
            }
            other => panic!("{command}: {other:?}"),
        }
        assert!(world.borrow().barred.is_empty(), "{command} ran");
        assert!(world.borrow().scrub_told.is_empty(), "{command} told");
        world.borrow_mut().status = Some(Shown {
            cache: true,
            held: None,
        });
        assert!(person_asks(&world, command).is_ok(), "{command}");
        let line = format!("zpool {command} {}", args(command).join(" "));
        assert_eq!(world.borrow().barred, [(EPOCH_MS, line)], "{command}");
    }
}

/// A status that cannot be read bars as a hold does; no status (no
/// daemon, or one before the holds) bars nothing, on a `complete`
/// volume as on a `cache` one. Mutants: an unread status taken as no
/// hold; a `complete` volume's hold not barring.
#[test]
fn an_unread_status_bars_and_no_status_does_not() {
    let unread = world(true, false);
    unread.borrow_mut().status_fails = true;
    match person_asks(&unread, Barred::Clear) {
        Err(Error::Held(why)) => assert!(why.contains("could not be read"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert!(unread.borrow().barred.is_empty());
    let none = World::new(Mode::Idle);
    assert!(person_asks(&none, Barred::Clear).is_ok());
    let complete = world(false, true);
    assert!(matches!(
        person_asks(&complete, Barred::Online),
        Err(Error::Held(_))
    ));
}

/// A person's scrub that starts one tells the daemon first; one that
/// stops or pauses tells nothing; a daemon that refuses the
/// pass-through is said and the scrub runs all the same. Mutants: the
/// scrub before the tell; `-s` told as a scrub that runs; a refusal
/// that stops the scrub.
#[test]
fn a_persons_scrub_tells_the_daemon_first() {
    let world = world(true, false);
    assert_eq!(person_asks(&world, Barred::Scrub).expect("run"), None);
    assert_eq!(world.borrow().scrub_told, [true]);
    let log = world.borrow().log.clone();
    let told = log.iter().position(|l| l == "scrub running=yes");
    let scrub = log.iter().position(|l| l == "zpool scrub tank");
    assert!(
        told.zip(scrub).is_some_and(|(told, scrub)| told < scrub),
        "the tell before the scrub: {log:?}"
    );
    for stop in ["-s", "-p", "-ws"] {
        let args = [stop.to_string(), POOL.to_string()];
        assert!(!starts_scrub(Barred::Scrub, &args), "{stop}");
    }
    assert!(starts_scrub(Barred::Scrub, &["-w".into(), POOL.into()]));
    assert!(!starts_scrub(Barred::Clear, &[POOL.into()]));
    world.borrow_mut().scrub_refused = true;
    let said = person_asks(&world, Barred::Scrub).expect("run");
    assert!(
        said.as_deref()
            .is_some_and(|s| s.contains("read through the cache")),
        "{said:?}"
    );
    assert_eq!(world.borrow().barred.len(), 2);
}

fn tend(agent: &mut FakeAgent, every: Option<Duration>) -> (Result<Tended, Error>, Vec<String>) {
    let mut said = Vec::new();
    let tended = agent.tend(every, &mut || true, &mut |line: &str| {
        said.push(line.to_string())
    });
    (tended, said)
}

const DAY: Duration = Duration::from_secs(24 * 3600);

/// The agent's own scrub waits while the daemon holds a write, says why
/// once, and begins once the hold ends; then records its time. Mutants:
/// the scrub run during the hold; no wait (the scrub refused instead);
/// the reason said at each look; the time not recorded.
#[test]
fn the_agents_own_scrub_waits_for_the_hold_to_end() {
    let world = world(true, true);
    world.borrow_mut().hold_ends_at = Some(EPOCH_MS + 7_500);
    let mut agent = agent(&world);
    let (tended, said) = tend(&mut agent, Some(DAY));
    let tended = tended.expect("tended");
    assert_eq!(tended.scrubbed, Some(Scrubbed::Begun { waited_ms: 8_000 }));
    assert_eq!(tended.periodic, None, "nothing set during a hold");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].starts_with("the agent's own scrub of tank waits for the hold's end: `zpool scrub` on tank is barred: "),
        "{said:?}"
    );
    let w = world.borrow();
    assert_eq!(
        w.barred,
        [(EPOCH_MS + 8_000, "zpool scrub tank".to_string())]
    );
    assert_eq!(w.scrub_told, [true]);
    assert_eq!(
        w.user_props.get(SCRUBBED).map(String::as_str),
        Some((EPOCH_MS + 8_000).to_string().as_str())
    );
}

/// An end asked while the own scrub waits begins nothing; the next round
/// asks again. A scrub under way once the wait is over is not begun
/// again. Mutants: the wait not asking `go`; a scrub begun on one under
/// way.
#[test]
fn the_own_scrub_that_waits_yields_to_an_end() {
    let world = world(true, true);
    let mut agent = agent(&world);
    let mut asked = 0;
    let scrubbed = agent.scrub_own(
        &mut || {
            asked += 1;
            asked < 3
        },
        &mut |_| {},
    );
    assert_eq!(scrubbed.expect("waited"), Scrubbed::Waiting);
    assert!(world.borrow().barred.is_empty());
    world.borrow_mut().status = Some(Shown {
        cache: true,
        held: None,
    });
    world.borrow_mut().scrubbing = true;
    let scrubbed = agent.scrub_own(&mut || true, &mut |_| {});
    assert_eq!(scrubbed.expect("looked"), Scrubbed::Running);
    assert!(world.borrow().barred.is_empty());
}

/// The own scrub is due where it has never run, where its time is a
/// period or more in the past, or ahead of the clock; not within the
/// period, not while a scrub is under way, not on a `complete` volume,
/// and not without `--scrub-every-s`. Mutants: the period not read; a
/// scrub on a `complete` volume.
#[test]
fn the_own_scrub_is_due_once_a_period() {
    let cases = [
        (None, true),
        (Some(EPOCH_MS - DAY.as_millis() as u64), true),
        (Some(EPOCH_MS - 1_000), false),
        (Some(EPOCH_MS + 60_000), true),
    ];
    for (then, due) in cases {
        let world = world(true, false);
        if let Some(then) = then {
            world
                .borrow_mut()
                .user_props
                .insert(SCRUBBED.into(), then.to_string());
        }
        let (tended, _) = tend(&mut agent(&world), Some(DAY));
        let begun = tended.expect("tended").scrubbed;
        assert_eq!(begun.is_some(), due, "{then:?}");
    }
    let running = world(true, false);
    running.borrow_mut().scrubbing = true;
    let (tended, _) = tend(&mut agent(&running), Some(DAY));
    assert_eq!(tended.expect("tended").scrubbed, None);
    for (world, every) in [(world(false, false), Some(DAY)), (world(true, false), None)] {
        let (tended, _) = tend(&mut agent(&world), every);
        assert_eq!(tended.expect("tended").scrubbed, None);
        assert!(world.borrow().barred.is_empty());
    }
}

/// On a `cache` volume the periodic scrub is set off, its local value
/// recorded first, and set off again while the record is there; on a
/// `complete` volume with the record, restored as recorded and the
/// record removed. Mutants: the record written after the change; the
/// value not restored (inherited where it was set); set off on a
/// `complete` volume.
#[test]
fn the_periodic_scrub_is_turned_off_and_restored() {
    for was in [None, Some("auto")] {
        let world = world(true, false);
        if let Some(was) = was {
            world
                .borrow_mut()
                .user_props
                .insert(PERIODIC_SCRUB.into(), was.into());
        }
        let mut agent = agent(&world);
        let (tended, _) = tend(&mut agent, None);
        assert_eq!(
            tended.expect("tended").periodic,
            Some(Periodic::Off {
                was: was.map(String::from)
            })
        );
        let sets: Vec<String> = world
            .borrow()
            .log
            .iter()
            .filter(|l| l.starts_with("zfs "))
            .cloned()
            .collect();
        assert_eq!(
            sets,
            [
                format!("zfs set {PERIODIC_SCRUB_WAS}={} tank", was.unwrap_or("-")),
                format!("zfs set {PERIODIC_SCRUB}=disable tank"),
            ]
        );
        // Off already: nothing more.
        let (tended, _) = tend(&mut agent, None);
        assert_eq!(tended.expect("tended").periodic, None);
        // A crash between the record and the change: the next round
        // sets it off, and keeps the record.
        world.borrow_mut().user_props.remove(PERIODIC_SCRUB);
        let (tended, _) = tend(&mut agent, None);
        assert_eq!(
            tended.expect("tended").periodic,
            Some(Periodic::Off {
                was: was.map(String::from)
            })
        );
        // The volume promoted: restored as recorded.
        world.borrow_mut().status = Some(Shown {
            cache: false,
            held: None,
        });
        let (tended, _) = tend(&mut agent, None);
        assert_eq!(
            tended.expect("tended").periodic,
            Some(Periodic::Restored {
                to: was.map(String::from)
            })
        );
        let props = world.borrow().user_props.clone();
        assert_eq!(props.get(PERIODIC_SCRUB).map(String::as_str), was);
        assert_eq!(props.get(PERIODIC_SCRUB_WAS), None);
        let (tended, _) = tend(&mut agent, None);
        assert_eq!(tended.expect("tended").periodic, None);
    }
}

/// During a hold nothing is set and nothing told; with no status,
/// nothing is read of the pool at all; an unread status is the round's
/// error. Mutants: the property set during a hold (a `zfs set` waits
/// for the release); the pass-through told during it.
#[test]
fn nothing_is_tended_during_a_hold_or_with_no_status() {
    let held = world(true, true);
    let mut agent = agent(&held);
    let (tended, said) = tend(&mut agent, None);
    let tended = tended.expect("tended");
    assert_eq!((tended.periodic, tended.scrubbing), (None, None));
    assert!(said.is_empty());
    assert!(held.borrow().user_props.is_empty());
    assert!(held.borrow().scrub_told.is_empty());
    let none = World::new(Mode::Idle);
    let log = none.borrow().log.len();
    let (tended, _) = tend(&mut self::agent(&none), Some(DAY));
    assert_eq!(tended.expect("tended"), Tended::default());
    assert_eq!(none.borrow().log.len(), log);
    let unread = world(true, false);
    unread.borrow_mut().status_fails = true;
    assert!(matches!(
        tend(&mut self::agent(&unread), None).0,
        Err(Error::Daemon(_))
    ));
}

/// On a `cache` volume with no write held, each round tells the daemon
/// whether a scrub is under way; a refusal is said once while it stays
/// the same. On a `complete` volume nothing is told. Mutants: the state
/// not told; the refusal said at each round.
#[test]
fn each_round_tells_the_daemon_whether_a_scrub_runs() {
    let world = world(true, false);
    let mut agent = agent(&world);
    let (tended, said) = tend(&mut agent, None);
    assert_eq!(tended.expect("tended").scrubbing, Some(false));
    assert!(said.is_empty());
    world.borrow_mut().scrubbing = true;
    world.borrow_mut().scrub_refused = true;
    let (_, said) = tend(&mut agent, None);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("refused malformed"), "{said:?}");
    let (_, said) = tend(&mut agent, None);
    assert!(said.is_empty(), "{said:?}");
    assert_eq!(world.borrow().scrub_told, [false, true, true]);
    let complete = self::world(false, false);
    let (tended, _) = tend(&mut self::agent(&complete), None);
    assert_eq!(tended.expect("tended").scrubbing, None);
    assert!(complete.borrow().scrub_told.is_empty());
}
