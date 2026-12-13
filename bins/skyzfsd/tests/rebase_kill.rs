//! `rebase --kill-at-rebase STEP` (M3.8 Q8), the binary run as the rigs
//! run it: in a build with the test hooks it dies by SIGKILL right
//! after the step named, saying so on standard error, and the same
//! command without the hook ends the rebase; a default build refuses
//! the hook as a usage error (exit 2).
//!
//! A volume whose record was written (step R1) needs no object storage
//! to be ended: the run again reads the record, not head.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use skyzfs_blk::{Base, BlockTarget, Buf, Op, Request, RequestId};
use skyzfs_local::fetch::{BaseContent, FakeFetch};
use skyzfs_local::fs::FsDir;
use skyzfs_local::inplace::rebase::{self, begin, read_record, Mode, Record, Stated};
use skyzfs_local::inplace::{self, Approved, OpenOptions, Opened, VolumeConfig};
use skyzfs_local::sim::SimDisk;
use skyzfs_local::volume::system_write_unit;

const HEAD: [u8; 32] = [0x4e; 32];

fn skyzfsd() -> Command {
    Command::new(env!("CARGO_BIN_EXE_skyzfsd"))
}

/// A `cache` volume with a block written, made on the simulated disk and
/// copied into `dir`, with the record of a rebase onto [`HEAD`].
fn begun(dir: &Path) {
    std::fs::create_dir(dir).expect("the volume's directory");
    let config = VolumeConfig {
        volume: *b"a rebased volume",
        size_mib: 8,
        base: Base::Empty,
        write_unit: system_write_unit(),
    };
    let disk = SimDisk::new(1);
    disk.set_write_unit(u64::from(system_write_unit()));
    disk.set_page_size(4096);
    disk.set_block_size(Some(4096));
    inplace::create_cache(&disk, &config, [0xc0; 32]).expect("a cache volume");
    {
        let lock = inplace::lock(&disk).expect("the lock");
        let mut opened = Opened::open(disk.clone(), lock, OpenOptions::default())
            .map_err(|(e, _)| e)
            .expect("opens");
        let base: BaseContent = Arc::new(|_, into: &mut [u8]| into.fill(0x80));
        opened.serve_cache(Box::new(FakeFetch::new(base).0), [7; 16]);
        let mut store = opened.start(None).expect("starts");
        for (id, op) in [
            (
                1,
                Op::Write {
                    offset: 3 * 4096,
                    data: Buf::filled(1, 0x33),
                },
            ),
            (2, Op::Flush),
        ] {
            store
                .submit(Request {
                    id: RequestId(id),
                    op,
                })
                .expect("submitted");
            let mut done = Vec::new();
            while done.is_empty() {
                store.wait(&mut done, std::time::Duration::from_secs(10));
            }
            done.pop().expect("done").result.expect("the request");
        }
    }
    disk.kill();
    for (name, bytes) in disk.image() {
        if name != "lock" {
            std::fs::write(dir.join(name), bytes).expect("a file of the volume");
        }
    }
    let fs = FsDir::new(dir).expect("the directory");
    let record = Record {
        identity: inplace::identity_of(&fs).expect("a volume"),
        mode: Mode::Discard,
        old_base: [0xc0; 32],
        old_pending: None,
        approved: Approved {
            head: HEAD,
            row: None,
        },
        stated: Stated::Operator,
    };
    assert!(begin(&fs, &record, &mut |_| std::ops::ControlFlow::Continue(())).expect("R1"));
}

fn rebase_args(dir: &Path, run_dir: &Path) -> Vec<String> {
    [
        "rebase",
        "--dir",
        &dir.display().to_string(),
        "--run-dir",
        &run_dir.display().to_string(),
        "--discard-local",
        "--pool-exported",
        "--onto",
        &"4e".repeat(32),
        "--yes",
    ]
    .map(String::from)
    .to_vec()
}

fn dirs() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    std::fs::create_dir(&run_dir).expect("the run directory");
    (keep, dir, run_dir)
}

/// Killed right after each step from R2 on, the rebase is ended by the
/// same command run again: the volume is a cache volume of the head,
/// marked rebased, with nothing present and no record.
#[cfg(all(target_os = "linux", feature = "test-hooks"))]
#[test]
fn a_rebase_killed_after_any_step_is_ended_by_the_same_command() {
    use skyzfs_local::inplace::rebase::Step;
    use skyzfs_local::inplace::RebaseMark;
    use std::os::unix::process::ExitStatusExt as _;
    for step in Step::ALL.into_iter().filter(|&step| step != Step::Record) {
        let (_keep, dir, run_dir) = dirs();
        begun(&dir);
        let output = skyzfsd()
            .args(rebase_args(&dir, &run_dir))
            .args(["--kill-at-rebase", step.name()])
            .output()
            .expect("run");
        assert_eq!(output.status.signal(), Some(9), "{step:?}: {output:?}");
        let err = String::from_utf8_lossy(&output.stderr);
        assert!(
            err.contains(&format!(
                "test hook --kill-at-rebase: killed {}",
                step.name()
            )),
            "{step:?}: {err}"
        );
        let fs = FsDir::new(&dir).expect("the directory");
        let left = read_record(&fs).expect("readable");
        assert_eq!(left.is_none(), step == Step::Removed, "{step:?}");
        if step != Step::Removed {
            let output = skyzfsd()
                .args(rebase_args(&dir, &run_dir))
                .output()
                .expect("run");
            assert_eq!(output.status.code(), Some(0), "{step:?}: {output:?}");
            assert!(
                String::from_utf8_lossy(&output.stdout).starts_with("rebased onto 4e4e"),
                "{step:?}: {output:?}"
            );
        }
        let stored = rebase::stored(&fs).expect("stored");
        assert_eq!(stored.base, HEAD, "{step:?}");
        assert_eq!(stored.present_bytes, 0, "{step:?}");
        assert!(
            matches!(stored.mark, Some(RebaseMark::Rebased(_))),
            "{step:?}"
        );
        assert_eq!(read_record(&fs), Ok(None), "{step:?}");
    }
}

/// A default build refuses the hook as a usage error, and touches
/// nothing.
#[cfg(not(feature = "test-hooks"))]
#[test]
fn a_default_build_refuses_the_hook_with_2() {
    let (_keep, dir, run_dir) = dirs();
    begun(&dir);
    let output = skyzfsd()
        .args(rebase_args(&dir, &run_dir))
        .args(["--kill-at-rebase", "slots"])
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("--kill-at-rebase: only in a build with the feature test-hooks"),
        "{output:?}"
    );
    let fs = FsDir::new(&dir).expect("the directory");
    assert!(read_record(&fs).expect("readable").is_some(), "untouched");
    let stored = rebase::stored(&fs).expect("stored");
    assert_eq!(stored.mark, None);
    assert_eq!(stored.present_bytes, 4096);
}
