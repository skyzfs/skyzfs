// ---- Review's scratch test, PR 182 at a034d39. Appended to
// crates/skyzfs-agent/src/program/tests.rs in a scratch tree only.

/// The usage's `--keep N`: after each round (its own publish settled),
/// N+1 names published and none marked, in the steady state.
#[test]
fn review182_keep_n_leaves_n_plus_one_between_rounds() {
    for n in [1usize, 3] {
        let world = World::new(Mode::Idle);
        let keep = MemKeep::default();
        let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
        let kept = Kept {
            keep: n,
            ..Kept::default()
        };
        let mut seen = Vec::new();
        for _ in 0..8 {
            let now = mono(&world);
            let (_, out, err) = scheduled_kept(
                &mut agent,
                Duration::from_secs(60),
                kept,
                &mut until(&world, now + 30_000),
            );
            assert_eq!(rounds(&out).len(), 1, "{out}{err}");
            let published = &agent.record().published;
            let marked = published.iter().filter(|p| p.retire.is_some()).count();
            seen.push((published.len(), marked));
        }
        eprintln!("keep {n}: (published, marked) after each round: {seen:?}");
        for &(published, marked) in &seen[n + 1..] {
            assert_eq!((published, marked), (n + 1, 0), "keep {n}: {seen:?}");
        }
    }
}
