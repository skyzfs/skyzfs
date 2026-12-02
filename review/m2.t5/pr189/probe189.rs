
/// Probe of the review of #189 (not for the tree): every `asking` save
/// takes `slow_s`, so that no request is ever sent; how the publish ends,
/// how many skips there were and how many `not-sent` lines were told.
#[test]
fn zz_probe_every_save_slow() {
    let mut lines = Vec::new();
    for mode in [Mode::Idle, Mode::Abandoned, Mode::Busy] {
        for slow_s in [11_u64, 41] {
            let world = World::new(mode);
            let keep = MemKeep::default();
            let askings = Rc::new(Cell::new(0_u32));
            let hook = {
                let (world, askings) = (world.clone(), askings.clone());
                move |p: Point, _: &str| {
                    if p == (Point {
                        effect: Effect::Asking,
                        after: true,
                    }) {
                        askings.set(askings.get() + 1);
                        world.borrow_mut().advance(Duration::from_secs(slow_s));
                    }
                    false
                }
            };
            let mut a = Agent::new(
                FakeZfs(world.clone()),
                FakeDaemon(world.clone()),
                keep.clone(),
                FakeClock(world.clone()),
                VOLUME,
                POOL,
            )
            .expect("the agent")
            .with_points(Box::new(hook));
            let t = a.begin().expect("begun");
            let settled = a.settle(LIMIT);
            let not_sent: Vec<u64> = a
                .reports()
                .iter()
                .filter_map(|(n, r)| match r {
                    Report::NotSent(ms) if *n == t => Some(*ms),
                    _ => None,
                })
                .collect();
            let others: Vec<String> = a
                .reports()
                .iter()
                .filter(|(_, r)| !matches!(r, Report::NotSent(_)))
                .map(|(n, r)| format!("{n} {r:?}"))
                .collect();
            let outcomes: Vec<String> = a
                .outcomes()
                .iter()
                .map(|(n, o)| format!("{n} {o:?}"))
                .collect();
            let w = world.borrow();
            let sent = w.calls.iter().filter(|c| **c == "publish").count();
            lines.push(format!(
                "PROBE {mode:?} slow={slow_s}: settled {settled:?}; outcomes {outcomes:?}; askings {}; sent {sent}; not-sent told {} {:?}; other reports {others:?}",
                askings.get(),
                not_sent.len(),
                not_sent
            ));
        }
    }
    for l in &lines {
        println!("{l}");
    }
}
