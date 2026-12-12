//! The depth `serve` gives the queue of a device it adds (M3 notes,
//! "M3.8: design note", item 5, Q4; build step 7).
//!
//! Writes held by a `cache` volume's bound keep their requests, each its
//! tag of the device's queue: holding them outside the tags would mean
//! answering them from memory, which breaks R9, or writing them past the
//! bound. So the queue is deep enough that they cannot take every tag.
//! The depth is sized from `zfs_vdev_max_active`, the most I/Os ZFS
//! keeps in flight to one leaf vdev (1000 by default), not from a
//! measurement: a bounded `cache` volume serves, unless `--depth` is
//! given, at the next power of two at or above it, 1024 at the default,
//! and at most [`MAX_DEPTH`]. `serve` reads the parameter at the start,
//! as it reads `zfs_dirty_data_max`, and takes 1000 where it cannot (the
//! module not loaded: ZFS may load after the device is served). Any
//! other volume, a `complete` one or a `cache` one with no bound, holds
//! no write by a bound and serves at [`DEFAULT_DEPTH`] unless `--depth`
//! is given. A `--depth` given is kept, whatever the volume.
//!
//! The read-ahead's memory does not grow with the depth: it has a cap
//! of its own (`serve --read-ahead-cap-mib`, the store's
//! `OpenOptions::read_ahead_cap`).

use std::path::Path;

use crate::cli::{DEFAULT_DEPTH, MAX_DEPTH};

/// Where the ZFS module gives `zfs_vdev_max_active`.
pub const VDEV_MAX_ACTIVE: &str = "/sys/module/zfs/parameters/zfs_vdev_max_active";

/// `zfs_vdev_max_active` where it cannot be read: ZFS's default.
pub const VDEV_MAX_ACTIVE_DEFAULT: u64 = 1000;

/// `zfs_vdev_max_active` as `file` gives it: a decimal number and a
/// newline. `None` where it cannot be read or is not a number.
pub fn read_vdev_max_active(file: &Path) -> Option<u64> {
    std::fs::read_to_string(file).ok()?.trim().parse().ok()
}

/// The depth of the queue of a device `serve` adds: `given` where
/// `--depth` is given; else, on a `cache` volume with a bound
/// (`bounded_cache`), the next power of two at or above
/// `vdev_max_active` (`None`: not readable, [`VDEV_MAX_ACTIVE_DEFAULT`]),
/// at least 1 and at most [`MAX_DEPTH`]; else [`DEFAULT_DEPTH`].
pub fn depth_for(given: Option<u16>, bounded_cache: bool, vdev_max_active: Option<u64>) -> u16 {
    if let Some(given) = given {
        return given;
    }
    if !bounded_cache {
        return DEFAULT_DEPTH;
    }
    let active = vdev_max_active
        .unwrap_or(VDEV_MAX_ACTIVE_DEFAULT)
        .clamp(1, u64::from(MAX_DEPTH));
    u16::try_from(active.next_power_of_two()).map_or(MAX_DEPTH, |depth| depth.min(MAX_DEPTH))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The depth from `zfs_vdev_max_active` (step 7): 1000 gives 1024, a
    /// value over 4096 gives 4096, unreadable gives 1024, a power of two
    /// is kept, and a `--depth` given is kept, whatever the volume. A
    /// volume with no bound serves at 64 unless given.
    #[test]
    fn the_depth_is_sized_from_zfs_vdev_max_active_unless_given() {
        for (active, depth) in [
            (Some(1000), 1024),
            (Some(4097), 4096),
            (Some(1 << 20), 4096),
            (Some(u64::MAX), 4096),
            (None, 1024),
            (Some(1024), 1024),
            (Some(4096), 4096),
            (Some(2048), 2048),
            (Some(100), 128),
            (Some(1), 1),
            (Some(0), 1),
        ] {
            assert_eq!(depth_for(None, true, active), depth, "{active:?}");
        }
        for active in [None, Some(1000), Some(8192)] {
            assert_eq!(depth_for(None, false, active), 64, "{active:?}");
            for given in [1, 16, 64, 1000, 4096] {
                assert_eq!(depth_for(Some(given), true, active), given);
                assert_eq!(depth_for(Some(given), false, active), given);
            }
        }
    }

    /// The parameter is read as the module gives it, and is `None` where
    /// the file is missing or holds no number.
    #[test]
    fn zfs_vdev_max_active_is_read_from_its_file() {
        let keep = tempfile::tempdir().expect("a directory");
        let file = keep.path().join("zfs_vdev_max_active");
        assert_eq!(read_vdev_max_active(&file), None);
        std::fs::write(&file, "1000\n").expect("written");
        assert_eq!(read_vdev_max_active(&file), Some(1000));
        std::fs::write(&file, "many\n").expect("written");
        assert_eq!(read_vdev_max_active(&file), None);
        assert_eq!(
            VDEV_MAX_ACTIVE,
            "/sys/module/zfs/parameters/zfs_vdev_max_active"
        );
    }
}
