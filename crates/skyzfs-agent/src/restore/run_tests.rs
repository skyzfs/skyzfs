//! The restore and the browse on a model of the clone's pool
//! ([`super::fake`]), in the case design §5.4 asks M3 to test: a
//! snapshot restored from a cut published later than it, with files
//! changed, a child dataset created, a dataset renamed, a member moved
//! beneath a dataset created after *t*, a mount point set locally in
//! between on a dataset that had one at *t* and on one that inherited
//! it, a quota set after *t*, and a newer snapshot held for its own
//! publish. And the rig's controls, each of which the result shows.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use super::fake::{Ds, Fake, TIGHT};
use super::labels;
use super::run::{self, Areas, Clone, Controls, Error, Ops, Options, Resolved};
use super::tests::cuts_of;
use super::undo::State;
use crate::hold::{Held, Hold};
use crate::manifest::{Kind, Manifest, Member};
use crate::zfs::HOLD_TAG;

const RESTORE_STEPS: [&str; 13] = [
    "resolve",
    "clone",
    "rewrite",
    "import",
    "log",
    "holds",
    "members",
    "aside",
    "destroys",
    "renames",
    "properties",
    "rollback",
    "mount",
];

fn member(name: &str, kind: Kind, sg: u64, local: &[(&str, &str)]) -> Member {
    Member {
        name: name.into(),
        kind,
        guid: 1000 + sg,
        snapshot_guid: sg,
        local: local
            .iter()
            .map(|(k, v)| (k.to_string(), v.as_bytes().to_vec()))
            .collect(),
    }
}

/// A clone of the recording `config` at its first cut, and its pool's
/// GUID.
fn clone_areas() -> (u64, Areas, u64) {
    let (group, areas) = cuts_of("config").into_iter().next().expect("a cut");
    let views = [
        (areas[0].0, areas[0].1.as_slice()),
        (areas[1].0, areas[1].1.as_slice()),
        (areas[2].0, areas[2].1.as_slice()),
        (areas[3].0, areas[3].1.as_slice()),
    ];
    let (label, _) = labels::configuration(views, group).expect("the first cut reads");
    (group, areas, label.pool_guid)
}

fn ds(kind: Kind, local: &[(&str, &str)], snaps: &[(&str, u64, u64)]) -> Ds {
    Ds {
        kind,
        guid: 0,
        origin: None,
        local: local
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        received: BTreeMap::new(),
        inherited: BTreeSet::new(),
        snaps: snaps
            .iter()
            .map(|(n, g, t)| (n.to_string(), *g, *t))
            .collect(),
        content: "live".into(),
        mounted: false,
    }
}

/// The case: the manifest of `tank@t` and the clone's pool as the cut,
/// published later, holds it, to be imported as `new`.
fn case() -> Fake {
    let (group, areas, pool_guid) = clone_areas();
    let fs = Kind::Filesystem;
    let manifest = Manifest {
        pool: "tank".into(),
        pool_guid,
        snapshot: "t".into(),
        createtxg: 40,
        members: vec![
            member("tank", fs, 1, &[]),
            member("tank/a", fs, 2, &[("mountpoint", "/srv/a")]),
            member("tank/a/b", fs, 3, &[]),
            member("tank/c", fs, 4, &[]),
            member("tank/d", fs, 5, &[]),
            member("tank/e", fs, 6, &[]),
            member("tank/n", fs, 9, &[("canmount", "noauto")]),
            member("tank/q", fs, 8, &[("compression", "lz4")]),
            member("tank/v", Kind::Volume, 7, &[]),
        ],
    };
    let mut f = Fake {
        pool: "new".into(),
        guid: 4242,
        resolved: Some(Resolved {
            manifest,
            group,
            facts: vec![("row".into(), vec!["cut".into(), "7".into()])],
        }),
        clone: Some(Clone {
            device: (259, 3),
            areas,
            facts: vec![],
        }),
        leaves: vec![Some((259, 1)), Some((8, 0))],
        // CLOCK_MONOTONIC counts from boot: a time measured from 0 and
        // not from where it began shows (the review of #230 at a808d58).
        clock: 1_000_000_000_000_000,
        ..Fake::default()
    };
    let d = &mut f.ds;
    d.insert(
        "new".into(),
        ds(fs, &[], &[("t", 1, 40), ("later", 101, 50)]),
    );
    // A mount point changed after t on a dataset that had one.
    d.insert(
        "new/a".into(),
        ds(fs, &[("mountpoint", "/srv/a2")], &[("t", 2, 40)]),
    );
    d.insert("new/a/b".into(), ds(fs, &[], &[("t", 3, 40)]));
    // One set after t on a dataset that inherited its own.
    d.insert(
        "new/c".into(),
        ds(fs, &[("mountpoint", "/elsewhere")], &[("t", 4, 40)]),
    );
    // tank/d renamed after t.
    d.insert("new/d2".into(), ds(fs, &[], &[("t", 5, 40)]));
    // A dataset made after t, and the member tank/e moved beneath it.
    d.insert("new/made".into(), ds(fs, &[], &[]));
    d.insert("new/made/e".into(), ds(fs, &[], &[("t", 6, 40)]));
    d.insert("new/made/kid".into(), ds(fs, &[], &[]));
    d.insert(
        "new/kid".into(),
        ds(fs, &[("atime", "off")], &[("x", 102, 48)]),
    );
    d.insert(
        "new/n".into(),
        ds(fs, &[("canmount", "noauto")], &[("t", 9, 40)]),
    );
    // A quota set after t; a property inherited at t set after it.
    d.insert(
        "new/q".into(),
        ds(
            fs,
            &[("quota", "1G"), ("compression", "lz4"), ("atime", "off")],
            &[("t", 8, 40)],
        ),
    );
    d.insert("new/v".into(), ds(Kind::Volume, &[], &[("t", 7, 40)]));
    // The publish's holds, on @t and on a newer snapshot under way; one
    // of another tag on @t, which the restore keeps.
    let tag = |t: &str| [t.to_string()].into_iter().collect::<BTreeSet<_>>();
    f.holds.insert("new@t".into(), tag(HOLD_TAG));
    f.holds.insert("new@later".into(), tag(HOLD_TAG));
    f.holds.insert("new/a@t".into(), tag("user"));
    f
}

fn options() -> Options {
    Options {
        snapshot: "t".into(),
        pool: "new".into(),
        altroot: PathBuf::from("/alt"),
        log: Some("/dev/nvme0n1p3".into()),
        controls: Controls::default(),
    }
}

fn steps(f: &Fake) -> Vec<String> {
    let lines: Vec<Vec<&str>> = f
        .out
        .iter()
        .filter(|l| l.starts_with("step "))
        .map(|l| l.split(' ').collect())
        .collect();
    let mut last = 0u64;
    for w in &lines {
        assert_eq!(w.len(), 4, "{w:?}");
        let (a, b): (u64, u64) = (w[2].parse().expect("start"), w[3].parse().expect("end"));
        assert!(last <= a && a <= b, "{w:?} after {last}");
        last = b;
    }
    lines.iter().map(|w| w[1].to_string()).collect()
}

fn fact<'a>(f: &'a Fake, key: &str) -> Vec<&'a str> {
    let prefix = format!("fact {key} ");
    let all: Vec<&str> = f
        .out
        .iter()
        .filter_map(|l| l.strip_prefix(&prefix))
        .collect();
    assert_eq!(all.len(), 1, "fact {key}: {all:?}");
    all[0].split(' ').collect()
}

fn fact_none(f: &Fake, key: &str) -> bool {
    let prefix = format!("fact {key} ");
    !f.out.iter().any(|l| l.starts_with(&prefix))
}

fn names(f: &Fake) -> Vec<&str> {
    f.ds.keys().map(String::as_str).collect()
}

#[test]
fn a_restore_puts_the_pool_at_t_and_mounts_nothing_before_its_mount_step() {
    let mut f = case();
    run::restore(&mut f, &options()).expect("restored");
    assert_eq!(steps(&f), RESTORE_STEPS);
    // The members at their names of t, and nothing else.
    assert_eq!(
        names(&f),
        ["new", "new/a", "new/a/b", "new/c", "new/d", "new/e", "new/n", "new/q", "new/v"]
    );
    for (n, d) in &f.ds {
        assert_eq!(d.content, "t", "{n} rolled back");
        assert!(d.snaps.iter().all(|s| s.2 <= 40), "{n}: {:?}", d.snaps);
    }
    // Properties both ways; canmount as the manifest has it, set local,
    // and where it has none returned with `zfs inherit -S` (here to
    // `on`, as nothing was received).
    let local = |n: &str| -> BTreeMap<String, String> { f.ds[n].local.clone() };
    let props = |v: &[(&str, &str)]| -> BTreeMap<String, String> {
        v.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    };
    assert_eq!(local("new/a"), props(&[("mountpoint", "/srv/a")]));
    assert_eq!(local("new/c"), props(&[]));
    assert_eq!(
        local("new/q"),
        props(&[("compression", "lz4"), ("quota", "none"),])
    );
    assert_eq!(local("new/n"), props(&[("canmount", "noauto")]));
    assert_eq!(local("new/v"), props(&[]));
    // Mounted where t had them, each by the explicit mount, after the
    // rollback; the noauto one and the volume not.
    let mounts: Vec<(String, String)> = f
        .mounts()
        .into_iter()
        .map(|(s, p)| (s, p.display().to_string()))
        .collect();
    let want: Vec<(String, String)> = [
        ("new", "/alt/new"),
        ("new/a", "/alt/srv/a"),
        ("new/a/b", "/alt/srv/a/b"),
        ("new/c", "/alt/new/c"),
        ("new/d", "/alt/new/d"),
        ("new/e", "/alt/new/e"),
        ("new/q", "/alt/new/q"),
    ]
    .iter()
    .map(|(a, b)| (a.to_string(), b.to_string()))
    .collect();
    assert_eq!(mounts, want);
    assert!(
        f.mount_log
            .iter()
            .all(|(_, why)| why.starts_with("mount: mount ")),
        "{:?}",
        f.mount_log
    );
    let first_mount = f
        .calls
        .iter()
        .position(|c| c.starts_with("mount "))
        .expect("a mount");
    let last_rollback = f
        .calls
        .iter()
        .rposition(|c| c.starts_with("rollback "))
        .expect("a rollback");
    assert!(last_rollback < first_mount);
    // Parents first: by the depth of the mount point, then by the
    // mount point.
    let order: Vec<&str> = f.mount_log.iter().map(|(d, _)| d.as_str()).collect();
    assert_eq!(
        order,
        ["new", "new/c", "new/d", "new/e", "new/q", "new/a", "new/a/b"]
    );
    assert_eq!(
        fact(&f, "mounted"),
        ["7", "by_canmount", "0", "explicit", "7"]
    );
    assert_eq!(fact(&f, "mounted_early"), ["0"]);
    // The holds: the publish's released, another tag's kept.
    assert_eq!(fact(&f, "holds_released"), ["2"]);
    assert_eq!(fact(&f, "holds_other"), ["1", "new/a@t:user"]);
    assert_eq!(f.holds.get("new/a@t").map(|t| t.len()), Some(1));
    // The rest of the report.
    assert_eq!(fact(&f, "logs_removed"), ["1", "55"]);
    assert_eq!(fact(&f, "resolver_refused"), ["1", "/dev/log"]);
    assert_eq!(
        fact(&f, "members"),
        ["9", "moved", "2", "tank/d:new/d2", "tank/e:new/made/e"]
    );
    assert_eq!(fact(&f, "members_missing"), ["0"]);
    assert_eq!(fact(&f, "destroyed"), ["2", "new/kid", "new/made"]);
    assert_eq!(fact(&f, "canmount_off"), ["8"]);
    assert_eq!(f.logs, ["/dev/nvme0n1p3"]);
    assert_eq!(fact(&f, "row"), ["cut", "7"]);
    // The tool was asked for the pool the labels and manifest name.
    let pool_guid = clone_areas().2;
    assert!(
        f.calls
            .contains(&format!("tool 259:3 {pool_guid} 4242 new")),
        "{:?}",
        f.calls
    );
    assert!(f.calls.contains(&"import 4242 new rw".to_string()));
    // The pauses: each step's look, and each set and inherit.
    let p = &f.pauses;
    for at in [
        "import",
        "log",
        "holds",
        "members",
        "aside",
        "destroys",
        "renames",
        "properties",
        "rollback",
    ] {
        assert!(p.contains(&at.to_string()), "{at}: {p:?}");
    }
    assert!(p.contains(&"set:mountpoint:new/a".to_string()), "{p:?}");
    assert!(p.contains(&"inherit:mountpoint:new/c".to_string()), "{p:?}");
    assert!(p.contains(&"set:quota:new/q".to_string()), "{p:?}");
    assert!(p.contains(&"inherit:atime:new/q".to_string()), "{p:?}");
}

#[test]
fn each_control_of_the_rig_shows_in_the_result() {
    let with = |c: Controls| {
        let mut f = case();
        let mut o = options();
        o.controls = c;
        run::restore(&mut f, &o).expect("restored");
        f
    };
    let skip = |s: &str| Controls {
        skip: [s.to_string()].into_iter().collect(),
        ..Controls::default()
    };
    // No rollback: the content is the cut's, and new@later is kept.
    let f = with(skip("rollback"));
    assert!(!steps(&f).contains(&"rollback".to_string()));
    assert_eq!(f.ds["new"].content, "live");
    assert!(f.ds["new"].snaps.iter().any(|s| s.0 == "later"));
    // No destroys: what t did not have is still there.
    let f = with(skip("destroys"));
    assert!(names(&f).contains(&"new/kid"));
    assert!(names(&f).contains(&"new/made"));
    // No renames: the members are under the restore's own names.
    let f = with(skip("renames"));
    assert!(!names(&f).contains(&"new/d"));
    assert!(names(&f).iter().any(|n| n.starts_with("new/skz-restore-")));
    // No properties: the mount point set after t stays.
    let f = with(skip("properties"));
    assert_eq!(
        f.ds["new/a"].local.get("mountpoint").map(String::as_str),
        Some("/srv/a2")
    );
    // Where it then mounts is not its place: a fact, not a failure.
    let differ = fact(&f, "places_differ");
    assert!(differ.contains(&"tank/a:/srv/a:/srv/a2"), "{differ:?}");
    // Mounted right after the import: named, at the import.
    let f = with(Controls {
        mount_early: true,
        ..Controls::default()
    });
    assert_eq!(fact(&f, "mounted_early"), ["1", "new=import"]);
    assert_eq!(fact(&f, "unmounted_early"), ["0"]);
    // Unguarded: a set of a mount point without -u mounts at once.
    let f = with(Controls {
        unguarded: true,
        ..Controls::default()
    });
    let early = fact(&f, "mounted_early");
    assert!(early.contains(&"new/a=set:mountpoint:new/a"), "{early:?}");
    assert!(
        early.contains(&"new/c=inherit:mountpoint:new/c"),
        "{early:?}"
    );
    assert!(f
        .mount_log
        .iter()
        .any(|(_, why)| why.starts_with("remount")));
}

#[test]
fn a_restore_is_refused_before_the_import_where_the_clone_could_be_another_device() {
    for (leaves, why) in [
        (
            vec![Some((8, 0)), Some((259, 3))],
            "the clone's device 259:3 is a leaf of an imported pool",
        ),
        (vec![Some((8, 0)), None], "cannot be read"),
    ] {
        let mut f = case();
        f.leaves = leaves;
        let e = run::restore(&mut f, &options()).expect_err("refused");
        assert!(matches!(&e, Error::Refused(w) if w.contains(why)), "{e:?}");
        assert_eq!(steps(&f), ["resolve", "clone"]);
        assert!(!f
            .calls
            .iter()
            .any(|c| c.starts_with("tool") || c.starts_with("import")));
    }
}

#[test]
fn a_restore_is_refused_where_the_labels_are_of_another_pool() {
    let mut f = case();
    if let Some(r) = f.resolved.as_mut() {
        r.manifest.pool_guid ^= 1;
    }
    let e = run::restore(&mut f, &options()).expect_err("refused");
    assert!(
        matches!(&e, Error::Refused(w) if w.contains("the clone's labels are of the pool")),
        "{e:?}"
    );
    assert!(!f.calls.iter().any(|c| c.starts_with("tool")));
}

#[test]
fn a_failed_tool_stops_the_restore_before_the_import() {
    let mut f = case();
    f.tool_out = Some((
        "config\tok\tpool_guid=1\tleaf=/dev/clone\nidentity\tfailed\tnot the device\n".into(),
        Some(1),
    ));
    let e = run::restore(&mut f, &options()).expect_err("failed");
    assert!(
        matches!(&e, Error::Failed(w) if w.contains("identity failed not the device")),
        "{e:?}"
    );
    assert_eq!(steps(&f), ["resolve", "clone"]);
    assert!(!f.calls.iter().any(|c| c.starts_with("import")));
}

#[test]
fn a_hold_of_another_tag_where_the_restore_destroys_refuses_it_before_any_change() {
    let mut f = case();
    f.holds.insert(
        "new/kid@x".into(),
        ["keep".to_string()].into_iter().collect(),
    );
    let e = run::restore(&mut f, &options()).expect_err("refused");
    assert!(
        matches!(&e, Error::Refused(w) if w.contains("new/kid@x:keep")),
        "{e:?}"
    );
    // Refused on what it reads alone, before the log is added (review
    // of #230, D7): the pool is as it was imported.
    assert_eq!(steps(&f), ["resolve", "clone", "rewrite", "import"]);
    assert!(!f.calls.iter().any(|c| c.starts_with("add-log")
        || c.starts_with("release")
        || c.starts_with("set")
        || c.starts_with("rename")
        || c.starts_with("destroy")));
}

#[test]
fn a_received_copy_of_a_member_refuses_the_restore_before_the_log_is_added() {
    // A copy of tank/a@t received after t: two snapshots of its GUID,
    // and no dataset of tank/a's GUID to tell them apart.
    let mut f = case();
    f.ds.insert(
        "new/copy".into(),
        ds(Kind::Filesystem, &[], &[("t", 2, 60)]),
    );
    let e = run::restore(&mut f, &options()).expect_err("refused");
    assert!(
        matches!(&e, Error::Refused(w) if w.contains("tank/a on new/a@t new/copy@t")),
        "{e:?}"
    );
    assert!(
        !f.calls.iter().any(|c| c.starts_with("add-log")),
        "{:?}",
        f.calls
    );
    // With the datasets' GUIDs, the member's own is taken.
    let mut f = case();
    f.ds.insert(
        "new/copy".into(),
        ds(Kind::Filesystem, &[], &[("t", 2, 60)]),
    );
    for (name, d) in f.ds.iter_mut() {
        d.guid = if name == "new/copy" { 77 } else { 1 };
    }
    if let Some(d) = f.ds.get_mut("new/a") {
        d.guid = 1002;
    }
    run::restore(&mut f, &options()).expect("restored");
    assert!(
        f.calls.contains(&"destroy new/copy".to_string()),
        "{:?}",
        f.calls
    );
}

#[test]
fn a_mount_point_read_under_the_altroot_is_not_set_again() {
    // new/a's mount point is the one it had at t; zfs reads it under
    // the altroot (review of #230, S3).
    let mut f = case();
    if let Some(d) = f.ds.get_mut("new/a") {
        d.local.insert("mountpoint".into(), "/srv/a".into());
    }
    run::restore(&mut f, &options()).expect("restored");
    assert!(
        !f.calls
            .iter()
            .any(|c| (c.starts_with("set ") || c.starts_with("inherit "))
                && c.contains(" mountpoint ")
                && c.ends_with(" new/a")),
        "{:?}",
        f.calls
    );
    // One set after t is still inherited away.
    assert!(
        f.calls.contains(&"inherit -S mountpoint new/c".to_string()),
        "{:?}",
        f.calls
    );
}

#[test]
fn a_member_lost_after_t_is_named_and_the_rest_restored() {
    let mut f = case();
    f.ds.remove("new/q");
    run::restore(&mut f, &options()).expect("restored");
    assert_eq!(fact(&f, "members_missing"), ["1", "tank/q"]);
    assert!(!names(&f).contains(&"new/q"));
}

#[test]
fn a_browse_shows_each_members_snapshot_where_it_was_at_t_and_changes_nothing() {
    let mut f = case();
    run::browse(&mut f, &options()).expect("browsed");
    assert_eq!(
        steps(&f),
        ["resolve", "clone", "rewrite", "import", "mount"]
    );
    assert!(f.calls.contains(&"import 4242 new readonly".to_string()));
    let ro: Vec<(&str, String)> = f
        .ro_mounts
        .iter()
        .map(|(s, p)| (s.as_str(), p.display().to_string()))
        .collect();
    assert_eq!(
        ro,
        [
            ("new@t", "/alt/tank".to_string()),
            ("new/a@t", "/alt/srv/a".to_string()),
            ("new/c@t", "/alt/tank/c".to_string()),
            ("new/d2@t", "/alt/tank/d".to_string()),
            ("new/made/e@t", "/alt/tank/e".to_string()),
            ("new/q@t", "/alt/tank/q".to_string()),
            ("new/a/b@t", "/alt/srv/a/b".to_string()),
        ]
    );
    assert_eq!(fact(&f, "mounted"), ["7"]);
    for c in &f.calls {
        for verb in [
            "set", "inherit", "rename", "destroy", "rollback", "release", "add-log",
        ] {
            assert!(!c.starts_with(&format!("{verb} ")), "{c}");
        }
    }
    // The control: the live datasets, not their @t.
    let mut f = case();
    let mut o = options();
    o.controls.head = true;
    run::browse(&mut f, &o).expect("browsed");
    assert_eq!(f.ro_mounts[0].0, "new");
    assert!(f.ro_mounts.iter().all(|(s, _)| !s.contains('@')));
}

#[test]
fn the_labels_are_read_at_the_group_of_the_clone_line() {
    // The clone's label areas as at group 18, read at the case's group
    // (4): every label was written after it, and the restore is refused
    // before the tool. Read at any later group, they would be taken
    // (review of #230, S2).
    let (group, areas) = cuts_of("config")
        .into_iter()
        .find(|(g, _)| *g == 18)
        .expect("the cut of group 18");
    let mut f = case();
    assert!(group > f.resolved.as_ref().map_or(0, |r| r.group));
    if let Some(c) = f.clone.as_mut() {
        c.areas = areas;
    }
    let e = run::restore(&mut f, &options()).expect_err("refused");
    assert!(
        matches!(&e, Error::Refused(w) if w.contains("were all written after")),
        "{e:?}"
    );
    assert!(
        !f.calls.iter().any(|c| c.starts_with("tool")),
        "{:?}",
        f.calls
    );
    // And the refusal of a cut inside a reguid names the clone line's
    // group.
    let (group, areas) = cuts_of("config")
        .into_iter()
        .find(|(g, _)| *g == 20)
        .expect("the cut of group 20");
    let mut f = case();
    if let (Some(r), Some(c)) = (f.resolved.as_mut(), f.clone.as_mut()) {
        r.group = group;
        c.areas = areas;
    }
    let e = run::browse(&mut f, &options()).expect_err("refused");
    assert!(
        matches!(&e, Error::Refused(w) if w.contains("the cut (group 20)")),
        "{e:?}"
    );
}

#[test]
fn a_member_that_is_a_clone_of_what_the_restore_destroys_is_refused_before_the_log() {
    // tank/c is now a clone of a snapshot of new/made, which was made
    // after t and which the restore destroys (review of #230, D6).
    let mut f = case();
    if let Some(d) = f.ds.get_mut("new/c") {
        d.origin = Some("new/made@s".into());
    }
    let e = run::restore(&mut f, &options()).expect_err("refused");
    assert!(
        matches!(&e, Error::Refused(w) if w.contains("new/c (a clone of new/made@s)")),
        "{e:?}"
    );
    assert_eq!(steps(&f), ["resolve", "clone", "rewrite", "import"]);
    assert!(!f.calls.iter().any(|c| c.starts_with("add-log")));
    // A clone of a member's snapshot is no matter: both are kept.
    let mut f = case();
    if let Some(d) = f.ds.get_mut("new/c") {
        d.origin = Some("new/a@t".into());
    }
    run::restore(&mut f, &options()).expect("restored");
}

/// M3.8, step 6 (the lead's ruling on #258): while the clone's daemon
/// holds a write, the restore issues no `zpool add`, which takes the
/// pool's config lock: it ends barred with the reason, as a person's
/// `zpool add` through the agent is, before its record says log-add, so
/// that its undo clears no label. Once the hold has ended, the same
/// restore runs.
#[test]
fn a_hold_bars_the_log_add_before_the_record_says_it() {
    let mut f = case();
    f.writes_held = Some(Held {
        writes: 2,
        oldest_ms: 7_000,
        hold: Hold::Bound,
    });
    let e = run::restore(&mut f, &options()).expect_err("barred");
    assert!(
        matches!(&e, Error::Barred(w) if w.starts_with(
            "`zpool add` on new is barred: the volume's daemon holds 2 writes (hold bound, the \
             oldest for 7 s)"
        )),
        "{e:?}"
    );
    assert!(
        !f.calls.iter().any(|c| c.starts_with("add-log")),
        "{:?}",
        f.calls
    );
    assert!(f.logs.is_empty());
    assert!(
        f.kept.iter().all(|(state, _)| *state < State::LogAdd),
        "{:?}",
        f.kept
    );
    assert_eq!(steps(&f), ["resolve", "clone", "rewrite", "import"]);
    let mut f = case();
    run::restore(&mut f, &options()).expect("restored");
    assert_eq!(f.logs, ["/dev/nvme0n1p3"]);
}

fn set_manifest_local(f: &mut Fake, name: &str, k: &str, v: &str) {
    if let Some(m) = f
        .resolved
        .as_mut()
        .and_then(|r| r.manifest.members.iter_mut().find(|m| m.name == name))
    {
        m.local.insert(k.into(), v.as_bytes().to_vec());
    }
}

fn set_clone_local(f: &mut Fake, ds: &str, k: &str, v: &str) {
    if let Some(d) = f.ds.get_mut(ds) {
        d.local.insert(k.into(), v.into());
    }
}

#[test]
fn the_space_properties_are_none_through_the_rollback_and_ts_after_the_frees() {
    // Design §5.4: a limit that came with the cut can refuse the
    // rollback (the model refuses a rollback under a quota), and the
    // manifest's values are set after every member's rollback and the
    // pool's frees (the model refuses a limit while frees are pending),
    // the quotas before the reservations, nothing mounted in between.
    let mut f = case();
    set_manifest_local(&mut f, "tank/q", "quota", "2G");
    set_manifest_local(&mut f, "tank/a", "reservation", "1M");
    set_manifest_local(&mut f, "tank/v", "refreservation", "1M");
    // The cut's: a quota too small for t's content, and the volume's
    // own refreservation.
    set_clone_local(&mut f, "new/q", "quota", TIGHT);
    set_clone_local(&mut f, "new/v", "refreservation", "1M");
    run::restore(&mut f, &options()).expect("restored");
    assert_eq!(steps(&f), RESTORE_STEPS);
    let c = &f.calls;
    let at = |line: &str| {
        c.iter()
            .position(|x| x == line)
            .unwrap_or_else(|| panic!("{line}: {c:?}"))
    };
    let first_rollback = c
        .iter()
        .position(|x| x.starts_with("rollback "))
        .expect("a rollback");
    let last_rollback = c
        .iter()
        .rposition(|x| x.starts_with("rollback "))
        .expect("a rollback");
    for none in [
        "set -u quota none new/q",
        "set -u refreservation none new/v",
    ] {
        assert!(at(none) < first_rollback, "{none}: {c:?}");
    }
    let wait = at("wait-free new");
    assert!(last_rollback < wait, "{c:?}");
    let after = [
        "set -u quota 2G new/q",
        "set -u reservation 1M new/a",
        "set -u refreservation 1M new/v",
    ];
    let spaced: Vec<&str> = c[wait + 1..]
        .iter()
        .map(String::as_str)
        .filter(|x| x.starts_with("set ") && !x.contains(" canmount "))
        .collect();
    assert_eq!(spaced, after);
    // Each set once: none of the manifest's values before the rollback.
    for line in after {
        assert_eq!(c.iter().filter(|x| *x == line).count(), 1, "{line}: {c:?}");
    }
    let first_mount = c
        .iter()
        .position(|x| x.starts_with("mount "))
        .expect("a mount");
    assert!(at("set -u refreservation 1M new/v") < first_mount, "{c:?}");
    assert_eq!(
        f.ds["new/q"].local.get("quota").map(String::as_str),
        Some("2G")
    );
    assert_eq!(
        f.ds["new/a"].local.get("reservation").map(String::as_str),
        Some("1M")
    );
    assert_eq!(
        f.ds["new/v"]
            .local
            .get("refreservation")
            .map(String::as_str),
        Some("1M")
    );
    assert_eq!(fact(&f, "space_set"), ["3"]);
    assert_eq!(fact(&f, "rolled_back"), ["9"]);
    assert!(f.pauses.contains(&"space:quota:new/q".to_string()));
}

#[test]
fn a_limit_the_manifest_lacks_is_set_to_none_and_not_inherited() {
    // Design §5.4: filesystem_limit and snapshot_limit cannot be
    // inherited (the model refuses it, as ZFS does).
    let mut f = case();
    set_clone_local(&mut f, "new/c", "filesystem_limit", "5");
    set_clone_local(&mut f, "new/c", "snapshot_limit", "3");
    run::restore(&mut f, &options()).expect("restored");
    for line in [
        "set -u filesystem_limit none new/c",
        "set -u snapshot_limit none new/c",
    ] {
        assert!(f.calls.contains(&line.to_string()), "{line}: {:?}", f.calls);
    }
    assert!(!f
        .calls
        .iter()
        .any(|c| c.starts_with("inherit ") && c.contains("_limit")));
}

#[test]
fn a_parents_quota_is_none_before_a_member_moves_back_beneath_it() {
    // Review of #230 at 1fa2b28: tank/a/b was moved out of tank/a after
    // t, and tank/a was given a quota too small to take it back. ZFS
    // checks the new parent's quota on a rename across parents (the
    // model refuses a rename beneath a quota of TIGHT), so the limits
    // are `none` before any member is moved.
    let mut f = case();
    let b = f.ds.remove("new/a/b").expect("new/a/b");
    f.ds.insert("new/b2".into(), b);
    set_clone_local(&mut f, "new/a", "quota", TIGHT);
    run::restore(&mut f, &options()).expect("restored");
    assert_eq!(steps(&f), RESTORE_STEPS);
    let c = &f.calls;
    let none = c
        .iter()
        .position(|x| x == "set -u quota none new/a")
        .unwrap_or_else(|| panic!("{c:?}"));
    let first_rename = c
        .iter()
        .position(|x| x.starts_with("rename "))
        .expect("a rename");
    assert!(none < first_rename, "{c:?}");
    assert!(f.ds.contains_key("new/a/b"), "{:?}", names(&f));
    // new/a's, and the case's quota on new/q.
    assert_eq!(fact(&f, "space_none"), ["2"]);
    assert!(f.pauses.contains(&"set:quota:new/a".to_string()));
}

#[test]
fn a_thick_volume_grown_back_holds_no_reservation_while_frees_are_pending() {
    // Review of #230 at 1fa2b28: tank/v was shrunk after t. On a thick
    // volume, libzfs grows the refreservation with the volsize (the
    // model refuses a volsize set on a thick volume, one whose
    // refreservation equals its size, while frees are pending), so the
    // refreservation is `none` before the volsize is set, and t's after
    // the frees.
    let mut f = case();
    set_manifest_local(&mut f, "tank/v", "volsize", "2G");
    set_manifest_local(&mut f, "tank/v", "refreservation", "2G");
    set_clone_local(&mut f, "new/v", "volsize", "1G");
    set_clone_local(&mut f, "new/v", "refreservation", "1G");
    run::restore(&mut f, &options()).expect("restored");
    let c = &f.calls;
    let at = |line: &str| {
        c.iter()
            .position(|x| x == line)
            .unwrap_or_else(|| panic!("{line}: {c:?}"))
    };
    assert!(
        at("set -u refreservation none new/v") < at("set -u volsize 2G new/v"),
        "{c:?}"
    );
    assert!(at("wait-free new") < at("set -u refreservation 2G new/v"));
    assert_eq!(
        f.ds["new/v"].local.get("volsize").map(String::as_str),
        Some("2G")
    );
}

#[test]
fn trees_whose_clones_depend_on_each_other_refuse_the_restore_before_the_log() {
    // Review of #230 at 1fa2b28: two trees made after t, each holding a
    // clone of the other's snapshot. Neither is kept, so no member is a
    // clone of what is destroyed, but neither can be destroyed first:
    // refused with the premises, before the log device is labelled.
    let mut f = case();
    if let Some(d) = f.ds.get_mut("new/kid") {
        d.origin = Some("new/made/kid@s".into());
    }
    if let Some(d) = f.ds.get_mut("new/made/kid") {
        d.origin = Some("new/kid@x".into());
    }
    let e = run::restore(&mut f, &options()).expect_err("refused");
    assert!(
        matches!(&e, Error::Refused(w) if w.contains("depend on each other")),
        "{e:?}"
    );
    assert_eq!(steps(&f), ["resolve", "clone", "rewrite", "import"]);
    assert!(!f.calls.iter().any(|c| c.starts_with("add-log")));
    assert!(!f.calls.iter().any(|c| c.starts_with("release")));
    // Asked of the layout after the aside: new/kid is a clone of the
    // member tank/e's @t, which lies inside new/made only until the
    // aside step moves it out, so new/made goes first and nothing
    // depends both ways.
    let mut f = case();
    if let Some(d) = f.ds.get_mut("new/kid") {
        d.origin = Some("new/made/e@t".into());
    }
    if let Some(d) = f.ds.get_mut("new/made/kid") {
        d.origin = Some("new/kid@x".into());
    }
    run::restore(&mut f, &options()).expect("restored");
    assert_eq!(steps(&f), RESTORE_STEPS);
}

#[test]
fn a_non_member_beneath_a_moved_member_is_its_own_tree() {
    // Review of #230 at 238b932, S1: new/made/e/z lies beneath the
    // member tank/e, which the aside moves out of new/made, and is a
    // clone of new/kid@x, itself a clone of new/made/kid@s. Projected
    // with its member, z leaves new/made and nothing depends both ways;
    // left behind, new/made and new/kid would look like a cycle.
    let mut f = case();
    let fs = Kind::Filesystem;
    if let Some(d) = f.ds.get_mut("new/made/kid") {
        d.snaps = vec![("s".into(), 202, 47)];
    }
    if let Some(d) = f.ds.get_mut("new/kid") {
        d.origin = Some("new/made/kid@s".into());
    }
    let mut z = ds(fs, &[], &[]);
    z.origin = Some("new/kid@x".into());
    f.ds.insert("new/made/e/z".into(), z);
    run::restore(&mut f, &options()).expect("restored");
    assert_eq!(steps(&f), RESTORE_STEPS);
}

#[test]
fn a_cycle_through_a_renamed_origin_refuses_the_restore_before_the_log() {
    // Review of #230 at 238b932, S1: new/a/x is a clone of new/kid@x,
    // and new/kid/c of new/a/x@s2. The premises see it only with the
    // origins renamed as the aside renames their datasets; refused
    // before the log device is labelled.
    let mut f = case();
    let fs = Kind::Filesystem;
    let mut x = ds(fs, &[], &[("s2", 203, 49)]);
    x.origin = Some("new/kid@x".into());
    f.ds.insert("new/a/x".into(), x);
    let mut c = ds(fs, &[], &[]);
    c.origin = Some("new/a/x@s2".into());
    f.ds.insert("new/kid/c".into(), c);
    let e = run::restore(&mut f, &options()).expect_err("refused");
    assert!(
        matches!(&e, Error::Refused(w) if w.contains("depend on each other")),
        "{e:?}"
    );
    assert_eq!(steps(&f), ["resolve", "clone", "rewrite", "import"]);
    assert!(!f.calls.iter().any(|c| c.starts_with("add-log")));
}

fn set_clone_received(f: &mut Fake, ds: &str, k: &str, v: &str) {
    if let Some(d) = f.ds.get_mut(ds) {
        d.received.insert(k.into(), v.into());
    }
}

#[test]
fn a_received_limit_is_none_through_the_rollback_and_returned_with_inherit_s_after_the_frees() {
    // Design §5.4 (the lead's ruling on #230's R1): a limit whose value
    // was received (a pool received from a replica) is read with its
    // source, set to none with the others before any rename, and after
    // the rollbacks and the frees returned with `zfs inherit -S` where
    // the manifest has no local value; a count limit the manifest lacks
    // and that was not received stays at none.
    let mut f = case();
    set_clone_received(&mut f, "new/a", "quota", "5G");
    // A received value hidden by a local one set after t.
    set_clone_received(&mut f, "new/a", "refquota", "4G");
    set_clone_local(&mut f, "new/a", "refquota", "2G");
    set_clone_received(&mut f, "new/c", "filesystem_limit", "3");
    set_clone_local(&mut f, "new/c", "snapshot_limit", "2");
    run::restore(&mut f, &options()).expect("restored");
    assert_eq!(steps(&f), RESTORE_STEPS);
    let c = &f.calls;
    let at = |line: &str| {
        c.iter()
            .position(|x| x == line)
            .unwrap_or_else(|| panic!("{line}: {c:?}"))
    };
    let first_rename = c
        .iter()
        .position(|x| x.starts_with("rename "))
        .expect("a rename");
    for none in [
        "set -u quota none new/a",
        "set -u refquota none new/a",
        "set -u filesystem_limit none new/c",
        "set -u snapshot_limit none new/c",
    ] {
        assert!(at(none) < first_rename, "{none}: {c:?}");
    }
    let wait = c
        .iter()
        .rposition(|x| x == "wait-free new")
        .expect("a wait");
    let returned: Vec<&str> = c[wait + 1..]
        .iter()
        .map(String::as_str)
        .filter(|x| x.starts_with("inherit ") && !x.contains(" canmount "))
        .collect();
    assert_eq!(
        returned,
        [
            "inherit -S quota new/a",
            "inherit -S refquota new/a",
            "inherit -S filesystem_limit new/c",
        ]
    );
    assert_eq!(f.value("new/a", "quota"), "5G");
    assert_eq!(f.value("new/a", "refquota"), "4G");
    assert_eq!(f.value("new/c", "filesystem_limit"), "3");
    assert_eq!(f.value("new/c", "snapshot_limit"), "none");
    assert!(!f.ds["new/a"].local.contains_key("quota"));
    assert_eq!(fact(&f, "limits_received"), ["3"]);
    assert_eq!(fact(&f, "limits_returned"), ["3"]);
    assert!(f
        .pauses
        .contains(&"space:filesystem_limit:new/c".to_string()));
}

#[test]
fn a_received_limit_that_cannot_be_returned_ends_the_restore_naming_it() {
    // Design §5.4: the received limit returned is the cut's and the
    // content is t's, so a quota below what t uses is refused at the
    // last step (the model refuses a quota of TIGHT returned). The
    // restore ends with an error naming the dataset and the limit; the
    // limits after it are still put back, and nothing is mounted.
    let mut f = case();
    set_clone_received(&mut f, "new/a", "quota", TIGHT);
    set_clone_received(&mut f, "new/c", "snapshot_limit", "9");
    set_manifest_local(&mut f, "tank/q", "refquota", "1G");
    let e = run::restore(&mut f, &options()).expect_err("refused at the last step");
    let Error::Failed(why) = &e else {
        panic!("{e:?}")
    };
    assert!(why.contains("new/a quota (inherit -S quota"), "{why}");
    assert!(why.contains("1 of the members' limits"), "{why}");
    assert!(why.contains("left at none"), "{why}");
    // The ones after it were tried and put back.
    assert!(f.calls.contains(&"set -u refquota 1G new/q".to_string()));
    assert!(f
        .calls
        .contains(&"inherit -S snapshot_limit new/c".to_string()));
    assert_eq!(f.value("new/c", "snapshot_limit"), "9");
    assert_eq!(f.value("new/a", "quota"), "none");
    assert_eq!(fact(&f, "space_set"), ["1"]);
    assert_eq!(fact(&f, "limits_returned"), ["1"]);
    assert!(!steps(&f).contains(&"mount".to_string()));
    assert!(f.mounts().is_empty(), "{:?}", f.mounts());
}

#[test]
fn the_wait_for_the_frees_has_no_total_limit_while_freeing_falls() {
    // Design §5.4: no total limit; the 300 s count from the last fall of
    // the pool's `freeing`. 60 slices of 10 s, falling every 25.
    let mut f = case();
    set_manifest_local(&mut f, "tank/q", "quota", "2G");
    set_clone_local(&mut f, "new/q", "quota", TIGHT);
    f.free_slices = 60;
    f.freeing = (0..=60u64).map(|i| Ok(1000 - 10 * (i / 25))).collect();
    run::restore(&mut f, &options()).expect("restored");
    assert_eq!(steps(&f), RESTORE_STEPS);
    let waits = f.calls.iter().filter(|c| *c == "wait-free new").count();
    assert_eq!(waits, 61);
    let ns: u64 = fact(&f, "free_wait")[0].parse().expect("ns");
    assert!(ns >= 600_000_000_000, "{ns}");
    assert_eq!(
        f.ds["new/q"].local.get("quota").map(String::as_str),
        Some("2G")
    );
}

#[test]
fn the_wait_for_the_frees_fails_when_freeing_has_not_fallen_for_300_s() {
    // It falls once, after the first slice, then rises and stays: the
    // wait ends 300 s after that fall (a rise is not a fall), with an
    // error, and no limit is put back.
    let mut f = case();
    set_manifest_local(&mut f, "tank/q", "quota", "2G");
    set_clone_local(&mut f, "new/q", "quota", TIGHT);
    f.free_slices = 1000;
    f.freeing = [100, 90, 95].into_iter().map(Ok).collect();
    let e = run::restore(&mut f, &options()).expect_err("stalled");
    let Error::Failed(why) = &e else {
        panic!("{e:?}")
    };
    assert!(why.contains("has not fallen for 300 s"), "{why}");
    assert!(why.contains("left at none"), "{why}");
    let waits = f.calls.iter().filter(|c| *c == "wait-free new").count();
    assert_eq!(waits, 31, "one slice to the fall, then 30 of 10 s");
    assert!(!f.calls.contains(&"set -u quota 2G new/q".to_string()));
    assert!(fact_none(&f, "free_wait"));
}

#[test]
fn a_failed_read_of_freeing_is_an_error_and_not_a_stall() {
    let mut f = case();
    f.free_slices = 5;
    f.freeing = [
        Ok(100),
        Err(Error::Failed("zpool get freeing new: cannot open".into())),
    ]
    .into_iter()
    .collect();
    let e = run::restore(&mut f, &options()).expect_err("failed");
    assert!(
        matches!(&e, Error::Failed(w) if w == "zpool get freeing new: cannot open"),
        "{e:?}"
    );
    let waits = f.calls.iter().filter(|c| *c == "wait-free new").count();
    assert_eq!(waits, 1, "the read after the first slice fails it");
}

/// The restore's and the browse's places of a member set apart by
/// received mount points (design §5.4): the pool's root received one,
/// tank/c received one and had a local one set after t, tank/d received
/// one and was renamed after t, and tank/a's local value is the
/// manifest's.
fn received_places(f: &mut Fake) {
    set_clone_received(f, "new", "mountpoint", "/top");
    set_clone_received(f, "new/c", "mountpoint", "/recv/c");
    set_clone_received(f, "new/d2", "mountpoint", "/recv/d");
    set_clone_received(f, "new/a", "mountpoint", "/recv/a");
}

#[test]
fn a_quota_disabled_at_t_is_set_to_none_after_the_frees_and_hides_a_received_one() {
    // Review of #230 at a808d58: the manifest records a disabled quota
    // as 0, which libzfs refuses to set (the model refuses it too). t's
    // local none hides the received quota, so it is set, not returned.
    let mut f = case();
    set_manifest_local(&mut f, "tank/q", "quota", "0");
    set_manifest_local(&mut f, "tank/a", "refquota", "0");
    set_manifest_local(&mut f, "tank/c", "filesystem_limit", "0");
    if let Some(d) = f.ds.get_mut("new/q") {
        d.received.insert("quota".into(), "5G".into());
    }
    run::restore(&mut f, &options()).expect("restored");
    let c = &f.calls;
    let wait = c
        .iter()
        .position(|x| x == "wait-free new")
        .unwrap_or_else(|| panic!("{c:?}"));
    for line in [
        "set -u quota none new/q",
        "set -u refquota none new/a",
        "set -u filesystem_limit 0 new/c",
    ] {
        assert!(c[wait..].iter().any(|x| x == line), "{line}: {c:?}");
    }
    assert!(!c.iter().any(|x| x == "inherit -S quota new/q"), "{c:?}");
    assert!(!c.iter().any(|x| x.starts_with("set -u quota 0 ")), "{c:?}");
    assert_eq!(fact(&f, "limits_returned"), ["0"]);
    assert_eq!(
        f.ds.get("new/q")
            .and_then(|d| d.local.get("quota"))
            .map(String::as_str),
        Some("none")
    );
}

#[test]
fn a_browse_reads_only_the_mount_properties_of_a_member() {
    // Review of #230 at a808d58: a browse sets nothing, so a user
    // property that `zfs set` could not write, on a volume or on a
    // file system, does not stop it; only `mountpoint` and `canmount`
    // are read.
    let mut f = case();
    if let Some(r) = f.resolved.as_mut() {
        for m in r.manifest.members.iter_mut() {
            if m.name == "tank/v" || m.name == "tank/q" {
                m.local.insert("example:backup".into(), vec![0xff, 0, 0xfe]);
            }
        }
    }
    run::browse(&mut f, &options()).expect("browsed");
    assert_eq!(fact(&f, "mounted"), ["7"]);
    assert!(
        f.ro_mounts
            .iter()
            .any(|(s, p)| s == "new/q@t" && p.as_path() == std::path::Path::new("/alt/tank/q")),
        "{:?}",
        f.ro_mounts
    );
}

#[test]
fn restore_and_browse_put_a_member_at_its_received_place_under_a_local_one_set_after_t() {
    let want = [
        "/alt/recv/c",
        "/alt/recv/d",
        "/alt/srv/a",
        "/alt/srv/a/b",
        "/alt/top",
        "/alt/top/e",
        "/alt/top/q",
    ];
    let mut f = case();
    received_places(&mut f);
    run::restore(&mut f, &options()).expect("restored");
    let mut restored: Vec<(String, String)> = f
        .mounts()
        .into_iter()
        .map(|(ds, p)| (ds.replacen("new", "tank", 1), p.display().to_string()))
        .collect();
    restored.sort_by(|a, b| a.1.cmp(&b.1));
    let paths: Vec<&str> = restored.iter().map(|(_, p)| p.as_str()).collect();
    assert_eq!(paths, want, "{restored:?}");
    assert_eq!(
        fact(&f, "places_received"),
        ["4", "tank", "tank/a", "tank/c", "tank/d"]
    );
    assert!(fact_none(&f, "places_differ"));

    let mut f = case();
    received_places(&mut f);
    run::browse(&mut f, &options()).expect("browsed");
    let mut browsed: Vec<(String, String)> = f
        .ro_mounts
        .iter()
        .map(|(s, p)| {
            let ds = s.trim_end_matches("@t");
            let name = match ds {
                "new/d2" => "tank/d".to_string(),
                "new/made/e" => "tank/e".to_string(),
                _ => ds.replacen("new", "tank", 1),
            };
            (name, p.display().to_string())
        })
        .collect();
    browsed.sort_by(|a, b| a.1.cmp(&b.1));
    assert_eq!(browsed, restored);
    assert_eq!(
        fact(&f, "places_received"),
        ["4", "tank", "tank/a", "tank/c", "tank/d"]
    );
}

#[test]
fn a_member_zfs_would_mount_elsewhere_than_its_place_fails_the_mount_step_before_any_mount() {
    let mut f = case();
    set_manifest_local(&mut f, "tank/e", "mountpoint", "none");
    f.zfs_places.insert("new/q".into(), "/alt/other".into());
    f.zfs_places.insert("new/n".into(), "none".into());
    f.zfs_places.insert("new/e".into(), "/alt/tank/e".into());
    let e = run::restore(&mut f, &options()).expect_err("the places differ");
    let Error::Failed(text) = &e else {
        panic!("{e:?}")
    };
    for part in [
        "2 of the members",
        "tank/q (its place /new/q, ZFS's /other)",
        "tank/e (its place none, ZFS's /tank/e)",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    // tank/n is noauto: it is not mounted, so where ZFS would mount it
    // is not compared (design §5.4, the lead's ruling on F3).
    assert!(!text.contains("tank/n"), "{text}");
    assert!(f.mounts().is_empty(), "{:?}", f.mounts());
    assert!(
        !f.calls.iter().any(|c| c.starts_with("mount ")),
        "{:?}",
        f.calls
    );
}

fn browsed(f: &Fake) -> Vec<(String, String)> {
    f.ro_mounts
        .iter()
        .map(|(s, p)| (s.clone(), p.display().to_string()))
        .collect()
}

#[test]
fn a_received_mount_point_hidden_by_an_explicit_inherit_gives_no_place() {
    // Design §5.4 (the lead's ruling on F2 of the review of #230 at
    // a808d58): `zfs inherit` or `zfs receive -x` leaves the received
    // column showing a value that is not in force; the member then
    // takes its place from its parent, in the restore and the browse.
    let setup = || {
        let mut f = case();
        if let Some(d) = f.ds.get_mut("new/c") {
            d.local.remove("mountpoint");
            d.received.insert("mountpoint".into(), "/recv/c".into());
            d.inherited.insert("mountpoint".into());
        }
        // One in force beside it, so that the read is not ignored.
        set_clone_received(&mut f, "new/d2", "mountpoint", "/recv/d");
        f
    };
    let mut f = setup();
    run::restore(&mut f, &options()).expect("restored");
    let mounts: BTreeMap<String, String> = f
        .mounts()
        .into_iter()
        .map(|(s, p)| (s, p.display().to_string()))
        .collect();
    assert_eq!(mounts["new/c"], "/alt/new/c");
    assert_eq!(mounts["new/d"], "/alt/recv/d");
    assert_eq!(fact(&f, "places_received"), ["1", "tank/d"]);
    assert!(
        !f.calls.iter().any(|c| c == "inherit -S mountpoint new/c"),
        "{:?}",
        f.calls
    );

    let mut f = setup();
    run::browse(&mut f, &options()).expect("browsed");
    let got = browsed(&f);
    assert!(
        got.contains(&("new/c@t".into(), "/alt/tank/c".into())),
        "{got:?}"
    );
    assert!(
        got.contains(&("new/d2@t".into(), "/alt/recv/d".into())),
        "{got:?}"
    );
    assert_eq!(fact(&f, "places_received"), ["1", "tank/d"]);
}

#[test]
fn a_received_canmount_off_or_noauto_is_carried_and_the_member_is_not_mounted() {
    // Design §5.4 (the lead's ruling on F3): a received canmount is
    // carried as it is; the restore does not make it a local on, and
    // neither the restore nor the browse mounts the member. Where ZFS
    // would mount such a member is not compared with its place.
    let setup = || {
        let mut f = case();
        set_clone_received(&mut f, "new/c", "canmount", "off");
        set_clone_received(&mut f, "new/d2", "canmount", "noauto");
        // A local on set after t hides a received off: the received one
        // is the member's.
        set_clone_received(&mut f, "new/made/e", "canmount", "off");
        set_clone_local(&mut f, "new/made/e", "canmount", "on");
        // The manifest's noauto beats a received on.
        set_clone_received(&mut f, "new/n", "canmount", "on");
        f.zfs_places.insert("new/c".into(), "/alt/other".into());
        f
    };
    let mut f = setup();
    run::restore(&mut f, &options()).expect("restored");
    let c = &f.calls;
    for name in ["new/c", "new/d", "new/e"] {
        assert!(
            c.contains(&format!("inherit -S canmount {name}")),
            "{name}: {c:?}"
        );
        assert!(
            !c.iter()
                .any(|x| x.starts_with("set ") && x.contains(" canmount on ") && x.ends_with(name)),
            "{name}: {c:?}"
        );
        assert!(!c.contains(&format!("mount {name}")), "{name}: {c:?}");
    }
    assert!(!c.contains(&"received canmount new/n".to_string()), "{c:?}");
    assert_eq!(f.value("new/c", "canmount"), "off");
    assert_eq!(f.value("new/d", "canmount"), "noauto");
    assert_eq!(f.value("new/e", "canmount"), "off");
    assert_eq!(f.value("new/n", "canmount"), "noauto");
    assert_eq!(
        fact(&f, "canmount_received"),
        ["3", "tank/c:off", "tank/d:noauto", "tank/e:off"]
    );
    assert_eq!(
        fact(&f, "mounted"),
        ["4", "by_canmount", "0", "explicit", "4"]
    );

    let mut f = setup();
    run::browse(&mut f, &options()).expect("browsed");
    let got: Vec<String> = browsed(&f).into_iter().map(|(s, _)| s).collect();
    for name in ["new/c@t", "new/d2@t", "new/made/e@t", "new/n@t"] {
        assert!(!got.contains(&name.to_string()), "{name}: {got:?}");
    }
    assert!(got.contains(&"new/q@t".to_string()), "{got:?}");
    assert_eq!(
        fact(&f, "canmount_received"),
        ["3", "tank/c:off", "tank/d:noauto", "tank/e:off"]
    );
}

#[test]
fn a_mount_point_with_a_trailing_slash_agrees_with_zfss_joined_one() {
    // Review of #230 at a808d58, F4: ZFS gives the child of `/srv/a/`
    // the mount point `/srv/a//b`.
    let mut f = case();
    set_manifest_local(&mut f, "tank/a", "mountpoint", "/srv/a/");
    run::restore(&mut f, &options()).expect("restored");
    assert_eq!(f.value("new/a/b", "mountpoint"), "/srv/a//b");
    assert!(
        f.calls.contains(&"mount new/a/b".to_string()),
        "{:?}",
        f.calls
    );
}

#[test]
fn a_received_count_limit_is_refused_before_the_log_where_the_feature_is_disabled() {
    // Design §5.4 (the lead's ruling on F5): `zfs inherit -S` of a count
    // limit fails (ENOTSUP) where the pool's feature@filesystem_limits
    // is disabled.
    let mut f = case();
    f.features
        .insert("filesystem_limits".into(), "disabled".into());
    set_clone_received(&mut f, "new/c", "snapshot_limit", "5");
    let e = run::restore(&mut f, &options()).expect_err("refused");
    assert!(
        matches!(&e, Error::Refused(w) if w.contains("feature@filesystem_limits is disabled: tank/c snapshot_limit=5")),
        "{e:?}"
    );
    assert!(
        !f.calls.iter().any(|c| c.starts_with("add-log")),
        "{:?}",
        f.calls
    );

    // A received none is not returned where the feature is disabled, so
    // it is no refusal; nor one the manifest has a local value for, nor
    // one an explicit inherit hides.
    let mut f = case();
    f.features
        .insert("filesystem_limits".into(), "disabled".into());
    set_clone_received(&mut f, "new/c", "filesystem_limit", "none");
    set_clone_received(&mut f, "new/a", "snapshot_limit", "5");
    set_manifest_local(&mut f, "tank/a", "snapshot_limit", "7");
    set_clone_received(&mut f, "new/q", "snapshot_limit", "5");
    if let Some(d) = f.ds.get_mut("new/q") {
        d.inherited.insert("snapshot_limit".into());
    }
    // A local count limit at t means the feature was enabled then: the
    // case is the model's, to show that a manifest value is no refusal
    // of the premise. The 7 is set after the rollback, which ZFS refuses
    // on a pool with the feature disabled (ENOTSUP), as the model does
    // since M3.5b (review of #230 at 5fe5cf4, S4): the run ends there,
    // with the limit at none.
    let r = run::restore(&mut f, &options());
    assert!(
        matches!(&r, Err(Error::Failed(w)) if w.contains("new/a snapshot_limit") && w.contains("operation not supported")),
        "{r:?}"
    );
    assert!(
        f.calls.iter().any(|c| c.starts_with("add-log")),
        "the premise refused: {:?}",
        f.calls
    );
    assert!(
        !f.calls
            .iter()
            .any(|c| c.starts_with("inherit -S filesystem_limit")
                || c.starts_with("inherit -S snapshot_limit")),
        "{:?}",
        f.calls
    );
    assert_eq!(fact(&f, "limits_returned"), ["0"]);
}

#[test]
fn a_received_limit_hidden_by_a_local_none_set_after_t_is_returned() {
    // The review's suggestion at a808d58: a received quota, a local none
    // set over it after t, and no quota in the manifest: t's quota was
    // the received one.
    let mut f = case();
    set_clone_received(&mut f, "new/c", "quota", "5G");
    set_clone_local(&mut f, "new/c", "quota", "none");
    run::restore(&mut f, &options()).expect("restored");
    assert!(
        f.calls.contains(&"inherit -S quota new/c".to_string()),
        "{:?}",
        f.calls
    );
    assert_eq!(f.value("new/c", "quota"), "5G");
    assert_eq!(fact(&f, "limits_returned"), ["1"]);
}

#[test]
fn a_browse_mounts_a_parent_spelt_with_repeated_slashes_before_its_children() {
    // The review of #230 at 87eacee, D1: the browse's order is the
    // tidied path's, as the restore's is.
    let mut f = case();
    set_manifest_local(&mut f, "tank/a", "mountpoint", "/x////y");
    set_manifest_local(&mut f, "tank/c", "mountpoint", "/x/y/z/w");
    run::browse(&mut f, &options()).expect("browsed");
    let got: Vec<String> = browsed(&f).into_iter().map(|(s, _)| s).collect();
    let at = |s: &str| {
        got.iter()
            .position(|x| x == s)
            .unwrap_or_else(|| panic!("{s}: {got:?}"))
    };
    assert!(at("new/a@t") < at("new/c@t"), "{got:?}");
}

#[test]
fn a_received_count_limit_of_none_is_returned_only_over_a_local_value_with_the_feature_active() {
    let returned = |f: &Fake, k: &str, ds: &str| {
        f.calls
            .iter()
            .any(|c| c.as_str() == format!("inherit -S {k} {ds}"))
    };
    let local = |f: &Fake, k: &str, ds: &str| {
        f.ds.get(ds)
            .map(|d| d.local.contains_key(k))
            .expect("the dataset")
    };
    // The feature is read once, by the premise, and the members step
    // takes its value (review of #230 at 898357b, S1).
    let reads = |f: &Fake| {
        f.calls
            .iter()
            .filter(|c| c.as_str() == "feature filesystem_limits new")
            .count()
    };

    // Review of #230 at ffcbcae, P2: a received snapshot_limit of none
    // at t, a local 7 set over it after t (so the feature is active),
    // and none in the manifest. The restore clears the 7 and returns
    // the received none: the source is `received` as at t, and a later
    // receive of a limit takes effect.
    let mut f = case();
    set_clone_received(&mut f, "new/c", "snapshot_limit", "none");
    set_clone_local(&mut f, "new/c", "snapshot_limit", "7");
    run::restore(&mut f, &options()).expect("restored");
    assert!(returned(&f, "snapshot_limit", "new/c"), "{:?}", f.calls);
    assert!(!local(&f, "snapshot_limit", "new/c"), "left local");
    assert_eq!(f.value("new/c", "snapshot_limit"), "none");
    assert_eq!(fact(&f, "limits_returned"), ["1"]);
    assert_eq!(reads(&f), 1, "{:?}", f.calls);
    set_clone_received(&mut f, "new/c", "snapshot_limit", "3");
    assert_eq!(f.value("new/c", "snapshot_limit"), "3");

    // Review at 898357b, B3: a received none already in force (source
    // `received`) has nothing to return; `inherit -S` would activate a
    // feature that is only enabled.
    for state in ["active", "enabled"] {
        let mut f = case();
        f.features.insert("filesystem_limits".into(), state.into());
        set_clone_received(&mut f, "new/a", "filesystem_limit", "none");
        set_clone_received(&mut f, "new/c", "snapshot_limit", "none");
        run::restore(&mut f, &options()).expect("restored");
        assert!(
            !returned(&f, "filesystem_limit", "new/a") && !returned(&f, "snapshot_limit", "new/c"),
            "{state}: {:?}",
            f.calls
        );
        assert!(!local(&f, "snapshot_limit", "new/c"), "{state}");
        assert_eq!(fact(&f, "limits_returned"), ["0"], "{state}");
        assert_eq!(reads(&f), 1, "{state}: {:?}", f.calls);
        // The model activates the feature as ZFS does (review of #230
        // at 5fe5cf4, S4): the restore never activates it.
        assert_eq!(f.features["filesystem_limits"], state, "{:?}", f.calls);
    }

    // With the feature enabled or disabled, ZFS lets only a local none
    // be set over it: the value in force is none either way, and it is
    // left as it is (enabled: `inherit -S` would activate the feature;
    // disabled: it fails with ENOTSUP), and the restore is not refused.
    for state in ["enabled", "disabled"] {
        let mut f = case();
        f.features.insert("filesystem_limits".into(), state.into());
        set_clone_received(&mut f, "new/c", "snapshot_limit", "none");
        set_clone_local(&mut f, "new/c", "snapshot_limit", "none");
        set_clone_received(&mut f, "new/a", "filesystem_limit", "none");
        set_clone_local(&mut f, "new/a", "filesystem_limit", "none");
        run::restore(&mut f, &options()).expect("restored");
        assert!(
            !returned(&f, "filesystem_limit", "new/a") && !returned(&f, "snapshot_limit", "new/c"),
            "{state}: {:?}",
            f.calls
        );
        assert_eq!(f.value("new/c", "snapshot_limit"), "none", "{state}");
        assert_eq!(fact(&f, "limits_returned"), ["0"], "{state}");
        assert_eq!(reads(&f), 1, "{state}: {:?}", f.calls);
        assert_eq!(f.features["filesystem_limits"], state, "{:?}", f.calls);
    }

    // A local none over a received none where the feature is active is
    // returned: nothing is activated that was not.
    let mut f = case();
    set_clone_received(&mut f, "new/c", "snapshot_limit", "none");
    set_clone_local(&mut f, "new/c", "snapshot_limit", "none");
    run::restore(&mut f, &options()).expect("restored");
    assert!(returned(&f, "snapshot_limit", "new/c"), "{:?}", f.calls);
    assert!(!local(&f, "snapshot_limit", "new/c"));
}

#[test]
fn a_parent_spelt_with_dot_components_is_refused() {
    // Review of #230 at 898357b, B2 (and the bot's r4806433652): ZFS's
    // name check lets `.` and `..` through. The order of such places
    // was that of the resolved path; since the lead's ruling on the
    // look at efbfe31 (B-2), a member that mounts at such a place is
    // refused before anything is mounted, and so are the members that
    // inherit it.
    for parent in ["/srv/././data", "/srv/x/../data"] {
        for restore in [true, false] {
            let mut f = case();
            set_manifest_local(&mut f, "tank/a", "mountpoint", parent);
            set_manifest_local(&mut f, "tank/c", "mountpoint", "/srv/data/db");
            let e = if restore {
                run::restore(&mut f, &options())
            } else {
                run::browse(&mut f, &options())
            }
            .expect_err("refused");
            assert!(
                matches!(&e, Error::Refused(w) if w.contains(&format!("tank/a: the place {parent:?} has a"))),
                "{parent} {restore}: {e:?}"
            );
            if restore {
                assert!(
                    matches!(&e, Error::Refused(w) if w.contains(&format!("tank/a/b: the place \"{parent}/b\" has a"))),
                    "{parent}: {e:?}"
                );
            }
            assert!(
                !f.calls
                    .iter()
                    .any(|c| c.starts_with("mount") || c.starts_with("add-log")),
                "{parent} {restore}: {:?}",
                f.calls
            );
        }
    }
}

#[test]
fn a_place_that_climbs_out_of_the_altroot_is_never_mounted() {
    // Review of #230 at 898357b, B1: libzfs builds `/alt/../data` and
    // mount(2) resolves it to `/data`, a path of the node's own (design
    // §5.4).
    let no_mount = |f: &Fake| {
        !f.calls
            .iter()
            .any(|c| c.starts_with("mount ") || c.starts_with("mount-ro "))
    };

    // The manifest's value: refused before the log.
    let mut f = case();
    set_manifest_local(&mut f, "tank/c", "mountpoint", "/../data");
    let e = run::restore(&mut f, &options()).expect_err("refused");
    assert!(
        matches!(&e, Error::Refused(w) if w.contains("tank/c: the place \"/../data\" has a \"..\" component")),
        "{e:?}"
    );
    assert!(
        !f.calls.iter().any(|c| c.starts_with("add-log")),
        "{:?}",
        f.calls
    );
    assert!(no_mount(&f));

    // Not where the manifest's canmount means it is never mounted.
    let mut f = case();
    set_manifest_local(&mut f, "tank/c", "mountpoint", "/../data");
    set_manifest_local(&mut f, "tank/c", "canmount", "off");
    run::restore(&mut f, &options()).expect("restored");
    assert!(!f.calls.iter().any(|c| c == "mount new/c"), "{:?}", f.calls);

    // A received value is read before the log too, by the mount step's
    // own rule, and refused there (review of #230 at 5fe5cf4, S1).
    let before_log = |f: &Fake| !f.calls.iter().any(|c| c.starts_with("add-log"));
    let mut f = case();
    set_clone_received(&mut f, "new/c", "mountpoint", "/../data");
    let e = run::restore(&mut f, &options()).expect_err("refused");
    assert!(
        matches!(&e, Error::Refused(w) if w.contains("mount points refused before the log is added (design §5.4): tank/c: the place \"/../data\"")),
        "{e:?}"
    );
    assert!(before_log(&f), "{:?}", f.calls);
    assert!(no_mount(&f), "{:?}", f.calls);

    // A place inherited from a member that does not mount: tank/a with
    // canmount off at /../srv passes /../srv/b to tank/a/b, which does.
    let mut f = case();
    set_manifest_local(&mut f, "tank/a", "mountpoint", "/../srv");
    set_manifest_local(&mut f, "tank/a", "canmount", "off");
    let e = run::restore(&mut f, &options()).expect_err("refused");
    assert!(
        matches!(&e, Error::Refused(w) if w.contains("mount points refused before the log is added (design §5.4): tank/a/b: the place \"/../srv/b\"")),
        "{e:?}"
    );
    assert!(
        matches!(&e, Error::Refused(w) if !w.contains("tank/a:")),
        "{e:?}"
    );
    assert!(before_log(&f), "{:?}", f.calls);

    // Not refused where the mount step would not mount: a received
    // canmount of off in force, or a member the clone does not hold.
    let mut f = case();
    set_manifest_local(&mut f, "tank/c", "mountpoint", "/../data");
    set_clone_received(&mut f, "new/c", "canmount", "off");
    run::restore(&mut f, &options()).expect("restored");
    assert!(!f.calls.iter().any(|c| c == "mount new/c"), "{:?}", f.calls);
    let mut f = case();
    if let Some(r) = f.resolved.as_mut() {
        r.manifest.members.push(member(
            "tank/gone",
            Kind::Filesystem,
            99,
            &[("mountpoint", "/../gone")],
        ));
    }
    run::restore(&mut f, &options()).expect("restored");

    // ZFS's value alone outside, the place inside, with the properties
    // step skipped so that the manifest's value is never set and no
    // `differ` refusal comes first: the check of ZFS's value is what
    // stops it, and no control passes it (review of #230 at 5fe5cf4,
    // T1).
    let mut f = case();
    set_clone_local(&mut f, "new/c", "mountpoint", "/../data");
    let mut o = options();
    o.controls.skip = ["properties".to_string()].into_iter().collect();
    let e = run::restore(&mut f, &o).expect_err("failed");
    assert!(
        matches!(&e, Error::Failed(w) if w.contains("are refused (design §5.4), and nothing was mounted: tank/c: the place \"/../data\"")),
        "{e:?}"
    );
    assert!(no_mount(&f), "{:?}", f.calls);

    // The browse checks every place before its first mount; this one
    // comes after the root's and tank/a's in the order.
    let mut f = case();
    set_manifest_local(&mut f, "tank/c", "mountpoint", "/../srv/z/w");
    let e = run::browse(&mut f, &options()).expect_err("refused");
    assert!(
        matches!(&e, Error::Refused(w) if w.contains("tank/c: the place \"/../srv/z/w\" has a \"..\" component")),
        "{e:?}"
    );
    assert!(browsed(&f).is_empty(), "{:?}", browsed(&f));
}

#[test]
fn a_link_in_a_parent_that_points_out_of_the_altroot_is_never_mounted_through() {
    // The lead's ruling at 5fe5cf4 (design §5.4): a parent member's
    // content is t's data, and an absolute link in it is resolved from
    // the node's root, so a child mounted through it would cover a path
    // of the node's own. Each mount's target is resolved, links
    // followed, after its parent is mounted and before anything that
    // could mount it.
    let out = || {
        (
            Some("new/a".to_string()),
            PathBuf::from("/alt/srv/a/b"),
            PathBuf::from("/mnt/data"),
        )
    };
    let after = |f: &Fake, call: &str| -> Vec<String> {
        let at = f.calls.iter().position(|c| c == call).expect(call);
        f.calls[at + 1..].to_vec()
    };

    // The restore: new/a is mounted, then new/a/b's target is resolved
    // and refused before its canmount is touched or it is mounted.
    let mut f = case();
    f.links.push(out());
    let e = run::restore(&mut f, &options()).expect_err("failed");
    assert!(
        matches!(&e, Error::Failed(w) if w.contains("new/a/b: its mount point /alt/srv/a/b is /mnt/data with its links followed, not under the altroot /alt")),
        "{e:?}"
    );
    // What was mounted before the refusal stays, and is named (review
    // of #230 at 1960f5b, S2).
    let kept = fact(&f, "mounted_before_refusal");
    assert!(
        kept.len() >= 2 && kept[0] == (kept.len() - 1).to_string(),
        "{kept:?}"
    );
    assert!(kept.contains(&"new/a"), "{kept:?}");
    assert!(
        matches!(&e, Error::Failed(w) if w.contains(&format!("; mounted before it: {}; the members after it in the order were not mounted (canmount=off)", kept[1..].join(" ")))),
        "{e:?}"
    );
    let at = f.calls.iter().position(|c| c == "mount new/a");
    let check = f.calls.iter().position(|c| c == "real-path /alt/srv/a/b");
    assert!(
        at.is_some() && check.is_some() && at < check,
        "{:?}",
        f.calls
    );
    // Nothing touches new/a/b once its parent is mounted: not its
    // canmount, which can mount it, nor a mount.
    assert!(
        !after(&f, "mount new/a")
            .iter()
            .any(|c| c.contains("new/a/b")),
        "{:?}",
        f.calls
    );
    assert!(
        !f.ds["new/a/b"].mounted && !f.mounts().iter().any(|(_, p)| p.starts_with("/mnt")),
        "{:?}",
        f.mounts()
    );

    // A link that stays under the altroot is followed and mounted.
    let mut f = case();
    f.links.push((
        Some("new/a".into()),
        PathBuf::from("/alt/srv/a/b"),
        PathBuf::from("/alt/srv/other"),
    ));
    run::restore(&mut f, &options()).expect("restored");
    assert!(
        f.calls.iter().any(|c| c == "mount new/a/b"),
        "{:?}",
        f.calls
    );

    // An altroot that is a link is refused before the import: ZFS is
    // given the altroot as typed, and every check is made on the path
    // the links lead to, so the two must be one path (review of #230 at
    // efbfe31, B-1).
    let mut f = case();
    f.links
        .push((None, PathBuf::from("/alt"), PathBuf::from("/real/alt")));
    let e = run::restore(&mut f, &options()).expect_err("refused");
    assert!(
        matches!(&e, Error::Refused(w) if w.contains("the altroot /alt is /real/alt with its links followed: ZFS is given the altroot as typed, so its path must hold no link")),
        "{e:?}"
    );
    assert!(
        !f.calls.iter().any(|c| c.starts_with("import")),
        "{:?}",
        f.calls
    );

    // The link of a member that is not mounted is not there, so the
    // child is mounted.
    let mut f = case();
    f.links.push((
        Some("new/n".into()),
        PathBuf::from("/alt/srv/a/b"),
        PathBuf::from("/mnt/data"),
    ));
    run::restore(&mut f, &options()).expect("restored");

    // The browse: tank/a's snapshot is mounted, then tank/a/b's target
    // is refused before its mount.
    let mut f = case();
    f.links.push(out());
    let e = run::browse(&mut f, &options()).expect_err("failed");
    assert!(
        matches!(&e, Error::Failed(w) if w.contains("tank/a/b: its mount point /alt/srv/a/b is /mnt/data with its links followed, not under the altroot /alt")),
        "{e:?}"
    );
    let b = browsed(&f);
    assert!(
        b.contains(&("new/a@t".into(), "/alt/srv/a".into())),
        "{b:?}"
    );
    assert!(!b.iter().any(|(s, _)| s.starts_with("new/a/b")), "{b:?}");
}

#[test]
fn the_root_dataset_and_the_altroot_are_checked_too() {
    let refused = |f: &Fake, e: &Error, what: &str| {
        assert!(matches!(e, Error::Failed(w) if w.contains(what)), "{e:?}");
        assert!(
            !f.calls.iter().any(|c| c.starts_with("mount ")),
            "{:?}",
            f.calls
        );
    };

    // An altroot whose links lead to `/` (review S1 at 1960f5b) is
    // refused before anything else:
    // `the_altroot_must_lie_below_a_private_directory`.

    // The first in the order, the pool's root, is checked as the others
    // are: a link of the node's own where it mounts is followed.
    // The import's altroot in front of the default `/new`.
    let root = PathBuf::from("/alt/new");
    let mut f = case();
    f.links.push((None, root.clone(), PathBuf::from("/etc")));
    let e = run::restore(&mut f, &options()).expect_err("failed");
    refused(
        &f,
        &e,
        &format!(
            "new: its mount point {} is /etc with its links followed, not under the altroot /alt",
            root.display()
        ),
    );
    assert_eq!(fact(&f, "mounted_before_refusal"), vec!["0"]);
    assert!(
        matches!(&e, Error::Failed(w) if w.contains("mounted before it: none; the members after it")),
        "{e:?}"
    );

    // A sibling of the altroot that shares its name's first letters is
    // not under it: the comparison is by component.
    let mut f = case();
    f.links.push((
        Some("new/a".into()),
        PathBuf::from("/alt/srv/a/b"),
        PathBuf::from("/alt2/b"),
    ));
    let e = run::restore(&mut f, &options()).expect_err("failed");
    assert!(
        matches!(&e, Error::Failed(w) if w.contains("new/a/b: its mount point /alt/srv/a/b is /alt2/b with its links followed, not under the altroot /alt")),
        "{e:?}"
    );
    assert!(!f.ds["new/a/b"].mounted);
}

#[test]
fn the_altroot_must_lie_below_a_private_directory() {
    // Design §5.4 (1ad9eec; review of #230 at 1960f5b, D2): the bar is
    // asked first, so a refusal leaves the clone unmade, nothing
    // imported, no log added and nothing mounted.
    let nothing_after = |f: &Fake| {
        let at = f
            .calls
            .iter()
            .position(|c| c == "private-dir /alt")
            .expect("asked");
        assert_eq!(at, 0, "{:?}", f.calls);
        assert!(
            !f.calls.iter().any(|c| c.starts_with("resolve")
                || c.starts_with("import")
                || c.starts_with("add-log")
                || c.starts_with("mount")),
            "{:?}",
            f.calls
        );
    };
    for restore in [true, false] {
        let go = |f: &mut Fake| {
            if restore {
                run::restore(f, &options())
            } else {
                run::browse(f, &options())
            }
        };
        // The machine refuses the directories above the altroot.
        let mut f = case();
        f.private_refused = Some("/srv has mode 0777".into());
        let e = go(&mut f).expect_err("refused");
        assert!(
            matches!(&e, Error::Refused(w) if w == "/srv has mode 0777"),
            "{e:?}"
        );
        nothing_after(&f);

        // An altroot whose links lead to `/` (review S1), to its private
        // directory itself, or out of it. One with a link on its path is
        // refused as such, wherever it leads (review of #230 at efbfe31,
        // B-1); one that is its private directory, as not below it.
        for (link, d, real) in [
            (Some("/"), None, "/"),
            (None, Some("/alt"), "/alt"),
            (Some("/elsewhere/alt"), Some("/p"), "/elsewhere/alt"),
            (Some("/p/alt"), Some("/p"), "/p/alt"),
        ] {
            let mut f = case();
            if let Some(to) = link {
                f.links
                    .push((None, PathBuf::from("/alt"), PathBuf::from(to)));
            }
            f.private_at = d.map(PathBuf::from);
            let d = d.unwrap_or("/");
            let e = go(&mut f).expect_err("refused");
            let want = if link.is_some() {
                format!("the altroot /alt is {real} with its links followed: ZFS is given the altroot as typed, so its path must hold no link (design §5.4)")
            } else {
                format!("the altroot /alt is {real} with its links followed, not below its private directory {d}")
            };
            assert!(
                matches!(&e, Error::Refused(w) if w.contains(&want)),
                "{e:?}"
            );
            assert!(
                f.calls.iter().any(|c| c == "real-path /alt"),
                "{:?}",
                f.calls
            );
            nothing_after(&f);
        }

        // Below it, the run goes on and says where both are.
        let mut f = case();
        f.private_at = Some("/".into());
        go(&mut f).expect("ran");
        assert_eq!(fact(&f, "private_dir"), vec!["/", "/alt"]);
    }
}

#[test]
fn the_head_control_skips_a_member_whose_live_place_cannot_be_resolved() {
    // Review of #230 (thread on run.rs): in `browse --head` a directory
    // of the snapshot can since have become a file in the live parent,
    // and the walk of `new/a/b`'s place then fails (ENOTDIR). The
    // control skips that member, as it skips one whose read-only mount
    // fails, and mounts the rest. A place that leads out of the altroot
    // still ends the run, and so does a failed walk in the browse
    // itself.
    let not_dir = || {
        Some((
            "real-path /alt/srv/a/b".to_string(),
            Error::Failed("cannot resolve /alt/srv/a/b: Not a directory (os error 20)".into()),
        ))
    };
    let mut f = case();
    f.fail = not_dir();
    let mut o = options();
    o.controls.head = true;
    run::browse(&mut f, &o).expect("browsed");
    assert_eq!(
        fact(&f, "browse_unplaced"),
        [
            "tank/a/b",
            "error:_cannot_resolve_/alt/srv/a/b:_Not_a_directory_(os_error_20)"
        ]
    );
    assert!(
        !f.ro_mounts.iter().any(|(s, _)| s == "new/a/b"),
        "{:?}",
        f.ro_mounts
    );
    assert_eq!(f.ro_mounts.len(), 6, "{:?}", f.ro_mounts);
    assert_eq!(fact(&f, "mounted"), ["6"]);

    // A member early in the order is skipped and the walk goes on: the
    // members after it are mounted (review of #230 at efbfe31, the plant
    // that ended the loop at the first skip).
    let mut f = case();
    f.fail = Some((
        "real-path /alt/tank/c".to_string(),
        Error::Failed("cannot resolve /alt/tank/c: Not a directory (os error 20)".into()),
    ));
    run::browse(&mut f, &o).expect("browsed");
    assert_eq!(fact(&f, "browse_unplaced")[0], "tank/c");
    for later in ["new/d2", "new/q", "new/a/b"] {
        assert!(
            f.ro_mounts.iter().any(|(s, _)| s == later),
            "{later}: {:?}",
            f.ro_mounts
        );
    }
    assert!(
        !f.ro_mounts.iter().any(|(s, _)| s == "new/c"),
        "{:?}",
        f.ro_mounts
    );
    assert_eq!(fact(&f, "mounted"), ["6"]);

    // A failed read-only mount early in the order is skipped the same
    // way, and the members after it are mounted (review of #230 at
    // 0ce4c60: the plant that ended the loop at the second skip).
    let mut f = case();
    f.fail = Some((
        "mount-ro new/c ".to_string(),
        Error::Failed("mount: /alt/tank/c: wrong fs type".into()),
    ));
    run::browse(&mut f, &o).expect("browsed");
    assert_eq!(fact(&f, "browse_unplaced")[0], "tank/c");
    for later in ["new/d2", "new/q", "new/a/b"] {
        assert!(
            f.ro_mounts.iter().any(|(s, _)| s == later),
            "{later}: {:?}",
            f.ro_mounts
        );
    }
    assert_eq!(fact(&f, "mounted"), ["6"]);

    // The browse of the snapshots: the same failure ends the run.
    let mut f = case();
    f.fail = not_dir();
    let e = run::browse(&mut f, &options()).expect_err("failed");
    assert!(
        matches!(&e, Error::Failed(w) if w.contains("Not a directory")),
        "{e:?}"
    );
    assert!(
        !f.ro_mounts.iter().any(|(s, _)| s == "new/a/b@t"),
        "{:?}",
        f.ro_mounts
    );

    // A place that leads out ends the control too.
    let mut f = case();
    f.links
        .push((None, PathBuf::from("/alt/srv/a/b"), PathBuf::from("/etc")));
    let e = run::browse(&mut f, &o).expect_err("failed");
    assert!(
        matches!(&e, Error::Failed(w) if w.contains("is /etc with its links followed, not under the altroot /alt")),
        "{e:?}"
    );
    assert!(
        !f.ro_mounts.iter().any(|(s, _)| s == "new/a/b"),
        "{:?}",
        f.ro_mounts
    );
}

#[test]
fn a_mount_point_with_dots_is_refused_before_any_mount() {
    // The lead's ruling on the review of #230 at efbfe31, B-2 (design
    // §5.4): `zfs mount` makes each prefix of ZFS's raw string a
    // directory (libzfs `mkdirp`) before the dots are resolved, so
    // `/srv/a/l/nologin/../../alt/srv/a/b`, with `l` a link of t's data
    // to `/etc`, would make `/etc/nologin` on the node and then land
    // under the altroot. A member whose mount point has a `.` or `..`
    // component is refused, in the restore and the browse, before the
    // log is added and before anything is mounted.
    let dotted = |f: &mut Fake, value: &str| {
        let r = f.resolved.as_mut().expect("resolved");
        let b = r
            .manifest
            .members
            .iter_mut()
            .find(|m| m.name == "tank/a/b")
            .expect("tank/a/b");
        *b = member("tank/a/b", Kind::Filesystem, 3, &[("mountpoint", value)]);
    };
    for value in [
        "/srv/a/l/nologin/../../alt/srv/a/b",
        // A `..` after a link (review of #230 at 1960f5b, B1): refused
        // as dots now, wherever the link leads.
        "/srv/a/l/../b",
        "/srv/a/none/../b",
        "/srv/a/./b",
        "/srv/a/b/.",
        "/srv/a/b/..",
    ] {
        for restore in [true, false] {
            let mut f = case();
            dotted(&mut f, value);
            f.links.push((
                Some("new/a".to_string()),
                PathBuf::from("/alt/srv/a/l"),
                PathBuf::from("/etc"),
            ));
            let e = if restore {
                run::restore(&mut f, &options())
            } else {
                run::browse(&mut f, &options())
            }
            .expect_err("refused");
            let dots = if value.ends_with("/.") || value.contains("/./") {
                "\".\""
            } else {
                "\"..\""
            };
            let want = format!("tank/a/b: the place {value:?} has a {dots} component, and zfs mount makes each prefix of it a directory before it resolves the dots (design §5.4)");
            let want = if restore {
                format!("mount points refused before the log is added (design §5.4): {want}")
            } else {
                want
            };
            assert!(
                matches!(&e, Error::Refused(w) if w.contains(&want)),
                "{value} {restore}: {e:?}"
            );
            assert!(
                !f.calls
                    .iter()
                    .any(|c| c.starts_with("add-log") || c.starts_with("mount")),
                "{value} {restore}: {:?}",
                f.calls
            );
            assert!(browsed(&f).is_empty(), "{:?}", browsed(&f));
        }
    }

    // A member that does not mount is not refused for its place (the
    // reading since 5fe5cf4, S1): it is never given to `zfs mount`, and
    // a child that mounts is checked on the value it inherits.
    for restore in [true, false] {
        let mut f = case();
        set_manifest_local(&mut f, "tank/a/b", "mountpoint", "/srv/a/x/../b");
        set_manifest_local(&mut f, "tank/a/b", "canmount", "off");
        if restore {
            run::restore(&mut f, &options()).expect("restored");
        } else {
            run::browse(&mut f, &options()).expect("browsed");
        }
    }

    // A parent that does not mount, with a dotted mount point, and a
    // child that mounts and inherits it: the child is refused for the
    // value it inherits, and the parent is not named (review of #230 at
    // 0ce4c60, a test gap). A `noauto` leaf with dots is accepted.
    for restore in [true, false] {
        let mut f = case();
        set_manifest_local(&mut f, "tank/a", "mountpoint", "/srv/x/../a");
        set_manifest_local(&mut f, "tank/a", "canmount", "off");
        let e = if restore {
            run::restore(&mut f, &options())
        } else {
            run::browse(&mut f, &options())
        }
        .expect_err("refused");
        let want = "tank/a/b: the place \"/srv/x/../a/b\" has a \"..\" component";
        assert!(
            matches!(&e, Error::Refused(w) if w.contains(want) && !w.contains("tank/a: ")),
            "{restore}: {e:?}"
        );
        assert!(
            !f.calls
                .iter()
                .any(|c| c.starts_with("add-log") || c.starts_with("mount")),
            "{restore}: {:?}",
            f.calls
        );

        let mut f = case();
        set_manifest_local(&mut f, "tank/n", "mountpoint", "/srv/x/../n");
        if restore {
            run::restore(&mut f, &options()).expect("restored");
        } else {
            run::browse(&mut f, &options()).expect("browsed");
        }
    }
}

#[test]
fn a_failed_mount_names_what_it_left_mounted() {
    // Review of #230 at efbfe31, defect 4: a failure of `zfs mount`,
    // `set` or `inherit` part way leaves the members before it mounted,
    // as the check's refusal does, and says so the same way.
    for at in ["mount new/c", "inherit -S canmount new/c"] {
        let mut f = case();
        f.fail = Some((at.to_string(), Error::Failed("boom".into())));
        let e = run::restore(&mut f, &options()).expect_err("failed");
        let kept = fact(&f, "mounted_before_refusal");
        assert!(
            kept.len() >= 2 && kept[0] == (kept.len() - 1).to_string(),
            "{at}: {kept:?}"
        );
        assert!(kept.contains(&"new"), "{at}: {kept:?}");
        assert!(!kept.contains(&"new/c"), "{at}: {kept:?}");
        assert!(
            matches!(&e, Error::Failed(w) if w.starts_with("boom; mounted before it: ") && w.contains(&kept[1..].join(" ")) && w.ends_with("the members after it in the order were not mounted (canmount=off)")),
            "{at}: {e:?}"
        );
    }
}

/// The model's `feature@filesystem_limits` as ZFS keeps it (review of
/// #230 at 5fe5cf4, S4): a count limit set to a value, or `inherit -S`
/// of one, activates an enabled feature; a set to none does not.
#[test]
fn the_model_activates_the_feature_as_zfs_does() {
    let enabled = || {
        let mut f = case();
        f.features
            .insert("filesystem_limits".into(), "enabled".into());
        f
    };
    let mut f = enabled();
    f.set("new/c", "snapshot_limit", "none", true).expect("set");
    assert_eq!(f.features["filesystem_limits"], "enabled");
    f.set("new/c", "snapshot_limit", "7", true).expect("set");
    assert_eq!(f.features["filesystem_limits"], "active");
    let mut f = enabled();
    f.inherit("new/c", "filesystem_limit").expect("inherit");
    assert_eq!(f.features["filesystem_limits"], "active");
    let mut f = case();
    f.features
        .insert("filesystem_limits".into(), "disabled".into());
    assert!(f.set("new/c", "snapshot_limit", "7", true).is_err());
    assert!(f.inherit("new/c", "snapshot_limit").is_err());
    assert_eq!(f.features["filesystem_limits"], "disabled");
}

/// A failed read of the feature ends the restore before the log device
/// is added and before the record says so (review of #230 at 5fe5cf4,
/// S4).
#[test]
fn a_failed_read_of_the_feature_ends_the_restore_before_the_log() {
    let mut f = case();
    f.fail = Some((
        "feature".into(),
        Error::Failed("zpool get: no such pool".into()),
    ));
    let e = run::restore(&mut f, &options()).expect_err("failed");
    assert!(
        matches!(&e, Error::Failed(w) if w.contains("no such pool")),
        "{e:?}"
    );
    assert!(
        !f.calls.iter().any(|c| c.starts_with("add-log")),
        "{:?}",
        f.calls
    );
    assert!(
        !f.kept.iter().any(|(s, _)| *s >= State::LogAdd),
        "{:?}",
        f.kept
    );
    assert!(f.mount_log.is_empty(), "{:?}", f.mount_log);
}

/// M3.5b: the record is written before what each state names: begun
/// before the clone, with the GUID that the tool writes; cloned once
/// `skyzfsd clone` has made it and before its manifest is read; log-add
/// before `zpool add`; done after everything but the mount step. Each write
/// and each step is a point of the test hook `--kill-at`.
#[test]
fn the_record_is_kept_before_what_each_state_names() {
    let mut f = case();
    run::restore(&mut f, &options()).expect("restored");
    assert_eq!(
        f.kept,
        [
            (State::Begun, 4242),
            (State::Cloned, 4242),
            (State::LogAdd, 4242),
            (State::Done, 4242)
        ]
    );
    let call = |f: &Fake, p: &str| {
        f.calls
            .iter()
            .position(|c| c.starts_with(p))
            .unwrap_or_else(|| panic!("{p}: {:?}", f.calls))
    };
    assert!(
        call(&f, "keep begun") < call(&f, "make-clone"),
        "{:?}",
        f.calls
    );
    assert!(
        call(&f, "make-clone") < call(&f, "keep cloned")
            && call(&f, "keep cloned") < call(&f, "resolve"),
        "{:?}",
        f.calls
    );
    assert!(
        call(&f, "keep log-add") < call(&f, "add-log"),
        "{:?}",
        f.calls
    );
    assert!(call(&f, "keep done") < call(&f, "mount "), "{:?}", f.calls);
    // The tool writes the GUID the record holds.
    assert!(
        f.calls
            .iter()
            .any(|c| c.starts_with("tool ") && c.contains(" 4242 ")),
        "{:?}",
        f.calls
    );
    // Each point once, in order: the records and the steps.
    let want: Vec<String> = [
        "record:begun",
        "record:cloned",
        "step:resolve",
        "step:clone",
        "step:rewrite",
        "step:import",
        "record:log-add",
        "step:log",
        "step:holds",
        "step:members",
        "step:aside",
        "step:destroys",
        "step:renames",
        "step:properties",
        "step:rollback",
        "record:done",
        "step:mount",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(f.reached, want);
    // Each record kept says so, for the kill rig: `fact record STATE GUID`.
    let records: Vec<&str> = f
        .out
        .iter()
        .filter(|l| l.starts_with("fact record "))
        .map(String::as_str)
        .collect();
    assert_eq!(
        records,
        [
            "fact record begun 4242",
            "fact record cloned 4242",
            "fact record log-add 4242",
            "fact record done 4242"
        ]
    );
    // A record's point comes after that record is kept, never before.
    for (p, n) in f.reached.iter().zip(&f.reached_kept) {
        if let Some(state) = p.strip_prefix("record:") {
            let last = n.checked_sub(1).map(|i| f.kept[i].0);
            assert_eq!(
                last.map(super::undo::state_word),
                Some(state),
                "{p} reached with {n} records kept"
            );
        }
    }
    for p in &f.reached {
        assert!(
            super::command::kill_points().contains(p),
            "{p} is not a point --kill-at takes"
        );
    }
    // The limits grow with the larger of the manifest's members (9) and
    // the pool's datasets (12 here).
    assert_eq!(f.scales.first(), Some(&9), "{:?}", f.scales);
    assert_eq!(f.scales.iter().max(), Some(&12), "{:?}", f.scales);
    assert!(f.scales.windows(2).all(|w| w[0] < w[1]), "{:?}", f.scales);

    // A browse: begun, then done before its mount step; no log.
    let mut f = case();
    run::browse(&mut f, &options()).expect("browsed");
    assert_eq!(
        f.kept,
        [
            (State::Begun, 4242),
            (State::Cloned, 4242),
            (State::Done, 4242)
        ]
    );
    assert!(
        call(&f, "keep done") < call(&f, "mount-ro"),
        "{:?}",
        f.calls
    );
}

/// Nothing is made before the record is: a GUID that cannot be drawn,
/// or a record that cannot be written, ends the run before the clone.
#[test]
fn nothing_is_made_before_the_record_is_written() {
    let made = |f: &Fake| {
        f.calls.iter().any(|c| {
            c.starts_with("make-clone") || c.starts_with("resolve") || c.starts_with("clone")
        })
    };
    let mut f = case();
    f.guid = 0;
    assert!(run::restore(&mut f, &options()).is_err());
    assert!(f.kept.is_empty() && !made(&f), "{:?}", f.calls);
    let mut f = case();
    f.fail = Some(("keep begun".into(), Error::Failed("disk full".into())));
    let e = run::restore(&mut f, &options()).expect_err("failed");
    assert!(
        matches!(&e, Error::Failed(w) if w.contains("disk full")),
        "{e:?}"
    );
    assert!(f.kept.is_empty() && !made(&f), "{:?}", f.calls);
    assert_eq!(f.calls.last().map(String::as_str), Some("keep begun 4242"));
    // A failed write of a later state ends the run before its act.
    // Review of #234: a `skyzfsd clone` that fails leaves the record at
    // begun, which does not say the run made the clone, so its undo
    // never deletes one of that name; a record of cloned that cannot be
    // written ends the run before the manifest is read.
    let mut f = case();
    f.fail = Some((
        "make-clone".into(),
        Error::Failed("skyzfsd clone: the name was served".into()),
    ));
    assert!(run::restore(&mut f, &options()).is_err());
    assert_eq!(f.kept, [(State::Begun, 4242)]);
    assert_eq!(f.calls.last().map(String::as_str), Some("make-clone t"));
    let mut f = case();
    f.fail = Some(("keep cloned".into(), Error::Failed("disk full".into())));
    assert!(run::restore(&mut f, &options()).is_err());
    assert_eq!(f.kept, [(State::Begun, 4242)]);
    assert_eq!(f.calls.last().map(String::as_str), Some("keep cloned 4242"));
    // A manifest refused after the clone was made: the record says
    // cloned, so the undo deletes the run's clone.
    let mut f = case();
    f.resolved = None;
    assert!(run::restore(&mut f, &options()).is_err());
    assert_eq!(f.kept, [(State::Begun, 4242), (State::Cloned, 4242)]);
    let mut f = case();
    f.fail = Some(("keep log-add".into(), Error::Failed("disk full".into())));
    assert!(run::restore(&mut f, &options()).is_err());
    assert!(
        !f.calls.iter().any(|c| c.starts_with("add-log")),
        "{:?}",
        f.calls
    );
    let mut f = case();
    f.fail = Some(("keep done".into(), Error::Failed("disk full".into())));
    assert!(run::restore(&mut f, &options()).is_err());
    assert!(f.mount_log.is_empty(), "{:?}", f.mount_log);
}
