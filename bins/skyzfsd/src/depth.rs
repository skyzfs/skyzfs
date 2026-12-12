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
//! given, at the next power of two at or above it, at least
//! [`DEFAULT_DEPTH`] and at most [`MAX_SIZED_DEPTH`] (256, so 256 at the
//! default). `serve` reads the parameter at the start, as it reads
//! `zfs_dirty_data_max`, and takes 1000 (so 256) where it cannot (the
//! module not loaded: ZFS may load after the device is served). Any
//! other volume, a `complete` one or a `cache` one with no bound, holds
//! no write by a bound and serves at [`DEFAULT_DEPTH`] unless `--depth`
//! is given. A `--depth` given is kept, whatever the volume.
//!
//! The depth costs memory: each tag has two request buffers of
//! `MAX_IO` (1 MiB), the library's and the queue's own, locked in
//! memory as all of `serve` is, so about 2 MiB locked per tag: 128 MiB
//! at 64, 512 MiB at 256, 8 GiB at `--depth 4096` (the lead's ruling on
//! the review of #259, which caps the sized depth at 256). The
//! read-ahead's memory has a cap of its own (`serve
//! --read-ahead-cap-mib`, the store's `OpenOptions::read_ahead_cap`).

use std::path::Path;

use crate::cli::DEFAULT_DEPTH;

/// Where the ZFS module gives `zfs_vdev_max_active`.
pub const VDEV_MAX_ACTIVE: &str = "/sys/module/zfs/parameters/zfs_vdev_max_active";

/// `zfs_vdev_max_active` where it cannot be read: ZFS's default.
pub const VDEV_MAX_ACTIVE_DEFAULT: u64 = 1000;

/// The most the depth sized from `zfs_vdev_max_active` is: 256, about
/// 512 MiB locked for the queue (the lead's ruling on the review of
/// #259). A `--depth` given may be more, up to `MAX_DEPTH`.
pub const MAX_SIZED_DEPTH: u16 = 256;

/// `zfs_vdev_max_active` as `file` gives it: a decimal number and a
/// newline. `None` where it cannot be read or is not a number.
pub fn read_vdev_max_active(file: &Path) -> Option<u64> {
    std::fs::read_to_string(file).ok()?.trim().parse().ok()
}

/// The depth of the queue of a device `serve` adds: `given` where
/// `--depth` is given; else, on a `cache` volume with a bound
/// (`bounded_cache`), the next power of two at or above
/// `vdev_max_active` (`None`: not readable, [`VDEV_MAX_ACTIVE_DEFAULT`]),
/// at least [`DEFAULT_DEPTH`] and at most [`MAX_SIZED_DEPTH`]; else
/// [`DEFAULT_DEPTH`].
pub fn depth_for(given: Option<u16>, bounded_cache: bool, vdev_max_active: Option<u64>) -> u16 {
    if let Some(given) = given {
        return given;
    }
    if !bounded_cache {
        return DEFAULT_DEPTH;
    }
    let active = vdev_max_active
        .unwrap_or(VDEV_MAX_ACTIVE_DEFAULT)
        .clamp(u64::from(DEFAULT_DEPTH), u64::from(MAX_SIZED_DEPTH));
    u16::try_from(active.next_power_of_two())
        .map_or(MAX_SIZED_DEPTH, |depth| depth.min(MAX_SIZED_DEPTH))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The depth from `zfs_vdev_max_active` (step 7, capped at 256 by
    /// the lead's ruling on the review of #259): 1000 gives 256, a value
    /// over 4096 gives 256, unreadable gives 256, a value under 64 gives
    /// 64, a power of two between is kept, and a `--depth` given is
    /// kept, whatever the volume. A volume with no bound serves at 64
    /// unless given.
    #[test]
    fn the_depth_is_sized_from_zfs_vdev_max_active_unless_given() {
        for (active, depth) in [
            (Some(1000), 256),
            (Some(4097), 256),
            (Some(1 << 20), 256),
            (Some(u64::MAX), 256),
            (None, 256),
            (Some(1024), 256),
            (Some(4096), 256),
            (Some(257), 256),
            (Some(256), 256),
            (Some(255), 256),
            (Some(129), 256),
            (Some(128), 128),
            (Some(100), 128),
            (Some(65), 128),
            (Some(64), 64),
            (Some(63), 64),
            (Some(16), 64),
            (Some(8), 64),
            (Some(1), 64),
            (Some(0), 64),
        ] {
            assert_eq!(depth_for(None, true, active), depth, "{active:?}");
        }
        for active in [None, Some(1000), Some(8192)] {
            assert_eq!(depth_for(None, false, active), 64, "{active:?}");
            for given in [1, 16, 64, 256, 1000, 4096] {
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
