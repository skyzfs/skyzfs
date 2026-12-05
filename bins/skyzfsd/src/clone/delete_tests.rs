//! `skyzfsd delete --clone` in object storage, on a store in memory.

use std::panic::{catch_unwind, AssertUnwindSafe};

use skynbd_engine::{keys, Engine};
use skynbd_format::CommitKind;
use skynbd_refs::{Lease, LeaseOutcome, RefOp, RefStore, TxnOutcome};
use skynbd_store::ObjectStore;
use skyzfs_upload::publish::{encode_pin_row, pin_row_key, snap_ref, PIN_ROW_PREFIX};

use super::delete::{delete, now_ms, DeleteStep, Deleted, NotDeleted};
use super::pin_holder;
use super::tests::{block_on, clone_remote, source_remote, World, BLOCK, MANIFEST};
use crate::upload::engine_config;

/// Everything of the name `name` and its pins that the delete may touch.
#[derive(Debug, Clone, PartialEq, Eq)]
struct State {
    objects: Vec<String>,
    head: Option<skynbd_types::CommitHash>,
    rows: Vec<(String, Vec<u8>)>,
    lease: Option<Lease>,
    /// Every pin and pin row on the source: (ref, holders), (key, row).
    pins: Vec<(String, Vec<String>)>,
    pin_rows: Vec<(String, Vec<u8>)>,
}

fn state(world: &World, name: &str) -> State {
    let vol = clone_remote(name).id;
    let source = source_remote().id;
    let refs = world.refs();
    let objects = world.objects(vol).into_iter().map(|(key, _)| key).collect();
    let head = world.head(vol);
    block_on(async {
        let mut pins = Vec::new();
        for (ref_name, _) in refs.list(source).await.expect("the refs") {
            let mut holders = refs.pins(source, &ref_name).await.expect("the pins");
            holders.sort();
            pins.push((ref_name, holders));
        }
        // Pins on refs the source does not have.
        for snapshot in ["gone", "w"] {
            let ref_name = snap_ref(snapshot);
            let mut holders = refs.pins(source, &ref_name).await.expect("the pins");
            holders.sort();
            pins.push((ref_name, holders));
        }
        let mut pin_rows = refs
            .meta_list(source, PIN_ROW_PREFIX)
            .await
            .expect("the rows");
        pin_rows.sort();
        let mut rows = refs.meta_list(vol, "").await.expect("the rows");
        rows.sort();
        State {
            objects,
            head,
            rows,
            lease: refs.lease_get(vol).await.expect("the lease"),
            pins,
            pin_rows,
        }
    })
}

fn deleted(world: &World, name: &str, source: &str) -> Result<Deleted, NotDeleted> {
    block_on(delete(
        world.store.as_ref(),
        world.refs().as_ref(),
        &clone_remote(name),
        source,
        now_ms(),
        &|_| {},
    ))
}

/// The clone `name` as a daemon that served it leaves it: written and
/// committed, the row of its last upload written, its lease taken and
/// let go.
fn served(world: &World, name: &str) {
    let vol = clone_remote(name).id;
    let refs = world.refs();
    let taken = block_on(refs.lease_acquire(vol, "node-a", 30_000)).expect("taken");
    assert!(matches!(taken, LeaseOutcome::Acquired(_)), "{taken:?}");
    block_on(async {
        let mut engine = Engine::open(world.store.clone(), world.refs(), vol, engine_config(0))
            .await
            .expect("opened");
        engine.write(0, &[0x5a; BLOCK]).expect("a write");
        engine.commit(CommitKind::Flush).await.expect("a commit");
        let outcome = refs
            .transact(
                vol,
                vec![RefOp::MetaPut {
                    key: skyzfs_upload::ROW_KEY.into(),
                    value: vec![3; 82],
                }],
            )
            .await
            .expect("the row");
        assert_eq!(outcome, TxnOutcome::Committed);
        refs.lease_release(vol, "node-a").await.expect("released");
    });
}

/// Pin `snap/<snapshot>` of the source for the clone `name`, with the
/// pin's row where `row`, as a clone does.
fn pinned(world: &World, snapshot: &str, name: &str, pin: bool, row: bool) {
    let mut ops = Vec::new();
    if pin {
        ops.push(RefOp::Pin {
            name: snap_ref(snapshot),
            holder: pin_holder(name),
        });
    }
    if row {
        ops.push(RefOp::MetaPut {
            key: pin_row_key(snapshot, &pin_holder(name)),
            value: encode_pin_row(&world.commit),
        });
    }
    let outcome = block_on(world.refs().transact(source_remote().id, ops)).expect("pinned");
    assert_eq!(outcome, TxnOutcome::Committed);
}

/// What a deleted clone leaves: its commits and segments, no head, no
/// row, no superblock, no clone base, its lease row as it was, and no
/// pin or pin row of its name on the source.
fn assert_deleted(world: &World, name: &str, lease: Option<Lease>) {
    let vol = clone_remote(name).id;
    let now = state(world, name);
    assert_eq!(now.head, None, "{name}: no head");
    assert_eq!(now.rows, [], "{name}: no row");
    assert_eq!(now.lease, lease, "{name}: the lease row as it was");
    for key in [keys::superblock(vol, 0), keys::clone_base(vol)] {
        assert!(!now.objects.contains(&key), "{name}: {key} deleted");
    }
    let holder = pin_holder(name);
    for (ref_name, holders) in &now.pins {
        assert!(!holders.contains(&holder), "{name}: pin on {ref_name}");
    }
    for (key, _) in &now.pin_rows {
        assert!(!key.ends_with(&format!("/{holder}")), "{name}: {key}");
    }
}

/// A clone served and written is deleted: its head, the row of its last
/// upload, its clone base, its superblock and its pin with the pin's
/// row. Its commits and segments are left, its lease row kept, and the
/// pins of other clones on the same snapshot are not touched. The name
/// is then cloned again, of the same snapshot or of another, and the
/// lease taken anew is at a newer epoch.
#[test]
fn a_served_clone_is_deleted_and_its_name_cloned_again() {
    let world = World::new();
    let other = world.write_source(9, 0x73);
    world.publish("u", other, MANIFEST);
    world.clone("pg-clone", "t").expect("made");
    world.clone("neighbour", "t").expect("made");
    served(&world, "pg-clone");
    let vol = clone_remote("pg-clone").id;
    let lease = state(&world, "pg-clone").lease;
    let epoch = lease.as_ref().map(|lease| lease.epoch);
    let of_neighbour = |world: &World| {
        let vol = clone_remote("neighbour").id;
        (
            world.objects(vol),
            world.head(vol),
            world.pin_row("t", "neighbour"),
        )
    };
    let neighbour = of_neighbour(&world);
    assert!(neighbour.2.is_some());

    let done = deleted(&world, "pg-clone", "pg-data").expect("deleted");
    assert_eq!(
        done,
        Deleted {
            head: true,
            row: true,
            clone_base: true,
            superblock: true,
            pins: vec!["t".into()],
        }
    );
    assert_eq!(
        done.said("pg-data"),
        "its head, the row of its last upload, its clone base, its superblock and its pin on \
         the snapshot t of pg-data"
    );
    assert_deleted(&world, "pg-clone", lease);
    let left = state(&world, "pg-clone").objects;
    assert!(
        left.iter().any(|key| key.contains("/seg/")),
        "its segments are left: {left:?}"
    );
    assert!(
        left.iter().any(|key| key.contains("/commit/")),
        "its commits are left: {left:?}"
    );
    assert_eq!(of_neighbour(&world), neighbour, "another clone and its pin");
    assert_eq!(world.pins("t"), [pin_holder("neighbour")]);

    // Cloned again of another snapshot: made anew, and its lease's epoch
    // is above the deleted clone's.
    let again = world.clone("pg-clone", "u").expect("cloned again");
    assert_eq!(again.placed, crate::upload::Placed::Made);
    assert!(world.read(vol) != world.at_snapshot, "of u");
    let taken = block_on(world.refs().lease_acquire(vol, "node-b", 30_000)).expect("taken");
    let LeaseOutcome::Acquired(taken) = taken else {
        panic!("{taken:?}");
    };
    assert!(Some(taken.epoch) > epoch, "{taken:?} after {epoch:?}");
}

/// A second delete, and a delete of a name that never had anything,
/// find nothing to delete and change nothing.
#[test]
fn a_delete_of_a_name_with_nothing_left_finds_nothing() {
    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    deleted(&world, "pg-clone", "pg-data").expect("deleted");
    let after = state(&world, "pg-clone");
    let again = deleted(&world, "pg-clone", "pg-data").expect("again");
    assert!(again.nothing(), "{again:?}");
    assert_eq!(again.said("pg-data"), "nothing");
    assert_eq!(state(&world, "pg-clone"), after);

    let never = state(&world, "never");
    assert!(deleted(&world, "never", "pg-data")
        .expect("never")
        .nothing());
    assert_eq!(state(&world, "never"), never);
}

/// A delete cut off right after each step leaves the clone's pin on the
/// source for as long as any of its objects or its head is left (the
/// source keeps the blocks the clone reads), and the same command run
/// again deletes the rest and leaves what a whole delete leaves.
#[test]
fn a_delete_cut_off_after_each_step_is_finished_by_the_next() {
    for step in DeleteStep::ALL {
        let world = World::new();
        world.clone("pg-clone", "t").expect("made");
        served(&world, "pg-clone");
        let lease = state(&world, "pg-clone").lease;
        let vol = clone_remote("pg-clone").id;
        let cut = catch_unwind(AssertUnwindSafe(|| {
            block_on(delete(
                world.store.as_ref(),
                world.refs().as_ref(),
                &clone_remote("pg-clone"),
                "pg-data",
                now_ms(),
                &|reached| {
                    if reached == step {
                        panic!("killed at {}", reached.name());
                    }
                },
            ))
        }));
        assert!(cut.is_err(), "{step:?}: cut off");
        let left = state(&world, "pg-clone");
        let something = left.head.is_some()
            || left.objects.contains(&keys::superblock(vol, 0))
            || left.objects.contains(&keys::clone_base(vol));
        assert_eq!(
            world.pins("t").contains(&pin_holder("pg-clone")),
            something || step != DeleteStep::Pins,
            "{step:?}: {left:?}"
        );
        if something {
            assert!(
                world.pins("t").contains(&pin_holder("pg-clone")),
                "{step:?}: the pin is kept while the clone has anything left"
            );
        }
        let rest = deleted(&world, "pg-clone", "pg-data").expect("the rest");
        assert_eq!(
            rest.nothing(),
            step == DeleteStep::Pins,
            "{step:?}: {rest:?}"
        );
        assert!(!rest.head, "{step:?}: the head went first");
        assert_deleted(&world, "pg-clone", lease.clone());
    }
}

/// A clone whose lease is live is refused as in use, with nothing
/// deleted; once the lease is let go, it is deleted.
#[test]
fn a_clone_served_now_is_refused_as_in_use() {
    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    let vol = clone_remote("pg-clone").id;
    let taken = block_on(world.refs().lease_acquire(vol, "node-a", 30_000)).expect("taken");
    assert!(matches!(taken, LeaseOutcome::Acquired(_)), "{taken:?}");
    let before = state(&world, "pg-clone");
    let refused = deleted(&world, "pg-clone", "pg-data").expect_err("in use");
    let NotDeleted::InUse(why) = refused else {
        panic!("{refused:?}");
    };
    assert!(why.contains("names node-a at epoch"), "{why}");
    assert!(why.contains("Nothing was deleted"), "{why}");
    assert_eq!(state(&world, "pg-clone"), before);

    block_on(world.refs().lease_release(vol, "node-a")).expect("released");
    let lease = state(&world, "pg-clone").lease;
    assert!(!deleted(&world, "pg-clone", "pg-data")
        .expect("deleted")
        .nothing());
    assert_deleted(&world, "pg-clone", lease);
}

/// A name that is not a clone of the source named, or holds what the
/// delete does not take away, is refused with nothing deleted: a volume
/// `create` made, a clone named with another source, a superblock with
/// no head, no clone base and no pin (a create cut off), a clone with a
/// published snapshot of its own, a clone with a row the delete does
/// not know, and a clone named as its own source.
#[test]
fn a_name_that_is_not_a_clone_of_the_source_is_refused_with_nothing_deleted() {
    let world = World::new();
    let created = clone_remote("created");
    block_on(crate::upload::place(
        world.store.clone(),
        world.refs(),
        &created,
        super::tests::SIZE,
    ))
    .expect("made");
    world.clone("pg-clone", "t").expect("made");
    // A superblock alone.
    let alone = clone_remote("alone");
    block_on(async {
        let block = world
            .store
            .get(&keys::superblock(source_remote().id, 0), None)
            .await
            .expect("read");
        world
            .store
            .put(&keys::superblock(alone.id, 0), block)
            .await
            .expect("put");
    });
    // A clone with a snapshot of its own published.
    world.clone("published", "t").expect("made");
    let published = clone_remote("published").id;
    let head = world.head(published).expect("a head");
    let outcome = block_on(world.refs().transact(
        published,
        vec![RefOp::CasRef {
            name: snap_ref("x"),
            expected: None,
            new_commit: Some(head),
        }],
    ))
    .expect("published");
    assert_eq!(outcome, TxnOutcome::Committed);
    // A clone with a row of another kind.
    world.clone("rowed", "t").expect("made");
    let outcome = block_on(world.refs().transact(
        clone_remote("rowed").id,
        vec![RefOp::MetaPut {
            key: "skyzfs/other".into(),
            value: vec![1],
        }],
    ))
    .expect("a row");
    assert_eq!(outcome, TxnOutcome::Committed);

    for (name, source, says) in [
        ("created", "pg-data", "not a clone (a volume create made)"),
        ("pg-clone", "elsewhere", "a clone of another volume"),
        ("alone", "pg-data", "begun by another command"),
        ("published", "pg-data", "refs other than its head (snap/x)"),
        (
            "rowed",
            "pg-data",
            "rows this version does not delete (skyzfs/other)",
        ),
        ("pg-data", "pg-data", "not a clone of itself"),
    ] {
        let before = (state(&world, name), world.pins("t"));
        let refused = deleted(&world, name, source).expect_err(name);
        let NotDeleted::Refused(why) = refused else {
            panic!("{name}: {refused:?}");
        };
        assert!(why.contains(says), "{name}: {why}");
        assert!(why.ends_with("Nothing was deleted"), "{name}: {why}");
        assert_eq!((state(&world, name), world.pins("t")), before, "{name}");
    }
}

/// Every pin `clone:<name>` on the source is let go with its row, not
/// only the one on the snapshot the clone was made of (S5 of #210's
/// review): a stray pin on another snapshot with its row, a pin with no
/// row, and a row with no pin on a ref the source does not have. A name
/// under which only stray pins remain is accepted (M3 notes L4). Pins
/// of other names on the same snapshots are kept.
#[test]
fn every_pin_of_the_name_on_the_source_is_let_go_with_its_row() {
    let world = World::new();
    let other = world.write_source(9, 0x73);
    world.publish("u", other, MANIFEST);
    world.publish("v", other, MANIFEST);
    world.clone("pg-clone", "t").expect("made");
    pinned(&world, "u", "pg-clone", true, true);
    pinned(&world, "v", "pg-clone", true, false);
    pinned(&world, "gone", "pg-clone", false, true);
    pinned(&world, "u", "keeper", true, true);
    let done = deleted(&world, "pg-clone", "pg-data").expect("deleted");
    assert_eq!(done.pins, ["gone", "t", "u", "v"]);
    assert_deleted(&world, "pg-clone", None);
    assert_eq!(world.pins("u"), [pin_holder("keeper")]);
    assert!(world.pin_row("u", "keeper").is_some());

    // Only stray pins: a pin and its row on a ref the source no longer
    // has is found by its row.
    pinned(&world, "w", "stray", true, true);
    pinned(&world, "t", "stray", true, false);
    let done = deleted(&world, "stray", "pg-data").expect("deleted");
    assert_eq!(
        done,
        Deleted {
            pins: vec!["t".into(), "w".into()],
            ..Deleted::default()
        }
    );
    assert_deleted(&world, "stray", None);
}

/// `clone` takes a name whose clone was deleted, its lease row released
/// or run out, and refuses one with no head and a live lease, with
/// nothing pinned or made.
#[test]
fn a_clone_refuses_a_name_with_no_head_and_a_live_lease() {
    let world = World::new();
    let vol = clone_remote("pg-clone").id;
    let taken = block_on(world.refs().lease_acquire(vol, "node-a", 30_000)).expect("taken");
    assert!(matches!(taken, LeaseOutcome::Acquired(_)), "{taken:?}");
    let refused = world.clone("pg-clone", "t").expect_err("live");
    assert!(
        refused.contains("has no head and a live lease: it names node-a at epoch"),
        "{refused}"
    );
    assert!(world.pins("t").is_empty());
    let objects: Vec<String> = world.objects(vol).into_iter().map(|(key, _)| key).collect();
    assert_eq!(
        objects,
        [format!("{}refs", keys::volume_prefix(vol))],
        "nothing made but the refs object that holds the lease"
    );

    // Run out: taken.
    let short = clone_remote("short").id;
    block_on(world.refs().lease_acquire(short, "node-a", 1)).expect("taken");
    std::thread::sleep(std::time::Duration::from_millis(5));
    world
        .clone("short", "t")
        .expect("taken once the lease ran out");
}
