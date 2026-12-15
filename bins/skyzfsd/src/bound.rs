//! `--bound BYTES` of `clone` and of `create --cache-of-head` (M3 notes,
//! "M3.8: design note", item 3, build step 1): the node's
//! `zfs_dirty_data_max`, and the refusal of a bound under the least this
//! node allows ([`skyzfs_local::inplace::bound`]).
//!
//! The parameter is read only where a bound is asked for: a command
//! with no `--bound` makes an unbounded volume and reads nothing, as
//! before (Q8). Where it is asked for and the parameter cannot be read
//! (the module not loaded) the command refuses with exit 1, naming the
//! file it read (Q6); where the bound is under the least, with exit 2
//! (`Exit::Usage`: nothing was done) and [`under_least`]'s words. Both
//! come before anything is made: no directory, no pin, nothing written
//! in object storage. A bounded volume's volume file (version 3) holds
//! the bound and the parameter read ([`Bound`]); the status shows the
//! bound beside N3's count (M3.8, step 2), and nothing is evicted before
//! M3.8's step 4: it is served as an unbounded one.

use std::path::Path;

use skyzfs_local::inplace::bound::{least, Least, FLOOR_MULTIPLE, LABELS};
use skyzfs_local::volume::Bound;

/// Where the ZFS module gives `zfs_dirty_data_max`, in bytes.
pub const DIRTY_DATA_MAX: &str = "/sys/module/zfs/parameters/zfs_dirty_data_max";

/// `zfs_dirty_data_max` as `file` gives it: a decimal number of bytes
/// and a newline. Else why not, naming the file.
pub fn read_dirty_data_max(file: &Path) -> Result<u64, String> {
    let shown = file.display();
    let text = std::fs::read_to_string(file).map_err(|e| {
        format!(
            "zfs_dirty_data_max could not be read from {shown} ({e}): is the zfs module loaded?"
        )
    })?;
    text.trim()
        .parse()
        .map_err(|_| format!("zfs_dirty_data_max in {shown} is not a number of bytes: {text:?}"))
}

/// The refusal of `--bound bound` given to `command` (`clone` or
/// `create`), under `least` on a node whose `zfs_dirty_data_max` is
/// `dirty_data_max`: the design note's words (item 3), with the figures
/// filled in.
pub fn under_least(command: &str, bound: u64, least: &Least, dirty_data_max: u64) -> String {
    let total = least.total();
    format!(
        "skyzfsd {command}: --bound {bound} is under the least this node allows, {total} \
         bytes:\nthe floor {} ({FLOOR_MULTIPLE} x zfs_dirty_data_max {dirty_data_max}, in 4 MiB \
         regions), the copies' bound {},\nthe state {} and the labels {LABELS}. Give --bound \
         {total} or more, or lower\nzfs_dirty_data_max on this node. Nothing was made.",
        least.floor, least.copies, least.state
    )
}

/// Whether `bound` is at least the least bound of a volume of `size`
/// bytes for the parameter it records; else the refusal of `command`
/// ([`under_least`]).
pub fn fit(command: &str, size: u64, bound: Bound) -> Result<(), String> {
    let least = least(size, bound.dirty_data_max);
    if bound.bytes >= least.total() {
        Ok(())
    } else {
        Err(under_least(
            command,
            bound.bytes,
            &least,
            bound.dirty_data_max,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The parameter as the module gives it, with its newline; a file
    /// that is not there, or not a number, is named in the refusal.
    #[test]
    fn the_parameter_is_read_as_the_module_gives_it_or_the_file_is_named() {
        let keep = tempfile::tempdir().expect("a directory");
        let file = keep.path().join("zfs_dirty_data_max");
        std::fs::write(&file, b"4294967296\n").expect("written");
        assert_eq!(read_dirty_data_max(&file), Ok(4 << 30));
        std::fs::write(&file, b"0\n").expect("written");
        assert_eq!(read_dirty_data_max(&file), Ok(0));
        for (bytes, says) in [
            (Some(&b"-1\n"[..]), "not a number"),
            (Some(b""), "not a number"),
            (Some(b"4G\n"), "not a number"),
            (None, "is the zfs module loaded?"),
        ] {
            let _ = std::fs::remove_file(&file);
            if let Some(bytes) = bytes {
                std::fs::write(&file, bytes).expect("written");
            }
            let refused = read_dirty_data_max(&file).expect_err("refused");
            assert!(
                refused.contains(&file.display().to_string()) && refused.contains(says),
                "{refused}"
            );
        }
    }

    /// A bound fits at exactly the least and not a byte under it.
    #[test]
    fn a_bound_fits_at_the_least_and_not_under_it() {
        let size = 64 << 30;
        let dirty_data_max = 4 << 30;
        let total = least(size, dirty_data_max).total();
        let bound = |bytes| Bound {
            bytes,
            dirty_data_max,
        };
        assert_eq!(fit("clone", size, bound(total)), Ok(()));
        assert_eq!(fit("clone", size, bound(u64::MAX)), Ok(()));
        let refused = fit("clone", size, bound(total - 1)).expect_err("refused");
        assert_eq!(
            refused,
            "skyzfsd clone: --bound 13170581503 is under the least this node allows, \
             13170581504 bytes:\nthe floor 12884901888 (3 x zfs_dirty_data_max 4294967296, in \
             4 MiB regions), the copies' bound 268435456,\nthe state 16195584 and the labels \
             1048576. Give --bound 13170581504 or more, or lower\nzfs_dirty_data_max on this \
             node. Nothing was made."
        );
        assert!(fit("create", size, bound(0))
            .expect_err("refused")
            .starts_with("skyzfsd create: --bound 0 is under"));
    }
}
