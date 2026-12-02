
/// Probe of the review of #191 (not for the tree), appended to
/// `engine/tests.rs`: what a restart at each failed round tells again,
/// while the daemon is away and once it is back (the sentence added to
/// `run`'s docs). Each round of phase B does what `schedule` does on a
/// round whose begin fails: begin, restart, settle, forget. Printed, not
/// asserted.
#[test]
fn zz_probe_restart_cost() {
    use crate::record::Person;
    let world = World::new(Mode::Idle);
    world.borrow_mut().plain_sync = true;
    let keep = MemKeep::default();
    let lines: Rc<RefCell<Vec<String>>> = Rc::default();
    let rebooted = Rc::new(Cell::new(false));
    let hook = {
        let (world, rebooted) = (world.clone(), rebooted.clone());
        move |point: Point, _: &str| {
            if point == ASKED && !rebooted.replace(true) {
                world.borrow_mut().restart(Restart::Reboot, None);
            }
            false
        }
    };
    let sink: Sink = {
        let lines = lines.clone();
        Box::new(move |n: &str, r: &Report| lines.borrow_mut().push(format!("report {n} {r:?}")))
    };
    let mut a = agent(&world, &keep)
        .with_points(Box::new(hook))
        .with_sink(sink);
    {
        let lines = lines.clone();
        a.set_outcome_sink(Box::new(move |n: &str, o: &Outcome| {
            lines.borrow_mut().push(format!("outcome {n} {o:?}"));
        }));
    }
    let t1 = a.begin().expect("t1");
    // Phase A: the daemon here; settled until t1's stall report is told.
    let mut go = {
        let lines = lines.clone();
        move || !lines.borrow().iter().any(|l| l.contains("NoProgress"))
    };
    let _ = a.settle_while(LIMIT, &mut go);
    let t2 = a.begin().expect("t2");
    {
        let mut files = keep.0.borrow_mut();
        let mut r = Record::decode(files.record.as_deref().expect("a record")).expect("decoded");
        for p in &mut r.under_way {
            if p.name == t2 {
                p.person = Some(Person::Stopped);
            }
        }
        files.record = Some(r.encode().expect("encoded"));
    }
    a.restart().expect("restart");
    let phase = |label: &str, lines: &Rc<RefCell<Vec<String>>>, world: &Rc<RefCell<World>>, from: (usize, usize)| {
        let l = lines.borrow();
        let w = world.borrow();
        let tagged = w.calls[from.1..].iter().filter(|c| **c == "tagged").count();
        println!("PROBE {label}: sweeps (tagged) {tagged}; lines {:?}", &l[from.0..]);
        (l.len(), w.calls.len())
    };
    let mut from = phase("A (daemon here)", &lines, &world, (0, 0));
    println!("PROBE t1 {t1} t2 {t2} (t2 recorded stopped for a person)");
    // Phase B: the daemon away; t1 too old, so that a report of the away
    // daemon (HeldAway) is due while its hold is held.
    world.borrow_mut().away_until = u64::MAX;
    let mut a = a.with_age_max(Duration::from_secs(1));
    for round in 1..=4 {
        let begun = a.begin();
        let restarted = a.restart();
        let settled = a.settle_while(Duration::from_secs(10), &mut || true);
        a.forget();
        println!("PROBE B round {round}: begin {begun:?}; restart {restarted:?}; settle {settled:?}");
        from = phase(&format!("B round {round}"), &lines, &world, from);
    }
    // Phase C: the daemon back, the age bound as it was; a restart, then
    // settled until t1 is asked anew.
    world.borrow_mut().away_until = 0;
    let mut a = a.with_age_max(plan::AGE_MAX);
    a.restart().expect("restart");
    let start = lines.borrow().len();
    let mut go = {
        let lines = lines.clone();
        move || !lines.borrow()[start..].iter().any(|l| l.contains("NoProgress"))
    };
    let settled = a.settle_while(Duration::from_secs(3600), &mut go);
    println!("PROBE C settle {settled:?}");
    from = phase("C (daemon back, one restart)", &lines, &world, from);
    // Phase D: no restart; settled until t1 is asked anew again.
    let start = lines.borrow().len();
    let stalls_before = a.record().publish(&t1).map(|p| p.stalls);
    let mut asked = 0u32;
    let mut go = {
        let keep = keep.clone();
        let t1 = t1.clone();
        move || {
            asked += 1;
            let r = Record::decode(keep.0.borrow().record.as_deref().unwrap_or_default()).ok();
            let now = r.and_then(|r| r.publish(&t1).map(|p| p.stalls));
            now == stalls_before && asked < 100_000
        }
    };
    let settled = a.settle_while(Duration::from_secs(3600), &mut go);
    println!("PROBE D settle {settled:?}; stalls {stalls_before:?} -> {:?}; lines since {}", a.record().publish(&t1).map(|p| p.stalls), lines.borrow().len() - start);
    let _ = phase("D (no restart)", &lines, &world, from);
}
