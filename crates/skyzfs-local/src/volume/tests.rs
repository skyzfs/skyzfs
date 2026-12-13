use super::*;
use crate::io::{Dir, File};
use crate::sim::{LoseAll, SeededCut, SimDisk};

fn sample() -> Volume {
    Volume {
        id: [7; 16],
        size: 1 << 20,
        block_size: 4096,
        write_unit: 4096,
        identity: [9; 16],
        policy: Policy::Complete,
        bound: None,
    }
}

/// A bounded `cache` volume (M3.8): 64 MiB of bound, recorded with a
/// `zfs_dirty_data_max` of 4 GiB.
fn bounded() -> Volume {
    Volume {
        policy: Policy::Cache,
        bound: Some(Bound {
            bytes: 64 << 20,
            dirty_data_max: 4 << 30,
        }),
        ..sample()
    }
}

/// What is created reads back, and names the volume by its identity.
#[test]
fn a_volume_file_reads_back_as_it_was_created() {
    let disk = SimDisk::new(1);
    sample().create(&disk).unwrap();
    assert_eq!(Volume::read(&disk), Ok(sample()));
    assert_eq!(identity_of(&disk), Some([9; 16]));
    let names = disk.list().unwrap();
    assert!(names.iter().any(|n| n == VOLUME_NAME));
    assert!(!names.iter().any(|n| n == VOLUME_NEW_NAME), "{names:?}");
}

/// The layout is the documented one.
#[test]
fn the_file_has_the_documented_layout() {
    let bytes = sample().encode();
    let mut expected = Vec::new();
    expected.extend(b"SKYZVOL1");
    expected.extend([7; 16]);
    expected.extend((1u64 << 20).to_le_bytes());
    expected.extend(4096u32.to_le_bytes());
    expected.extend(4096u32.to_le_bytes());
    expected.extend([9; 16]);
    expected.extend(crc32c::crc32c(&expected).to_le_bytes());
    assert_eq!(bytes.to_vec(), expected);
    assert_eq!(bytes.len(), 60);
}

/// A `cache` volume's file is version 2: the fields of version 1 at
/// their offsets, the policy, and a checksum of all before it. A
/// version 2 file that says `complete` reads as such; another policy is
/// refused as damaged (M3.1a).
#[test]
fn a_cache_volume_is_written_as_version_2() {
    let cache = Volume {
        policy: Policy::Cache,
        ..sample()
    };
    let bytes = cache.encode();
    let mut expected = sample().encode()[..56].to_vec();
    expected[..8].copy_from_slice(b"SKYZVOL2");
    expected.extend(1u32.to_le_bytes());
    expected.extend(crc32c::crc32c(&expected).to_le_bytes());
    assert_eq!(bytes, expected);
    assert_eq!(Volume::decode(&bytes), Ok(cache));
    let disk = SimDisk::new(11);
    cache.create(&disk).unwrap();
    assert_eq!(Volume::read(&disk), Ok(cache));
    let reseal = |policy: u32| {
        let mut bytes = expected.clone();
        bytes[56..60].copy_from_slice(&policy.to_le_bytes());
        let sum = crc32c::crc32c(&bytes[..60]);
        bytes[60..].copy_from_slice(&sum.to_le_bytes());
        Volume::decode(&bytes)
    };
    assert_eq!(reseal(0), Ok(sample()));
    assert!(matches!(reseal(2), Err(VolumeError::Damaged(_))));
    let mut torn = expected.clone();
    torn[57] ^= 1;
    assert!(matches!(
        Volume::decode(&torn),
        Err(VolumeError::Damaged(_))
    ));
}

/// A bounded `cache` volume's file is version 3 (M3.8, item 3): the
/// fields of version 2 at their offsets, then the bound and the
/// `zfs_dirty_data_max` read at the creation, and a checksum of all
/// before it. It reads back with both. A version 3 file that says
/// `complete`, or a bound of nothing, is no file this daemon writes and
/// is refused as damaged.
#[test]
fn a_bounded_cache_volume_is_written_as_version_3_and_reads_back() {
    let volume = bounded();
    let bytes = volume.encode();
    let unbounded = Volume {
        bound: None,
        ..volume
    };
    let mut expected = unbounded.encode()[..60].to_vec();
    expected[..8].copy_from_slice(b"SKYZVOL3");
    expected.extend((64u64 << 20).to_le_bytes());
    expected.extend((4u64 << 30).to_le_bytes());
    expected.extend(crc32c::crc32c(&expected).to_le_bytes());
    assert_eq!(bytes, expected);
    assert_eq!(bytes.len(), 80);
    assert_eq!(Volume::decode(&bytes), Ok(volume));
    let disk = SimDisk::new(12);
    volume.create(&disk).unwrap();
    let read = Volume::read(&disk).unwrap();
    assert_eq!(read, volume);
    assert_eq!(
        read.bound,
        Some(Bound {
            bytes: 64 << 20,
            dirty_data_max: 4 << 30
        })
    );
    // A recorded parameter of zero is kept as it was read.
    let zero = Volume {
        bound: Some(Bound {
            bytes: 1,
            dirty_data_max: 0,
        }),
        ..volume
    };
    assert_eq!(Volume::decode(&zero.encode()), Ok(zero));
    let reseal = |at: usize, value: &[u8]| {
        let mut bytes = expected.clone();
        bytes[at..at + value.len()].copy_from_slice(value);
        let sum = crc32c::crc32c(&bytes[..76]);
        bytes[76..].copy_from_slice(&sum.to_le_bytes());
        Volume::decode(&bytes)
    };
    assert!(matches!(
        reseal(56, &0u32.to_le_bytes()),
        Err(VolumeError::Damaged(_))
    ));
    assert!(matches!(
        reseal(60, &0u64.to_le_bytes()),
        Err(VolumeError::Damaged(_))
    ));
    let mut torn = expected.clone();
    torn[70] ^= 1;
    assert!(matches!(
        Volume::decode(&torn),
        Err(VolumeError::Damaged(_))
    ));
    // Neither can be made: a bound is a `cache` volume's, and is not
    // nothing.
    for wrong in [
        Volume {
            policy: Policy::Complete,
            ..volume
        },
        Volume {
            bound: Some(Bound {
                bytes: 0,
                dirty_data_max: 1,
            }),
            ..volume
        },
    ] {
        let disk = SimDisk::new(13);
        let refused = wrong.create(&disk).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::InvalidInput, "{wrong:?}");
        assert_eq!(Volume::read(&disk), Err(VolumeError::Missing));
    }
}

/// Across versions: a version 2 file, as a daemon before M3.8 wrote it,
/// reads as an unbounded `cache` volume (no bound, not a bound of
/// nothing), and a version 1 file as an unbounded `complete` one. An
/// unbounded `cache` volume is still written as version 2, so a daemon
/// before M3.8 reads it.
#[test]
fn version_2_reads_as_unbounded_and_an_unbounded_cache_volume_is_still_version_2() {
    let mut v2 = Vec::new();
    v2.extend(b"SKYZVOL2");
    v2.extend([7; 16]);
    v2.extend((1u64 << 20).to_le_bytes());
    v2.extend(4096u32.to_le_bytes());
    v2.extend(4096u32.to_le_bytes());
    v2.extend([9; 16]);
    v2.extend(1u32.to_le_bytes());
    v2.extend(crc32c::crc32c(&v2).to_le_bytes());
    let read = Volume::decode(&v2).unwrap();
    assert_eq!(read.policy, Policy::Cache);
    assert_eq!(read.bound, None);
    let unbounded = Volume {
        bound: None,
        ..bounded()
    };
    assert_eq!(read, unbounded);
    assert_eq!(unbounded.encode(), v2);
    assert_eq!(Volume::decode(&sample().encode()).unwrap().bound, None);
}

/// A create that returned is durable: a power cut right after it, which
/// keeps nothing that was not synced, leaves the file whole, under its
/// name.
#[test]
fn a_create_that_returned_survives_a_power_cut() {
    let disk = SimDisk::new(2);
    sample().create(&disk).unwrap();
    disk.power_cut(LoseAll);
    assert_eq!(Volume::read(&disk), Ok(sample()));
}

/// A cut inside the create leaves either the whole file or no file
/// under its name, never a part of one: the power goes after each of
/// the create's writes and syncs in turn, and whatever a cut keeps of
/// what was not synced, a read finds the volume or finds none.
#[test]
fn a_cut_inside_a_create_leaves_the_whole_file_or_none() {
    let mut found = [0u32; 2];
    for calls in 0..4 {
        for seed in 0..64 {
            let disk = SimDisk::new(seed);
            disk.halt_after(calls);
            let created = sample().create(&disk);
            disk.power_cut(SeededCut::new(seed));
            match Volume::read(&disk) {
                Ok(volume) => {
                    assert_eq!(volume, sample(), "after {calls} calls, seed {seed}");
                    found[0] += 1;
                }
                Err(VolumeError::Missing) => {
                    assert!(created.is_err(), "after {calls} calls, seed {seed}: lost");
                    found[1] += 1;
                }
                Err(other) => panic!("after {calls} calls, seed {seed}: {other}"),
            }
        }
    }
    // Both outcomes happen, so the cuts reach inside the create.
    assert!(found[0] > 0 && found[1] > 0, "{found:?}");
}

/// No file is a directory without a volume; the log store's superblock
/// without one is a volume of a daemon from before M1.3t.
#[test]
fn no_file_is_missing_and_a_log_superblock_is_legacy() {
    let disk = SimDisk::new(3);
    assert_eq!(Volume::read(&disk), Err(VolumeError::Missing));
    assert_eq!(identity_of(&disk), None);
    disk.create(LEGACY_NAME).unwrap();
    assert_eq!(Volume::read(&disk), Err(VolumeError::Legacy));
    let said = VolumeError::Legacy.to_string();
    assert!(
        said.contains("log store") && said.contains("another directory"),
        "{said}"
    );
}

/// A flipped byte anywhere is damage; another length or magic is a
/// version this daemon does not know; values no volume has are damage.
#[test]
fn a_damaged_or_unknown_file_is_refused_by_reason() {
    let write = |bytes: &[u8]| {
        let disk = SimDisk::new(4);
        let mut file = disk.create(VOLUME_NAME).unwrap();
        file.write_at(0, bytes).unwrap();
        file.sync().unwrap();
        Volume::read(&disk)
    };
    let good = sample().encode();
    for at in 0..good.len() {
        let mut bytes = good.clone();
        bytes[at] ^= 0x10;
        let read = write(&bytes);
        if at < 8 {
            assert!(
                matches!(read, Err(VolumeError::Unknown { .. })),
                "byte {at}: {read:?}"
            );
        } else {
            assert_eq!(
                read,
                Err(VolumeError::Damaged("its checksum does not match")),
                "byte {at}"
            );
        }
    }
    let read = write(&good[..40]);
    assert!(
        matches!(read, Err(VolumeError::Unknown { len: 40, .. })),
        "{read:?}"
    );
    let mut longer = good.to_vec();
    longer.extend([0; 8]);
    assert!(matches!(
        write(&longer),
        Err(VolumeError::Unknown { len: 68, .. })
    ));
    let mut later = good;
    later[..8].copy_from_slice(b"SKYZVOL9");
    let said = write(&later).unwrap_err().to_string();
    assert!(
        said.contains("SKYZVOL9") && said.contains("newer daemon"),
        "{said}"
    );
    let odd = Volume {
        write_unit: 3000,
        ..sample()
    };
    assert!(matches!(write(&odd.encode()), Err(VolumeError::Damaged(_))));
    // A block size other than the contract's is not served in blocks
    // of 4096 bytes: the file is refused.
    for block_size in [512, 8192] {
        let other = Volume {
            block_size,
            ..sample()
        };
        assert_eq!(
            write(&other.encode()),
            Err(VolumeError::Damaged(
                "the block size is not the one this version has"
            )),
            "{block_size}"
        );
    }
}

/// A second create is refused and leaves the first; a file left under
/// the other name by a create that did not finish is replaced.
#[test]
fn a_second_create_is_refused_and_a_leftover_is_replaced() {
    let disk = SimDisk::new(5);
    let mut left = disk.create(VOLUME_NEW_NAME).unwrap();
    left.write_at(0, b"half a file").unwrap();
    drop(left);
    sample().create(&disk).unwrap();
    assert_eq!(Volume::read(&disk), Ok(sample()));
    let other = Volume {
        identity: [1; 16],
        ..sample()
    };
    let refused = other.create(&disk).unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(Volume::read(&disk), Ok(sample()));
}

/// The write unit of a new volume is the page or the file system's
/// block, whichever is larger, within what a volume can have.
#[test]
fn the_write_unit_is_the_larger_of_page_and_block() {
    let page = system_write_unit();
    assert!((MIN_WRITE_UNIT..=MAX_WRITE_UNIT).contains(&page));
    assert_eq!(write_unit_for(512), Some(page));
    assert_eq!(write_unit_for(65536), Some(65536));
    assert_eq!(write_unit_for(131_072), None);
    assert_eq!(write_unit_for(3000), None);
}

/// The page-size audit (M3.9's preparation): on a system of 16 or
/// 64 KiB pages a new volume's write unit is the page, or the file
/// system's block where that is larger; a block above 64 KiB has no
/// unit. Mutant: the page left out, 4 KiB put back.
fn units_on_large_pages(unit: impl Fn(u32, u64) -> Option<u32>) -> Result<(), String> {
    for (page, block, want) in [
        (16 << 10, 4096, Some(16 << 10)),
        (16 << 10, 512, Some(16 << 10)),
        (16 << 10, 65536, Some(65536)),
        (64 << 10, 4096, Some(64 << 10)),
        (64 << 10, 16 << 10, Some(64 << 10)),
        (64 << 10, 131_072, None),
        (4096, 4096, Some(4096)),
        // A page above what a volume can have is taken as its most.
        (1 << 20, 4096, Some(MAX_WRITE_UNIT)),
    ] {
        let got = unit(page, block);
        if got != want {
            return Err(format!("page {page}, block {block}: {got:?}, not {want:?}"));
        }
    }
    Ok(())
}

#[test]
fn the_write_unit_on_large_pages_is_the_page() {
    units_on_large_pages(unit_for).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(unit_for(crate::fs::page_size(), 512), write_unit_for(512));
    let said = units_on_large_pages(|_, block| unit_for(4096, block)).expect_err("caught");
    assert!(said.contains("page 16384, block 4096"), "{said}");
}
