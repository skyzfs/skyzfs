//! The clone's configuration, from its four labels at the cut's group
//! (`skyzfs_nvlist::read_labels`), for the GUID tool: one leaf, the
//! clone, at [`LEAF`]. A cut whose labels name two pools or two vdevs
//! falls inside a change of the pool's identity or shape, and the
//! restore refuses it before anything is imported, by its cause, so
//! that the user picks another snapshot (the lead's ruling on #223).

use skyzfs_nvlist::{import_config, read_labels, Config, ConfigError, LabelError, LabelsError};

/// The clone's path in the tool's private mount namespace (design §5.4:
/// always `/dev/clone`, a name no host path has).
pub const LEAF: &str = "/dev/clone";

/// The configuration (the label's, and the packed list the tool reads)
/// of a clone whose label areas, each with its offset on the device, are
/// `areas`, at a cut of group `group`; or why there is none, in words
/// for whoever restores.
pub fn configuration(areas: [(u64, &[u8]); 4], group: u64) -> Result<(Config, Vec<u8>), String> {
    let label = read_labels(areas, group).map_err(|e| refusal(&e, group))?;
    let list = import_config(&label, LEAF).map_err(|e| match e {
        ConfigError::NotALeaf => {
            "the clone's top-level vdev is not one disk: a restore takes a pool of one data device"
                .to_string()
        }
        ConfigError::Log => {
            "the clone's labels are those of a log device, not of the pool's data device"
                .to_string()
        }
        ConfigError::Tree => {
            "the clone's labels name a vdev tree that is not their own leaf".to_string()
        }
        ConfigError::Path => format!("{LEAF} is not a path the tool takes"),
        ConfigError::Children(n) => {
            format!("the clone's pool has {n} top-level vdevs, more than a restore reads")
        }
    })?;
    let bytes = skyzfs_nvlist::encode(&list)
        .map_err(|e| format!("the clone's configuration is not written: {e:?}"))?;
    Ok((label, bytes))
}

/// The words of a refusal of the labels at a cut of group `group`.
pub fn refusal(e: &LabelsError, group: u64) -> String {
    let pick = "Nothing was imported: restore another snapshot.";
    match &e.why {
        LabelError::OtherDevice("pool_guid") => format!(
            "the cut (group {group}) falls inside a change of the pool's GUID (zpool reguid): \
             its labels name two pools. {pick}"
        ),
        LabelError::OtherDevice("top_guid") => format!(
            "the cut (group {group}) falls inside a change of the pool's shape (zpool attach or \
             detach): its labels name two top-level vdevs. {pick}"
        ),
        LabelError::OtherDevice(field) => format!(
            "the cut (group {group}) falls inside a change of the device's identity (zpool attach \
             or detach): its labels name two devices ({field}). {pick}"
        ),
        LabelError::UnsyncedFirst => format!(
            "the cut (group {group}) falls before the device's first labels were synced: its \
             first label is at group 0 and the others are not. {pick}"
        ),
        LabelError::AfterGroup(g) => format!(
            "the clone's labels were all written after the cut's group {group} (from group {g}). {pick}"
        ),
        why => format!(
            "the clone's label {} does not read ({why:?}) at the cut's group {group}. {pick}",
            e.label
        ),
    }
}
