//! The configuration the clone's offline session imports from
//! (`skyzfs-reguid run CONFIG ...`), as `skyzfs-reguid-trials config` writes it
//! (`contrib/skyzfs-reguid/skyzfs-reguid.c`, `write_config`), and as the
//! goldens under `golden/` show byte for byte.

use crate::{Config, NvList, Value};

/// Why the configuration was not written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// The clone's top-level vdev is not one leaf of type `disk` or
    /// `file` (it has children, or another type): the conservative
    /// reading, as the spike handles no other.
    NotALeaf,
    /// The clone's top-level vdev is a log device (`is_log` not 0): a
    /// top-level log is a `disk` or `file` leaf too, and the one leaf
    /// of the configuration is the pool's data device, never a log
    /// (design §5.4). The C tool refuses it as well (trial case O).
    Log,
    /// The tree is not the label's own leaf: its GUID is not the label's
    /// `guid` and `top_guid`, or its id is not below `vdev_children`.
    Tree,
    /// A path that is not absolute (empty, or not starting with `/`),
    /// or has a NUL. libzpool's file and disk vdevs refuse a path that
    /// does not start with `/` when they open it, so such a
    /// configuration could not import.
    Path,
    /// More top-level vdevs than [`MAX_CHILDREN`].
    Children(u64),
}

/// The most top-level vdevs the configuration is written for: a bound
/// on what a label read here makes this crate allocate (a pool has a
/// handful; ZFS sets none, so this is this crate's own).
pub const MAX_CHILDREN: u64 = 1 << 12;

fn path_ok(path: &str) -> bool {
    path.starts_with('/') && !path.contains('\0')
}

/// The configuration to import the clone from: the label's top-level
/// vdev with its `path` set to `leaf_path` and its `phys_path`, `devid`
/// and `vdev_enc_sysfs_path` (the host's names for the original's
/// device) removed, its only leaf; every other top-level vdev the
/// "missing" placeholder an import uses, a log device and a hole left by
/// a removed vdev alike; under a root vdev with the pool's GUID and
/// empty `spares` and `l2cache` arrays, with the label's version, name,
/// state, txg, pool GUID and number of top-level vdevs.
///
/// No log device is named (design §5.4: the configuration has no log
/// leaf; the tool's resolver and its private mount namespace keep the
/// original's devices closed, each alone). The empty arrays are what
/// `spa_import` installs in place of the pool's own lists of spare and
/// cache devices, so that the session's syncs write them empty and no
/// later import of the clone opens the original's; `skyzfs-reguid run`
/// refuses a configuration without them.
///
/// The pairs are in the order the C tool adds them, so that the packed
/// list is the C tool's byte for byte. A `hole_array` in the label is
/// not carried, as the C tool does not carry it: with libzpool 2.4.1 a
/// "missing" placeholder at a hole's id imports (trial case M of
/// `contrib/skyzfs-reguid/trials.sh`, a hole before a mirrored log).
pub fn import_config(label: &Config, leaf_path: &str) -> Result<NvList, ConfigError> {
    let tree = &label.vdev_tree;
    if tree.get("children").is_some() || !matches!(tree.str("type"), Some("disk") | Some("file")) {
        return Err(ConfigError::NotALeaf);
    }
    if tree.u64("is_log").is_some_and(|v| v != 0) {
        return Err(ConfigError::Log);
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

    let mut child = Vec::with_capacity(usize::try_from(children).map_err(|_| ConfigError::Tree)?);
    for id in 0..children {
        if id == top_id {
            child.push(top.clone());
            continue;
        }
        let mut missing = NvList::new();
        missing.set("type", Value::Str("missing".to_string()));
        missing.set("id", Value::U64(id));
        missing.set("guid", Value::U64(0));
        child.push(missing);
    }

    let mut root = NvList::new();
    root.set("type", Value::Str("root".to_string()));
    root.set("id", Value::U64(0));
    root.set("guid", Value::U64(label.pool_guid));
    root.set("children", Value::Lists(child));
    root.set("spares", Value::Lists(Vec::new()));
    root.set("l2cache", Value::Lists(Vec::new()));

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
