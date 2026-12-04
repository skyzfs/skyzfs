//! The configuration the clone's offline session imports from
//! (`skyzfs-reguid run CONFIG ...`), as `skyzfs-reguid config` writes it
//! (`contrib/skyzfs-reguid/skyzfs-reguid.c`, `write_config`), and as the
//! goldens under `golden/` show byte for byte.

use crate::{Config, NvList, Value};

/// A vdev type a leaf of the configuration may have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeafKind {
    /// `disk`.
    Disk,
    /// `file`.
    File,
}

impl LeafKind {
    fn name(self) -> &'static str {
        match self {
            LeafKind::Disk => "disk",
            LeafKind::File => "file",
        }
    }
}

/// A leaf for a top-level vdev other than the clone's (a log device):
/// its id and GUID and the type the pool's own configuration gives it,
/// and a path that does not resolve (design §5.4, N4: with any other
/// type, or the "missing" placeholder alone, libzpool takes the path
/// from the pool's own configuration and opens the original's device).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogLeaf {
    /// The top-level vdev's id (its place among the root's children).
    pub id: u64,
    /// The top-level vdev's GUID.
    pub guid: u64,
    /// Its type in the pool's own configuration.
    pub kind: LeafKind,
    /// A path that does not resolve.
    pub path: String,
}

/// Why the configuration was not written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// The clone's top-level vdev is not one leaf of type `disk` or
    /// `file` (it has children, or another type): the conservative
    /// reading, as the spike handles no other.
    NotALeaf,
    /// The tree is not the label's own leaf: its GUID is not the label's
    /// `guid` and `top_guid`, or its id is not below `vdev_children`.
    Tree,
    /// A log leaf's id is the clone's own, past the children, or given
    /// twice.
    LogId(u64),
    /// A path that is empty or has a NUL.
    Path,
    /// More top-level vdevs than [`MAX_CHILDREN`].
    Children(u64),
}

/// The most top-level vdevs the configuration is written for: a bound
/// on what a label read here makes this crate allocate (a pool has a
/// handful; ZFS sets none, so this is this crate's own).
pub const MAX_CHILDREN: u64 = 1 << 12;

fn path_ok(path: &str) -> bool {
    !path.is_empty() && !path.contains('\0')
}

/// The configuration to import the clone from: the label's top-level
/// vdev with its `path` set to `leaf_path` and its `phys_path`, `devid`
/// and `vdev_enc_sysfs_path` (the host's names for the original's
/// device) removed; each of `logs` as a leaf of its own; every other
/// top-level vdev the "missing" placeholder an import uses; under a root
/// vdev with the pool's GUID, with the label's version, name, state, txg,
/// pool GUID and number of top-level vdevs.
///
/// The pairs are in the order the C tool adds them, so that the packed
/// list is the C tool's byte for byte. A `hole_array` in the label is
/// not carried, as the C tool does not carry it (open question for
/// pools with a removed top-level vdev).
pub fn import_config(
    label: &Config,
    leaf_path: &str,
    logs: &[LogLeaf],
) -> Result<NvList, ConfigError> {
    let tree = &label.vdev_tree;
    if tree.get("children").is_some() || !matches!(tree.str("type"), Some("disk") | Some("file")) {
        return Err(ConfigError::NotALeaf);
    }
    let children = label.vdev_children;
    if children > MAX_CHILDREN {
        return Err(ConfigError::Children(children));
    }
    let top_id = tree.u64("id").ok_or(ConfigError::Tree)?;
    if tree.u64("guid") != Some(label.guid) || label.guid != label.top_guid || top_id >= children {
        return Err(ConfigError::Tree);
    }
    if !path_ok(leaf_path) {
        return Err(ConfigError::Path);
    }

    let mut top = tree.clone();
    top.set("path", Value::Str(leaf_path.to_string()));
    for name in ["phys_path", "devid", "vdev_enc_sysfs_path"] {
        top.remove(name);
    }

    // At most `children` entries, each id below it and given once.
    let mut slots: Vec<Option<NvList>> = Vec::new();
    let mut taken = vec![top_id];
    for log in logs {
        if log.id >= children || taken.contains(&log.id) {
            return Err(ConfigError::LogId(log.id));
        }
        if !path_ok(&log.path) {
            return Err(ConfigError::Path);
        }
        taken.push(log.id);
    }
    let len = usize::try_from(children).map_err(|_| ConfigError::Tree)?;
    slots.resize(len, None);
    let at = |id: u64| usize::try_from(id).map_err(|_| ConfigError::Tree);
    slots[at(top_id)?] = Some(top);
    for log in logs {
        let mut leaf = NvList::new();
        leaf.set("type", Value::Str(log.kind.name().to_string()));
        leaf.set("id", Value::U64(log.id));
        leaf.set("guid", Value::U64(log.guid));
        leaf.set("path", Value::Str(log.path.clone()));
        leaf.set("is_log", Value::U64(1));
        slots[at(log.id)?] = Some(leaf);
    }
    let mut child = Vec::with_capacity(len);
    for (id, slot) in slots.into_iter().enumerate() {
        child.push(slot.unwrap_or_else(|| {
            let mut missing = NvList::new();
            missing.set("type", Value::Str("missing".to_string()));
            missing.set("id", Value::U64(id as u64));
            missing.set("guid", Value::U64(0));
            missing
        }));
    }

    let mut root = NvList::new();
    root.set("type", Value::Str("root".to_string()));
    root.set("id", Value::U64(0));
    root.set("guid", Value::U64(label.pool_guid));
    root.set("children", Value::Lists(child));

    let mut config = NvList::new();
    config.set("version", Value::U64(label.version));
    config.set("name", Value::Str(label.name.clone()));
    config.set("state", Value::U64(label.state));
    config.set("txg", Value::U64(label.txg));
    config.set("pool_guid", Value::U64(label.pool_guid));
    config.set("vdev_children", Value::U64(children));
    config.set("vdev_tree", Value::List(root));
    Ok(config)
}
