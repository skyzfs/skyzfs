## Work package

**M3.1a: the present map of a `cache` volume, in the store.** A `cache` volume holds locally only the blocks it has written or fetched; the rest are the base's, in object storage. This package adds the map that says which blocks are present, the store's use of it (reads of absent blocks wait for a fetch; writes make blocks present), and the cut and upload paths taking the map instead of the image's holes. The fetch from object storage itself is M3.1b; here it is a trait with a fake.

Design: `docs/skyzfs-design.md` §5.1 (`cache` policy) and the M3 notes N1 (the present map) and N2 (holes), with the amendments of 19ded8d and dcf7a2b.

**Commits.** This branch is built on #195 (M3.3), which has not merged yet, and merges its head `83d8c34`, so #195's commits are in this pull request's history. This package's own commits are `c02f07a` (the map, pure, with its model test) and `aba3542` (the map in the store); the last commit merges #195's head. **To review only this package, diff `83d8c34..HEAD`.** Once #195 merges, the diff against `zfs-topology` shows only this package. The read of the control channel (#195's `read_volume`) keeps #195's checks, a failed volume and an overlapping write, and then goes through the fetch.

## What was done

Against the acceptance criteria:

1. **A read of a range that is not present waits for the fetch, then reads locally.** A read with an absent block waits in a lane of its own (`Cache::reads` in `inplace/cache.rs`), so nothing received after it waits for object storage. The store begins one fetch per absent run that no fetch under way covers. When a fetch ends its blocks are *filled* (written into the image where still absent, then marked present) and the read runs from the image. A fetch that ends with an error fails the reads that wait for it, not the volume. The daemon's channel read (`read_volume`, from #195) goes through the same fetch.
2. **A write makes its range present.** A write or write-zeroes marks its absent blocks after its data write has returned and before its completion. The map's pages are written then (direct I/O, not synced). A flush's image sync takes the tentative bits as they are when it begins, makes them firm when it has ended, then writes and syncs the map before the flush completes (N1's order). N1's rule for a partial unit does not arise: the store's writes are block-aligned (see below).
3. **The cut and upload paths take the map instead of holes (N2).** A cut-state begin on a `cache` volume takes the present runs as changed and records no holes. The copies refuse to read an absent block from the image. A ring of the cut state that holds an absent block is not read at the start (see below).
4. **A power cut at each step on the simulated disk, and mutants on the order.**
   - `present/model.rs`: a model test of the map alone. Random programs run on a file that a power cut can leave as a volatile cache allows. After a death of the daemon and after power cuts at every step, the start finds what R9 and R10 ask.
   - `tests/cache.rs`: the store on the simulated disk. Random programs (writes, write-zeroes, reads, flushes, held fetches, kills) end four ways: a death, a power cut, a failed write, a failed sync. The checks are what was acknowledged and what a flush promised. The conformance suite passes on a `cache` volume with every block absent at creation: three harnesses, on the threads and on the caller's thread, holding cuts and not.
   - Twelve mutants, each failing a test:

| Mutant | Caught by |
|---|---|
| `PRESENT_TORN_TRUSTED` (a copy whose checksum fails is read) | `present/tests.rs`, model test |
| `PRESENT_BOOT_UNRECORDED` (the take-up does not write the boot) | `present/tests.rs`, model test |
| `PRESENT_TENTATIVE_TRUSTED` (tentative marks trusted after a reboot) | `present/tests.rs`, model test, cache test |
| `PRESENT_MARK_UNWRITTEN` (a mark's page not written) | `present/tests.rs`, model test, cache test |
| `PRESENT_FIRM_UNSNAPPED` (the sync firms bits set after its begin) | `present/tests.rs`, model test |
| `PRESENT_TWO_COPIES` (two copies of a page, as N1 first said) | `present/tests.rs`, model test |
| `CACHE_MARK_BEFORE_WRITE` (mark, then data write) | `a_death_between_the_write_and_its_mark_leaves_the_block_absent` |
| `CACHE_FIRM_BEFORE_SYNC` (firm at the sync's begin) | cache test |
| `CACHE_FILL_OVER_PRESENT` (a fill goes over a written block) | cache test, fill test |
| `CACHE_READ_ABSENT_FROM_IMAGE` (absent blocks read from the image) | read test, ring test |
| `CACHE_CUT_READS_ABSENT` (a cut counts holes and reads absent blocks) | `a_cut_of_a_cache_volume_holds_no_absent_block` |
| `CACHE_ACKNOWLEDGED_TRUSTED` (an acknowledged failure trusts its boot's tentative marks) | cache test (failed-sync ending) |

**Also in this package:**
- **The map's file.** It has three copies of each page, as the lead ruled; N1 said two and the note is amended. A header names the boot that wrote it and the base's commit. Its capacity is one slot per chunk of the volume, which is temporary until M3.8.
- **The start.** An unreadable map refuses the start. The marks are taken up in this boot before the start's sync: tentative marks from another boot are dropped and their blocks deallocated where the file system can.
- **The volume file.** `create_cache` writes version 2 of the volume file (`SKYZVOL2`, with the policy). A `complete` volume is still written as version 1. An older daemon refuses a `cache` volume rather than serving its holes as zeros.
- **The daemon** refuses a `cache` volume (`StartError::Present`) until M3.1b gives it a fetch.

## How it was verified

Locally, on the current stable toolchain (`rustup update stable`):

Gates on `a88d0b6`:
- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean, plain and with each of `skyzfsd/test-hooks,skyzfs-local/test-hooks`, `skyzfs-ublk-sys/control-test-program` and `skyzfs-agent-cli/test-hooks`.
- `cargo test --workspace`:
  - plain: 2231 passed, 0 failed, 16 ignored;
  - with `skyzfsd/test-hooks,skyzfs-local/test-hooks`: 2290 passed, 0 failed, 16 ignored;
  - with `skyzfs-ublk-sys/control-test-program`: 2255 passed, 0 failed, 18 ignored;
  - with `skyzfs-agent-cli/test-hooks`: 2231 passed, 0 failed, 16 ignored.
- `cargo doc -D warnings`: clean, plain and with each feature.

CI runs on this pull request; the description is updated with the links once they end. No kernel rig drives a `cache` volume yet, since the daemon refuses one until M3.1b.

## Not done, and open questions

**Conservative readings** where N1/N2 are silent. Each is marked in the code's documentation:
1. **The fill is made on the store's queue thread**, by direct I/O, one fetch's blocks at a time. N1 allows a job of the I/O threads. This is simpler and no less ordered, and acceptable with the fake only (the lead's ruling). **M3.1b must take the fill off the queue thread:** a fetch from object storage of even 10 ms would stall every read and write behind it. The lead makes this an acceptance item of M3.1b.
2. **A start that acknowledges a failure takes the marks up as in another boot**, even in the same boot. A failed sync may drop unsynced pages, as kernels do and the simulated disk does. The tentative marks of that boot may then name blocks whose data is gone. The conformance suite found this (a block read back torn after write, failed log, flush, reopen). `CACHE_ACKNOWLEDGED_TRUSTED` pins it.
3. **A deallocation error at the take-up refuses the start.**
4. **A full table fails the volume.** This cannot happen before M3.8, since the table has a slot per chunk; N3's hold-and-retry is M3.8's.
5. **Reads waiting in the fetch lane are dropped at the store's drop**, as requests on the threads are at a kill.
6. **A partial unit cannot occur.** Writes are block-aligned (4 KiB), so N1's rule for one is not exercised.
7. **A ring of the cut state with an absent block is not read at the start.** It stays "unknown" (`rings_unread`, with the reason) rather than being fetched there.

**Deferred:**
- B4 is deferred, likely to M3.2.
- Off Linux, `cache` is unsupported until a deallocate exists there (the lead's ruling).

**For the reviewer:** the order in `InPlace::write`/`marked` and in `settle`/`settle_cache` (a wait on a flush now also waits for the map's sync that the image's sync began). Also the take-up in `cache.rs`.


---
_Generated by [Claude Code](https://claude.ai/code)_
