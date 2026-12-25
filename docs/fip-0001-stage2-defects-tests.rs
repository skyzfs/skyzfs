
// Tests written with the stage 2 list of defects: each passes on the
// code at 319ce00f and fails under the defects its name gives. Appended
// to crates/skyzfs-local/src/inplace/state/tests.rs to run.

fn s2_region() -> MemRegion {
    MemRegion::new(words_for(BLOCKS, records_for(REFUSING_BOUND)))
}
fn s2_disk() -> Refusing {
    Refusing {
        disk: Disk {
            image: vec![0; BLOCKS as usize],
            copies: BTreeMap::new(),
        },
        refuse: false,
    }
}
fn s2_begin(region: &MemRegion) -> CutState<MemRegion> {
    CutState::begin(region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0))
}
fn s2_restore(region: &MemRegion) -> Option<CutState<MemRegion>> {
    region.revive();
    CutState::restore(region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0)).ok()
}
/// Write `value` to `block` as the store does.
fn s2_write(state: &mut CutState<MemRegion>, io: &mut Refusing, block: u64, value: u64) {
    state.change(block, 1, io).expect("the change");
    io.disk.image[block as usize] = value;
}
fn s2_content(state: &CutState<MemRegion>, io: &Refusing, cut: u64, block: u64) -> Option<u64> {
    match state.read(cut, block)? {
        Read::Image => Some(io.disk.image[block as usize]),
        Read::Copy(slot) => io.disk.copies.get(&slot).copied(),
        Read::Zero => Some(0),
        Read::Unchanged => None,
    }
}
/// Run `step`; whether a death ended it.
fn s2_dies(step: impl FnOnce()) -> bool {
    quiet_deaths();
    match catch_unwind(AssertUnwindSafe(step)) {
        Ok(()) => false,
        Err(e) if e.downcast_ref::<Lost>().is_some() => true,
        Err(e) => std::panic::resume_unwind(e),
    }
}

#[test]
fn s2_cs008_cs009_cs010_cuts_past_65536() {
    let region = s2_region();
    let (mut state, mut io) = (s2_begin(&region), s2_disk());
    for number in 1..=65_540u64 {
        assert_eq!(state.freeze(&marked(number), true), number);
        state.flushed(number);
        assert!(state.release(number));
    }
    s2_write(&mut state, &mut io, 5, 1);
    let cut = state.freeze(&marked(65_541), true);
    assert_eq!((state.held()[0].number, state.held()[0].lo), (65_541, 65_540));
    s2_write(&mut state, &mut io, 5, 2);
    assert_eq!(s2_content(&state, &io, cut, 5), Some(1));
}

#[test]
fn s2_cs011_a_begin_over_a_state_with_every_map_in_use() {
    let region = s2_region();
    let (old, _) = three_held(&region);
    drop(old);
    let (mut state, mut io) = (s2_begin(&region), s2_disk());
    for number in 1..=6u64 {
        let mut before = Vec::new();
        for block in [20, 30, 40, 50, 100] {
            before.push((block, io.disk.image[block as usize]));
        }
        let cut = state.freeze(&marked(number), true);
        state.flushed(cut);
        for &(block, _) in &before {
            s2_write(&mut state, &mut io, block, number * 1000 + block);
        }
        for &(block, want) in &before {
            assert_eq!(s2_content(&state, &io, cut, block), Some(want), "cut {cut}, block {block}");
        }
        assert!(state.release(cut));
    }
}

#[test]
fn s2_cs023_a_death_in_a_begin_from_an_intent_map() {
    for death in 0.. {
        let region = s2_region();
        region.die_at(death);
        let lost = s2_dies(|| {
            CutState::begin_with(
                region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0),
                Some(&[(0, 64), (128, 64)]), None,
            );
        });
        if !lost {
            break;
        }
        if let Some(mut state) = s2_restore(&region) {
            let cut = state.freeze(&marked(1), true);
            assert_eq!(state.map(cut).len(), 128, "a death at {death}");
        }
    }
}

#[test]
fn s2_cs057_cs058_a_mark_is_the_old_or_the_new_after_a_death() {
    for death in 0.. {
        let region = s2_region();
        let mut state = s2_begin(&region);
        state.set_mark(Some(&marked(1)));
        state.set_mark(Some(&marked(2)));
        region.die_at(death);
        if !s2_dies(|| state.set_mark(Some(&marked(3)))) {
            break;
        }
        let mark = s2_restore(&region).expect("the state").mark();
        assert!(mark == Some(marked(2)) || mark == Some(marked(3)), "a death at {death}: {mark:?}");
    }
}

#[test]
fn s2_cs063_a_death_in_a_freeze_leaves_the_mark_or_the_cut() {
    for death in 0.. {
        let region = s2_region();
        let mut state = s2_begin(&region);
        assert_eq!(state.freeze(&marked(1), true), 1);
        state.flushed(1);
        assert!(state.release(1));
        state.set_mark(Some(&marked(2)));
        region.die_at(death);
        if !s2_dies(|| {
            state.freeze(&marked(2), true);
        }) {
            break;
        }
        let state = s2_restore(&region).expect("the state");
        assert!(state.count() == 2 || state.mark() == Some(marked(2)), "a death at {death}");
    }
}

#[test]
fn s2_cs066_cs067_a_freeze_leaves_a_newer_mark() {
    for newer in [marked(9), State { txg: marked(1).txg, root: [7; ROOT_WORDS] }] {
        let region = s2_region();
        let mut state = s2_begin(&region);
        state.set_mark(Some(&marked(1)));
        state.set_mark(Some(&newer));
        state.freeze(&marked(1), true);
        assert_eq!(state.mark(), Some(newer));
    }
}

#[test]
fn s2_cs061_cs101_cs103_a_cut_says_whether_it_opens_as_itself() {
    for death in 0.. {
        let region = s2_region();
        let mut state = s2_begin(&region);
        assert_eq!(state.freeze(&marked(1), true), 1);
        state.flushed(1);
        assert!(state.release(1));
        region.die_at(death);
        let lost = s2_dies(|| {
            state.freeze(&marked(2), false);
        });
        let state = if lost { s2_restore(&region).expect("the state") } else { state };
        region.revive();
        if state.count() == 1 {
            continue;
        }
        if state.count() == 2 {
            assert!(!state.held()[0].itself, "a death at {death}");
            assert_eq!(state.newest_cut(), Some((marked(2), false)), "a death at {death}");
        }
        if !lost {
            let mut state = state;
            state.freeze(&marked(3), true);
            assert!(state.held()[0].itself, "cut 3 opens as itself");
            break;
        }
    }
}

#[test]
fn s2_cs126_the_next_lo_after_a_newer_cut_went() {
    let region = s2_region();
    let (mut state, mut io) = three_held(&region);
    io.refuse = true;
    state.change(32, 2, &mut io).expect("the change goes on");
    assert!(state.release(2));
    let cut = state.freeze(&marked(5), true);
    assert_eq!((cut, state.held()[0].lo), (5, 2));
}

#[test]
fn s2_cs132_a_death_in_a_release_leaves_one_cut_being_uploaded() {
    for death in 0.. {
        let region = s2_region();
        let (mut state, _) = three_held(&region);
        region.die_at(death);
        if !s2_dies(|| {
            state.release(2);
        }) {
            break;
        }
        let state = s2_restore(&region).expect("the state");
        let up = state.held().iter().filter(|c| c.phase == Phase::Uploading).count();
        assert_eq!(up, 1, "a death at {death}: {:?}", state.held());
    }
}

#[test]
fn s2_cs157_a_death_while_the_present_blocks_are_counted() {
    for death in 0.. {
        let region = s2_region();
        let mut state = s2_begin(&region);
        state.hold_present_only(true);
        assert_eq!(state.freeze(&marked(1), true), 1);
        state.flushed(1);
        assert!(state.release(1));
        region.die_at(death);
        if !s2_dies(|| {
            state.abandon_all_present(&[(10, 5), (130, 2)]);
        }) {
            break;
        }
        let mut state = s2_restore(&region).expect("the state");
        state.hold_present_only(true);
        let cut = state.freeze(&marked(2), true);
        assert!(!state.is_whole_cut(cut) || state.map(cut).len() == 7, "a death at {death}");
    }
}

#[test]
fn s2_cs169_after_a_death_every_cut_has_one_map_and_the_others_are_clean() {
    for death in 0.. {
        let region = s2_region();
        let (mut state, _) = three_held(&region);
        region.die_at(death);
        if !s2_dies(|| state.flushed(4)) {
            break;
        }
        let state = s2_restore(&region).expect("the state");
        for held in state.holds() {
            assert_eq!(held.parts.also, None, "a death at {death}: {:?}", held.cut);
        }
    }
}

#[test]
fn s2_cs202_a_second_write_after_a_newer_cut_went() {
    let region = s2_region();
    let (mut state, mut io) = (s2_begin(&region), s2_disk());
    for number in 1..=3 {
        s2_write(&mut state, &mut io, 20, number * 10);
        s2_write(&mut state, &mut io, 60 + number, number);
        assert_eq!(state.freeze(&marked(number), true), number);
        state.flushed(number);
        if number == 1 {
            assert!(state.release(1));
        }
    }
    // Cut 2 is being uploaded and has a copy of block 20; cut 3 goes.
    io.refuse = true;
    state.change(63, 1, &mut io).expect("the change goes on");
    io.refuse = false;
    assert_eq!(state.held().len(), 1);
    s2_write(&mut state, &mut io, 20, 40);
    assert_eq!(s2_content(&state, &io, 2, 20), Some(20));
    let state = s2_restore(&region).expect("the state");
    assert_eq!(s2_content(&state, &io, 2, 20), Some(20), "after a start");
}

#[test]
fn s2_cs229_a_death_while_the_cuts_that_need_a_failed_copy_go() {
    for death in 0.. {
        let region = s2_region();
        let (mut state, mut io) = three_held(&region);
        for block in 0..BLOCKS {
            io.disk.image[block as usize] = 1000 + block;
        }
        io.refuse = true;
        region.die_at(death);
        if !s2_dies(|| {
            state.change(32, 1, &mut io).expect("the change goes on");
        }) {
            break;
        }
        // The kernel issues the write again.
        let mut state = s2_restore(&region).expect("the state");
        s2_write(&mut state, &mut io, 32, 7);
        for cut in state.held() {
            if state.map(cut.number).contains(&32) {
                assert_eq!(s2_content(&state, &io, cut.number, 32), Some(1032), "a death at {death}");
            }
        }
    }
}
