// Probe of the next look at #191 (P1's retention clause): appended to
// crates/skyzfs-agent/src/engine/retain/tests.rs of a scratch worktree at
// 8cd4fca, run alone, then the file restored. Not a test of the pull
// request.
//
// With the daemon away, a retire is not answered and retention tells
// `not-retired`. A round of `run` that fails restarts the agent
// (`Agent::restart` clears `retention.told`) and then retains: the line
// is told again each round. Without the restart, it is told once.

#[test]
fn zz_probe_retention_told_again_after_each_restart() {
    for with_restart in [true, false] {
        let (world, keep, _names) = published(2);
        world.borrow_mut().away_until = u64::MAX;
        let lines = Rc::new(RefCell::new(Vec::<String>::new()));
        let seen = lines.clone();
        let mut a = agent(&world, &keep).with_sink(Box::new(move |n: &str, r: &Report| {
            if matches!(r, Report::NotRetired(_)) {
                seen.borrow_mut().push(n.to_string());
            }
        }));
        a.set_keep(1);
        let mut per_round = Vec::new();
        for _ in 0..4 {
            let before = lines.borrow().len();
            if with_restart {
                a.restart().expect("restarted");
            }
            a.retain().expect("retained");
            a.forget();
            world.borrow_mut().advance(Duration::from_secs(60));
            per_round.push(lines.borrow().len() - before);
        }
        println!("PROBE restart={with_restart} not-retired lines per round {per_round:?}");
    }
}
