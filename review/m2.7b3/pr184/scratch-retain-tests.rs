
/// Review of #184 (scratch, appended to
/// `crates/skyzfs-agent/src/engine/retain/tests.rs`; not product code).
/// After `forget` of a name stopped `other`, the next process's rounds
/// do not touch it: no stop told, its `@t` kept, its ref kept, no name
/// taken again, and it is out of the record.
#[test]
fn review184_after_forget_the_next_run_leaves_the_name_alone() {
    let (world, keep, names) = published(3);
    let t = names[0].clone();
    if let Some(r) = world.borrow_mut().refs.get_mut(&t) {
        r.commit = [0x77; 32];
    }
    let snaps = snaps_of(&world, &t);
    assert!(!snaps.is_empty());
    let mut a = agent(&world, &keep);
    a.set_keep(2);
    a.retain().expect("retained");
    assert_eq!(
        a.record()
            .published
            .iter()
            .find(|p| p.name == t)
            .and_then(|p| p.retire),
        Some(Retire::Other)
    );
    drop(a);
    change_record(&keep, |r| {
        r.forget(&t).expect("forgotten");
    });
    let mut b = agent(&world, &keep);
    b.set_keep(2);
    for _ in 0..4 {
        b.begin().expect("begun");
        b.settle(LIMIT).expect("settled");
        b.retain().expect("retained");
        world.borrow_mut().advance(Duration::from_secs(3));
    }
    assert!(
        b.outcomes().iter().all(|(n, _)| *n != t),
        "{:?}",
        b.outcomes()
    );
    assert_eq!(snaps_of(&world, &t), snaps);
    assert_eq!(
        world.borrow().refs.get(&t).map(|r| r.commit),
        Some([0x77; 32])
    );
    assert!(!b.record().names(&t));
    assert!(!retired(b.outcomes()).is_empty(), "{:?}", b.outcomes());
}

/// [`RETIRING_MAX`] names stopped `other` stop every mark (L3 of the
/// review of #179); one forgotten frees one mark at the next round.
#[test]
fn review184_a_forget_frees_one_mark() {
    let (world, keep, _) = published(3);
    change_record(&keep, |r| {
        let template = r.published[0].clone();
        r.published.clear();
        for i in 0..RETIRING_MAX + 5 {
            let mut p = template.clone();
            p.name = format!("{}x{i:03}", template.name);
            if i < RETIRING_MAX {
                p.retire = Some(Retire::Other);
            }
            r.published.push(p);
        }
    });
    let marks = |a: &FakeAgent| {
        a.record()
            .published
            .iter()
            .filter(|p| p.retire == Some(Retire::Ref))
            .count()
    };
    let away = world.borrow().now_ms + 3_600_000;
    world.borrow_mut().away_until = away;
    let mut a = agent(&world, &keep);
    a.set_keep(1);
    a.retain().expect("retained");
    assert_eq!(marks(&a), 0);
    drop(a);
    change_record(&keep, |r| {
        let first = r.published[0].name.clone();
        r.forget(&first).expect("forgotten");
    });
    let mut b = agent(&world, &keep);
    b.set_keep(1);
    b.retain().expect("retained");
    assert_eq!(marks(&b), 1);
}
