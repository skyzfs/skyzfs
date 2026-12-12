//! A model of the clone's pool for the restore's tests, with the
//! behaviour of ZFS 2.4.1 that the ruling on design §5.4 rests on (M3
//! notes, from the restore rig's kernel runs): `zfs set mountpoint`
//! without `-u`, and `zfs inherit mountpoint`, mount at once what
//! should be mounted; `zfs set canmount=off` unmounts; `zfs set
//! canmount=on` mounts nothing; `zfs rename -u` and an import with `-N`
//! mount nothing; a held snapshot cannot be destroyed, by `destroy -r`
//! or by `rollback -r`, and neither can a snapshot with a clone outside
//! what `destroy -r` takes; `zfs get -s local` reads a mount point with
//! the altroot before it.
//!
//! And, as a model and not a recording, the two reasons design §5.4
//! gives for setting the space properties after the rollback: a
//! dataset with a quota or a refquota of [`TIGHT`] cannot be rolled
//! back (a limit that came with the cut can refuse the rollback; any
//! other value is taken to leave room), and a space
//! property other than `none` cannot be set while the pool has frees
//! pending from a destroy or a rollback, until `zpool wait -t free`.
//! A rename beneath a dataset with a quota of [`TIGHT`] that is not
//! already above the renamed one is refused (ZFS checks the new
//! parent's quota on a rename across parents), and so is a `volsize`
//! set on a thick volume (a refreservation equal to its size) while
//! frees are pending (libzfs grows a thick volume's refreservation with
//! its size). Stricter than ZFS: a rollback under a tight `quota` and a
//! quota set while frees are pending are refused too.
//! `zfs inherit -S` (the only inherit the restore runs) removes the
//! local value and an explicit inherit, so that a received value, or
//! else the default, shows; it refuses `volsize` and `version` only, a
//! received `quota` or `refquota` of [`TIGHT`] (below what the dataset
//! uses), as ZFS checks a quota against the space used, and a count
//! limit where the pool's `feature@filesystem_limits` is `disabled`
//! (ENOTSUP, as `dsl_dir_activate_fs_ss_limit` gives). An explicitly
//! inherited property ([`Ds::inherited`], ZFS's `$inherit`: `zfs
//! inherit`, `zfs receive -x`) keeps its received value in the
//! `received` column, not in force. A child inherits a mount point
//! joined as libzfs joins it: the value as set, a `/` and its name, so
//! `/srv/a/` gives `/srv/a//b`. libzfs's refusal of `quota=0` and
//! `refquota=0` is modelled. A rename renames the origin of each
//! clone of the renamed datasets' snapshots, as ZFS names it. The frees
//! take [`Fake::free_slices`] slices of `zpool wait -t free` of
//! [`FREE_SLICE_NS`] each, and `freeing` reads as [`Fake::freeing`]
//! gives it.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

use super::plan::{no_space_limit, Dataset, Limit, Received, Snap, COUNT_LIMITS, LIMITS, SPACE};
use super::run::{Clone, Error, Ops, Resolved};
use super::undo::{state_word, State};
use crate::hold::{Held, Shown};
use crate::manifest::Kind;

/// A dataset of the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ds {
    pub kind: Kind,
    /// Its GUID.
    pub guid: u64,
    /// The snapshot it is a clone of, where it is one.
    pub origin: Option<String>,
    pub local: BTreeMap<String, String>,
    /// The values it received with a send.
    pub received: BTreeMap<String, String>,
    /// The properties explicitly inherited (`zfs inherit`, `zfs receive
    /// -x`): a received value then shows in the `received` column but is
    /// not in force, and the source reads `inherited from` or `default`.
    pub inherited: BTreeSet<String>,
    /// Its snapshots: name, GUID, createtxg.
    pub snaps: Vec<(String, u64, u64)>,
    /// What its content is now: the name of the snapshot it was rolled
    /// back to, or what wrote it last.
    pub content: String,
    pub mounted: bool,
}

/// The model, and what the restore did to it.
#[derive(Debug, Default)]
pub struct Fake {
    pub pool: String,
    pub altroot: PathBuf,
    pub ds: BTreeMap<String, Ds>,
    /// Holds: snapshot -> tags.
    pub holds: BTreeMap<String, BTreeSet<String>>,
    pub imported: bool,
    pub readonly: bool,
    pub logs: Vec<String>,
    /// Every line emitted.
    pub out: Vec<String>,
    /// Every call, in order, as a word list.
    pub calls: Vec<String>,
    /// The pause points, in order.
    pub pauses: Vec<String>,
    /// The browse's mounts: (source, target).
    pub ro_mounts: Vec<(String, PathBuf)>,
    /// Where `zfs get mountpoint` says a dataset mounts, where a test
    /// makes it differ from the model's own rule.
    pub zfs_places: BTreeMap<String, String>,
    pub clock: u64,
    pub resolved: Option<Resolved>,
    pub clone: Option<Clone>,
    pub leaves: Vec<Option<(u32, u32)>>,
    pub guid: u64,
    /// The tool's output, or None to print a good run for the new GUID.
    pub tool_out: Option<(String, Option<i32>)>,
    /// Where each mount happened: the dataset and the last call before.
    pub mount_log: Vec<(String, String)>,
    /// The call that fails, by its first words, with its error.
    pub fail: Option<(String, Error)>,
    /// A destroy or rollback has released space that the pool has not
    /// freed yet.
    pub frees: bool,
    /// How many slices of `zpool wait -t free` end before the frees do.
    pub free_slices: u64,
    /// What each read of `freeing` gives, the first first; the last is
    /// given again once the others are used, and 0 where none is given.
    pub freeing: VecDeque<Result<u64, Error>>,
    /// The pool's features' states by name; `active` where none is given.
    pub features: BTreeMap<String, String>,
    /// Symbolic links: the dataset whose content holds one (present
    /// while it is mounted, or its snapshot mounted by the browse; `None`
    /// for one of the node's own, always present), the link's path and
    /// where it points. [`Ops::real_path`] follows them.
    pub links: Vec<(Option<String>, PathBuf, PathBuf)>,
    /// What `private_dir` gives: the altroot's parent unless set; a
    /// refusal with this text when `private_refused` is set.
    pub private_at: Option<PathBuf>,
    pub private_refused: Option<String>,
    /// The points reached ([`Ops::reached`]), in order.
    pub reached: Vec<String>,
    /// For each point reached, how many records had been kept by then.
    pub reached_kept: Vec<usize>,
    /// The records kept ([`Ops::keep`]): state and GUID, in order.
    pub kept: Vec<(State, u64)>,
    /// The counts the limits were grown with ([`Ops::scale`]), in order.
    pub scales: Vec<u64>,
    /// The writes the clone's daemon holds ([`Ops::status`]).
    pub writes_held: Option<Held>,
}

/// One slice of `zpool wait -t free` in the model, in ns of its clock.
pub const FREE_SLICE_NS: u64 = 10_000_000_000;

/// A quota too small for a dataset's content at *t*: the model refuses
/// a rollback under it.
pub const TIGHT: &str = "1K";

fn depth(n: &str) -> usize {
    n.matches('/').count()
}

impl Fake {
    fn call(&mut self, words: &[&str]) -> Result<(), Error> {
        let line = words.join(" ");
        self.calls.push(line.clone());
        if let Some((prefix, e)) = &self.fail {
            if line.starts_with(prefix.as_str()) {
                return Err(e.clone());
            }
        }
        Ok(())
    }

    fn get(&self, ds: &str) -> Result<&Ds, Error> {
        self.ds
            .get(ds)
            .ok_or_else(|| Error::Failed(format!("cannot open '{ds}': dataset does not exist")))
    }

    fn get_mut(&mut self, ds: &str) -> Result<&mut Ds, Error> {
        self.ds
            .get_mut(ds)
            .ok_or_else(|| Error::Failed(format!("cannot open '{ds}': dataset does not exist")))
    }

    /// A property's value: local, received, or inherited (mountpoint
    /// only, the others' defaults).
    pub fn value(&self, ds: &str, prop: &str) -> String {
        if let Some(d) = self.ds.get(ds) {
            let received = (!d.inherited.contains(prop))
                .then(|| d.received.get(prop))
                .flatten();
            if let Some(v) = d.local.get(prop).or(received) {
                return v.clone();
            }
        }
        match prop {
            "mountpoint" => match ds.rsplit_once('/') {
                None => format!("/{ds}"),
                Some((parent, last)) => {
                    let p = self.value(parent, "mountpoint");
                    // As libzfs joins it (`zfs_prop_get`): the value as
                    // set, a `/` and the name, `/` alone the exception.
                    if p == "/" {
                        format!("/{last}")
                    } else if p.starts_with('/') {
                        format!("{p}/{last}")
                    } else {
                        p
                    }
                }
            },
            "canmount" => "on".into(),
            p if LIMITS.contains(&p) => "none".into(),
            _ => "-".into(),
        }
    }

    /// Where a dataset mounts now, under the altroot, if it does.
    pub fn place(&self, ds: &str) -> Option<PathBuf> {
        let d = self.ds.get(ds)?;
        if d.kind != Kind::Filesystem {
            return None;
        }
        let mp = self.value(ds, "mountpoint");
        mp.starts_with('/').then(|| {
            let mut p = self.altroot.clone();
            p.push(mp.trim_start_matches('/'));
            p
        })
    }

    fn mount_now(&mut self, ds: &str, why: &str) {
        let last = self.calls.last().cloned().unwrap_or_default();
        if let Some(d) = self.ds.get_mut(ds) {
            if !d.mounted {
                d.mounted = true;
                self.mount_log
                    .push((ds.to_string(), format!("{why}: {last}")));
            }
        }
    }

    /// What a set or inherit of `mountpoint` without -u mounts: the
    /// dataset and the descendants that inherit it, where canmount=on.
    fn remount(&mut self, ds: &str) {
        let names: Vec<String> = self
            .ds
            .keys()
            .filter(|n| *n == ds || n.starts_with(&format!("{ds}/")))
            .cloned()
            .collect();
        for n in names {
            if self.value(&n, "canmount") == "on" && self.place(&n).is_some() && !self.readonly {
                self.mount_now(&n, "remount");
            }
        }
    }

    fn below(&self, ds: &str) -> Vec<String> {
        self.ds
            .keys()
            .filter(|n| *n == ds || n.starts_with(&format!("{ds}/")))
            .cloned()
            .collect()
    }

    /// Whether the links of `owner`'s content are there: the node's own
    /// always, a dataset's while it or its snapshot is mounted.
    fn link_present(&self, owner: Option<&str>) -> bool {
        let Some(ds) = owner else {
            return true;
        };
        self.ds.get(ds).is_some_and(|d| d.mounted)
            || self
                .ro_mounts
                .iter()
                .any(|(s, _)| s == ds || s.starts_with(&format!("{ds}@")))
    }

    /// The model's mounts, as (source, place), for checks.
    pub fn mounts(&self) -> Vec<(String, PathBuf)> {
        self.ds
            .iter()
            .filter(|(_, d)| d.mounted)
            .filter_map(|(n, _)| self.place(n).map(|p| (n.clone(), p)))
            .collect()
    }
}

impl Ops for Fake {
    fn now_ns(&mut self) -> u64 {
        self.clock += 10;
        self.clock
    }

    fn emit(&mut self, line: &str) {
        self.out.push(line.to_string());
    }

    fn pause(&mut self, at: &str) -> Result<(), Error> {
        self.pauses.push(at.to_string());
        Ok(())
    }

    fn reached(&mut self, at: &str) {
        self.reached.push(at.to_string());
        self.reached_kept.push(self.kept.len());
    }

    fn keep(&mut self, state: State, guid: u64) -> Result<(), Error> {
        self.call(&["keep", state_word(state), &guid.to_string()])?;
        self.kept.push((state, guid));
        Ok(())
    }

    fn scale(&mut self, datasets: u64) {
        self.scales.push(datasets);
    }

    fn make_clone(&mut self, snapshot: &str) -> Result<String, Error> {
        self.call(&["make-clone", snapshot])?;
        Ok(String::new())
    }

    fn resolve(&mut self, snapshot: &str, _said: &str) -> Result<Resolved, Error> {
        self.call(&["resolve", snapshot])?;
        self.resolved
            .clone()
            .ok_or_else(|| Error::Refused(format!("no snap/{snapshot}")))
    }

    fn clone_volume(&mut self, snapshot: &str) -> Result<Clone, Error> {
        self.call(&["clone", snapshot])?;
        self.clone
            .clone()
            .ok_or_else(|| Error::Failed("no clone".into()))
    }

    fn imported_leaves(&mut self) -> Result<Vec<Option<(u32, u32)>>, Error> {
        self.call(&["leaves"])?;
        Ok(self.leaves.clone())
    }

    fn new_guid(&mut self) -> Result<u64, Error> {
        Ok(self.guid)
    }

    fn run_tool(
        &mut self,
        config: &[u8],
        device: (u32, u32),
        expected: u64,
        new: u64,
        name: &str,
    ) -> Result<(String, Option<i32>), Error> {
        let dev = format!("{}:{}", device.0, device.1);
        self.call(&["tool", &dev, &expected.to_string(), &new.to_string(), name])?;
        skyzfs_nvlist::decode(config).map_err(|e| Error::Failed(format!("{e:?}")))?;
        Ok(self.tool_out.clone().unwrap_or_else(|| {
            (
                format!(
                    "config\tok\tpool_guid={expected}\tleaf=/dev/clone\nidentity\tok\tdevice={dev}\n\
                     resolver\trefused\t/dev/log\nimport\tok\tname={name}\nstate\tok\troot=7\n\
                     aux\tok\tcache=0\tspare=0\nlog\tok\tid=1\tguid=55\tstate=3\n\
                     remove-log\tok\tguid=55\nhealthy\tok\nreguid\tok\tpool_guid={new}\n\
                     lists\tok\tlog=0\tcache=0\tspare=0\nexport\tok\n"
                ),
                Some(0),
            )
        }))
    }

    fn import(
        &mut self,
        guid: u64,
        pool: &str,
        altroot: &Path,
        readonly: bool,
    ) -> Result<(), Error> {
        let ro = if readonly { "readonly" } else { "rw" };
        self.call(&["import", &guid.to_string(), pool, ro])?;
        if guid != self.guid || pool != self.pool {
            return Err(Error::Failed(format!("no pool {guid} to import as {pool}")));
        }
        self.imported = true;
        self.readonly = readonly;
        self.altroot = altroot.to_path_buf();
        Ok(())
    }

    fn status(&mut self) -> std::io::Result<Option<Shown>> {
        Ok(Some(Shown {
            cache: true,
            held: self.writes_held,
        }))
    }

    fn add_log(&mut self, pool: &str, device: &str) -> Result<(), Error> {
        self.call(&["add-log", pool, device])?;
        self.logs.push(device.to_string());
        Ok(())
    }

    fn snapshots(&mut self, pool: &str) -> Result<Vec<Snap>, Error> {
        self.call(&["snapshots", pool])?;
        Ok(self
            .ds
            .iter()
            .flat_map(|(n, d)| {
                d.snaps.iter().map(move |(s, g, t)| Snap {
                    name: format!("{n}@{s}"),
                    guid: *g,
                    createtxg: *t,
                })
            })
            .collect())
    }

    fn holds(&mut self, snapshots: &[String]) -> Result<Vec<(String, String)>, Error> {
        self.call(&["holds"])?;
        Ok(snapshots
            .iter()
            .flat_map(|s| {
                self.holds
                    .get(s)
                    .into_iter()
                    .flatten()
                    .map(move |t| (s.clone(), t.clone()))
            })
            .collect())
    }

    fn release(&mut self, tag: &str, snapshot: &str) -> Result<(), Error> {
        self.call(&["release", tag, snapshot])?;
        let removed = self.holds.get_mut(snapshot).is_some_and(|t| t.remove(tag));
        if !removed {
            return Err(Error::Failed(format!("no such tag on {snapshot}")));
        }
        Ok(())
    }

    fn datasets(&mut self, pool: &str) -> Result<Vec<Dataset>, Error> {
        self.call(&["datasets", pool])?;
        Ok(self
            .ds
            .iter()
            .map(|(n, d)| Dataset {
                name: n.clone(),
                guid: d.guid,
                origin: d.origin.clone(),
            })
            .collect())
    }

    fn set(
        &mut self,
        dataset: &str,
        prop: &str,
        value: &str,
        unmounted: bool,
    ) -> Result<(), Error> {
        let u = if unmounted { "-u" } else { "" };
        self.call(&["set", u, prop, value, dataset])?;
        if self.readonly {
            return Err(Error::Failed("pool is read-only".into()));
        }
        // libzfs's parser (`zprop_parse_value`): a quota of 0 is refused.
        if (prop == "quota" || prop == "refquota") && value == "0" {
            return Err(Error::Failed(format!(
                "cannot set property for '{dataset}': use 'none' to disable quota/refquota"
            )));
        }
        // Thick: a refreservation that is a limit and equals the
        // volume's size (libzfs grows only such a one with `volsize`;
        // review of #230 at 238b932, S2).
        let thick = self.ds.get(dataset).is_some_and(|d| {
            d.local
                .get("refreservation")
                .is_some_and(|r| !no_space_limit(r.as_bytes()) && d.local.get("volsize") == Some(r))
        });
        if self.frees
            && ((SPACE.contains(&prop) && !no_space_limit(value.as_bytes()))
                || (prop == "volsize" && thick))
        {
            return Err(Error::Failed(format!(
                "cannot set property for '{dataset}': out of space"
            )));
        }
        // A count limit set to a value activates the pool's
        // feature@filesystem_limits where it is enabled, for good, and is
        // refused where it is disabled (`dsl_dir_activate_fs_ss_limit`).
        if COUNT_LIMITS.contains(&prop) && value != "none" {
            match self.features.get("filesystem_limits").map(String::as_str) {
                Some("disabled") => {
                    return Err(Error::Failed(format!(
                        "cannot set property for '{dataset}': operation not supported"
                    )))
                }
                Some("enabled") => {
                    self.features
                        .insert("filesystem_limits".into(), "active".into());
                }
                _ => {}
            }
        }
        self.get_mut(dataset)?
            .local
            .insert(prop.into(), value.into());
        match (prop, value) {
            ("canmount", "off") => self.get_mut(dataset)?.mounted = false,
            ("mountpoint", _) if !unmounted => self.remount(dataset),
            _ => {}
        }
        Ok(())
    }

    fn inherit(&mut self, dataset: &str, prop: &str) -> Result<(), Error> {
        self.call(&["inherit", "-S", prop, dataset])?;
        if prop == "volsize" || prop == "version" {
            return Err(Error::Failed(format!(
                "'{prop}' property cannot be reverted"
            )));
        }
        if COUNT_LIMITS.contains(&prop)
            && self.features.get("filesystem_limits").map(String::as_str) == Some("disabled")
        {
            return Err(Error::Failed(format!(
                "cannot inherit {prop} for '{dataset}': operation not supported"
            )));
        }
        // `inherit -S` of a count limit activates an enabled feature
        // (`dsl_dir_activate_fs_ss_limit`, before the value is changed).
        if COUNT_LIMITS.contains(&prop)
            && self.features.get("filesystem_limits").map(String::as_str) == Some("enabled")
        {
            self.features
                .insert("filesystem_limits".into(), "active".into());
        }
        let back = self.get(dataset)?.received.get(prop).cloned();
        if let Some(v) = &back {
            if (prop == "quota" || prop == "refquota") && v == TIGHT {
                return Err(Error::Failed(format!(
                    "cannot inherit {prop} for '{dataset}': size is less than current used or \
                     reserved space"
                )));
            }
            if self.frees && SPACE.contains(&prop) && !no_space_limit(v.as_bytes()) {
                return Err(Error::Failed(format!(
                    "cannot inherit {prop} for '{dataset}': out of space"
                )));
            }
        }
        let d = self.get_mut(dataset)?;
        d.local.remove(prop);
        d.inherited.remove(prop);
        if prop == "mountpoint" {
            self.remount(dataset);
        }
        Ok(())
    }

    fn limits(&mut self, dataset: &str) -> Result<BTreeMap<String, Limit>, Error> {
        self.call(&["limits", dataset])?;
        let d = self.get(dataset)?;
        Ok(LIMITS
            .iter()
            .map(|k| {
                let source = if d.local.contains_key(*k) {
                    "local"
                } else if d.received.contains_key(*k) && !d.inherited.contains(*k) {
                    "received"
                } else {
                    "default"
                };
                let limit = Limit {
                    value: self.value(dataset, k),
                    source: source.into(),
                    received: d.received.get(*k).cloned(),
                };
                (k.to_string(), limit)
            })
            .collect())
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), Error> {
        self.call(&["rename", from, to])?;
        if self.ds.contains_key(to) {
            return Err(Error::Failed(format!(
                "cannot rename to '{to}': dataset already exists"
            )));
        }
        let parent = to.rsplit_once('/').map(|(p, _)| p.to_string());
        if parent.as_ref().is_some_and(|p| !self.ds.contains_key(p)) || is_below(to, from) {
            return Err(Error::Failed(format!("cannot rename to '{to}': no parent")));
        }
        let mut up = to;
        while let Some((p, _)) = up.rsplit_once('/') {
            if is_below(from, p) {
                break;
            }
            if self.ds.contains_key(p) && self.value(p, "quota") == TIGHT {
                return Err(Error::Failed(format!(
                    "cannot rename '{from}': out of space (quota of {p})"
                )));
            }
            up = p;
        }
        for n in self.below(from) {
            let d = self.ds.remove(&n).ok_or_else(|| Error::Failed(n.clone()))?;
            let new = format!("{to}{}", &n[from.len()..]);
            for (s, _, _) in &d.snaps {
                if let Some(t) = self.holds.remove(&format!("{n}@{s}")) {
                    self.holds.insert(format!("{new}@{s}"), t);
                }
            }
            self.ds.insert(new, d);
        }
        // A clone's origin is named by its snapshot's dataset, which
        // the rename renamed.
        for d in self.ds.values_mut() {
            let Some((ods, snap)) = d.origin.as_deref().and_then(|o| o.split_once('@')) else {
                continue;
            };
            if ods == from || is_below(ods, from) {
                d.origin = Some(format!("{to}{}@{snap}", &ods[from.len()..]));
            }
        }
        Ok(())
    }

    fn destroy(&mut self, dataset: &str) -> Result<(), Error> {
        self.call(&["destroy", dataset])?;
        let gone = self.below(dataset);
        for n in &gone {
            for (s, _, _) in &self.get(n)?.snaps {
                if self
                    .holds
                    .get(&format!("{n}@{s}"))
                    .is_some_and(|t| !t.is_empty())
                {
                    return Err(Error::Failed(format!(
                        "cannot destroy '{n}@{s}': dataset is busy"
                    )));
                }
            }
        }
        for (n, d) in &self.ds {
            let of = d.origin.as_deref().and_then(|o| o.split_once('@'));
            if let Some((ods, _)) = of {
                if gone.iter().any(|g| g == ods) && !gone.contains(n) {
                    return Err(Error::Failed(format!(
                        "cannot destroy '{dataset}': filesystem has dependent clones ({n})"
                    )));
                }
            }
        }
        for n in gone {
            self.ds.remove(&n);
        }
        self.frees = true;
        Ok(())
    }

    fn local(&mut self, dataset: &str) -> Result<BTreeMap<String, Vec<u8>>, Error> {
        self.call(&["local", dataset])?;
        let alt = self.altroot.display().to_string();
        let alt = alt.trim_end_matches('/');
        Ok(self
            .get(dataset)?
            .local
            .iter()
            .map(|(k, v)| {
                let v = if k == "mountpoint" && v.starts_with('/') && !alt.is_empty() {
                    if v == "/" {
                        alt.to_string()
                    } else {
                        format!("{alt}{v}")
                    }
                } else {
                    v.clone()
                };
                (k.clone(), v.into_bytes())
            })
            .collect())
    }

    fn rollback(&mut self, snapshot: &str) -> Result<(), Error> {
        self.call(&["rollback", snapshot])?;
        let (ds, t) = snapshot
            .split_once('@')
            .ok_or_else(|| Error::Failed(snapshot.to_string()))?;
        for k in ["quota", "refquota"] {
            if self.value(ds, k) == TIGHT {
                return Err(Error::Failed(format!(
                    "cannot rollback '{ds}': out of space ({k})"
                )));
            }
        }
        let d = self.get(ds)?;
        let at = d
            .snaps
            .iter()
            .find(|(s, _, _)| s == t)
            .map(|x| x.2)
            .ok_or_else(|| Error::Failed(format!("no {snapshot}")))?;
        let later: Vec<String> = d
            .snaps
            .iter()
            .filter(|x| x.2 > at)
            .map(|x| x.0.clone())
            .collect();
        for s in &later {
            if self
                .holds
                .get(&format!("{ds}@{s}"))
                .is_some_and(|t| !t.is_empty())
            {
                return Err(Error::Failed(format!(
                    "cannot destroy '{ds}@{s}': dataset is busy"
                )));
            }
        }
        let d = self.get_mut(ds)?;
        d.snaps.retain(|x| x.2 <= at);
        d.content = t.to_string();
        self.frees = true;
        Ok(())
    }

    fn wait_free(&mut self, pool: &str) -> Result<bool, Error> {
        self.call(&["wait-free", pool])?;
        if self.free_slices > 0 {
            self.free_slices -= 1;
            self.clock += FREE_SLICE_NS;
            return Ok(false);
        }
        self.frees = false;
        Ok(true)
    }

    fn freeing(&mut self, pool: &str) -> Result<u64, Error> {
        self.call(&["freeing", pool])?;
        match self.freeing.len() {
            0 => Ok(0),
            1 => self.freeing[0].clone(),
            _ => self.freeing.pop_front().unwrap_or(Ok(0)),
        }
    }

    fn mountpoint(&mut self, dataset: &str) -> Result<String, Error> {
        self.call(&["mountpoint", dataset])?;
        self.get(dataset)?;
        if let Some(v) = self.zfs_places.get(dataset) {
            return Ok(v.clone());
        }
        let mp = self.value(dataset, "mountpoint");
        Ok(if mp.starts_with('/') {
            self.place(dataset).map_or(mp, |p| p.display().to_string())
        } else if self.get(dataset)?.kind == Kind::Volume {
            "-".into()
        } else {
            mp
        })
    }

    fn received(&mut self, dataset: &str, prop: &str) -> Result<Received, Error> {
        self.call(&["received", prop, dataset])?;
        let d = self.get(dataset)?;
        let source = if d.local.contains_key(prop) {
            "local".to_string()
        } else if d.received.contains_key(prop) && !d.inherited.contains(prop) {
            "received".to_string()
        } else {
            match dataset.rsplit_once('/') {
                Some((parent, _)) if prop == "mountpoint" => format!("inherited from {parent}"),
                _ => "default".to_string(),
            }
        };
        // libzfs puts the altroot before a received path too.
        let value = d.received.get(prop).map(|v| {
            if prop == "mountpoint" && v.starts_with('/') {
                let mut p = self.altroot.clone();
                p.push(v.trim_start_matches('/'));
                p.display().to_string()
            } else {
                v.clone()
            }
        });
        Ok(Received { value, source })
    }

    fn feature(&mut self, pool: &str, name: &str) -> Result<String, Error> {
        self.call(&["feature", name, pool])?;
        Ok(self
            .features
            .get(name)
            .cloned()
            .unwrap_or_else(|| "active".into()))
    }

    fn mount(&mut self, dataset: &str) -> Result<(), Error> {
        self.call(&["mount", dataset])?;
        if self.value(dataset, "canmount") == "off" || self.place(dataset).is_none() {
            return Err(Error::Failed(format!("cannot mount '{dataset}'")));
        }
        if self.get(dataset)?.mounted {
            return Err(Error::Failed(format!(
                "cannot mount '{dataset}': already mounted"
            )));
        }
        self.mount_now(dataset, "mount");
        Ok(())
    }

    fn unmount(&mut self, source: &str, place: &str) -> Result<(), Error> {
        self.call(&["unmount", source, place])?;
        self.get_mut(source)?.mounted = false;
        Ok(())
    }

    fn mounted(&mut self, _pool: &str) -> Result<Vec<(String, String)>, Error> {
        let mut m: Vec<(String, String)> = self
            .mounts()
            .into_iter()
            .map(|(s, p)| (s, p.display().to_string()))
            .collect();
        m.sort_by(|a, b| depth(&b.1).cmp(&depth(&a.1)).then(a.1.cmp(&b.1)));
        Ok(m)
    }

    fn private_dir(&mut self, altroot: &Path) -> Result<PathBuf, Error> {
        self.call(&["private-dir", &altroot.display().to_string()])?;
        if let Some(why) = &self.private_refused {
            return Err(Error::Refused(why.clone()));
        }
        Ok(self.private_at.clone().unwrap_or_else(|| {
            altroot
                .parent()
                .map_or_else(|| PathBuf::from("/"), Path::to_path_buf)
        }))
    }

    fn real_path(&mut self, path: &Path) -> Result<PathBuf, Error> {
        self.call(&["real-path", &path.display().to_string()])?;
        // As the kernel walks a path: a component at a time, a link of
        // the table (whose dataset is mounted) replaced by its target
        // where it is met, so that a `..` after it applies to where it
        // led; `.` dropped and `..` taking a component off what is
        // resolved. Nothing else is a link, and every other path is
        // taken to exist.
        let parts = |p: &Path| -> Vec<String> {
            p.components()
                .filter_map(|c| match c {
                    std::path::Component::Normal(n) => Some(n.to_string_lossy().into_owned()),
                    std::path::Component::ParentDir => Some("..".to_string()),
                    _ => None,
                })
                .collect()
        };
        let mut todo: VecDeque<String> = parts(path).into();
        let mut done = PathBuf::from("/");
        let mut links = 0usize;
        while let Some(part) = todo.pop_front() {
            if part == ".." {
                done.pop();
                continue;
            }
            let next = done.join(&part);
            let to = self
                .links
                .iter()
                .find(|(owner, link, _)| self.link_present(owner.as_deref()) && *link == next)
                .map(|(_, _, to)| to.clone());
            match to {
                Some(to) => {
                    links += 1;
                    if links > 40 {
                        return Err(Error::Failed(format!(
                            "cannot resolve {}: too many levels of symbolic links",
                            path.display()
                        )));
                    }
                    if to.is_absolute() {
                        done = PathBuf::from("/");
                    }
                    for c in parts(&to).into_iter().rev() {
                        todo.push_front(c);
                    }
                }
                None => done = next,
            }
        }
        Ok(done)
    }

    fn mount_read_only(&mut self, source: &str, target: &Path) -> Result<(), Error> {
        self.call(&["mount-ro", source, &target.display().to_string()])?;
        self.ro_mounts
            .push((source.to_string(), target.to_path_buf()));
        Ok(())
    }
}

fn is_below(name: &str, parent: &str) -> bool {
    name.strip_prefix(parent)
        .is_some_and(|r| r.starts_with('/'))
}
