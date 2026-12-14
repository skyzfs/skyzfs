//! `rebase --kill-at-rebase STEP` (M3.8 Q8), the binary run as the rigs
//! run it: in a build with the test hooks it dies by SIGKILL right
//! after the step named, saying so on standard error, and the same
//! command without the hook ends the rebase; a default build refuses
//! the hook as a usage error (exit 2).
//!
//! A volume whose record was written (step R1) needs no object storage
//! to be ended: the run again reads the record, not head. A keep's
//! (M3.10) is made with every block present, so that its walker fetches
//! nothing: its points after R1 but those of K2 (`fetch:N`, `firm`,
//! `batch:N`, which the unit tests of the store and the command take),
//! and the abort's.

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
    made(dir, Mode::Discard);
}

/// [`begun`] for `mode`: a keep's volume has every block written, and a
/// place in object storage (never reached).
fn made(dir: &Path, mode: Mode) {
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
        let mut ops = vec![Op::Write {
            offset: 3 * 4096,
            data: Buf::filled(1, 0x33),
        }];
        if mode == Mode::Keep {
            ops.extend((0..8u64).map(|mib| Op::Write {
                offset: mib << 20,
                data: Buf::filled(256, 0x44),
            }));
        }
        ops.push(Op::Flush);
        for (id, op) in ops.into_iter().enumerate() {
            let id = id as u64 + 1;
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
    if mode == Mode::Keep {
        let remote = skyzfsd::remote::Remote::new("http://store.invalid", "bucket", "a-volume")
            .expect("a place");
        skyzfsd::remote::write(dir, &remote).expect("the place");
    }
    let record = Record {
        identity: inplace::identity_of(&fs).expect("a volume"),
        mode,
        old_base: [0xc0; 32],
        old_pending: None,
        approved: Approved {
            head: HEAD,
            row: None,
        },
        stated: Stated::Operator,
        start: match mode {
            Mode::Discard => None,
            Mode::Keep => skyzfs_local::volume::start_token(&fs),
        },
    };
    assert!(begin(&fs, &record, &mut |_| std::ops::ControlFlow::Continue(())).expect("R1"));
}

fn rebase_args(dir: &Path, run_dir: &Path) -> Vec<String> {
    mode_args(dir, run_dir, "--discard-local")
}

fn mode_args(dir: &Path, run_dir: &Path, mode: &str) -> Vec<String> {
    [
        "rebase",
        "--dir",
        &dir.display().to_string(),
        "--run-dir",
        &run_dir.display().to_string(),
        mode,
        "--pool-exported",
        "--onto",
        &"4e".repeat(32),
        "--yes",
    ]
    .map(String::from)
    .to_vec()
}

#[cfg(all(target_os = "linux", feature = "test-hooks"))]
fn abort_args(dir: &Path, run_dir: &Path) -> Vec<String> {
    [
        "rebase",
        "--dir",
        &dir.display().to_string(),
        "--run-dir",
        &run_dir.display().to_string(),
        "--keep-local",
        "--abort",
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

/// Killed right after each point of a keep from R2 on (but K2's), the
/// keep is ended by the same command run again: the volume is a cache
/// volume of the head, marked rebased, with every block present and no
/// record. Killed right after the abort's header, the abort is ended by
/// the same command.
#[cfg(all(target_os = "linux", feature = "test-hooks"))]
#[test]
fn a_keep_or_an_abort_killed_after_any_point_is_ended_by_the_same_command() {
    use skyzfs_local::inplace::RebaseMark;
    use std::os::unix::process::ExitStatusExt as _;
    let killed = |args: Vec<String>, point: &str| {
        let output = skyzfsd()
            .args(args)
            .args(["--kill-at-rebase", point])
            .output()
            .expect("run");
        assert_eq!(output.status.signal(), Some(9), "{point}: {output:?}");
        let err = String::from_utf8_lossy(&output.stderr);
        assert!(
            err.contains(&format!("test hook --kill-at-rebase: killed {point}")),
            "{point}: {err}"
        );
    };
    for point in ["begun", "copies", "token", "rebased", "removed"] {
        let (_keep, dir, run_dir) = dirs();
        made(&dir, Mode::Keep);
        killed(mode_args(&dir, &run_dir, "--keep-local"), point);
        let fs = FsDir::new(&dir).expect("the directory");
        let left = read_record(&fs).expect("readable");
        assert_eq!(left.is_none(), point == "removed", "{point}");
        if point != "removed" {
            let output = skyzfsd()
                .args(mode_args(&dir, &run_dir, "--keep-local"))
                .output()
                .expect("run");
            assert_eq!(output.status.code(), Some(0), "{point}: {output:?}");
            assert!(
                String::from_utf8_lossy(&output.stdout)
                    .starts_with("kept the volume's content onto 4e4e"),
                "{point}: {output:?}"
            );
        }
        let stored = rebase::stored(&fs).expect("stored");
        assert_eq!(stored.base, HEAD, "{point}");
        assert_eq!(stored.present_bytes, 8 << 20, "{point}");
        assert!(
            matches!(stored.mark, Some(RebaseMark::Rebased(_))),
            "{point}"
        );
        assert_eq!(read_record(&fs), Ok(None), "{point}");
    }
    for point in ["abort", "removed"] {
        let (_keep, dir, run_dir) = dirs();
        made(&dir, Mode::Keep);
        killed(abort_args(&dir, &run_dir), point);
        if point == "abort" {
            let output = skyzfsd()
                .args(abort_args(&dir, &run_dir))
                .output()
                .expect("run");
            assert_eq!(output.status.code(), Some(0), "{point}: {output:?}");
        }
        let fs = FsDir::new(&dir).expect("the directory");
        let stored = rebase::stored(&fs).expect("stored");
        assert_eq!((stored.base, stored.mark), ([0xc0; 32], None), "{point}");
        assert_eq!(read_record(&fs), Ok(None), "{point}");
    }
    // A point the rebase asked never reaches is refused, nothing done.
    let (_keep, dir, run_dir) = dirs();
    made(&dir, Mode::Keep);
    let output = skyzfsd()
        .args(mode_args(&dir, &run_dir, "--keep-local"))
        .args(["--kill-at-rebase", "punch"])
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let fs = FsDir::new(&dir).expect("the directory");
    assert!(read_record(&fs).expect("readable").is_some());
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
