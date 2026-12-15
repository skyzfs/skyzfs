//! What a restore does to the clone's datasets, as plans made from
//! what it read (design §5.4, "The datasets are put at snapshot *t*
//! before anything is mounted"; the ruling on property changes and
//! mounting in the M3 notes). Nothing here runs a command: the steps
//! ([`super`]) read, ask these for a plan, and carry it out.
//!
//! Names: the manifest's members are named in the manifest's pool; the
//! restore imports the clone under a name of its own (a clone beside its
//! original needs another), and [`mapped`] gives a manifest name in it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::manifest::{Kind, Manifest, Member};

/// The first part of the names the restore moves members to while it
/// destroys what is not one: `POOL/skz-restore-N`.
pub const ASIDE: &str = "skz-restore-";

/// The count limits, which plain `zfs inherit` refuses (`zfs inherit
/// -S` takes them, as it takes [`SPACE`]: libzfs and the kernel refuse
/// only `volsize` and `version` with `-S`, OpenZFS
/// `zfs_ioc_inherit_prop`). A count limit on a parent can refuse a
/// rename back beneath it, so they go with the space limits
/// ([`LIMITS`]; design §5.4).
pub const COUNT_LIMITS: [&str; 2] = ["filesystem_limit", "snapshot_limit"];

/// The space properties, which plain `zfs inherit` refuses too and
/// which can refuse a rollback, a rename back beneath them, or a thick
/// volume's `volsize` (its refreservation grows with it; review of #230
/// at 1fa2b28).
pub const SPACE: [&str; 4] = ["quota", "refquota", "reservation", "refreservation"];

/// The limits, in the order the rollback step puts them back: the
/// quotas of every member before the reservations of any (a
/// reservation above a quota is refused), then the count limits (design
/// §5.4). The members step reads each with its source and its received
/// value ([`Limit`]) and sets every one that limits to `none` before
/// any member is renamed or resized; [`property_plan`] neither sets nor
/// inherits them; the rollback step, after every member's rollback and
/// the pool's frees, sets the manifest's values and returns a received
/// value the manifest has no local value for ([`limit_plan`]).
pub const LIMITS: [&str; 6] = [
    "quota",
    "refquota",
    "reservation",
    "refreservation",
    "filesystem_limit",
    "snapshot_limit",
];

/// Whether a space property's value, as `zfs get -p` or the manifest
/// gives it, is no limit: `none`, or 0, which is how ZFS reads a space
/// property set to `none` back.
pub fn no_space_limit(value: &[u8]) -> bool {
    value == b"none" || value == b"0"
}

/// Whether a limit's value (`zfs get -p`) limits nothing: for a space
/// property `none` or 0 ([`no_space_limit`]); for a count limit `none`,
/// or the largest count, which is how ZFS stores `none` (0 is a limit
/// there: no child, or no snapshot); for either `-`, a property the
/// dataset's type does not have (a volume's `quota`).
pub fn no_limit(prop: &str, value: &[u8]) -> bool {
    if value == b"-" {
        return true;
    }
    if COUNT_LIMITS.contains(&prop) {
        value == b"none" || value == u64::MAX.to_string().as_bytes()
    } else {
        no_space_limit(value)
    }
}

/// One limit of a dataset as the members step reads it, `zfs get -H -p
/// -o property,value,received,source`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limit {
    /// Its value now.
    pub value: String,
    /// `local`, `received`, `default`, or `-` for none.
    pub source: String,
    /// The value it received with a send, where it has one, whether or
    /// not a local value hides it.
    pub received: Option<String>,
}

impl Limit {
    /// The received value where it is the one in force or hidden only
    /// by a local value ([`in_force`]): the one `zfs inherit -S` gives
    /// back.
    pub fn received_in_force(&self) -> Option<&str> {
        in_force(&self.source, self.received.as_deref())
    }
}

/// A received `value` where the property's `source` makes it the one in
/// force: `received`, or `local` (a value set after *t* over the
/// received one, which the restore clears with `zfs inherit -S` where
/// the manifest has no local value). An explicit `zfs inherit` or `zfs
/// receive -x` leaves the `received` column showing a value the dataset
/// no longer has, its source `inherited from ...` or `default`: no value
/// then (design §5.4; review of #230 at a808d58, F2). One rule for the
/// mount properties ([`Received::in_force`]) and the limits
/// ([`Limit::received_in_force`]).
pub fn in_force<'a>(source: &str, value: Option<&'a str>) -> Option<&'a str> {
    match source {
        "received" | "local" => value,
        _ => None,
    }
}

/// What the rollback step does to one limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Put {
    /// `zfs set -u PROP=VALUE`: the manifest's local value.
    Set(String),
    /// `zfs inherit -S PROP`: back to its received value.
    Return,
}

/// What the rollback step does after every member's rollback and the
/// pool's frees: `(dataset, property, put)` in the order of [`LIMITS`],
/// each in the members' order. `want` gives each member's dataset, the
/// manifest's local values and the limits the clone had received values
/// for (read at the members step). A limit the manifest has is set to
/// its value; one it lacks and that was received is returned with
/// `zfs inherit -S`; one neither has stays at the `none` the members
/// step left (design §5.4: "else set none where the manifest has
/// none"; the members step already did).
///
/// A space limit the manifest has as 0 (`zfs get -p` gives a disabled
/// one so) is set as `none`: libzfs refuses `quota=0` and `refquota=0`
/// ("use 'none' to disable"), and 0 is none for the reservations too.
/// A count limit of 0 is set as 0, a limit of no child or no snapshot
/// (review of #230 at a808d58). Either way it is set and not returned:
/// *t*'s local value hides a received one.
pub fn limit_plan(
    want: &[(String, BTreeMap<String, String>, BTreeSet<String>)],
) -> Vec<(String, String, Put)> {
    let mut out = Vec::new();
    for k in LIMITS {
        for (ds, props, received) in want {
            if let Some(v) = props.get(k) {
                let v = if SPACE.contains(&k) && no_space_limit(v.as_bytes()) {
                    "none".to_string()
                } else {
                    v.clone()
                };
                out.push((ds.clone(), k.to_string(), Put::Set(v)));
            } else if received.contains(k) {
                out.push((ds.clone(), k.to_string(), Put::Return));
            }
        }
    }
    out
}

/// The six limits read by `zfs get -H -p -o property,value,received,source
/// LIMITS DATASET`: each exactly once, in any order, four fields split by
/// tabs, and a source of `local`, `received`, `default` or `-`; a received
/// value of `-` is none.
pub fn limit_lines(out: &str) -> Result<BTreeMap<String, Limit>, String> {
    let mut read = BTreeMap::new();
    for line in out.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let [prop, value, received, source] = f[..] else {
            return Err(format!("a line of the limits is not four fields: {line:?}"));
        };
        if !LIMITS.contains(&prop) {
            return Err(format!("a line of the limits names {prop:?}"));
        }
        if !["local", "received", "default", "-"].contains(&source) {
            return Err(format!("the limit {prop} has the source {source:?}"));
        }
        let limit = Limit {
            value: value.to_string(),
            source: source.to_string(),
            received: (received != "-").then(|| received.to_string()),
        };
        if read.insert(prop.to_string(), limit).is_some() {
            return Err(format!("the limit {prop} is read twice"));
        }
    }
    if read.len() != LIMITS.len() {
        return Err(format!(
            "{} of the {} limits read",
            read.len(),
            LIMITS.len()
        ));
    }
    Ok(read)
}

/// The property the mount step sets, and the properties step leaves
/// alone: it cannot be inherited, and setting it is what may mount.
pub const CANMOUNT: &str = "canmount";

/// A snapshot of the clone's pool, as `zfs list -t snapshot` reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snap {
    /// `DATASET@NAME`.
    pub name: String,
    /// Its GUID.
    pub guid: u64,
    /// Its `createtxg`.
    pub createtxg: u64,
}

impl Snap {
    /// The dataset it is of.
    pub fn dataset(&self) -> &str {
        self.name.split_once('@').map_or(&self.name, |(d, _)| d)
    }
}

/// A file system or volume of the clone's pool, as `zfs list -o
/// name,guid,origin` reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dataset {
    /// Its name.
    pub name: String,
    /// Its GUID.
    pub guid: u64,
    /// The snapshot it is a clone of, `DATASET@NAME`, where it is one.
    pub origin: Option<String>,
}

/// The counters that `zfs get -s local` lists and the manifest does not
/// carry; the properties step leaves them alone on the clone, since ZFS
/// refuses to set or inherit them (review of #230, D2).
pub use crate::zfs::COUNTERS;

/// A member of the manifest found in the clone, by the GUID of its
/// `@t`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Its name in the manifest.
    pub name: String,
    /// The dataset that holds its `@t` in the clone now.
    pub dataset: String,
    /// That snapshot's full name, `DATASET@NAME` (its name need not be
    /// `t`: a snapshot renamed after *t* keeps its GUID).
    pub snapshot: String,
    /// What it is.
    pub kind: Kind,
}

/// The members of the manifest, as found in the clone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Members {
    /// Those whose `@t` the clone holds, in the manifest's order (the
    /// root first).
    pub found: Vec<Found>,
    /// Those whose `@t` it does not hold, by name: destroyed with their
    /// snapshots between *t* and the cut (design §5.4: left out and
    /// named).
    pub missing: Vec<String>,
}

/// A manifest name, of the pool `old`, as a name in the pool `new`; a
/// name that is not of `old` is refused.
pub fn mapped(name: &str, old: &str, new: &str) -> Result<String, String> {
    if name == old {
        return Ok(new.to_string());
    }
    match name.strip_prefix(old).and_then(|r| r.strip_prefix('/')) {
        Some(rest) => Ok(format!("{new}/{rest}")),
        None => Err(format!("{name} is not of the pool {old}")),
    }
}

/// A member's locally set properties as text: the CLI sets text only,
/// so a value that is not UTF-8, or holds a NUL, is refused.
pub fn text_locals(member: &Member) -> Result<BTreeMap<String, String>, String> {
    member
        .local
        .iter()
        .map(|(k, v)| Ok((k.clone(), text(member, k, v)?)))
        .collect()
}

/// One of a member's locally set properties as text, `None` where it
/// has no local value; refused as [`text_locals`] refuses one, but for
/// this property alone. The browse and the mount step read only the
/// properties they need with it, so a value of another one that `zfs
/// set` could not write (a user property of any bytes) does not stop
/// a browse, which sets nothing (review of #230 at a808d58).
pub fn text_local(member: &Member, prop: &str) -> Result<Option<String>, String> {
    member
        .local
        .get(prop)
        .map(|v| text(member, prop, v))
        .transpose()
}

fn text(member: &Member, k: &str, v: &[u8]) -> Result<String, String> {
    match std::str::from_utf8(v) {
        Ok(s) if !s.contains('\0') => Ok(s.to_string()),
        _ => Err(format!(
            "the local property {k} of {} is not text: zfs set cannot write it",
            member.name
        )),
    }
}

/// The members of `manifest` found in the clone (`snaps`, every
/// snapshot of the pool imported as `pool`; `datasets`, its file
/// systems and volumes), each by the GUID of its `@t`.
///
/// A send and receive keeps a snapshot's GUID: a copy of a member's
/// `@t` received into the pool after *t* holds the same GUID. Where a
/// member's GUID is on more than one snapshot, the one on the dataset
/// whose GUID is the member's own (the manifest's) is taken, since a
/// receive makes a dataset of a new GUID; where none or several are,
/// the restore and the browse are refused, the snapshots named (review
/// of #230, D1). A member's `@t` that is on another dataset alone (after
/// `zfs promote` of a clone made after *t*, it moves) is taken there.
///
/// Refused too: the root's `@t` not on the pool's root dataset (the root
/// cannot be renamed, and a restore without it is not of this
/// snapshot), and, for a restore (`restore`), a member whose parent at
/// *t* is missing, since a member is renamed back beneath its parent
/// and would have nowhere to go.
pub fn find_members(
    manifest: &Manifest,
    snaps: &[Snap],
    datasets: &[Dataset],
    pool: &str,
    restore: bool,
) -> Result<Members, String> {
    let mut by_guid: BTreeMap<u64, Vec<&Snap>> = BTreeMap::new();
    for s in snaps {
        by_guid.entry(s.guid).or_default().push(s);
    }
    let guid_of: BTreeMap<&str, u64> = datasets.iter().map(|d| (d.name.as_str(), d.guid)).collect();
    let mut found = Vec::new();
    let mut missing = Vec::new();
    let mut twins = Vec::new();
    for m in &manifest.members {
        let all = by_guid.get(&m.snapshot_guid).map_or(&[][..], Vec::as_slice);
        let one = match all {
            [] => None,
            [s] => Some(*s),
            _ => {
                let own: Vec<&&Snap> = all
                    .iter()
                    .filter(|s| guid_of.get(s.dataset()) == Some(&m.guid))
                    .collect();
                match own[..] {
                    [s] => Some(*s),
                    _ => {
                        let names: Vec<&str> = all.iter().map(|s| s.name.as_str()).collect();
                        twins.push(format!(
                            "{} on {} ({} of its dataset's GUID {})",
                            m.name,
                            names.join(" "),
                            if own.is_empty() { "none" } else { "several" },
                            m.guid
                        ));
                        continue;
                    }
                }
            }
        };
        match one {
            Some(s) => found.push(Found {
                name: m.name.clone(),
                dataset: s.dataset().to_string(),
                snapshot: s.name.clone(),
                kind: m.kind,
            }),
            None => missing.push(m.name.clone()),
        }
    }
    if !twins.is_empty() {
        return Err(format!(
            "the GUID of a member's @{} is on more than one snapshot (a copy received after {}?): {}",
            manifest.snapshot,
            manifest.snapshot,
            twins.join("; ")
        ));
    }
    let root = found.first().filter(|f| f.name == manifest.pool);
    match root {
        Some(r) if r.dataset == pool => {}
        Some(r) => {
            return Err(format!(
                "the root's @{} is on {}, not on the pool's root {pool}",
                manifest.snapshot, r.dataset
            ))
        }
        None => {
            return Err(format!(
                "the clone holds no @{} of the pool's root {}: the cut is not of this snapshot",
                manifest.snapshot, manifest.pool
            ))
        }
    }
    if restore {
        let orphans: Vec<String> = found
            .iter()
            .flat_map(|f| {
                missing
                    .iter()
                    .filter(|p| is_beneath(&f.name, p))
                    .map(move |p| format!("{} (beneath {p})", f.name))
            })
            .collect();
        if !orphans.is_empty() {
            return Err(format!(
                "members whose parent at {} has no @{} in the cut: {}",
                manifest.snapshot,
                manifest.snapshot,
                orphans.join(", ")
            ));
        }
    }
    Ok(Members { found, missing })
}

/// Whether `name` is a descendant of `parent`.
pub fn is_beneath(name: &str, parent: &str) -> bool {
    name.strip_prefix(parent)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// The holds of another tag than the agent's (`(snapshot, tag)`) that
/// block what the restore destroys, as `SNAPSHOT:TAG`: one on a
/// snapshot of a dataset that is not a member, and one on a member's
/// snapshot later than its `@t` (`zfs rollback -r` destroys those). A
/// held snapshot not among `snaps` blocks too: what it is is not known.
pub fn blocking_holds(others: &[(String, String)], snaps: &[Snap], found: &[Found]) -> Vec<String> {
    let txg: BTreeMap<&str, u64> = snaps
        .iter()
        .map(|s| (s.name.as_str(), s.createtxg))
        .collect();
    let keep: BTreeMap<&str, Option<u64>> = found
        .iter()
        .map(|f| (f.dataset.as_str(), txg.get(f.snapshot.as_str()).copied()))
        .collect();
    others
        .iter()
        .filter(|(s, _)| {
            let dataset = s.split_once('@').map_or(s.as_str(), |(d, _)| d);
            match (keep.get(dataset), txg.get(s.as_str())) {
                (Some(Some(at)), Some(t)) => t > at,
                _ => true,
            }
        })
        .map(|(s, tag)| format!("{s}:{tag}"))
        .collect()
}

/// Where each member but the root goes while the others are destroyed:
/// `(from, to)`, deepest first (so that no rename moves a member that
/// is yet to be renamed), to `ROOT/skz-restore-N`. `avoid` holds the
/// names that are taken (the pool's datasets) and the names the members
/// get back, so that no aside name is one a member returns to.
pub fn aside_plan(
    datasets: &[&str],
    root: &str,
    avoid: &BTreeSet<String>,
) -> Vec<(String, String)> {
    let mut names: Vec<&str> = datasets.iter().copied().filter(|d| *d != root).collect();
    names.sort_by(|a, b| depth(b).cmp(&depth(a)).then(a.cmp(b)));
    names.dedup();
    let mut k = 0u64;
    names
        .into_iter()
        .map(|d| loop {
            k += 1;
            let to = format!("{root}/{ASIDE}{k}");
            if !avoid.contains(&to) {
                break (d.to_string(), to);
            }
        })
        .collect()
}

fn depth(name: &str) -> usize {
    name.matches('/').count()
}

/// `name` after the renames `plan`, made in their order (a rename takes
/// what is beneath the renamed dataset with it).
fn renamed_one(name: &str, plan: &[(String, String)]) -> String {
    let mut now = name.to_string();
    for (from, to) in plan {
        if now == *from {
            now = to.clone();
        } else if is_beneath(&now, from) {
            now = format!("{to}{}", &now[from.len()..]);
        }
    }
    now
}

/// The datasets as the renames `plan` leave them, their origins
/// renamed with them: what the aside step leaves, for the destroys
/// step's planner, asked before the log is added (review of #230 at
/// 1fa2b28).
pub fn renamed(datasets: &[Dataset], plan: &[(String, String)]) -> Vec<Dataset> {
    datasets
        .iter()
        .map(|d| Dataset {
            name: renamed_one(&d.name, plan),
            guid: d.guid,
            origin: d.origin.as_deref().map(|o| match o.split_once('@') {
                Some((ds, snap)) => format!("{}@{snap}", renamed_one(ds, plan)),
                None => renamed_one(o, plan),
            }),
        })
        .collect()
}

/// The names `names` after the renames `plan` ([`renamed`]).
pub fn renamed_names(names: &BTreeSet<String>, plan: &[(String, String)]) -> BTreeSet<String> {
    names.iter().map(|n| renamed_one(n, plan)).collect()
}

/// The dataset of a clone's origin snapshot.
fn origin_dataset(d: &Dataset) -> Option<&str> {
    let origin = d.origin.as_deref()?;
    Some(origin.split_once('@').map_or(origin, |(ds, _)| ds))
}

/// Refused: a kept dataset (of `keep`) that is a clone of a snapshot of
/// a dataset not kept, which the restore destroys. Its destroy would take
/// `zfs destroy -R`, which destroys the kept clone too (review of #230,
/// D6). Read by names alone, so it holds before the members are moved
/// aside and after: the restore asks it before the log is added.
pub fn kept_clones(datasets: &[Dataset], keep: &BTreeSet<String>) -> Result<(), String> {
    let known: BTreeSet<&str> = datasets.iter().map(|d| d.name.as_str()).collect();
    let clones: Vec<String> = datasets
        .iter()
        .filter(|d| keep.contains(&d.name))
        .filter_map(|d| {
            let origin = origin_dataset(d)?;
            (known.contains(origin) && !keep.contains(origin)).then(|| {
                format!(
                    "{} (a clone of {})",
                    d.name,
                    d.origin.as_deref().unwrap_or_default()
                )
            })
        })
        .collect();
    if clones.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "members that are clones of what the restore destroys: {}",
            clones.join(", ")
        ))
    }
}

/// The datasets to destroy: every one of `datasets` not in `keep`, none
/// beneath another of them (`zfs destroy -r` takes those), in an order
/// that `zfs destroy -r` takes: a tree that holds a clone of a snapshot
/// in another tree goes before that other one, since ZFS refuses to
/// destroy a snapshot that has a clone (review of #230, D6). Otherwise
/// shallowest first, then by name.
///
/// Refused, before anything is destroyed: a kept dataset that is a clone
/// of a snapshot of one to be destroyed ([`kept_clones`]), and clones
/// that depend on each other's trees both ways.
pub fn destroy_plan(datasets: &[Dataset], keep: &BTreeSet<String>) -> Result<Vec<String>, String> {
    let mut gone: Vec<&str> = datasets
        .iter()
        .map(|d| d.name.as_str())
        .filter(|d| !keep.contains(*d))
        .collect();
    gone.sort_by(|a, b| depth(a).cmp(&depth(b)).then(a.cmp(b)));
    let mut tops: Vec<&str> = Vec::new();
    for d in gone {
        if !tops.iter().any(|g| *g == d || is_beneath(d, g)) {
            tops.push(d);
        }
    }
    let top_of = |name: &str| tops.iter().position(|t| *t == name || is_beneath(name, t));
    kept_clones(datasets, keep)?;
    // before[i]: the trees that must be destroyed before tree i.
    let mut before: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); tops.len()];
    for d in datasets {
        let Some(origin) = origin_dataset(d) else {
            continue;
        };
        if let (Some(of), Some(at)) = (top_of(origin), top_of(&d.name)) {
            if at != of {
                before[of].insert(at);
            }
        }
    }
    let mut out: Vec<String> = Vec::new();
    let mut done = vec![false; tops.len()];
    while out.len() < tops.len() {
        let next = (0..tops.len()).find(|&i| !done[i] && before[i].iter().all(|&j| done[j]));
        let Some(i) = next else {
            let left: Vec<&str> = (0..tops.len())
                .filter(|&i| !done[i])
                .map(|i| tops[i])
                .collect();
            return Err(format!(
                "datasets to destroy whose clones depend on each other: {}",
                left.join(", ")
            ));
        };
        done[i] = true;
        out.push(tops[i].to_string());
    }
    Ok(out)
}

/// The renames that bring each member back to its name at *t*:
/// `(from, to)`, parents first. `at` is each member's manifest name and
/// its dataset now.
pub fn rename_plan(
    at: &[(String, String)],
    old: &str,
    new: &str,
) -> Result<Vec<(String, String)>, String> {
    let mut sorted: Vec<&(String, String)> = at.iter().collect();
    sorted.sort_by(|a, b| depth(&a.0).cmp(&depth(&b.0)).then(a.0.cmp(&b.0)));
    let mut out = Vec::new();
    for (name, now) in sorted {
        let want = mapped(name, old, new)?;
        if *now != want {
            out.push((now.clone(), want));
        }
    }
    Ok(out)
}

/// What the properties step does to one member: `(sets, inherits)`.
/// The manifest's local properties (`want`) that the clone does not
/// hold locally with that value (`have`, its bytes) are set; the local
/// ones it lacks are inherited (`zfs inherit -S`: back to a received
/// value, or else inherited or the default, as at *t*; design §5.4).
/// [`CANMOUNT`] is the mount step's, on either side, and the
/// [`COUNTERS`] are left alone. The [`LIMITS`] are the members and
/// rollback steps': never set to the manifest's values or inherited
/// here, since the rollback comes after this step and a limit can
/// refuse it; the members step has set each to `none`, and any still
/// held (`have`) is set to `none` again. The agent's own
/// `skyzfs:assist`, which the manifest never carries, is inherited
/// away on the restored pool: it is the publish state of the original
/// pool, not of this one.
pub fn property_plan(
    want: &BTreeMap<String, String>,
    have: &BTreeMap<String, Vec<u8>>,
) -> (Vec<(String, String)>, Vec<String>) {
    let mut sets: Vec<(String, String)> = want
        .iter()
        .filter(|(k, v)| {
            k.as_str() != CANMOUNT
                && !COUNTERS.contains(&k.as_str())
                && !LIMITS.contains(&k.as_str())
                && have.get(*k).map(Vec::as_slice) != Some(v.as_bytes())
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let mut inherits = Vec::new();
    for (k, v) in have {
        if LIMITS.contains(&k.as_str()) {
            if !no_limit(k, v) {
                sets.push((k.clone(), "none".to_string()));
            }
            continue;
        }
        if k == CANMOUNT || COUNTERS.contains(&k.as_str()) || want.contains_key(k) {
            continue;
        }
        inherits.push(k.clone());
    }
    (sets, inherits)
}

/// A property's received value with its source, as `zfs get -H -o
/// received,source PROP DATASET` reads it ([`received_line`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Received {
    /// The value it received with a send, `None` for `-`; a path with
    /// the altroot before it, as libzfs prints it.
    pub value: Option<String>,
    /// `local`, `received`, `default`, `inherited from DATASET`,
    /// `temporary` or `-`.
    pub source: String,
}

impl Received {
    /// The received value where it is the one in force ([`in_force`]).
    pub fn in_force(&self) -> Option<&str> {
        in_force(&self.source, self.value.as_deref())
    }
}

/// The one line of `zfs get -H -o received,source PROP DATASET`: the
/// two fields split at the last tab (a source never holds one), a
/// source of `local`, `received`, `default`, `temporary`, `-` or
/// `inherited from DATASET`, and a received value of `-` for none.
pub fn received_line(out: &str) -> Result<Received, String> {
    let line = out
        .strip_suffix('\n')
        .filter(|l| !l.contains('\n'))
        .ok_or_else(|| format!("not one line: {out:?}"))?;
    let (value, source) = line
        .rsplit_once('\t')
        .ok_or_else(|| format!("not two fields: {line:?}"))?;
    let known = ["local", "received", "default", "temporary", "-"].contains(&source)
        || source
            .strip_prefix("inherited from ")
            .is_some_and(|d| !d.is_empty());
    if !known {
        return Err(format!("the source {source:?} in {line:?}"));
    }
    if value.is_empty() {
        return Err(format!("no received value in {line:?}"));
    }
    Ok(Received {
        value: (value != "-").then(|| value.to_string()),
        source: source.to_string(),
    })
}

/// A member's `canmount` in force (design §5.4): the manifest's local
/// value, else the value it received where that is in force
/// ([`Received::in_force`]; a replica's `off` or `noauto` is carried as
/// it is), else `on`, the default (`canmount` is not inherited). The
/// restore's mount step and the browse both decide with it, and with
/// [`mounted_by`], which members are mounted.
pub fn effective_canmount(local: Option<&str>, received: Option<&str>) -> String {
    local.or(received).unwrap_or("on").to_string()
}

/// Whether a member whose `canmount` in force is `canmount`
/// ([`effective_canmount`]) is mounted: only `on`. `noauto` and `off`
/// are not, by the restore nor by the browse (design §5.4).
pub fn mounted_by(canmount: &str) -> bool {
    canmount == "on"
}

/// Whether two mount points name the same place. ZFS keeps a mount
/// point as it was set and gives an inheriting child the parent's
/// value, a `/` and its name, so `/srv/a/` gives the child `/srv/a//b`
/// (review of #230 at a808d58, F4), and its name check lets `.` and
/// `..` through, which `mount(2)` resolves (review of #230 at 898357b,
/// B2): two paths are compared as `resolve` reads them, the flag that
/// a `..` climbed above the root included, so `/../data` is not
/// `/data` (review of #230 at 5fe5cf4, S2). A value that is not a path
/// (`none`, `legacy`, `-`) is compared as it is, and is never the same
/// place as a path.
pub fn same_place(a: &str, b: &str) -> bool {
    match (a.starts_with('/'), b.starts_with('/')) {
        (true, true) => resolve(a) == resolve(b),
        (false, false) => a == b,
        _ => false,
    }
}

/// The components of an absolute mount point, resolved as a path is
/// without looking at the file system: repeated slashes, a trailing one
/// and `.` dropped, and a `..` taking the component before it away. The
/// flag is whether a `..` climbed above the root, where it stays. The
/// one reading of a mount point for the comparison ([`same_place`]),
/// the order ([`place_order`]) and the altroot check ([`under`]).
///
/// Lexical, not through symbolic links: a member mounted before a
/// child holds the snapshot's data, links included, and what those
/// links lead to is checked at each mount, with the links followed, by
/// the run's `through_links` (the lead's ruling on #230 at 5fe5cf4).
fn resolve(p: &str) -> (Vec<&str>, bool) {
    let mut out: Vec<&str> = Vec::new();
    let mut climbed = false;
    for part in p.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if out.pop().is_none() {
                    climbed = true;
                }
            }
            _ => out.push(part),
        }
    }
    (out, climbed)
}

/// A mount point as `resolve` reads it, as a path (`/` for the root);
/// a value that is not a path as it is ([`same_place`]).
pub fn tidy_place(p: &str) -> String {
    if !p.starts_with('/') {
        return p.to_string();
    }
    let (parts, _) = resolve(p);
    if parts.is_empty() {
        return "/".to_string();
    }
    let mut out = String::new();
    for part in parts {
        out.push('/');
        out.push_str(part);
    }
    out
}

/// The order in which mount points are mounted, the restore's and the
/// browse's: by the number of components of the tidied path
/// ([`tidy_place`]), then by the tidied path, so that a parent's place
/// comes before every place beneath it however its value was spelt
/// (`/x////y` before `/x/y/z`, `/x//.c` before `/x/.c/d`; the review of
/// #230 at 87eacee, D1; `/srv/././data` and `/srv/x/../data` before
/// `/srv/data/db`, the review at 898357b, B2).
pub fn place_order(a: &str, b: &str) -> std::cmp::Ordering {
    let key = |p: &str| {
        let t = tidy_place(p);
        (t.split('/').filter(|x| !x.is_empty()).count(), t)
    };
    key(a).cmp(&key(b))
}

/// A mount point as `zfs get` gives it under the altroot, as stored.
pub fn strip_altroot(value: &str, altroot: &str) -> String {
    let alt = altroot.trim_end_matches('/');
    if alt.is_empty() {
        return value.to_string();
    }
    if value == alt {
        return "/".to_string();
    }
    match value.strip_prefix(alt) {
        Some(rest) if rest.starts_with('/') => rest.to_string(),
        _ => value.to_string(),
    }
}

/// One member at the mount step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountItem {
    /// Its dataset.
    pub dataset: String,
    /// Its `canmount` in force ([`effective_canmount`]).
    pub canmount: String,
    /// Whether the manifest has a local `canmount` for it, which the
    /// mount step sets; where it has none, the mount step returns the
    /// property with `zfs inherit -S` (a received value, else `on`).
    pub local: bool,
    /// Its `mountpoint` as `zfs get` reads it now, the altroot taken
    /// off.
    pub mountpoint: String,
    /// Where `zfs mount` and a `canmount` set or inherit mount it: its
    /// `mountpoint` as `zfs get` reads it, the altroot in front, as
    /// written (a `..` in it is the kernel's to resolve, after any link
    /// before it; review of #230 at 1960f5b, B1).
    pub at: String,
}

impl MountItem {
    /// Whether the mount step mounts it: a `canmount` in force that
    /// mounts ([`mounted_by`]) and a mount point that is a path (not
    /// `none` or `legacy`).
    pub fn mounts(&self) -> bool {
        mounted_by(&self.canmount) && self.mountpoint.starts_with('/')
    }
}

/// The order of the mount step: those that do not mount first (their
/// `canmount` set, nothing mounted), then those that do, the
/// shallowest mount point first, so that a parent's is mounted before
/// its children's and none mounts over another's.
pub fn mount_order(mut items: Vec<MountItem>) -> Vec<MountItem> {
    items.sort_by(|a, b| {
        a.mounts()
            .cmp(&b.mounts())
            .then_with(|| {
                if a.mounts() {
                    place_order(&a.mountpoint, &b.mountpoint)
                } else {
                    a.mountpoint.cmp(&b.mountpoint)
                }
            })
            .then_with(|| a.dataset.cmp(&b.dataset))
    });
    items
}

/// Where each member mounts, by its manifest name (design §5.4): the
/// one rule that a restore's mount step and a browse share. A
/// member's place is
///
/// 1. its local `mountpoint` in the manifest, else
/// 2. the value the property received with a send, where it is in
///    force (`received`, by manifest name: [`Received::in_force`] of
///    `zfs get -o received,source` on the member's dataset, the
///    altroot taken off; a local value set after *t* does not hide it,
///    an explicit `zfs inherit` or `zfs receive -x` does), else
/// 3. its parent's place by this same rule and its own last component
///    (never the parent's live mount point); the root's is
///    `/ROOT_NAME`.
///
/// `none` and `legacy` are no place (`None`), nor are the places of
/// the descendants that take theirs from such a member; a volume has
/// none, and nor has a member whose parent is not a member. A received
/// value is the cut's and not *t*'s where one was received between *t*
/// and the cut (design §5.4: the manifest does not record it).
/// `canmount` plays no part here: see [`places`]. A value that is
/// neither absolute, `none` nor `legacy` is refused.
pub fn member_places(
    manifest: &Manifest,
    root_name: &str,
    received: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, Option<String>>, String> {
    let by_name: BTreeMap<&str, &Member> = manifest
        .members
        .iter()
        .map(|m| (m.name.as_str(), m))
        .collect();
    let mut out = BTreeMap::new();
    for m in &manifest.members {
        place_of(m.name.as_str(), &by_name, root_name, received, &mut out)?;
    }
    Ok(out)
}

/// [`member_places`] for one member, its ancestors first, each worked
/// out once.
fn place_of(
    name: &str,
    by_name: &BTreeMap<&str, &Member>,
    root_name: &str,
    received: &BTreeMap<String, String>,
    out: &mut BTreeMap<String, Option<String>>,
) -> Result<Option<String>, String> {
    if let Some(p) = out.get(name) {
        return Ok(p.clone());
    }
    let place = match by_name.get(name) {
        None => None,
        Some(m) if m.kind != Kind::Filesystem => None,
        Some(m) => {
            let own = match text_local(m, "mountpoint")? {
                Some(v) => Some(v),
                None => received.get(name).cloned(),
            };
            match own {
                Some(v) if v == "none" || v == "legacy" => None,
                Some(v) if v.starts_with('/') => Some(v),
                Some(v) => {
                    return Err(format!(
                        "the member {name}'s mount point {v:?} is not a path, none or legacy"
                    ));
                }
                None => match name.rsplit_once('/') {
                    Some((parent, last)) => place_of(parent, by_name, root_name, received, out)?
                        .map(|pp| format!("{}/{last}", pp.trim_end_matches('/'))),
                    None => Some(format!("/{root_name}")),
                },
            }
        }
    };
    out.insert(name.to_string(), place.clone());
    Ok(place)
}

/// For a browse: where each member's snapshot is mounted, by its
/// manifest name (`None` where it is not): its place by
/// [`member_places`], where its `canmount` in force is `on`
/// ([`effective_canmount`], [`mounted_by`]; `received_canmount` holds
/// the received values in force, by manifest name). `canmount=off` or
/// `noauto` mounts nowhere but passes the place on to the descendants.
/// Only `mountpoint` and `canmount` are read of a member, and
/// `canmount` only where it has a place: a browse sets nothing, so
/// another property that `zfs set` could not write does not stop it.
pub fn places(
    manifest: &Manifest,
    root_name: &str,
    received: &BTreeMap<String, String>,
    received_canmount: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, Option<String>>, String> {
    let all = member_places(manifest, root_name, received)?;
    let mut out = BTreeMap::new();
    for m in &manifest.members {
        let place = match all.get(&m.name).cloned().flatten() {
            Some(p) => {
                let local = text_local(m, CANMOUNT)?;
                let cm = effective_canmount(
                    local.as_deref(),
                    received_canmount.get(&m.name).map(String::as_str),
                );
                mounted_by(&cm).then_some(p)
            }
            None => None,
        };
        out.insert(m.name.clone(), place);
    }
    Ok(out)
}

/// `place`, an absolute mount point as stored, under the altroot
/// `alt`: refused where it is not absolute, or where it has a `.` or
/// `..` component (design §5.4, the lead's ruling on the review of
/// #230 at efbfe31, B-2): `zfs mount` makes each prefix of ZFS's raw
/// string a directory before the dots are resolved (libzfs `mkdirp`),
/// so a `..` after a link out of the altroot and a component that does
/// not exist would make that component outside the altroot, while the
/// target comes back inside it.
pub fn under(alt: &Path, place: &str) -> Result<PathBuf, String> {
    if !place.starts_with('/') {
        return Err(format!(
            "the place {place:?} is not an absolute mount point"
        ));
    }
    if let Some(dots) = place.split('/').find(|c| *c == "." || *c == "..") {
        return Err(format!(
            "the place {place:?} has a {dots:?} component, and zfs mount makes each prefix \
             of it a directory before it resolves the dots (design §5.4)"
        ));
    }
    let (parts, _) = resolve(place);
    let mut out = alt.to_path_buf();
    for part in parts {
        out.push(part);
    }
    Ok(out)
}
