// ---- Review's scratch test, PR 182 at a034d39. Appended to
// crates/skyzfs-agent/src/engine/retain/tests.rs in a scratch tree only
// (after the head's `RetireRefused`).

/// A retire refused `stopped`, or not answered, ends the round's retires
/// and not the members' destroys of a name whose ref is already retired
/// (`Retire::Members`): those ask nothing of the daemon. Mutants: N1-f
/// (`stopped` skips them too) and the next look's T2 (`silent` does).
#[test]
fn review182_a_stopped_or_silent_retire_leaves_the_members_destroys_on() {
    for code in [
        skyzfs_control::Code::Stopped,
        skyzfs_control::Code::NoAnswer,
    ] {
        let (world, keep, names) = published(3);
        let counted = Rc::default();
        let mut a = Agent::new(
            FakeZfs(world.clone()),
            RetireRefused {
                daemon: FakeDaemon(world.clone()),
                code,
                retires: Rc::clone(&counted),
            },
            keep.clone(),
            FakeClock(world.clone()),
            VOLUME,
            POOL,
        )
        .expect("the agent");
        a.set_keep(1);
        let (first, second) = (names[0].clone(), names[1].clone());
        a.commit(Effect::Retain, |r| {
            for p in &mut r.published {
                if p.name == first {
                    p.retire = Some(Retire::Ref);
                }
                if p.name == second {
                    p.retire = Some(Retire::Members);
                }
            }
        })
        .expect("saved");
        assert!(!snaps_of(&world, &second).is_empty());
        a.retain().expect("retained");
        assert_eq!(counted.get(), 1, "{code:?}");
        assert!(
            snaps_of(&world, &second).is_empty(),
            "{code:?}: members kept"
        );
        assert!(!a.record().names(&second), "{code:?}");
        assert!(!snaps_of(&world, &first).is_empty(), "{code:?}");
    }
}
