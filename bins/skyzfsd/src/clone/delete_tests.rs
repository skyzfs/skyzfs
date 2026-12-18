//! `skyzfsd delete --clone` in object storage, on a store in memory.

use std::panic::{catch_unwind, AssertUnwindSafe};

use skynbd_engine::{keys, Engine};
use skynbd_format::CommitKind;
use skynbd_refs::{Lease, LeaseOutcome, RefOp, RefStore, TxnOutcome};
use skynbd_store::ObjectStore;
use skyzfs_upload::publish::{encode_pin_row, pin_row_key, snap_ref, PIN_ROW_PREFIX};

use super::delete::{delete, now_ms, DeleteStep, Deleted, NotDeleted, HOLDER};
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
        let mut engine = Engine::open(
            world.store.clone(),
            world.refs(),
            vol,
            engine_config(0, skynbd_engine::Encryption::Plain),
        )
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

/// The objects under the clone `name`'s prefix that the delete takes
/// top-down (M4.4, Q6): all but its refs object, its superblock and its
/// clone base.
fn more(world: &World, name: &str) -> u64 {
    let vol = clone_remote(name).id;
    world
        .objects(vol)
        .into_iter()
        .filter(|(key, _)| {
            *key != skynbd_refs::refs_key(vol)
                && *key != keys::superblock(vol, 0)
                && *key != keys::clone_base(vol)
        })
        .count() as u64
}

/// What a deleted clone leaves: nothing under its prefix but its refs
/// object (its commits, nodes and segments deleted top-down, M4.4), no
/// head, no row, its lease row as it was, and no pin or pin row of its
/// name on the source.
fn assert_deleted(world: &World, name: &str, lease: Option<Lease>) {
    let vol = clone_remote(name).id;
    let now = state(world, name);
    let left: Vec<&String> = now
        .objects
        .iter()
        .filter(|key| **key != skynbd_refs::refs_key(vol))
        .collect();
    assert_eq!(left, Vec::<&String>::new(), "{name}: nothing left");
    assert_eq!(now.head, None, "{name}: no head");
    assert_eq!(now.rows, [], "{name}: no row");
    assert_eq!(
        now.lease,
        fenced_from(lease),
        "{name}: the lease row taken over by the delete and let go"
    );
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

/// The lease row a delete leaves where `before` was the row it found:
/// the delete's, released, at epoch 1 where there was none (a clone
/// never served), at the next epoch where another holder had it, or at
/// the same where the delete held it already (one cut off).
fn fenced_from(before: Option<Lease>) -> Option<Lease> {
    Some(Lease {
        holder: HOLDER.to_owned(),
        epoch: match before {
            None => 1,
            Some(before) if before.holder == HOLDER => before.epoch,
            Some(before) => before.epoch + 1,
        },
        expires_at_ms: 0,
    })
}

/// A clone served and written is deleted: its head, the row of its last
/// upload, its clone base, its superblock, its commits, nodes and
/// segments (top-down, M4.4) and its pin with the pin's row. Its lease
/// row is kept but taken
/// over at a newer epoch, so that the daemon that served it can neither
/// renew its lease nor commit under it (the lead's ruling on #233's
/// question 1), and the pins of other clones on the same snapshot are
/// not touched. The name is then cloned again, of the same snapshot or
/// of another, and the lease taken anew is at a newer epoch still.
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
    let Some(epoch) = lease.as_ref().map(|lease| lease.epoch) else {
        panic!("served: {lease:?}");
    };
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
    let objects = more(&world, "pg-clone");
    let kinds = state(&world, "pg-clone").objects;
    for kind in ["/seg/", "/commit/", "/node/"] {
        assert!(
            kinds.iter().any(|key| key.contains(kind)),
            "{kind}: {kinds:?}"
        );
    }

    let done = deleted(&world, "pg-clone", "pg-data").expect("deleted");
    assert_eq!(
        done,
        Deleted {
            fenced: Some(epoch + 1),
            head: true,
            row: true,
            base_pin: false,
            clone_base: true,
            superblock: true,
            objects,
            pins: vec!["t".into()],
            stray: Vec::new(),
            ages: Default::default(),
            readers: Vec::new(),
        }
    );
    assert_eq!(
        done.said("pg-data"),
        format!(
            "its lease, taken over at epoch {}, its head, the row of its last upload, its \
             superblock, its clone base, {objects} more objects and its pin on the snapshot t \
             of pg-data",
            epoch + 1
        )
    );
    assert_deleted(&world, "pg-clone", lease);
    assert_eq!(of_neighbour(&world), neighbour, "another clone and its pin");
    assert_eq!(world.pins("t"), [pin_holder("neighbour")]);
    old_daemon_fenced(&world, vol, epoch);

    // Cloned again of another snapshot: made anew, and its lease's epoch
    // is above the deleted clone's.
    let again = world.clone("pg-clone", "u").expect("cloned again");
    assert_eq!(again.placed, crate::upload::Placed::Made);
    assert!(world.read(vol) != world.at_snapshot, "of u");
    // D1 of #233's review: the clone run again (one cut off after its
    // head) finds what it made, though the lease row names the delete.
    let found = world.clone("pg-clone", "u").expect("cloned a second time");
    assert_eq!(found.placed, crate::upload::Placed::Found);
    assert_eq!(found.commit, again.commit);
    let taken = block_on(world.refs().lease_acquire(vol, "node-b", 30_000)).expect("taken");
    let LeaseOutcome::Acquired(taken) = taken else {
        panic!("{taken:?}");
    };
    assert_eq!(taken.epoch, epoch + 2, "{taken:?} after {epoch}");
    old_daemon_fenced(&world, vol, epoch);
}

/// The daemon `node-a` that served the volume at `epoch` can neither
/// renew its lease nor commit under it.
fn old_daemon_fenced(world: &World, vol: skynbd_types::VolumeId, epoch: u64) {
    let refs = world.refs();
    let renewed = block_on(refs.lease_renew(vol, "node-a", epoch, 30_000)).expect("asked");
    assert!(
        matches!(renewed, skynbd_refs::RenewOutcome::NotHeld(_)),
        "{renewed:?}"
    );
    let committed = block_on(refs.transact_as(
        vol,
        vec![RefOp::MetaPut {
            key: skyzfs_upload::ROW_KEY.into(),
            value: vec![4; 82],
        }],
        "node-a",
        epoch,
    ));
    assert!(
        matches!(committed, Err(skynbd_refs::RefError::LeaseLost { .. })),
        "{committed:?}"
    );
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
        // The lease is the delete's, live: the old daemon is fenced, and
        // a serve or a clone of the name is refused until the same
        // command runs again.
        let held = left.lease.clone().expect("a lease row");
        assert_eq!(held.holder, HOLDER, "{step:?}");
        assert!(held.expires_at_ms > now_ms(), "{step:?}: {held:?}");
        let Some(epoch) = lease.as_ref().map(|lease| lease.epoch) else {
            panic!("served: {lease:?}");
        };
        assert_eq!(held.epoch, epoch + 1, "{step:?}");
        old_daemon_fenced(&world, vol, epoch);
        let serve = block_on(world.refs().lease_acquire(vol, "node-b", 30_000)).expect("asked");
        assert!(
            matches!(serve, LeaseOutcome::Held(_)),
            "{step:?}: {serve:?}"
        );
        let refused = world
            .clone("pg-clone", "t")
            .expect_err("held by the delete");
        assert!(refused.contains("held by a delete"), "{step:?}: {refused}");
        let refused = create(&world, "pg-clone").expect_err("held by the delete");
        assert!(refused.contains("held by a delete"), "{step:?}: {refused}");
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
        assert_eq!(
            rest.head,
            step == DeleteStep::Lease,
            "{step:?}: the head goes right after the lease is taken"
        );
        assert_eq!(
            rest.fenced, None,
            "{step:?}: taken over once, by the first run"
        );
        assert_deleted(&world, "pg-clone", lease.clone());
    }
}

/// A delete cut off, whose lease then ran out without being let go,
/// leaves a name `create` and `clone` refuse as a delete's; the same
/// delete run again takes its own lease over at the same epoch (it is
/// its holder's), finishes, and lets it go (the lead's ruling on #233's
/// D1 and D3).
#[test]
fn a_cut_off_delete_whose_lease_ran_out_is_taken_up_by_the_next() {
    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    served(&world, "pg-clone");
    let vol = clone_remote("pg-clone").id;
    let cut = catch_unwind(AssertUnwindSafe(|| {
        block_on(delete(
            world.store.as_ref(),
            world.refs().as_ref(),
            &clone_remote("pg-clone"),
            "pg-data",
            now_ms(),
            &|reached| {
                if reached == DeleteStep::Head {
                    panic!("killed at {}", reached.name());
                }
            },
        ))
    }));
    assert!(cut.is_err(), "cut off");
    let held = state(&world, "pg-clone").lease.expect("the delete's lease");
    // The lease runs out: renewed by its own holder for 1 ms.
    block_on(world.refs().lease_acquire(vol, HOLDER, 1)).expect("renewed");
    std::thread::sleep(std::time::Duration::from_millis(5));
    let ran_out = state(&world, "pg-clone").lease.expect("the delete's lease");
    assert_eq!(
        (ran_out.holder.as_str(), ran_out.epoch),
        (HOLDER, held.epoch)
    );
    assert!(
        ran_out.expires_at_ms != 0 && ran_out.expires_at_ms <= now_ms(),
        "run out, not let go: {ran_out:?}"
    );
    let refused = create(&world, "pg-clone").expect_err("held by a delete");
    assert!(refused.contains("held by a delete"), "{refused}");
    let refused = world.clone("pg-clone", "t").expect_err("held by a delete");
    assert!(refused.contains("held by a delete"), "{refused}");

    let rest = deleted(&world, "pg-clone", "pg-data").expect("taken up");
    assert_eq!(rest.fenced, None, "its own lease, at the same epoch");
    assert!(rest.superblock && rest.clone_base, "{rest:?}");
    let after = state(&world, "pg-clone").lease.expect("kept");
    assert_eq!(
        after,
        Lease {
            holder: HOLDER.to_owned(),
            epoch: held.epoch,
            expires_at_ms: 0,
        }
    );
    world
        .clone("pg-clone", "t")
        .expect("cloned again once let go");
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
    // Refused before anything is read or taken, with the words that say
    // what to do: not as a lease taken during the delete.
    assert!(
        why.contains("is served: its lease names node-a at epoch"),
        "{why}"
    );
    assert!(why.contains("Stop its daemon first"), "{why}");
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

/// What [`Meddle`] does to the delete's first transaction on the clone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Meddling {
    /// A daemon uploads first: the head moves to another commit.
    MoveHead,
    /// The transaction lands, and its answer is a conflict: a retry of
    /// it met its own result.
    LandThenConflict,
    /// Another holder takes the lease from the delete first.
    StealLease,
    /// The transaction fails, and nothing lands.
    Fail,
    /// The head goes and the row of the last upload is written anew by
    /// another first: the transaction meets a conflict on the head.
    HeadGoneRowWritten,
    /// The head and the row go by another first: the transaction meets
    /// a conflict on the head.
    HeadAndRowGone,
    /// The head goes by another first, and this transaction and every
    /// later one on the volume is answered with a conflict, with nothing
    /// landed.
    HeadGoneThenConflicts,
    /// Every transaction goes through, and the delete's release of the
    /// lease fails, with nothing released.
    FailRelease,
    /// The reader `nodeb-1` renews its pin row (an expiry ten minutes
    /// later) first.
    RenewReader,
    /// A reader (`nodeb-brief`) puts its pin row first, and lets it go
    /// once the transaction has been answered, before the delete reads
    /// the rows again: a reader that pinned and was done at once.
    ReaderComesAndGoes,
    /// As [`Meddling::ReaderComesAndGoes`], and a daemon moves the head
    /// too before the transaction.
    ReaderComesAndGoesHeadMoved,
}

/// The refs, with the delete's first transaction on `vol` (or on any
/// volume, for `on: None`) meddled with as `how` says; every other call
/// goes through.
struct Meddle<R> {
    inner: R,
    on: Option<skynbd_types::VolumeId>,
    how: Meddling,
    done: std::sync::Mutex<bool>,
}

impl<R: RefStore> Meddle<R> {
    fn new(inner: R, on: Option<skynbd_types::VolumeId>, how: Meddling) -> Self {
        Self {
            inner,
            on,
            how,
            done: std::sync::Mutex::new(false),
        }
    }

    /// The transaction `run` on `vol`, meddled with where it is the first.
    async fn meddled<F, Fut>(
        &self,
        vol: skynbd_types::VolumeId,
        run: F,
    ) -> skynbd_refs::Result<TxnOutcome>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = skynbd_refs::Result<TxnOutcome>>,
    {
        let first = {
            let mut done = self.done.lock().expect("the flag");
            let first = !*done && self.on.is_none_or(|on| on == vol);
            *done |= first;
            first
        };
        if !first {
            if self.how == Meddling::HeadGoneThenConflicts && self.on.is_none_or(|on| on == vol) {
                return Ok(TxnOutcome::Conflict {
                    op_index: 0,
                    actual: None,
                });
            }
            return run().await;
        }
        let head_gone = |row: Option<Vec<u8>>| async move {
            let head = self.inner.get(vol, "head").await?;
            let mut ops = vec![RefOp::CasRef {
                name: "head".into(),
                expected: head,
                new_commit: None,
            }];
            ops.push(match row {
                Some(value) => RefOp::MetaPut {
                    key: skyzfs_upload::ROW_KEY.into(),
                    value,
                },
                None => RefOp::MetaDelete {
                    key: skyzfs_upload::ROW_KEY.into(),
                },
            });
            let gone = self.inner.transact(vol, ops).await?;
            assert_eq!(gone, TxnOutcome::Committed);
            skynbd_refs::Result::Ok(())
        };
        match self.how {
            Meddling::HeadGoneRowWritten => {
                head_gone(Some(vec![9; 82])).await?;
                run().await
            }
            Meddling::HeadAndRowGone => {
                head_gone(None).await?;
                run().await
            }
            Meddling::HeadGoneThenConflicts => {
                head_gone(Some(vec![9; 82])).await?;
                Ok(TxnOutcome::Conflict {
                    op_index: 0,
                    actual: None,
                })
            }
            Meddling::FailRelease => run().await,
            Meddling::RenewReader => {
                let key = skyzfs_upload::gc::reader_key("nodeb-1");
                let row = self.inner.meta_get(vol, &key).await?.expect("the row");
                let mut pin = skyzfs_upload::gc::ReaderRow::decode(&row).expect("a reader row");
                pin.expires_ms = now_ms() + 600_000;
                let renewed = self
                    .inner
                    .transact(
                        vol,
                        vec![RefOp::MetaCas {
                            key,
                            expected: Some(row),
                            value: pin.encode(),
                        }],
                    )
                    .await?;
                assert_eq!(renewed, TxnOutcome::Committed);
                run().await
            }
            Meddling::MoveHead => {
                let head = self.inner.get(vol, "head").await?;
                let moved = self
                    .inner
                    .transact(
                        vol,
                        vec![RefOp::CasRef {
                            name: "head".into(),
                            expected: head,
                            new_commit: Some([0x77; 32]),
                        }],
                    )
                    .await?;
                assert_eq!(moved, TxnOutcome::Committed);
                run().await
            }
            Meddling::LandThenConflict => {
                let landed = run().await?;
                assert_eq!(landed, TxnOutcome::Committed);
                Ok(TxnOutcome::Conflict {
                    op_index: 0,
                    actual: None,
                })
            }
            Meddling::StealLease => {
                self.inner.lease_release(vol, HOLDER).await?;
                let taken = self.inner.lease_acquire(vol, "node-b", 30_000).await?;
                assert!(matches!(taken, LeaseOutcome::Acquired(_)), "{taken:?}");
                run().await
            }
            Meddling::ReaderComesAndGoes | Meddling::ReaderComesAndGoesHeadMoved => {
                let key = skyzfs_upload::gc::reader_key("nodeb-brief");
                let pinned = self
                    .inner
                    .transact(
                        vol,
                        vec![RefOp::MetaPut {
                            key: key.clone(),
                            value: skyzfs_upload::gc::ReaderRow {
                                expires_ms: now_ms() + 120_000,
                                commits: vec![[0x55; 32]],
                            }
                            .encode(),
                        }],
                    )
                    .await?;
                assert_eq!(pinned, TxnOutcome::Committed);
                if self.how == Meddling::ReaderComesAndGoesHeadMoved {
                    let head = self.inner.get(vol, "head").await?;
                    let moved = self
                        .inner
                        .transact(
                            vol,
                            vec![RefOp::CasRef {
                                name: "head".into(),
                                expected: head,
                                new_commit: Some([0x77; 32]),
                            }],
                        )
                        .await?;
                    assert_eq!(moved, TxnOutcome::Committed);
                }
                let answered = run().await?;
                assert_eq!(
                    answered,
                    TxnOutcome::Conflict {
                        op_index: 0,
                        actual: None
                    },
                    "the reader's row is met first"
                );
                let let_go = self
                    .inner
                    .transact(vol, vec![RefOp::MetaDelete { key }])
                    .await?;
                assert_eq!(let_go, TxnOutcome::Committed);
                Ok(answered)
            }
            Meddling::Fail => Err(skynbd_refs::RefError::Backend("injected".into())),
        }
    }
}

#[async_trait::async_trait]
impl<R: RefStore> RefStore for Meddle<R> {
    fn expectation(&self) -> skynbd_refs::RefExpectation {
        self.inner.expectation()
    }

    async fn get(
        &self,
        vol: skynbd_types::VolumeId,
        name: &str,
    ) -> skynbd_refs::Result<Option<skynbd_refs::RefValue>> {
        self.inner.get(vol, name).await
    }
    async fn compare_and_swap(
        &self,
        vol: skynbd_types::VolumeId,
        name: &str,
        expected: Option<skynbd_refs::RefValue>,
        new_commit: Option<skynbd_types::CommitHash>,
    ) -> skynbd_refs::Result<skynbd_refs::CasOutcome> {
        self.inner
            .compare_and_swap(vol, name, expected, new_commit)
            .await
    }
    async fn list(
        &self,
        vol: skynbd_types::VolumeId,
    ) -> skynbd_refs::Result<Vec<(String, skynbd_refs::RefValue)>> {
        self.inner.list(vol).await
    }
    fn watch(&self) -> tokio::sync::broadcast::Receiver<skynbd_refs::RefEvent> {
        self.inner.watch()
    }
    async fn transact(
        &self,
        vol: skynbd_types::VolumeId,
        ops: Vec<RefOp>,
    ) -> skynbd_refs::Result<TxnOutcome> {
        self.meddled(vol, || self.inner.transact(vol, ops)).await
    }
    async fn transact_as(
        &self,
        vol: skynbd_types::VolumeId,
        ops: Vec<RefOp>,
        holder: &str,
        epoch: u64,
    ) -> skynbd_refs::Result<TxnOutcome> {
        self.meddled(vol, || self.inner.transact_as(vol, ops, holder, epoch))
            .await
    }
    async fn pins(
        &self,
        vol: skynbd_types::VolumeId,
        name: &str,
    ) -> skynbd_refs::Result<Vec<String>> {
        self.inner.pins(vol, name).await
    }
    async fn meta_get(
        &self,
        vol: skynbd_types::VolumeId,
        key: &str,
    ) -> skynbd_refs::Result<Option<Vec<u8>>> {
        self.inner.meta_get(vol, key).await
    }
    async fn meta_list(
        &self,
        vol: skynbd_types::VolumeId,
        prefix: &str,
    ) -> skynbd_refs::Result<Vec<(String, Vec<u8>)>> {
        self.inner.meta_list(vol, prefix).await
    }
    async fn lease_acquire(
        &self,
        vol: skynbd_types::VolumeId,
        holder: &str,
        ttl_ms: u64,
    ) -> skynbd_refs::Result<LeaseOutcome> {
        self.inner.lease_acquire(vol, holder, ttl_ms).await
    }
    async fn lease_renew(
        &self,
        vol: skynbd_types::VolumeId,
        holder: &str,
        epoch: u64,
        ttl_ms: u64,
    ) -> skynbd_refs::Result<skynbd_refs::RenewOutcome> {
        self.inner.lease_renew(vol, holder, epoch, ttl_ms).await
    }
    async fn lease_release(
        &self,
        vol: skynbd_types::VolumeId,
        holder: &str,
    ) -> skynbd_refs::Result<()> {
        if self.how == Meddling::FailRelease && self.on.is_none_or(|on| on == vol) {
            return Err(skynbd_refs::RefError::Backend("injected".into()));
        }
        self.inner.lease_release(vol, holder).await
    }
    async fn lease_get(&self, vol: skynbd_types::VolumeId) -> skynbd_refs::Result<Option<Lease>> {
        self.inner.lease_get(vol).await
    }
}

/// The delete of `name` through refs meddled with as `how` says, on the
/// clone's volume or, for `on_source`, on the source's.
fn meddled(
    world: &World,
    name: &str,
    how: Meddling,
    on_source: bool,
) -> Result<Deleted, NotDeleted> {
    let on = if on_source {
        source_remote().id
    } else {
        clone_remote(name).id
    };
    let refs = Meddle::new(world.refs(), Some(on), how);
    block_on(delete(
        world.store.as_ref(),
        &refs,
        &clone_remote(name),
        "pg-data",
        now_ms(),
        &|_| {},
    ))
}

/// D5 of #233's review: a head that moves while the clone is deleted is
/// refused as in use (exit 5), with nothing deleted; a head transaction
/// that landed and was answered with a conflict (a retry that met its
/// own result) counts as landed, and the delete goes on to its end.
#[test]
fn a_head_that_moved_is_refused_and_one_already_gone_is_taken_as_deleted() {
    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    let vol = clone_remote("pg-clone").id;
    let refused = meddled(&world, "pg-clone", Meddling::MoveHead, false).expect_err("moved");
    let NotDeleted::InUse(why) = refused else {
        panic!("{refused:?}");
    };
    assert!(
        why.contains("its head moved while it was being deleted"),
        "{why}"
    );
    let left = state(&world, "pg-clone");
    assert_eq!(
        left.head,
        Some([0x77; 32]),
        "the head as the upload left it"
    );
    for key in [keys::superblock(vol, 0), keys::clone_base(vol)] {
        assert!(left.objects.contains(&key), "{key} kept");
    }
    assert_eq!(world.pins("t"), [pin_holder("pg-clone")]);

    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    served(&world, "pg-clone");
    let lease = state(&world, "pg-clone").lease;
    let done = meddled(&world, "pg-clone", Meddling::LandThenConflict, false).expect("deleted");
    assert!(
        done.head && done.row && done.superblock && done.clone_base,
        "{done:?}"
    );
    assert_eq!(done.pins, ["t"]);
    assert_deleted(&world, "pg-clone", lease);
}

/// D5 of #233's review, the read again after a conflict on the head's
/// transaction (review of #233's leftovers): where the head is gone,
/// the row is read again, and a row written anew meanwhile is deleted
/// in a transaction of its own, one gone with the head is taken as
/// deleted; either way the step counts as landed and the delete goes on
/// to its end. Where the row's transaction is answered with a conflict
/// again, the delete is refused as in use, with the lease kept by the
/// delete and nothing deleted after the head; the same command then
/// deletes the rest.
#[test]
fn a_conflict_on_the_head_reads_the_row_again() {
    for how in [Meddling::HeadGoneRowWritten, Meddling::HeadAndRowGone] {
        let world = World::new();
        world.clone("pg-clone", "t").expect("made");
        served(&world, "pg-clone");
        let lease = state(&world, "pg-clone").lease;
        let objects = more(&world, "pg-clone");
        let done = meddled(&world, "pg-clone", how, false).expect("deleted");
        assert_eq!(
            done,
            Deleted {
                fenced: Some(2),
                head: true,
                row: true,
                base_pin: false,
                clone_base: true,
                superblock: true,
                objects,
                pins: vec!["t".into()],
                stray: Vec::new(),
                ages: Default::default(),
                readers: Vec::new(),
            },
            "{how:?}"
        );
        assert_deleted(&world, "pg-clone", lease);
    }

    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    served(&world, "pg-clone");
    let before = state(&world, "pg-clone");
    let refused =
        meddled(&world, "pg-clone", Meddling::HeadGoneThenConflicts, false).expect_err("refused");
    assert_eq!(
        refused,
        NotDeleted::InUse(
            "the clone pg-clone of pg-data: its row changed while it was being deleted: a \
             daemon uploads to it. Nothing was deleted"
                .into()
        )
    );
    let left = state(&world, "pg-clone");
    assert_eq!(left.head, None, "the head as the other left it");
    assert_eq!(
        left.rows,
        [(skyzfs_upload::ROW_KEY.to_owned(), vec![9; 82])],
        "the row as the other wrote it"
    );
    assert_eq!(left.objects, before.objects, "nothing else deleted");
    assert_eq!((left.pins, left.pin_rows), (before.pins, before.pin_rows));
    let held = left.lease.expect("the lease");
    assert_eq!(
        (
            held.holder.as_str(),
            held.epoch,
            held.expires_at_ms > now_ms()
        ),
        (HOLDER, 2, true),
        "the delete's lease, kept"
    );
    let objects = more(&world, "pg-clone");
    let rest = deleted(&world, "pg-clone", "pg-data").expect("the rest");
    assert_eq!(
        rest,
        Deleted {
            row: true,
            clone_base: true,
            superblock: true,
            objects,
            pins: vec!["t".into()],
            ..Deleted::default()
        }
    );
    assert_deleted(&world, "pg-clone", before.lease);
}

/// The read again after a conflict on the head's transaction, where it
/// matters (review of #237): a clone never served has a head and no row,
/// so the delete's transaction holds the head alone. Another takes the
/// head and writes the row first; the delete meets a conflict on the
/// head, reads the row again, finds it and deletes it. Without the read
/// again, nothing would be left to do and the row would outlive the
/// delete.
#[test]
fn a_conflict_on_the_head_of_a_clone_never_served_deletes_a_row_written_meanwhile() {
    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    let before = state(&world, "pg-clone");
    assert!(before.head.is_some(), "a head");
    assert_eq!(before.rows, [], "no row: never served");
    let done = meddled(&world, "pg-clone", Meddling::HeadGoneRowWritten, false).expect("deleted");
    assert!(done.head && done.clone_base && done.superblock, "{done:?}");
    assert_eq!(done.fenced, None, "{done:?}");
    assert_eq!(done.pins, ["t"]);
    assert_deleted(&world, "pg-clone", before.lease);
}

/// The delete's release of the lease, its last step, fails (review of
/// #233's leftovers: a plant that swallowed it was not caught). It is
/// not swallowed: the delete ends with the error, saying all it deleted
/// and that the same command lets the lease go. Everything else is
/// deleted, and the lease is the delete's, live; the same command then
/// lets it go, with nothing left to delete.
#[test]
fn a_failed_release_of_the_lease_is_an_error_and_the_next_lets_it_go() {
    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    served(&world, "pg-clone");
    let lease = state(&world, "pg-clone").lease;
    let objects = more(&world, "pg-clone");
    let failed = meddled(&world, "pg-clone", Meddling::FailRelease, false).expect_err("failed");
    assert_eq!(
        failed,
        NotDeleted::Failed(format!(
            "the clone pg-clone of pg-data: deleted its lease, taken over at epoch 2, its head, \
             the row of its last upload, its superblock, its clone base, {objects} more objects \
             and its pin on the snapshot t of pg-data, but letting its lease go failed: backend \
             error: injected. The same command lets it go"
        ))
    );
    let left = state(&world, "pg-clone");
    assert_eq!((left.head, left.rows.len()), (None, 0));
    assert!(world.pins("t").is_empty());
    let held = left.lease.expect("the lease");
    assert_eq!(
        (
            held.holder.as_str(),
            held.epoch,
            held.expires_at_ms > now_ms()
        ),
        (HOLDER, 2, true),
        "the delete's lease, not let go"
    );
    let rest = deleted(&world, "pg-clone", "pg-data").expect("let go");
    assert!(rest.nothing(), "{rest:?}");
    assert_deleted(&world, "pg-clone", lease);
}

/// D2 of #233's review: the head goes in a transaction fenced by the
/// delete's lease. Where another holder took the lease after the delete
/// did, the head is not deleted and the delete is refused as in use,
/// naming the holder.
#[test]
fn the_head_is_deleted_only_under_the_deletes_lease() {
    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    served(&world, "pg-clone");
    let before = state(&world, "pg-clone");
    let refused = meddled(&world, "pg-clone", Meddling::StealLease, false).expect_err("stolen");
    let NotDeleted::InUse(why) = refused else {
        panic!("{refused:?}");
    };
    assert!(
        why.contains("its lease was taken while it was being deleted: it names node-b"),
        "{why}"
    );
    let left = state(&world, "pg-clone");
    assert_eq!(left.head, before.head, "the head kept");
    assert_eq!(left.rows, before.rows, "the row kept");
    assert_eq!(left.objects, before.objects, "nothing deleted");
    assert_eq!(world.pins("t"), [pin_holder("pg-clone")]);
}

/// A step that fails in object storage ends the delete with the error,
/// says what was deleted before, takes nothing after it, and leaves the
/// clone's pin while anything of the clone is left; the same command
/// then deletes the rest.
#[test]
fn a_failed_step_ends_the_delete_and_the_next_finishes_it() {
    // The head's transaction: nothing deleted.
    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    let before = state(&world, "pg-clone");
    let failed = meddled(&world, "pg-clone", Meddling::Fail, false).expect_err("failed");
    let NotDeleted::Failed(why) = failed else {
        panic!("{failed:?}");
    };
    assert!(
        why.contains("deleting its head") && why.contains("Deleted before: nothing"),
        "{why}"
    );
    let left = state(&world, "pg-clone");
    let held = left.lease.clone().expect("the delete's lease, kept");
    assert_eq!((held.holder.as_str(), held.epoch), (HOLDER, 1));
    assert_eq!(
        State {
            lease: None,
            ..left
        },
        before,
        "nothing else changed"
    );
    deleted(&world, "pg-clone", "pg-data").expect("the rest");
    assert_deleted(&world, "pg-clone", None);

    // The pins' transaction: the clone's objects gone, its pin kept.
    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    let failed = meddled(&world, "pg-clone", Meddling::Fail, true).expect_err("failed");
    let NotDeleted::Failed(why) = failed else {
        panic!("{failed:?}");
    };
    assert!(
        why.contains("deleting its pins")
            && why.contains("Deleted before: its head, its superblock, its clone base and ")
            && why.contains(" more object"),
        "{why}"
    );
    assert_eq!(world.pins("t"), [pin_holder("pg-clone")]);
    assert!(world.pin_row("t", "pg-clone").is_some());
    let rest = deleted(&world, "pg-clone", "pg-data").expect("the rest");
    assert_eq!(
        rest,
        Deleted {
            pins: vec!["t".into()],
            ..Deleted::default()
        }
    );
    assert_deleted(&world, "pg-clone", None);

    // An object's delete: the superblock, then the clone base.
    for (key_of, said) in [
        (
            keys::superblock as fn(skynbd_types::VolumeId, u64) -> String,
            "its superblock",
        ),
        (|vol, _| keys::clone_base(vol), "its clone base"),
    ] {
        let world = World::new();
        world.clone("pg-clone", "t").expect("made");
        let vol = clone_remote("pg-clone").id;
        let faulty = skynbd_store::FaultStore::new(world.store.clone());
        block_on(faulty.arm(skynbd_store::FaultOp::Delete, &key_of(vol, 0), 0));
        let failed = block_on(delete(
            &faulty,
            world.refs().as_ref(),
            &clone_remote("pg-clone"),
            "pg-data",
            now_ms(),
            &|_| {},
        ))
        .expect_err("failed");
        let NotDeleted::Failed(why) = failed else {
            panic!("{failed:?}");
        };
        assert!(why.contains(&format!("deleting {said}")), "{why}");
        assert!(
            state(&world, "pg-clone").objects.contains(&key_of(vol, 0)),
            "{said} kept"
        );
        assert_eq!(
            world.pins("t"),
            [pin_holder("pg-clone")],
            "{said}: the pin kept"
        );
        deleted(&world, "pg-clone", "pg-data").expect("the rest");
        assert_deleted(&world, "pg-clone", None);
    }
}

/// D3 of #233's review: a delete of a clone never served, cut off after
/// its head or its superblock, leaves its clone base, so that `create`
/// `create` of the name `name`, of the clones' size.
fn create(world: &World, name: &str) -> Result<crate::upload::Placed, String> {
    block_on(crate::upload::place(
        world.store.clone(),
        world.refs(),
        &clone_remote(name),
        super::tests::SIZE,
    ))
}

/// A clone never served, whose delete is cut off after each step, is
/// left with the delete's lease at epoch 1, live: `create` and `clone`
/// refuse the name, saying a delete holds it, until the same command
/// finishes, and then take it (the lead's ruling on D3 of #233's review:
/// a name half deleted, with a pin left on the source, is not taken).
/// The superblock goes before the clone base, so that one cut off
/// between them has a clone base and no superblock.
#[test]
fn a_delete_cut_off_at_each_step_leaves_a_name_create_and_clone_refuse() {
    for step in DeleteStep::ALL {
        let world = World::new();
        world.clone("pg-clone", "t").expect("made");
        let vol = clone_remote("pg-clone").id;
        assert_eq!(state(&world, "pg-clone").lease, None, "never served");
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
        let held = left.lease.clone().expect("the delete's lease");
        assert_eq!((held.holder.as_str(), held.epoch), (HOLDER, 1), "{step:?}");
        assert!(held.expires_at_ms > now_ms(), "{step:?}: {held:?}");
        if step == DeleteStep::Superblock {
            assert!(
                !left.objects.contains(&keys::superblock(vol, 0))
                    && left.objects.contains(&keys::clone_base(vol)),
                "the superblock goes first: {left:?}"
            );
        }
        let refused = create(&world, "pg-clone").expect_err("held by the delete");
        assert!(refused.contains("held by a delete"), "{step:?}: {refused}");
        let refused = world
            .clone("pg-clone", "t")
            .expect_err("held by the delete");
        assert!(refused.contains("held by a delete"), "{step:?}: {refused}");
        deleted(&world, "pg-clone", "pg-data").expect("the rest");
        assert_deleted(&world, "pg-clone", None);
        assert_eq!(
            create(&world, "pg-clone"),
            Ok(crate::upload::Placed::Made),
            "{step:?}: the name is free once the delete has let its lease go"
        );
    }
}

/// A name with a head whose lease row names another holder is refused by
/// `clone`, whether that lease is released or has run out: the volume
/// under it has been served, and only a delete's lease that it let go
/// is no serve.
#[test]
fn a_served_name_with_a_head_is_refused_whatever_its_lease() {
    for released in [true, false] {
        let world = World::new();
        world.clone("pg-clone", "t").expect("made");
        let vol = clone_remote("pg-clone").id;
        let refs = world.refs();
        if released {
            block_on(refs.lease_acquire(vol, "node-a", 30_000)).expect("taken");
            block_on(refs.lease_release(vol, "node-a")).expect("released");
        } else {
            block_on(refs.lease_acquire(vol, "node-a", 1)).expect("taken");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let lease = state(&world, "pg-clone").lease.expect("a lease row");
        assert!(lease.expires_at_ms <= now_ms(), "not live: {lease:?}");
        let refused = world.clone("pg-clone", "t").expect_err("served");
        assert!(
            refused.contains("has been served: its lease names node-a at epoch 1"),
            "released {released}: {refused}"
        );
    }
}

/// [`super::delete::delete_within`]'s body deletes on what it connects
/// to, and past its time limit fails, saying that what was deleted
/// before is not known (the reviewer's plant of #233: `delete_within`
/// read as nothing deleted).
#[test]
fn the_delete_runs_on_its_connection_within_its_limit() {
    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    let (store, refs) = (world.store.clone(), world.refs());
    let done = super::delete::connected_within(
        &clone_remote("pg-clone"),
        "pg-data",
        std::time::Duration::from_secs(30),
        move || async move { (store, refs) },
        &|_| {},
    )
    .expect("deleted");
    assert!(done.head && done.clone_base && done.superblock, "{done:?}");
    assert_deleted(&world, "pg-clone", None);

    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    let before = state(&world, "pg-clone");
    let (store, refs) = (world.store.clone(), world.refs());
    let late = super::delete::connected_within(
        &clone_remote("pg-clone"),
        "pg-data",
        std::time::Duration::from_millis(20),
        move || async move {
            std::future::pending::<()>().await;
            (store, refs)
        },
        &|_| {},
    );
    let Err(NotDeleted::Failed(why)) = late else {
        panic!("{late:?}");
    };
    assert!(
        why.contains("did not answer within")
            && why.contains("What was deleted before is not known"),
        "{why}"
    );
    assert_eq!(state(&world, "pg-clone"), before, "nothing deleted");
}

/// The pins of a name are matched whole, and on the source's snapshots
/// only: a clone whose name begins with the deleted one's keeps its pin
/// and row, and a pin of the deleted name on a ref other than `snap/*`
/// is not taken for a snapshot's.
#[test]
fn only_the_names_own_pins_on_snapshots_are_let_go() {
    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    world.clone("pg-clone-2", "t").expect("made");
    let on_head = block_on(world.refs().transact(
        source_remote().id,
        vec![RefOp::Pin {
            name: "head".into(),
            holder: pin_holder("pg-clone"),
        }],
    ))
    .expect("pinned");
    assert_eq!(on_head, TxnOutcome::Committed);
    let done = deleted(&world, "pg-clone", "pg-data").expect("deleted");
    assert_eq!(done.pins, ["t"]);
    assert_eq!(world.pins("t"), [pin_holder("pg-clone-2")]);
    assert!(world.pin_row("t", "pg-clone-2").is_some());
    let on_head = block_on(world.refs().pins(source_remote().id, "head")).expect("the pins");
    assert_eq!(on_head, [pin_holder("pg-clone")], "not a snapshot's pin");
}

/// A `cache` clone's base pin row (`skyzfs/basepin/<holder>`, M4.4) is
/// one the delete knows: its own, the row of the instance that last held
/// the clone's lease, goes with the head and the row of the last upload,
/// in their transaction, and is said. Before M4.4 the delete refused
/// every row but the cut row, so every `cache` clone that had uploaded
/// once would have been undeletable (the design note's §3). Another
/// instance's row (B2 of the review of #313) is not the delete's to take:
/// it is left and reported as stray, and the delete goes on. A row of a
/// kind this version does not know is still refused.
#[test]
fn a_cache_clones_base_pin_row_goes_with_its_head() {
    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    served(&world, "pg-clone");
    let vol = clone_remote("pg-clone").id;
    let outcome = block_on(world.refs().transact(
        vol,
        vec![RefOp::MetaPut {
            key: skyzfs_upload::gc::basepin_key("node-a"),
            value: skyzfs_upload::gc::encode_basepin(&world.commit),
        }],
    ))
    .expect("the base pin row");
    assert_eq!(outcome, TxnOutcome::Committed);
    let lease = state(&world, "pg-clone").lease;
    let done = deleted(&world, "pg-clone", "pg-data").expect("deleted");
    assert!(done.head && done.row && done.base_pin, "{done:?}");
    assert!(done.stray.is_empty(), "{done:?}");
    assert!(done.said("pg-data").contains("its base pin"), "{done:?}");
    assert_deleted(&world, "pg-clone", lease);

    // Another instance's base pin row: left, reported as stray.
    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    served(&world, "pg-clone");
    let other = skyzfs_upload::gc::basepin_key("node-b");
    let outcome = block_on(world.refs().transact(
        vol,
        vec![
            RefOp::MetaPut {
                key: skyzfs_upload::gc::basepin_key("node-a"),
                value: skyzfs_upload::gc::encode_basepin(&world.commit),
            },
            RefOp::MetaPut {
                key: other.clone(),
                value: skyzfs_upload::gc::encode_basepin(&world.commit),
            },
        ],
    ))
    .expect("the rows");
    assert_eq!(outcome, TxnOutcome::Committed);
    let done = deleted(&world, "pg-clone", "pg-data").expect("deleted");
    assert!(done.head && done.row && done.base_pin, "{done:?}");
    assert_eq!(done.stray, ["node-b"], "{done:?}");
    assert!(
        done.said("pg-data").contains("node-b"),
        "{}",
        done.said("pg-data")
    );
    let rows = block_on(world.refs().meta_list(vol, "")).expect("the rows");
    let keys: Vec<&str> = rows.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        keys,
        [other.as_str()],
        "only the other instance's row is left"
    );
    // Run again: nothing of the clone is left but the stray row.
    let again = deleted(&world, "pg-clone", "pg-data").expect("deleted again");
    assert!(again.nothing(), "{again:?}");
    assert_eq!(again.stray, ["node-b"], "{again:?}");

    // A row of a kind this version does not know: refused.
    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    let unknown = "skyzfs/unknown/x".to_owned();
    let outcome = block_on(world.refs().transact(
        vol,
        vec![RefOp::MetaPut {
            key: unknown.clone(),
            value: vec![1],
        }],
    ))
    .expect("the row");
    assert_eq!(outcome, TxnOutcome::Committed);
    let refused = deleted(&world, "pg-clone", "pg-data").expect_err("refused");
    assert!(
        matches!(&refused, NotDeleted::Refused(why) if why.contains(&unknown)),
        "{refused:?}"
    );
}

/// Put the reader pin row of `id`, expiring at `expires_ms` (the store's
/// clock) and holding the snapshot's commit, on the clone `name`.
fn reader_on(world: &World, name: &str, id: &str, expires_ms: u64) {
    let outcome = block_on(world.refs().transact(
        clone_remote(name).id,
        vec![RefOp::MetaPut {
            key: skyzfs_upload::gc::reader_key(id),
            value: skyzfs_upload::gc::ReaderRow {
                expires_ms,
                commits: vec![world.commit],
            }
            .encode(),
        }],
    ))
    .expect("the reader's row");
    assert_eq!(outcome, TxnOutcome::Committed);
}

/// Non-blocking 2 of the delta review of #313: a reader pin row
/// (`skyzfs/reader/<id>`) left on a clone by a reader killed mid-read no
/// longer blocks `delete --clone` while sweeps are off (the default):
/// once past its expiry and the margin on the store's clock (the refs
/// object's last write), the delete sets it aside, by a compare of the
/// row as read and its delete in one transaction, and goes on. A row not
/// yet past its expiry, or past it but not past the margin, still
/// refuses, with nothing deleted.
#[test]
fn an_expired_reader_pin_is_set_aside_and_a_live_one_refuses() {
    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    served(&world, "pg-clone");
    let key = skyzfs_upload::gc::reader_key("nodeb-1");
    for expires_ms in [now_ms() + 600_000, now_ms().saturating_sub(1_000)] {
        reader_on(&world, "pg-clone", "nodeb-1", expires_ms);
        let before = state(&world, "pg-clone");
        let refused = deleted(&world, "pg-clone", "pg-data").expect_err("refused");
        assert!(
            matches!(&refused, NotDeleted::Refused(why) if why.contains(&key)
                && why.contains("Nothing was deleted")),
            "{refused:?}"
        );
        assert_eq!(state(&world, "pg-clone"), before, "nothing deleted");
    }
    let past = now_ms().saturating_sub(skyzfs_upload::gc::READER_MARGIN_MS + 60_000);
    reader_on(&world, "pg-clone", "nodeb-1", past);
    reader_on(&world, "pg-clone", "nodeb-2", 1);
    let lease = state(&world, "pg-clone").lease;
    let done = deleted(&world, "pg-clone", "pg-data").expect("deleted");
    assert_eq!(done.readers, ["nodeb-1", "nodeb-2"], "{done:?}");
    assert!(done.head && done.row, "{done:?}");
    assert!(
        done.said("pg-data").contains("nodeb-1"),
        "{}",
        done.said("pg-data")
    );
    assert_deleted(&world, "pg-clone", lease);
}

/// A reader pin not yet past its expiry and the margin when the delete is
/// first refused is set aside by a later delete once they are past, also
/// on a quiet clone where nothing else writes the refs object: the
/// delete takes a fresh time of the store's clock rather than the refs
/// object's last write, which the dead reader made (finding 4 of Codex's
/// review of #313: every retry read the same last write and refused for
/// ever). The fresh time is taken by putting the row back onto itself,
/// so a renewal meanwhile still refuses.
#[test]
fn a_reader_pin_refused_at_first_is_set_aside_once_past_on_a_quiet_clone() {
    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    served(&world, "pg-clone");
    let key = skyzfs_upload::gc::reader_key("nodeb-1");
    // Its last write is the reader's, 300 ms short of the margin.
    let expires_ms = now_ms().saturating_sub(skyzfs_upload::gc::READER_MARGIN_MS) + 300;
    reader_on(&world, "pg-clone", "nodeb-1", expires_ms);
    let before = state(&world, "pg-clone");
    let refused = deleted(&world, "pg-clone", "pg-data").expect_err("refused");
    assert!(
        matches!(&refused, NotDeleted::Refused(why) if why.contains(&key)
            && why.contains("Nothing was deleted")),
        "{refused:?}"
    );
    assert_eq!(state(&world, "pg-clone"), before, "nothing deleted");
    std::thread::sleep(std::time::Duration::from_millis(600));
    let lease = state(&world, "pg-clone").lease;
    let done = deleted(&world, "pg-clone", "pg-data").expect("deleted once past");
    assert_eq!(done.readers, ["nodeb-1"], "{done:?}");
    assert_deleted(&world, "pg-clone", lease);
}

/// The fresh time of the store's clock that a delete takes by putting a
/// reader's row back onto itself compares the row as read: a reader that
/// renews meanwhile keeps its row, and the delete is refused with nothing
/// deleted (finding 4 of Codex's review of #313).
#[test]
fn a_reader_that_renews_while_the_delete_reads_the_clock_keeps_its_pin() {
    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    served(&world, "pg-clone");
    let key = skyzfs_upload::gc::reader_key("nodeb-1");
    let expires_ms = now_ms().saturating_sub(skyzfs_upload::gc::READER_MARGIN_MS) + 300;
    reader_on(&world, "pg-clone", "nodeb-1", expires_ms);
    let before = state(&world, "pg-clone");
    let refused = meddled(&world, "pg-clone", Meddling::RenewReader, false).expect_err("refused");
    assert!(
        matches!(&refused, NotDeleted::Refused(why) if why.contains("renewed")
            && why.contains("Nothing was deleted")),
        "{refused:?}"
    );
    let after = state(&world, "pg-clone");
    let row = after
        .rows
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| skyzfs_upload::gc::ReaderRow::decode(v).expect("a reader row"))
        .expect("the renewed row kept");
    assert!(row.expires_ms > expires_ms + 500_000, "{row:?}");
    assert_eq!(
        State {
            rows: before.rows.clone(),
            ..after
        },
        before,
        "nothing else changed"
    );
}

/// §6: another instance's base pin row left on a deleted clone is said by
/// its holder and the age of its commit (the refs object's last write
/// less the commit's listed time), or as gone where its commit is not
/// there.
#[test]
fn another_instances_base_pin_row_is_said_with_its_age() {
    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    served(&world, "pg-clone");
    std::thread::sleep(std::time::Duration::from_millis(5));
    let vol = clone_remote("pg-clone").id;
    let outcome = block_on(world.refs().transact(
        vol,
        vec![
            RefOp::MetaPut {
                key: skyzfs_upload::gc::basepin_key("node-b"),
                value: skyzfs_upload::gc::encode_basepin(&world.commit),
            },
            RefOp::MetaPut {
                key: skyzfs_upload::gc::basepin_key("node-gone"),
                value: skyzfs_upload::gc::encode_basepin(&[9; 32]),
            },
        ],
    ))
    .expect("the rows");
    assert_eq!(outcome, TxnOutcome::Committed);
    let done = deleted(&world, "pg-clone", "pg-data").expect("deleted");
    assert_eq!(done.stray, ["node-b", "node-gone"], "{done:?}");
    let age = done
        .ages
        .get("node-b")
        .copied()
        .flatten()
        .expect("node-b's commit has an age");
    assert!(age >= 5, "the row written 5 ms after the commit: {age}");
    assert_eq!(done.ages.get("node-gone"), Some(&None), "{done:?}");
    let said = done.said("pg-data");
    assert!(
        said.contains(&format!("node-b (its commit {age} ms old)"))
            && said.contains("node-gone (its commit gone)"),
        "{said}"
    );
}

/// The pin a reader takes as node B does (`pin_head` in
/// `skyzfs-nodeb`): head and the cut row looked up, the pin taken
/// comparing the row as `seen` (the lookup's, or `None` for a fresh
/// lookup), then head read again, which must still name the commit held.
/// On a thread of its own, as a reader on another machine. `None` where
/// the row moved or head no longer names the commit (the pin let go).
type Pin = skyzfs_upload::gc::ReaderPin<
    super::tests::Mem,
    std::sync::Arc<skynbd_refs::ObjectRefStore<super::tests::Mem>>,
>;

fn node_b_pins(
    world: &World,
    name: &str,
    id: &str,
    looked_up: Option<(skynbd_types::CommitHash, Option<Vec<u8>>)>,
) -> Option<Pin> {
    let store = world.store.clone();
    let refs = world.refs();
    let vol = clone_remote(name).id;
    let id = id.to_owned();
    std::thread::spawn(move || {
        block_on(async move {
            let (commit, seen) = match looked_up {
                Some(looked_up) => looked_up,
                None => {
                    let head = refs.get(vol, "head").await.expect("head")?;
                    let seen = refs
                        .meta_get(vol, skyzfs_upload::ROW_KEY)
                        .await
                        .expect("the row");
                    (head.commit, seen)
                }
            };
            let pin = match skyzfs_upload::gc::ReaderPin::take(
                store,
                refs.clone(),
                vol,
                id,
                vec![commit],
                (skyzfs_upload::ROW_KEY, seen),
                std::time::Duration::from_secs(120),
                skyzfs_upload::gc::GcPlants::default(),
            )
            .await
            {
                Ok(pin) => pin,
                Err(skyzfs_upload::gc::PinError::Moved(_)) => return None,
                Err(e) => panic!("the pin: {e}"),
            };
            let now = refs.get(vol, "head").await.expect("head");
            if now.map(|h| h.commit) != Some(commit) {
                pin.release().await.expect("let go");
                return None;
            }
            Some(pin)
        })
    })
    .join()
    .expect("the reader")
}

/// Codex's P1 on #313: a reader that arrives after the delete has read
/// the clone's reader rows (paused at its lease, the step before the
/// head) and pins head with a fresh id, as node B does, keeps what it
/// pinned: the delete is refused with nothing deleted past its lease,
/// which it lets go, and the commit the pin holds is still there. As
/// first built the delete's head transaction compared only head, and
/// deleted the commit under the pin.
#[test]
fn a_reader_that_pins_after_the_deletes_scan_keeps_its_commit() {
    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    served(&world, "pg-clone");
    let vol = clone_remote("pg-clone").id;
    let before = state(&world, "pg-clone");
    let commit = before.head.expect("a head");
    let held = std::sync::Mutex::new(None);
    let done = block_on(delete(
        world.store.as_ref(),
        world.refs().as_ref(),
        &clone_remote("pg-clone"),
        "pg-data",
        now_ms(),
        &|reached| {
            if reached == DeleteStep::Lease {
                let pin = node_b_pins(&world, "pg-clone", "nodeb-late", None);
                *held.lock().expect("the pin") = pin;
            }
        },
    ));
    let pin = held
        .lock()
        .expect("the pin")
        .take()
        .expect("the reader pinned head while the delete held its lease");
    assert!(pin.valid(), "the pin is valid");
    let refused = done.expect_err("refused: a reader pins the clone");
    assert!(
        matches!(&refused, NotDeleted::Refused(why) if why.contains("a reader pinned it")
            && why.contains(&skyzfs_upload::gc::reader_key("nodeb-late"))
            && why.contains("Nothing was deleted")),
        "{refused:?}"
    );
    let after = state(&world, "pg-clone");
    assert_eq!(after.head, Some(commit), "head kept");
    assert!(
        after.objects.contains(&keys::commit(vol, &commit)),
        "the pinned commit kept"
    );
    assert_eq!(
        after.lease,
        fenced_from(before.lease.clone()),
        "the delete's lease let go"
    );
    assert_eq!(
        State {
            rows: before.rows.clone(),
            lease: before.lease.clone(),
            ..after.clone()
        },
        before,
        "nothing else changed"
    );
    assert!(
        after
            .rows
            .iter()
            .any(|(key, _)| *key == skyzfs_upload::gc::reader_key("nodeb-late")),
        "the reader's row kept"
    );

    // Once the reader is done, the same command deletes the clone.
    block_on(pin.release()).expect("let go");
    let lease = state(&world, "pg-clone").lease;
    let done = deleted(&world, "pg-clone", "pg-data").expect("deleted");
    assert!(done.head && done.row, "{done:?}");
    assert_deleted(&world, "pg-clone", lease);
}

/// After the head is gone, a reader finds the clone gone, never half
/// deleted: one that looks up then sees no head, one that looked up
/// before and pins after finds the cut row it compares gone with the
/// head (its pin is not taken), and on a clone never served (no cut row,
/// whose absence it compares) its pin lands but head no longer names its
/// commit, so it lets it go. The delete goes on to its end at each.
#[test]
fn a_reader_after_the_head_is_gone_finds_the_clone_gone() {
    for served_first in [true, false] {
        let world = World::new();
        world.clone("pg-clone", "t").expect("made");
        if served_first {
            served(&world, "pg-clone");
        }
        let vol = clone_remote("pg-clone").id;
        let commit = world.head(vol).expect("a head");
        let seen = block_on(world.refs().meta_get(vol, skyzfs_upload::ROW_KEY)).expect("the row");
        assert_eq!(seen.is_some(), served_first);
        let lease = state(&world, "pg-clone").lease;
        let pins = std::sync::Mutex::new(Vec::new());
        let done = block_on(delete(
            world.store.as_ref(),
            world.refs().as_ref(),
            &clone_remote("pg-clone"),
            "pg-data",
            now_ms(),
            &|reached| {
                if reached != DeleteStep::Lease {
                    let mut pins = pins.lock().expect("the pins");
                    pins.push((
                        reached,
                        node_b_pins(&world, "pg-clone", "nodeb-new", None).is_some(),
                    ));
                    pins.push((
                        reached,
                        node_b_pins(
                            &world,
                            "pg-clone",
                            "nodeb-old",
                            Some((commit, seen.clone())),
                        )
                        .is_some(),
                    ));
                }
            },
        ))
        .expect("deleted");
        assert!(done.head, "{done:?}");
        let pins = pins.into_inner().expect("the pins");
        assert!(!pins.is_empty());
        assert!(
            pins.iter().all(|(_, pinned)| !pinned),
            "no reader holds a pin past the head: {pins:?}"
        );
        assert_deleted(&world, "pg-clone", lease);
    }
}

/// Codex's P2 on #313: a reader that pins head after the delete read the
/// rows and lets its pin go again before the delete reads them after the
/// conflict leaves the head as it was and no reader row. The conflict is
/// on the condition that no reader pin row exist (the transaction's
/// first op while the head is still to be deleted), so the delete is
/// refused as for a reader still there: nothing deleted past its lease,
/// which it lets go at once (a serve may take it again), and the same
/// command then deletes the clone. As first built the delete took an
/// empty listing for a daemon that uploads, and kept its lease for its
/// whole term. Both on a served clone (with a cut row) and on one never
/// served; and a head that moved as well is still refused as in use,
/// with the lease kept.
#[test]
fn a_reader_that_pins_and_lets_go_during_the_head_transaction_is_a_reader() {
    for served_first in [true, false] {
        let world = World::new();
        world.clone("pg-clone", "t").expect("made");
        if served_first {
            served(&world, "pg-clone");
        }
        let vol = clone_remote("pg-clone").id;
        let before = state(&world, "pg-clone");
        let commit = before.head.expect("a head");
        let refused = meddled(&world, "pg-clone", Meddling::ReaderComesAndGoes, false)
            .expect_err("refused: a reader pinned the clone");
        assert!(
            matches!(&refused, NotDeleted::Refused(why) if why.contains("a reader pinned it")
                && why.contains("Nothing was deleted")),
            "served {served_first}: {refused:?}"
        );
        let after = state(&world, "pg-clone");
        assert_eq!(after.head, Some(commit), "head kept");
        assert!(
            after.objects.contains(&keys::commit(vol, &commit)),
            "the commit kept"
        );
        assert_eq!(
            after.lease,
            fenced_from(before.lease.clone()),
            "served {served_first}: the delete's lease let go"
        );
        assert_eq!(
            State {
                lease: before.lease.clone(),
                ..after.clone()
            },
            before,
            "served {served_first}: nothing else changed"
        );
        let lease = after.lease;
        let done = deleted(&world, "pg-clone", "pg-data").expect("deleted");
        assert!(done.head, "{done:?}");
        assert_deleted(&world, "pg-clone", lease);
    }

    let world = World::new();
    world.clone("pg-clone", "t").expect("made");
    served(&world, "pg-clone");
    let refused = meddled(
        &world,
        "pg-clone",
        Meddling::ReaderComesAndGoesHeadMoved,
        false,
    )
    .expect_err("refused: the head moved");
    let NotDeleted::InUse(why) = refused else {
        panic!("{refused:?}");
    };
    assert!(
        why.contains("its head moved while it was being deleted"),
        "{why}"
    );
    let left = state(&world, "pg-clone");
    assert_eq!(
        left.head,
        Some([0x77; 32]),
        "the head as the daemon left it"
    );
    let held = left.lease.expect("the lease");
    assert_eq!(
        (held.holder.as_str(), held.expires_at_ms > now_ms()),
        (HOLDER, true),
        "the delete's lease, kept"
    );
}
