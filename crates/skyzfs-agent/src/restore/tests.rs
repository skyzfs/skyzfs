//! The restore's plans, the reading of the GUID tool's output, and the
//! configuration from the clone's labels, the last on the recorded pools
//! (`tests/fixtures/pools`).

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;

use super::labels;
use super::plan::*;
use super::tool;
use crate::manifest::{Kind, Manifest, Member};

fn member(name: &str, kind: Kind, snapshot_guid: u64, local: &[(&str, &str)]) -> Member {
    Member {
        name: name.to_string(),
        kind,
        guid: snapshot_guid + 1000,
        snapshot_guid,
        local: local
            .iter()
            .map(|(k, v)| (k.to_string(), v.as_bytes().to_vec()))
            .collect(),
    }
}

fn fs(name: &str, sg: u64) -> Member {
    member(name, Kind::Filesystem, sg, &[])
}

fn manifest(members: Vec<Member>) -> Manifest {
    Manifest {
        pool: "tank".into(),
        pool_guid: 7,
        snapshot: "t".into(),
        createtxg: 40,
        members,
    }
}

fn snap(name: &str, guid: u64, createtxg: u64) -> Snap {
    Snap {
        name: name.into(),
        guid,
        createtxg,
    }
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

#[test]
fn a_manifest_name_maps_to_the_restores_pool() {
    assert_eq!(mapped("tank", "tank", "new"), Ok("new".into()));
    assert_eq!(mapped("tank/a/b", "tank", "new"), Ok("new/a/b".into()));
    assert!(mapped("tankx/a", "tank", "new").is_err());
    assert!(mapped("other/a", "tank", "new").is_err());
    assert!(mapped("tan", "tank", "new").is_err());
}

#[test]
fn local_values_that_are_not_text_are_refused() {
    let mut m = fs("tank/a", 1);
    m.local.insert("user:x".into(), b"ok".to_vec());
    assert_eq!(
        text_locals(&m)
            .expect("text")
            .get("user:x")
            .map(String::as_str),
        Some("ok")
    );
    m.local.insert("user:y".into(), vec![0xff, 0xfe]);
    let e = text_locals(&m).expect_err("not UTF-8");
    assert!(e.contains("user:y") && e.contains("tank/a"), "{e}");
    let mut m = fs("tank/a", 1);
    m.local.insert("user:z".into(), b"a\0b".to_vec());
    assert!(text_locals(&m).is_err());
    // One property alone: the others' bytes do not matter.
    m.local.insert("mountpoint".into(), b"/srv/a".to_vec());
    assert_eq!(text_local(&m, "mountpoint"), Ok(Some("/srv/a".to_string())));
    assert_eq!(text_local(&m, "canmount"), Ok(None));
    let e = text_local(&m, "user:z").expect_err("a NUL");
    assert!(e.contains("user:z") && e.contains("tank/a"), "{e}");
}

#[test]
fn members_are_found_by_the_guid_of_their_snapshot() {
    let m = manifest(vec![
        fs("tank", 1),
        fs("tank/a", 2),
        fs("tank/a/b", 3),
        fs("tank/c", 4),
    ]);
    // tank/a was renamed to tank/x after t; tank/c was destroyed with
    // its snapshots; later snapshots and a new dataset are not members.
    let snaps = [
        snap("new@t", 1, 40),
        snap("new/x@t", 2, 40),
        snap("new/x/b@t", 3, 40),
        snap("new/x@later", 22, 50),
        snap("new/made@later", 23, 50),
    ];
    let got = find_members(&m, &snaps, &[], "new", false).expect("found");
    let found: Vec<(&str, &str, &str)> = got
        .found
        .iter()
        .map(|f| (f.name.as_str(), f.dataset.as_str(), f.snapshot.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("tank", "new", "new@t"),
            ("tank/a", "new/x", "new/x@t"),
            ("tank/a/b", "new/x/b", "new/x/b@t"),
        ]
    );
    assert_eq!(got.missing, s(&["tank/c"]));
    // The same for a restore: tank/c's children are not members.
    assert!(find_members(&m, &snaps, &[], "new", true).is_ok());
}

#[test]
fn a_restore_without_the_roots_snapshot_on_the_root_is_refused() {
    let m = manifest(vec![fs("tank", 1), fs("tank/a", 2)]);
    let e = find_members(&m, &[snap("new/a@t", 2, 40)], &[], "new", false).expect_err("no root");
    assert!(e.contains("no @t of the pool's root tank"), "{e}");
    let e = find_members(
        &m,
        &[snap("new/a@t", 1, 40), snap("new@t", 2, 40)],
        &[],
        "new",
        true,
    )
    .expect_err("root elsewhere");
    assert!(e.contains("is on new/a, not on the pool's root new"), "{e}");
}

#[test]
fn a_member_whose_parent_is_missing_refuses_a_restore_and_not_a_browse() {
    let m = manifest(vec![
        fs("tank", 1),
        fs("tank/a", 2),
        fs("tank/a/b", 3),
        fs("tank/ab", 4),
    ]);
    let snaps = [
        snap("new@t", 1, 40),
        snap("new/q@t", 3, 40),
        snap("new/ab@t", 4, 40),
    ];
    let e = find_members(&m, &snaps, &[], "new", true).expect_err("orphan");
    assert!(e.contains("tank/a/b (beneath tank/a)"), "{e}");
    assert!(!e.contains("tank/ab"), "{e}");
    let got = find_members(&m, &snaps, &[], "new", false).expect("browse");
    assert_eq!(got.missing, s(&["tank/a"]));
}

#[test]
fn holds_of_other_tags_block_only_what_the_restore_destroys() {
    let snaps = [
        snap("new@old", 9, 30),
        snap("new@t", 1, 40),
        snap("new@later", 5, 50),
        snap("new/made@x", 6, 45),
        snap("new/a@t", 2, 40),
    ];
    let found = [
        Found {
            name: "tank".into(),
            dataset: "new".into(),
            snapshot: "new@t".into(),
            kind: Kind::Filesystem,
        },
        Found {
            name: "tank/a".into(),
            dataset: "new/a".into(),
            snapshot: "new/a@t".into(),
            kind: Kind::Filesystem,
        },
    ];
    let others = |v: &[&str]| -> Vec<(String, String)> {
        v.iter()
            .map(|n| (n.to_string(), "keep".to_string()))
            .collect()
    };
    // On @t and before it: kept by the rollback, block nothing.
    assert!(blocking_holds(&others(&["new@t", "new@old", "new/a@t"]), &snaps, &found).is_empty());
    // Later than @t on a member, any on a non-member, one not listed.
    assert_eq!(
        blocking_holds(
            &others(&["new@later", "new/made@x", "new/gone@y"]),
            &snaps,
            &found
        ),
        s(&["new@later:keep", "new/made@x:keep", "new/gone@y:keep"])
    );
}

#[test]
fn members_go_aside_deepest_first_to_free_names() {
    let avoid: BTreeSet<String> = ["new/skz-restore-1", "new/skz-restore-3"]
        .iter()
        .map(|x| x.to_string())
        .collect();
    let plan = aside_plan(
        &["new", "new/a", "new/a/b/c", "new/z/y", "new/b"],
        "new",
        &avoid,
    );
    assert_eq!(
        plan,
        [
            ("new/a/b/c".to_string(), "new/skz-restore-2".to_string()),
            ("new/z/y".to_string(), "new/skz-restore-4".to_string()),
            ("new/a".to_string(), "new/skz-restore-5".to_string()),
            ("new/b".to_string(), "new/skz-restore-6".to_string()),
        ]
    );
    assert!(aside_plan(&["new"], "new", &BTreeSet::new()).is_empty());
}

fn dataset(name: &str, guid: u64, origin: Option<&str>) -> Dataset {
    Dataset {
        name: name.into(),
        guid,
        origin: origin.map(str::to_string),
    }
}

fn datasets(names: &[&str]) -> Vec<Dataset> {
    names.iter().map(|n| dataset(n, 0, None)).collect()
}

#[test]
fn what_is_not_kept_is_destroyed_shallowest_first_once() {
    let all = datasets(&[
        "new",
        "new/made",
        "new/made/kid",
        "new/k",
        "new/kept",
        "new/made2",
        "new/k/x",
    ]);
    let keep: BTreeSet<String> = s(&["new", "new/k", "new/kept"]).into_iter().collect();
    assert_eq!(
        destroy_plan(&all, &keep),
        Ok(s(&["new/made", "new/made2", "new/k/x"]))
    );
    assert_eq!(destroy_plan(&datasets(&["new"]), &keep), Ok(vec![]));
}

#[test]
fn a_tree_that_holds_a_clone_is_destroyed_before_its_origin() {
    // new/a is a clone of new/z's snapshot, new/z/k of new/b's: z goes
    // before b, a before z. A clone within the tree it comes from takes
    // no order (`zfs destroy -r` takes it with the tree).
    let all = vec![
        dataset("new", 1, None),
        dataset("new/a", 2, Some("new/z@s")),
        dataset("new/b", 3, None),
        dataset("new/z", 4, None),
        dataset("new/z/k", 5, Some("new/b@s")),
        dataset("new/z/j", 6, Some("new/z@s")),
    ];
    let keep: BTreeSet<String> = s(&["new"]).into_iter().collect();
    assert_eq!(
        destroy_plan(&all, &keep),
        Ok(s(&["new/a", "new/z", "new/b"]))
    );
}

#[test]
fn a_kept_clone_of_a_destroyed_tree_or_a_cycle_is_refused() {
    let keep: BTreeSet<String> = s(&["new", "new/kept"]).into_iter().collect();
    let all = vec![
        dataset("new", 1, None),
        dataset("new/kept", 2, Some("new/made/kid@s")),
        dataset("new/made", 3, None),
        dataset("new/made/kid", 4, None),
    ];
    let e = destroy_plan(&all, &keep).expect_err("kept clone");
    assert!(e.contains("new/kept (a clone of new/made/kid@s)"), "{e}");
    // A clone of a kept dataset is no matter: the kept one stays.
    let all = vec![
        dataset("new", 1, None),
        dataset("new/kept", 2, None),
        dataset("new/made", 3, Some("new/kept@s")),
    ];
    assert_eq!(destroy_plan(&all, &keep), Ok(s(&["new/made"])));
    // Two trees each holding a clone of the other's snapshot.
    let all = vec![
        dataset("new", 1, None),
        dataset("new/p", 2, None),
        dataset("new/p/c", 3, Some("new/q@s")),
        dataset("new/q", 4, None),
        dataset("new/q/c", 5, Some("new/p@s")),
    ];
    let keep: BTreeSet<String> = s(&["new"]).into_iter().collect();
    let e = destroy_plan(&all, &keep).expect_err("cycle");
    assert!(e.contains("depend on each other: new/p, new/q"), "{e}");
}

#[test]
fn members_come_back_parents_first() {
    let at = vec![
        ("tank/a/b".to_string(), "new/skz-restore-1".to_string()),
        ("tank".to_string(), "new".to_string()),
        ("tank/a".to_string(), "new/skz-restore-2".to_string()),
        ("tank/c".to_string(), "new/c".to_string()),
    ];
    assert_eq!(
        rename_plan(&at, "tank", "new").expect("plan"),
        [
            ("new/skz-restore-2".to_string(), "new/a".to_string()),
            ("new/skz-restore-1".to_string(), "new/a/b".to_string()),
        ]
    );
}

fn props(v: &[(&str, &str)]) -> BTreeMap<String, String> {
    v.iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn bytes(v: &BTreeMap<String, String>) -> BTreeMap<String, Vec<u8>> {
    v.iter()
        .map(|(k, v)| (k.clone(), v.as_bytes().to_vec()))
        .collect()
}

#[test]
fn properties_are_made_those_of_the_manifest_both_ways() {
    let want = props(&[
        ("mountpoint", "/srv"),
        ("compression", "lz4"),
        ("canmount", "noauto"),
    ]);
    let have = props(&[
        ("compression", "lz4"),
        ("atime", "off"),
        ("quota", "1G"),
        ("refreservation", "5M"),
        ("canmount", "off"),
        ("user:x", "y"),
    ]);
    let (sets, inherits) = property_plan(&want, &bytes(&have));
    assert_eq!(
        sets,
        [
            ("mountpoint".to_string(), "/srv".to_string()),
            ("quota".to_string(), "none".to_string()),
            ("refreservation".to_string(), "none".to_string()),
        ]
    );
    assert_eq!(inherits, s(&["atime", "user:x"]));
    let (sets, inherits) = property_plan(&want, &bytes(&want));
    assert!(sets.is_empty() && inherits.is_empty());
    for k in LIMITS {
        let (sets, inherits) = property_plan(&BTreeMap::new(), &bytes(&props(&[(k, "1M")])));
        assert_eq!(sets, [(k.to_string(), "none".to_string())]);
        assert!(inherits.is_empty());
    }
    assert_eq!(COUNT_LIMITS, ["filesystem_limit", "snapshot_limit"]);
    // A count limit the manifest has is the rollback step's, like a
    // space limit: none here, whatever the manifest says.
    let want = props(&[("snapshot_limit", "4")]);
    assert_eq!(
        property_plan(&want, &bytes(&props(&[("snapshot_limit", "9")]))),
        (
            vec![("snapshot_limit".to_string(), "none".to_string())],
            vec![]
        )
    );
    // 0 is a count limit (no snapshot), and the largest count is none.
    assert_eq!(
        property_plan(&BTreeMap::new(), &bytes(&props(&[("snapshot_limit", "0")]))).0,
        [("snapshot_limit".to_string(), "none".to_string())]
    );
    let max = u64::MAX.to_string();
    assert_eq!(
        property_plan(
            &BTreeMap::new(),
            &bytes(&props(&[("filesystem_limit", max.as_str())]))
        ),
        (vec![], vec![])
    );
}

#[test]
fn a_space_limit_is_none_through_the_rollback_and_the_manifests_after_it() {
    // Design §5.4: the four space properties are set to none before the
    // rollback, even where the clone holds the manifest's value, since
    // a limit that came with the cut can refuse the rollback; and none
    // of them is set to the manifest's value before it.
    for k in SPACE {
        let want = props(&[(k, "2G")]);
        for held in ["2G", "1G", "5M"] {
            assert_eq!(
                property_plan(&want, &bytes(&props(&[(k, held)]))),
                (vec![(k.to_string(), "none".to_string())], vec![]),
                "{k}={held}"
            );
        }
        // No limit held: nothing to clear, and still nothing set.
        for held in ["none", "0"] {
            assert_eq!(
                property_plan(&want, &bytes(&props(&[(k, held)]))),
                (vec![], vec![]),
                "{k}={held}"
            );
        }
        assert_eq!(property_plan(&want, &BTreeMap::new()), (vec![], vec![]));
    }
    // After: every member's quotas before any member's reservations,
    // then the count limits, each kind in the members' order; a
    // received limit the manifest lacks is returned, one it has is set.
    let rec = |v: &[&str]| {
        v.iter()
            .map(|x| x.to_string())
            .collect::<BTreeSet<String>>()
    };
    let want = vec![
        (
            "p".to_string(),
            props(&[("reservation", "1M"), ("refquota", "3G"), ("atime", "off")]),
            rec(&["quota", "refquota", "snapshot_limit"]),
        ),
        (
            "p/a".to_string(),
            props(&[
                ("refreservation", "2M"),
                ("quota", "2G"),
                ("filesystem_limit", "7"),
            ]),
            rec(&[]),
        ),
        (
            "p/b".to_string(),
            props(&[("quota", "none")]),
            rec(&["reservation"]),
        ),
    ];
    let t = |d: &str, k: &str, v: &str| (d.to_string(), k.to_string(), Put::Set(v.to_string()));
    let r = |d: &str, k: &str| (d.to_string(), k.to_string(), Put::Return);
    assert_eq!(
        limit_plan(&want),
        [
            r("p", "quota"),
            t("p/a", "quota", "2G"),
            t("p/b", "quota", "none"),
            t("p", "refquota", "3G"),
            t("p", "reservation", "1M"),
            r("p/b", "reservation"),
            t("p/a", "refreservation", "2M"),
            t("p/a", "filesystem_limit", "7"),
            r("p", "snapshot_limit"),
        ]
    );
    assert!(limit_plan(&[]).is_empty());
}

#[test]
fn a_space_limit_of_0_is_put_back_as_none_and_a_count_limit_of_0_as_0() {
    // A limit disabled at t is recorded as 0 (`zfs get -p`). libzfs
    // refuses `quota=0` and `refquota=0` ("use 'none' to disable"), and
    // 0 is none for the reservations too; for a count limit 0 is a
    // limit: no child, or no snapshot (review of #230 at a808d58).
    let props = |kv: &[(&str, &str)]| -> BTreeMap<String, String> {
        kv.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    };
    let want = vec![(
        "p".to_string(),
        props(&[
            ("quota", "0"),
            ("refquota", "0"),
            ("reservation", "0"),
            ("refreservation", "0"),
            ("filesystem_limit", "0"),
            ("snapshot_limit", "0"),
        ]),
        ["quota".to_string()].into_iter().collect::<BTreeSet<_>>(),
    )];
    let t = |k: &str, v: &str| ("p".to_string(), k.to_string(), Put::Set(v.to_string()));
    assert_eq!(
        limit_plan(&want),
        [
            t("quota", "none"),
            t("refquota", "none"),
            t("reservation", "none"),
            t("refreservation", "none"),
            t("filesystem_limit", "0"),
            t("snapshot_limit", "0"),
        ]
    );
}

#[test]
fn the_limits_are_read_whole_with_their_source_and_received_value() {
    let line = |k: &str, v: &str, r: &str, src: &str| format!("{k}\t{v}\t{r}\t{src}\n");
    let mut out = String::new();
    out += &line("quota", "1073741824", "2147483648", "local");
    out += &line("refquota", "0", "-", "default");
    out += &line("reservation", "5", "5", "received");
    out += &line("refreservation", "-", "-", "-");
    out += &line("filesystem_limit", "none", "-", "default");
    out += &line("snapshot_limit", "3", "4", "local");
    let read = limit_lines(&out).expect("read");
    assert_eq!(read.len(), 6);
    assert_eq!(
        read["quota"],
        Limit {
            value: "1073741824".into(),
            source: "local".into(),
            received: Some("2147483648".into())
        }
    );
    assert_eq!(read["refquota"].received, None);
    assert_eq!(read["reservation"].source, "received");
    assert_eq!(read["snapshot_limit"].received.as_deref(), Some("4"));
    assert!(no_limit(
        "refreservation",
        read["refreservation"].value.as_bytes()
    ));
    assert!(no_limit("filesystem_limit", b"none"));
    assert!(!no_limit("filesystem_limit", b"0"));
    assert!(no_limit("quota", b"0"));
    // A line missing, twice, of another property, cut, or of an unknown
    // source: refused.
    let first = line("quota", "0", "-", "default");
    let rest: String = out.lines().skip(1).map(|l| format!("{l}\n")).collect();
    for bad in [
        rest.clone(),
        format!("{first}{out}"),
        format!("{rest}{}", line("volsize", "0", "-", "default")),
        format!("{rest}quota\t0\t-\n"),
        format!("{rest}{}", line("quota", "0", "-", "inherited from p")),
    ] {
        assert!(limit_lines(&bad).is_err(), "{bad:?}");
    }
}

#[test]
fn the_counters_and_bytes_that_are_not_the_manifests_value_are_compared() {
    // The counters are local on a dataset whose limit is set, but are
    // never set or inherited (review of #230, D2): ZFS refuses both.
    let want = props(&[("filesystem_limit", "4"), ("filesystem_count", "1")]);
    let mut have = bytes(&props(&[("filesystem_limit", "4")]));
    have.insert("snapshot_count".into(), b"3".to_vec());
    have.insert("filesystem_count".into(), b"2".to_vec());
    // The limit held is the members and rollback steps': none here.
    assert_eq!(
        property_plan(&want, &have),
        (
            vec![("filesystem_limit".to_string(), "none".to_string())],
            vec![]
        )
    );
    for k in COUNTERS {
        assert_eq!(
            property_plan(&props(&[(k, "1")]), &BTreeMap::new()),
            (vec![], vec![])
        );
    }
    // The clone's value is bytes, compared whole: one that is not the
    // manifest's text is set again.
    let want = props(&[("user:x", "a")]);
    let have: BTreeMap<String, Vec<u8>> = [("user:x".to_string(), b"a\n".to_vec())].into();
    assert_eq!(
        property_plan(&want, &have).0,
        [("user:x".to_string(), "a".to_string())]
    );
}

#[test]
fn a_received_copy_of_a_members_snapshot_is_told_apart_by_its_dataset() {
    // tank/a@t was sent and received as new/copy after t: the copy's
    // snapshot has the GUID of tank/a@t, its dataset a GUID of its own.
    // member() gives a dataset the GUID 1000 + its snapshot's.
    let m = manifest(vec![fs("tank", 1), fs("tank/a", 2)]);
    let snaps = [
        snap("new@t", 1, 40),
        snap("new/copy@t", 2, 60),
        snap("new/a@t", 2, 40),
    ];
    let all = vec![
        dataset("new", 1001, None),
        dataset("new/a", 1002, None),
        dataset("new/copy", 77, None),
    ];
    for restore in [false, true] {
        let got = find_members(&m, &snaps, &all, "new", restore).expect("found");
        assert_eq!(got.found[1].dataset, "new/a");
        assert_eq!(got.found[1].snapshot, "new/a@t");
    }
    // Where no dataset, or more than one, has the member's GUID, nothing
    // is guessed.
    let none = vec![
        dataset("new", 1001, None),
        dataset("new/a", 5, None),
        dataset("new/copy", 77, None),
    ];
    let e = find_members(&m, &snaps, &none, "new", true).expect_err("none");
    assert!(
        e.contains("tank/a on new/copy@t new/a@t (none of its dataset's GUID 1002)"),
        "{e}"
    );
    let two = vec![
        dataset("new", 1001, None),
        dataset("new/a", 1002, None),
        dataset("new/copy", 1002, None),
    ];
    let e = find_members(&m, &snaps, &two, "new", false).expect_err("several");
    assert!(e.contains("(several of its dataset's GUID 1002)"), "{e}");
    assert!(e.contains("a copy received after t?"), "{e}");
}

#[test]
fn a_mount_point_is_read_as_stored() {
    assert_eq!(strip_altroot("/alt/srv/x", "/alt"), "/srv/x");
    assert_eq!(strip_altroot("/alt", "/alt/"), "/");
    assert_eq!(strip_altroot("/altx/srv", "/alt"), "/altx/srv");
    assert_eq!(strip_altroot("none", "/alt"), "none");
    assert_eq!(strip_altroot("/srv", ""), "/srv");
}

fn item(dataset: &str, canmount: &str, mountpoint: &str) -> MountItem {
    MountItem {
        dataset: dataset.into(),
        canmount: canmount.into(),
        local: true,
        mountpoint: mountpoint.into(),
        at: format!("/alt{mountpoint}"),
    }
}

#[test]
fn the_mount_step_mounts_parents_first_after_those_that_do_not_mount() {
    let order = mount_order(vec![
        item("new/a/b", "on", "/alt/new/a/b"),
        item("new/v", "on", "-"),
        item("new/a", "on", "/alt/new/a"),
        item("new/n", "noauto", "/alt/n"),
        item("new/l", "on", "legacy"),
        item("new", "on", "/alt/new"),
        item("new/m", "on", "/alt/b"),
    ]);
    let got: Vec<(&str, bool)> = order
        .iter()
        .map(|m| (m.dataset.as_str(), m.mounts()))
        .collect();
    assert_eq!(
        got,
        [
            ("new/v", false),
            ("new/n", false),
            ("new/l", false),
            ("new/m", true),
            ("new", true),
            ("new/a", true),
            ("new/a/b", true),
        ]
    );
}

#[test]
fn a_browse_mounts_each_member_where_it_was_at_t() {
    let m = manifest(vec![
        fs("tank", 1),
        member("tank/a", Kind::Filesystem, 2, &[("mountpoint", "/srv/a")]),
        fs("tank/a/b", 3),
        member("tank/n", Kind::Filesystem, 4, &[("mountpoint", "none")]),
        fs("tank/n/k", 5),
        member("tank/o", Kind::Filesystem, 6, &[("canmount", "off")]),
        fs("tank/o/k", 7),
        member("tank/v", Kind::Volume, 8, &[]),
        member("tank/l", Kind::Filesystem, 9, &[("mountpoint", "legacy")]),
    ]);
    let p = places(&m, "tank", &BTreeMap::new(), &BTreeMap::new()).expect("places");
    let want: [(&str, Option<&str>); 9] = [
        ("tank", Some("/tank")),
        ("tank/a", Some("/srv/a")),
        ("tank/a/b", Some("/srv/a/b")),
        ("tank/l", None),
        ("tank/n", None),
        ("tank/n/k", None),
        ("tank/o", None),
        ("tank/o/k", Some("/tank/o/k")),
        ("tank/v", None),
    ];
    let got: Vec<(&str, Option<&str>)> =
        p.iter().map(|(k, v)| (k.as_str(), v.as_deref())).collect();
    assert_eq!(got, want);
}

#[test]
fn a_members_place_is_its_local_mount_point_else_its_received_one_else_its_parents() {
    let m = manifest(vec![
        fs("tank", 1),
        // A received place, and a child that takes its place from it.
        fs("tank/r", 2),
        fs("tank/r/k", 3),
        // A local value is the manifest's: a received one does not
        // replace it.
        member("tank/l", Kind::Filesystem, 4, &[("mountpoint", "/srv/l")]),
        // A received none: no place, nor for the child.
        fs("tank/n", 5),
        fs("tank/n/k", 6),
        // A received place beneath a received none.
        fs("tank/n/k/p", 7),
        // A child whose own received place beats its parent's.
        fs("tank/r/o", 8),
        // Off: no mount, but the place passes on.
        member("tank/off", Kind::Filesystem, 9, &[("canmount", "off")]),
        fs("tank/off/k", 10),
        member("tank/v", Kind::Volume, 11, &[]),
    ]);
    let received: BTreeMap<String, String> = [
        ("tank/r", "/data/r"),
        ("tank/l", "/recv/l"),
        ("tank/n", "none"),
        ("tank/n/k/p", "/p"),
        ("tank/r/o", "/own"),
        ("tank/off", "/o"),
        ("tank/v", "/never"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let all = member_places(&m, "tank", &received).expect("places");
    let want: [(&str, Option<&str>); 11] = [
        ("tank", Some("/tank")),
        ("tank/l", Some("/srv/l")),
        ("tank/n", None),
        ("tank/n/k", None),
        ("tank/n/k/p", Some("/p")),
        ("tank/off", Some("/o")),
        ("tank/off/k", Some("/o/k")),
        ("tank/r", Some("/data/r")),
        ("tank/r/k", Some("/data/r/k")),
        ("tank/r/o", Some("/own")),
        ("tank/v", None),
    ];
    let got: Vec<(&str, Option<&str>)> = all
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_deref()))
        .collect();
    assert_eq!(got, want);
    // The browse mounts the same places, but where canmount is off.
    let browse = places(&m, "tank", &received, &BTreeMap::new()).expect("places");
    for (k, v) in &all {
        let off = k == "tank/off";
        assert_eq!(browse[k], if off { None } else { v.clone() }, "{k}");
    }
    // A received root's place is its own, not /ROOT_NAME.
    let root: BTreeMap<String, String> = [("tank".to_string(), "/top".to_string())].into();
    assert_eq!(
        member_places(&m, "tank", &root).expect("places")["tank/r/k"].as_deref(),
        Some("/top/r/k")
    );
    // Legacy is no place; a value that is not a path is refused.
    let legacy: BTreeMap<String, String> = [("tank/r".to_string(), "legacy".to_string())].into();
    assert_eq!(
        member_places(&m, "tank", &legacy).expect("places")["tank/r/k"],
        None
    );
    let bad: BTreeMap<String, String> = [("tank/r".to_string(), "srv".to_string())].into();
    assert!(member_places(&m, "tank", &bad).is_err());
    // The order of the members does not matter.
    let mut rev = m.clone();
    rev.members.reverse();
    assert_eq!(member_places(&rev, "tank", &received).expect("places"), all);
}

#[test]
fn a_place_must_stay_under_the_altroot() {
    let alt = Path::new("/alt");
    assert_eq!(
        under(alt, "/srv/a").expect("under"),
        Path::new("/alt/srv/a")
    );
    assert_eq!(under(alt, "/").expect("under"), Path::new("/alt"));
    // A `.` or `..` component is refused wherever it leads (design
    // §5.4, the lead's ruling on the review of #230 at efbfe31, B-2).
    for dotted in ["/a/../b", "/a/./b", "/a/b/.", "/a/b/..", "/./a", "/.."] {
        let e = under(alt, dotted).expect_err(dotted);
        assert!(
            e.contains("component, and zfs mount makes each prefix"),
            "{e}"
        );
    }
    assert_eq!(under(alt, "//a//b/").expect("under"), Path::new("/alt/a/b"));
    assert_eq!(
        under(alt, "/a.b/..c/.d").expect("under"),
        Path::new("/alt/a.b/..c/.d")
    );
    assert!(under(alt, "/../etc").is_err());
    assert!(under(alt, "/a/../../etc").is_err());
    assert!(under(alt, "relative").is_err());
}

const GOOD: &str = "config\tok\tpool_guid=7\tleaf=/dev/clone
identity\tok\tdevice=259:3
resolver\trefused\t/dev/disk/by-id/log
resolver\trefused\t/dev/sdc\topen: Device or resource busy
import\tok\tname=new
state\tok\troot=7
aux\tok\tcache=0\tspare=0
log\tok\tid=1\tguid=11\tstate=3
remove-log\tok\tguid=11
log\tok\tid=2\tguid=12\tstate=3
remove-log\tok\tguid=12
healthy\tok
reguid\tok\tpool_guid=99
lists\tok\tlog=0\tcache=0\tspare=0
export\tok
";

#[test]
fn a_run_of_the_tool_is_read_strictly() {
    assert_eq!(
        tool::read(GOOD, Some(0), 99, "new"),
        Ok(tool::Report {
            logs_removed: vec![11, 12],
            pool_guid: 99,
            refused: vec!["/dev/disk/by-id/log".into(), "/dev/sdc".into()],
        })
    );
    let no_logs: String = GOOD
        .lines()
        .filter(|l| !l.starts_with("log") && !l.starts_with("remove-log"))
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(
        tool::read(&no_logs, Some(0), 99, "new").map(|r| r.logs_removed),
        Ok(vec![])
    );
    let bad = |text: &str, status: Option<i32>, why: &str| {
        let e = tool::read(text, status, 99, "new").expect_err(why);
        assert!(e.contains(why), "{why}: {e}");
    };
    bad(GOOD, Some(1), "ended with exit 1");
    bad(GOOD, None, "ended with exit by a signal");
    bad(
        &GOOD.replace("pool_guid=99", "pool_guid=98"),
        Some(0),
        "the GUID 98, not 99",
    );
    bad(
        &GOOD.replace("name=new", "name=old"),
        Some(0),
        "another name",
    );
    bad(
        &GOOD.replace("log=0\tcache=0\tspare=0", "log=0\tcache=1\tspare=0"),
        Some(0),
        "lists ok log=0 cache=1",
    );
    bad(
        &GOOD.replace(
            "lists\tok\tlog=0\tcache=0\tspare=0",
            "lists\tfailed\tlog=1\tcache=0\tspare=0",
        ),
        Some(1),
        "the GUID tool: lists failed log=1",
    );
    bad(
        &GOOD.replace(
            "import\tok\tname=new",
            "import\tfailed\tNo such device or address",
        ),
        Some(1),
        "the GUID tool: import failed No such device or address",
    );
    bad(
        &GOOD.replace("/dev/disk/by-id/log", ""),
        Some(0),
        "does not read",
    );
    bad(
        &GOOD.replace("export\tok\n", ""),
        Some(0),
        "before its step export",
    );
    bad(
        &GOOD.replace("healthy\tok\n", ""),
        Some(0),
        "where the restore expects healthy",
    );
    bad(
        &GOOD.replace("remove-log\tok\tguid=12\n", ""),
        Some(0),
        "did not remove",
    );
    bad(
        &GOOD.replace("log\tok\tid=1\tguid=11\tstate=3\n", ""),
        Some(0),
        "with no log line",
    );
    bad(
        &format!("{GOOD}extra\tok\n"),
        Some(0),
        "where the restore expects nothing more",
    );
    bad(
        &GOOD.replace("healthy\tok", "healthy"),
        Some(0),
        "does not read",
    );
    bad(
        &GOOD.replace("guid=11\n", "guid=0x11\n"),
        Some(0),
        "no guid",
    );
    let late_log = GOOD
        .replace("aux\tok\tcache=0\tspare=0\n", "")
        .replace("healthy\tok\n", "healthy\tok\naux\tok\tcache=0\tspare=0\n");
    bad(&late_log, Some(0), "out of order");
}

// The recorded pools: the label areas at each cut.

const POOLS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/pools");

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex"))
        .collect()
}

/// The recording `name`'s label areas at each of its cuts: (group,
/// areas).
pub(super) fn cuts_of(name: &str) -> Vec<(u64, super::run::Areas)> {
    let dir = Path::new(POOLS).join(name);
    let mut text = String::new();
    flate2::read::GzDecoder::new(
        std::fs::File::open(dir.join("requests.tsv.gz")).expect("requests.tsv.gz"),
    )
    .read_to_string(&mut text)
    .expect("read");
    let dev_bytes: u64 = text
        .lines()
        .find_map(|l| l.strip_prefix("# dev_bytes "))
        .and_then(|v| v.trim().parse().ok())
        .expect("dev_bytes");
    let offsets = skyzfs_nvlist::phys_offsets(dev_bytes).expect("four labels");
    let size = skyzfs_nvlist::PHYS_SIZE as u64;
    let mut writes = Vec::new();
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let cols: Vec<&str> = line.split('\t').collect();
        let [i, op, offset, _, data] = cols.as_slice() else {
            panic!("a record of {} columns", cols.len());
        };
        if !op.starts_with("write") || *data == "-" {
            continue;
        }
        let offset: u64 = offset.parse().expect("an offset");
        let data = unhex(data);
        let end = offset + data.len() as u64;
        if offsets.iter().any(|&at| offset < at + size && at < end) {
            writes.push((i.parse::<usize>().expect("number"), offset, data));
        }
    }
    std::fs::read_to_string(dir.join("cuts.tsv"))
        .expect("cuts.tsv")
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(|line| {
            let cols: Vec<&str> = line.split('\t').collect();
            let group: u64 = cols[1].parse().expect("group");
            let prefix: usize = cols[2].parse().expect("prefix");
            let mut areas: Vec<(u64, Vec<u8>)> = offsets
                .iter()
                .map(|&at| (at, vec![0u8; size as usize]))
                .collect();
            for (_, offset, data) in writes.iter().filter(|(i, _, _)| *i < prefix) {
                for (at, area) in areas.iter_mut() {
                    let start = (*offset).max(*at);
                    let end = (offset + data.len() as u64).min(*at + size);
                    if start < end {
                        area[(start - *at) as usize..(end - *at) as usize].copy_from_slice(
                            &data[(start - offset) as usize..(end - offset) as usize],
                        );
                    }
                }
            }
            (group, areas)
        })
        .collect()
}

fn views(areas: &[(u64, Vec<u8>)]) -> [(u64, &[u8]); 4] {
    [
        (areas[0].0, areas[0].1.as_slice()),
        (areas[1].0, areas[1].1.as_slice()),
        (areas[2].0, areas[2].1.as_slice()),
        (areas[3].0, areas[3].1.as_slice()),
    ]
}

/// The three cuts of the recording `config` that fall inside a change
/// of the pool's identity or shape are refused by their cause, before
/// anything is imported; the five while the pool is a mirror are
/// refused as not one disk; every other cut of it gives the tool one
/// leaf, the clone at `/dev/clone`, of the pool the labels name.
#[test]
fn a_cut_inside_a_change_of_identity_is_refused_by_its_cause() {
    let mut refused = Vec::new();
    let mut read = 0;
    for (group, areas) in cuts_of("config") {
        match labels::configuration(views(&areas), group) {
            Ok((label, bytes)) => {
                read += 1;
                let list = skyzfs_nvlist::decode(&bytes).expect("the tool's list decodes");
                assert_eq!(
                    list.u64("pool_guid"),
                    Some(label.pool_guid),
                    "group {group}"
                );
                let tree = list.list("vdev_tree").expect("a root");
                let leaves: Vec<&str> = tree
                    .lists("children")
                    .expect("children")
                    .iter()
                    .filter_map(|c| c.str("path"))
                    .collect();
                assert_eq!(leaves, [labels::LEAF], "group {group}");
            }
            Err(why) => refused.push((group, why)),
        }
    }
    // Groups 28 to 32: the pool is a mirror between the attach and the
    // detach, which a restore does not take (design §5.2's premise).
    let (mirror, refused): (Vec<_>, Vec<_>) = refused
        .into_iter()
        .partition(|(g, _)| (28..=32).contains(g));
    assert_eq!(mirror.len(), 5);
    for (group, why) in &mirror {
        assert!(
            why.starts_with("the clone's top-level vdev is not one disk"),
            "{group}: {why}"
        );
    }
    let groups: Vec<u64> = refused.iter().map(|(g, _)| *g).collect();
    assert_eq!(groups, [20, 25, 35]);
    for ((group, why), cause) in refused.iter().zip([
        "a change of the pool's GUID (zpool reguid): its labels name two pools",
        "a change of the pool's shape (zpool attach or detach): its labels name two top-level vdevs",
        "a change of the device's identity (zpool attach or detach): its labels name two devices (guid)",
    ]) {
        assert!(
            why.starts_with(&format!("the cut (group {group}) falls inside {cause}")),
            "{why}"
        );
        assert!(why.ends_with("Nothing was imported: restore another snapshot."), "{why}");
    }
    assert_eq!(read, 18, "cuts read");
}

#[test]
fn a_received_value_is_in_force_only_where_its_source_is_received_or_local() {
    // Review of #230 at a808d58, F2: `zfs get -o received,source`.
    let r = |out: &str| received_line(out).expect(out);
    assert_eq!(r("/recv/c\treceived\n").in_force(), Some("/recv/c"));
    assert_eq!(r("/recv/c\tlocal\n").in_force(), Some("/recv/c"));
    // An explicit inherit or receive -x hides it.
    assert_eq!(r("/recv/c\tinherited from tank\n").in_force(), None);
    assert_eq!(r("/recv/c\tdefault\n").in_force(), None);
    assert_eq!(r("-\treceived\n").in_force(), None);
    assert_eq!(r("-\tlocal\n").value, None);
    // A value with a tab in it: the source is after the last one.
    assert_eq!(r("/a\tb\tlocal\n").value.as_deref(), Some("/a\tb"));
    for bad in [
        "",
        "/x\n",
        "/x\treceived",
        "/x\treceived\n/y\treceived\n",
        "\treceived\n",
        "/x\tsomething\n",
        "/x\tinherited from \n",
    ] {
        assert!(received_line(bad).is_err(), "{bad:?}");
    }
    // The limits follow the same rule.
    let limit = |source: &str| Limit {
        value: "none".into(),
        source: source.into(),
        received: Some("5G".into()),
    };
    assert_eq!(limit("received").received_in_force(), Some("5G"));
    assert_eq!(limit("local").received_in_force(), Some("5G"));
    assert_eq!(limit("default").received_in_force(), None);
    assert_eq!(limit("-").received_in_force(), None);
}

#[test]
fn a_members_canmount_is_the_manifests_else_the_received_one_else_on() {
    // Review of #230 at a808d58, F3: one test for the restore and the
    // browse.
    assert_eq!(effective_canmount(Some("noauto"), Some("on")), "noauto");
    assert_eq!(effective_canmount(Some("on"), Some("off")), "on");
    assert_eq!(effective_canmount(None, Some("off")), "off");
    assert_eq!(effective_canmount(None, Some("noauto")), "noauto");
    assert_eq!(effective_canmount(None, None), "on");
    assert!(mounted_by("on"));
    assert!(!mounted_by("noauto"));
    assert!(!mounted_by("off"));
    // The browse leaves out a member whose received canmount is off or
    // noauto, and its child still takes its place from it.
    let m = manifest(vec![
        fs("tank", 1),
        fs("tank/o", 2),
        fs("tank/o/k", 3),
        fs("tank/n", 4),
        member("tank/l", Kind::Filesystem, 5, &[("canmount", "on")]),
    ]);
    let cm: BTreeMap<String, String> = [("tank/o", "off"), ("tank/n", "noauto"), ("tank/l", "off")]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let p = places(&m, "tank", &BTreeMap::new(), &cm).expect("places");
    assert_eq!(p["tank/o"], None);
    assert_eq!(p["tank/n"], None);
    assert_eq!(p["tank/o/k"].as_deref(), Some("/tank/o/k"));
    assert_eq!(p["tank/l"].as_deref(), Some("/tank/l"));
}

#[test]
fn mount_points_that_differ_only_in_repeated_or_trailing_slashes_are_one_place() {
    // Review of #230 at a808d58, F4.
    assert!(same_place("/srv/a//b", "/srv/a/b"));
    assert!(same_place("/srv/a/", "/srv/a"));
    assert!(same_place("//", "/"));
    assert!(same_place("none", "none"));
    assert!(!same_place("/srv/a", "/srv/ab"));
    assert!(!same_place("/srv/a", "none"));
    assert!(!same_place("legacy", "none"));
    assert!(!same_place("srv/a", "/srv/a"));
}

#[test]
fn mount_points_are_ordered_by_their_tidied_path() {
    // The review of #230 at 87eacee, D1: a parent spelt with repeated
    // slashes, or a child of `/x/` that ZFS reads as `/x//.c`, is
    // mounted before what lies beneath it.
    let order = |items: Vec<MountItem>| -> Vec<String> {
        mount_order(items).into_iter().map(|m| m.dataset).collect()
    };
    assert_eq!(
        order(vec![
            item("new/c", "on", "/x/y/z/w"),
            item("new/p", "on", "/x////y")
        ]),
        ["new/p", "new/c"]
    );
    assert_eq!(
        order(vec![
            item("new/p", "on", "/x/"),
            item("new/d", "on", "/x/.c/d"),
            item("new/p/.c", "on", "/x//.c"),
        ]),
        ["new/p", "new/p/.c", "new/d"]
    );
    use std::cmp::Ordering;
    assert_eq!(place_order("/x////y", "/x/y/z"), Ordering::Less);
    assert_eq!(place_order("/x//.c", "/x/.c/d"), Ordering::Less);
    assert_eq!(place_order("/a/", "/a"), Ordering::Equal);
    assert_eq!(place_order("/b", "/a"), Ordering::Greater);
    assert_eq!(tidy_place("/x////y/"), "/x/y");
    assert_eq!(tidy_place("none"), "none");
}

#[test]
fn a_mount_point_is_resolved_lexically_for_comparison_order_and_the_altroot() {
    // Review of #230 at 898357b, B2 and B1: one reading for all three.
    use std::cmp::Ordering;
    assert_eq!(tidy_place("/srv/././data"), "/srv/data");
    assert_eq!(tidy_place("/srv/x/../data/"), "/srv/data");
    assert_eq!(tidy_place("/.."), "/");
    assert_eq!(tidy_place("/a/.."), "/");
    assert!(same_place("/srv/x/../data", "/srv//data"));
    assert!(!same_place("/srv/x/../data", "/srv/x/data"));
    // A climb above the root is kept apart: /../data is not /data, nor
    // does it name the root's /data under an altroot (review of #230 at
    // 5fe5cf4, S2).
    assert!(!same_place("/../data", "/data"));
    assert!(!same_place("/data", "/x/../../data"));
    assert!(same_place("/../data", "/x/../../data"));
    assert_eq!(place_order("/srv/././data", "/srv/data/db"), Ordering::Less);
    assert_eq!(
        place_order("/srv/x/../data", "/srv/data/db"),
        Ordering::Less
    );
    let alt = std::path::Path::new("/alt");
    assert!(under(alt, "/a/../b/./c").is_err());
    assert!(under(alt, "/a/..").is_err());
    assert!(under(alt, "/../data").is_err());
    assert!(under(alt, "/a/../../data").is_err());
    assert!(under(alt, "data").is_err());
}
