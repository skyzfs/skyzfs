## Review of #223 (M3.4, the offline GUID tool and `skyzfs-nvlist`) at ff46580

**Verdict.** I found no defect in the tool that blocks the merge. The resolver, the one-leaf check, the build split and O_DIRECT hold as the description says. I tried each of them against the code, against libzpool 2.4.1, and with faults planted one at a time.

One finding in the codec needs the lead's decision (1 below). `read_labels` refuses about one recovery point in eight, every time for the same reason: the cut is taken between ZFS's even and odd label writes. I do not count it as blocking this pull request, because nothing calls `read_labels` yet and the refusal fails closed. It does block the agent's package from using `read_labels` as written. One latent use-after-free in the tool should be fixed (2). Everything else is a suggestion.

It is not ready to merge yet, for two reasons:

- **CI at the head is red.** One job failed: the agent rig's `rt`. Its one failed pin is in the agent's retain logic, which this pull request does not touch, and the evidence points to a race between the rig and the agent on the base (see "CI"). It still has to be rerun green, or ruled on by the lead.
- **CI at the head is not finished.** Several jobs are still running.

The trials and the kernel rig ran at 8275434, not at the head; the difference does not touch the tool or the codec (see "What I could not verify").

### Defects

**1. `read_labels` refuses every cut taken at a group that rewrote the labels' configuration. Needs the lead's decision. Not blocking here; blocking for the agent's package.**
`crates/skyzfs-nvlist/src/lib.rs:386-405` (the comparison at 392); its doc at 376-385.

- **The rule.** `read_labels` requires all four labels to hold the same list.
- **Why cuts fail it.** `vdev_config_sync` writes the even labels (L0, L2), then the uberblocks, then flushes, and only then writes the odd labels (L1, L3). Design §5.2 defines a cut as the barrier of the first flush after the uberblock write. So at every cut of a group whose configuration was dirty, L0 = L2 hold that group's configuration and L1 = L3 hold the previous one. This is not a race window, as the doc comment presents it. It is where the cut always falls for such a group.
- **Which groups.** Creation, every import and export, `zpool set comment`, `zpool reguid`, and an attach or a detach.
- **Measured.** I replayed each record in `tests/fixtures/pools` up to each of its cuts and called `read_labels` on the four label areas: **40 of the 324 cuts are refused**, each with `LabelsError { label: 1, why: Disagrees }`.

  | Record | Refused | Cuts (`n@group`) |
  |---|---|---|
  | autotrim | 2 of 40 | |
  | config | 9 of 26 | |
  | life | 5 of 26 | 1@4, 14@35, 15@37, 16@39, 26@67 |
  | multihost | 2 of 93 | |
  | rewind | 5 of 32 | |
  | rewindf | 5 of 29 | |
  | rewindsync | 5 of 32 | |
  | slog | 5 of 29 | 1@4, 6@19, 7@21, 8@23, 29@60 |
  | stray | 2 of 17 | |

  - **Which cuts these are.** Every record's first cut (group 4, the creation), its cut at each export (the last cut among them), and the cuts just after each import.
  - **What the refused cuts look like.** In all 40, L0 = L2 and L1 = L3 byte for byte, and the two pairs differ.
  - **ZFS opens them.** The fixtures' README records almost all of these cuts as opening as themselves, every one of slog's, config's and life's included. ZFS imports them: `vdev_label_read_config` takes the label with the highest `txg` it may.
- **Effect.**
  - The recovery point of a clean export, and those taken just after a node imports the pool, are published (§5.2) but cannot be restored through this codec.
  - It fails closed: nothing wrong is opened.
  - Refusing these cuts protects nothing. The tool's GUID change dirties the configuration, so its own sync rewrites all four labels, and the clone the kernel later imports has agreeing labels whichever pair the codec read.
- **Why the tests pass.** They read each record's final state only (`tests.rs:536` applies every write; the test at 598 reads once). That state comes after the odd labels of the last group were written, so the four labels agree there, though they disagree at the last cut.
- **A rule for the lead to consider.**
  - Accept the labels when L0 = L2 and L1 = L3, each checksum holding.
  - Take the pair with the higher `txg` not above the cut's group.
  - Refuse anything else: a pair that disagrees within itself, a missing label, or pairs that name different pools or different top-level vdevs.
  - Test it at every recorded cut.
  - Notes N4 says "agreement between the labels". Whether that means all four or each pair is the lead's reading to make.
- **How sure.** Certain of the count and the mechanism. What to do about it is a design call.

**2. `clone_path` points into a list that is freed right after the import. Low; should be fixed, not blocking.**
`contrib/skyzfs-reguid/skyzfs-reguid.c:753` sets `clone_path = one_leaf(tree)`, a pointer into `config`. Line 786 frees `config` (`fnvlist_free(config)`) as soon as `spa_import` returns. From then on, the wrapper's `strcmp(path, clone_path)` at 181 reads freed heap for any further `zfs_file_open`.

- **Not reached today.**
  - Under ASan, on a file-backed pool, every leaf open came before `import ok`.
  - A reopen of a leaf (the log removal's `vdev_reopen`) keeps its descriptor (`vdev_file_open` skips the open while `vdev_tsd` is set), so it does not call `zfs_file_open` again.
- **What would reach it.** Any later path that opens a leaf afresh. The comparison is then undefined behaviour: it either refuses (the pool faults and `run` fails) or passes to the real open, where the `fstat` check still guards the device's identity.
- **Fix.** `strdup` the path, or free `config` at the end of `run`.
- **How sure.** Certain of the dangling pointer; I found no path that dereferences it today.

### Suggestions (none blocks)

3. **Nothing exercises the wrapper's `fstat` refusal** (`skyzfs-reguid.c:186-193`).
   - Case I is refused by the `stat` pre-check (766-775) before `kernel_init`, so the check that answers stat/open races and swapped nodes is never seen to fire. By my reading of the trials, removing that check would change no row.
   - A trial could slow the leaf's open, for example with `strace -e inject=openat:delay_enter=...` on the path. While the open waits, it replaces the node with another device and expects `resolver refused ... not the device` and exit 1.

4. **The second import can pass without running** (`contrib/skyzfs-reguid/trials.sh:241-251`).
   - `again=0` is set whatever `config` or `run` returned. A second import that fails before it opens anything therefore counts as "opens 0".
   - Check `again.txt` for `import ok` (or for `lists ok`).
   - In run 47281971704's artifact, `again.txt` for G, P and M does show a full second import, so today's table stands.

5. **`run` has never met the device it will meet in production.**
   - skyzfsd's ublk devices have 4096-byte logical blocks (`logical_bs_shift` 12 in `crates/skyzfs-ublk-sys/src/queue.rs`). The trials and the kernel rig give the clone a loop device with 512-byte sectors.
   - The kernel rig (#224) also creates its pool without `-o ashift=12`, so ZFS picks ashift 9 for its 512-byte loops, against §6.2's `ashift=12`.
   - Under O_DIRECT a 4096-byte-logical device refuses I/O that a 512-byte one takes, and libzpool aborts on EINVAL. That is the failure the description already met in `create`.
   - Suggestions: `losetup -b 4096` for the clone in G, P and the rig, and `ashift=12` in the rig.
   - I could not test this here (no block devices).

6. **libzpool reads the environment.**
   - `ZFS_HOSTID` sets the hostid libzpool uses (otherwise `/proc/sys/kernel/spl/hostid`, then `/etc/hostid`; in the namespace neither exists, so it is 0).
   - `LIBZPOOL_PANIC_STOP` makes a panic send SIGSTOP to the whole process group before it aborts: that is the agent's group, unless the tool runs in a group of its own.
   - `ZFS_STACK_SIZE` sets the threads' stack size.
   - Whatever the agent's environment holds reaches the production build. A `clearenv()` at the top of `main` (or the agent running the tool with an empty environment, in a process group of its own) closes this.

7. **The tool is compiled with other flags than the library it reads into** (`contrib/skyzfs-reguid/build.sh:98`).
   - The tool gets `-DDEBUG -UNDEBUG -DZFS_DEBUG`; the libzpool it links was built with `-UDEBUG -DNDEBUG`. `run` reads `spa_t` and `vdev_t` fields directly.
   - The offsets it uses agree today. I compared `spa_root_vdev`, `spa_spares`, `spa_l2cache`, `sav_count`, `vdev_islog`, `vdev_path` and the others `run` touches.
   - But `sizeof(spa_t)` differs (20088 bytes against 19968), so a debug-only field ahead of one of them in a later release would shift it silently.
   - Building the tool with the tree's own flags removes the question.

8. **The trials build has `run` too.**
   - `main` (876) is outside `#ifdef SKYZFS_REGUID_TRIALS`, so `skyzfs-reguid-trials run` exists, with no resolver and with O_DIRECT cleared. The comment at 206-207 says "Only `create` and `create-mirror` open devices in this build". `trials.sh` never calls it.
   - Compiling `run` out of the trials build, and adding it to `build.sh`'s split check, would make the comment true.
   - Relatedly, `build.sh:121` calls `skyzfs-reguid` and `skyzfs-reguid-unguarded` "the builds the agent may run". Only the first is. The unguarded build is a negative control and sits beside it in the same directory.

9. **Smaller points.**
   - **Exit codes.** A malformed `MAJOR:MINOR` exits 1 with `identity failed Invalid argument` (737-739), where the header (89) gives 2 to a usage error.
   - **Messages.** A new GUID of 0, or one equal to the old, prints `config failed Invalid argument` (749-750), which does not say which. `resolver refused` is a third status word that the header's line grammar (`ok` or `failed`) does not list.
   - **The root's type.** `one_leaf` (230-256) does not check that the tree's own type is `root`. A tree that is itself a mirror fails later in the import (closed), but the check is cheap.
   - **Absolute paths.** `import_config` accepts a relative leaf path (`crates/skyzfs-nvlist/src/config.rs:29-31`). The C pre-check would `stat` it relative to the working directory, and `vdev_file_open` then refuses it (EINVAL), so it fails closed. Requiring an absolute path in the codec says so earlier.
   - **O_EXCL.** Worth trying in the wrapper for a block device. Kernel ZFS holds its leaves exclusively, so a clone node that is a leaf of an imported pool would be refused with EBUSY inside the tool. That adds depth to the agent's in-use check, provided libzpool never holds two opens of the leaf at once (on a file pool it did not).

### The author's four questions

1. **The resolver.**
   - *Which opens it covers.* Every leaf open in the production binary goes through `__wrap_zfs_file_open` (checked in the disassembly). The only opens that bypass it are `kernel_init`'s cache-file read (`spa_config_load`, inside the same object, which a link-time wrap does not reach) and the random devices, as the header says. The empty `spa_config_path` and the namespace guard those.
   - *Symlinks, `/dev/disk/by-*` names, `..`, races.* The identity check is `fstat` on the descriptor actually opened, compared on `S_ISBLK` and `st_rdev`. So none of these can bring in another device, and `O_NOFOLLOW` adds nothing.
   - *Regular files and directories.* A regular file or a directory is refused at the pre-check, before `kernel_init`.
   - *Auxiliary devices.* Log, cache and spare paths taken from the MOS are refused by name, before they are opened. Holes and `missing` vdevs are never opened.
   - *A second call.* There is one `run` per process; the shared state is `clone_path`, for which see 2.
   - *Order.* A mismatch is refused before any write. The pre-check comes before `kernel_init`, and the wrapper refuses before libzpool has read a label.
2. **The one-leaf check and `lists ok`.**
   - *When.* `one_leaf` runs before `kernel_init` and `spa_import`.
   - *What it admits.* Exactly one `disk` or `file` vdev with a path and no children, directly under the root; every other top-level vdev must be `missing` or a hole.
   - *What it refuses.* A second leaf (case L), a mirror or raidz, and a leaf with no type or no path.
   - *Other layouts.* Special, dedup and several data vdevs pass the check as `missing`. They then fail the import closed, because their MOS paths are refused by the resolver.
   - *What `lists ok` asserts.* It is printed after `spa_change_guid` and `txg_wait_synced` and before the export. It reads three things back from the MOS: the `spares` and `l2cache` objects, and the number of top-level vdevs in the MOS configuration that are logs and not holes. It asserts that all three are zero. The export that follows does not change them.
3. **The build split.**
   - `skyzfs-reguid` and `skyzfs-reguid-unguarded` contain none of the trials functions (checked with `nm`).
   - `build.sh`'s check works. I planted a `golden` subcommand in the production build that returns 0, and `build.sh` failed with exit 1: `skyzfs-reguid takes 'golden' (status 0): only run belongs in it`. On the clean build it passes.
   - What leaks the other way is in 8, and the environment in 6.
4. **O_DIRECT.**
   - Only `#ifdef SKYZFS_REGUID_TRIALS` touches the descriptor's flags.
   - In the production build, `zfs_file_open` adds O_DIRECT for any block device, a node bind-mounted into the namespace included.
   - `zfs_file_pread` and `zfs_file_pwrite` abort on EINVAL, and nothing retries or falls back.
   - So `run` keeps O_DIRECT end to end. The gap is the device it has been tried on (5).

### Also checked

- **The rewrite, crash safety, and a pool in use.**
  - *The rewrite.* The tool writes only through libzpool's own syncs (`spa_vdev_remove`, `spa_change_guid`, `txg_wait_synced`, `spa_export`), so a crash mid-run leaves the clone in a state ZFS can open at its last group.
  - *Refusals after the import.* Except for the checkpoint refusal, which exports, these return 1 with the clone imported and partly changed. The description has the agent load the clone only on `lists ok`. Its package must also treat a clone on any other outcome as spoiled and never run the tool on it again; that is required, not optional.
  - *A pool still in use.* By design the tool makes no in-use check (the agent's package), beyond the device-number match. The checkpoint is checked only after the import.
- **The codec.**
  - *Strict decoding.* Decoding checks the encode and decode sizes, padding, NUL bytes and UTF-8 in names and strings, duplicate names, and a depth of 20. It bounds pre-allocation by what remains of the input, so a huge count is refused before anything is allocated. A truncated or nested stream fails with an error, never a panic. There is no `unwrap` outside the tests.
  - *Planted faults.* I planted six, one at a time; every one failed the crate's tests:
    - a NUL accepted;
    - the decode size not checked;
    - no pre-allocation bound (the test binary aborts on the allocation);
    - labels compared by `pool_guid` only;
    - the tree's GUID not checked;
    - byte order 2 accepted.
  - *Goldens and libnvpair.* Both goldens regenerate byte for byte from `tests/fixtures/pools/slog` with the trials build. The ignored `libnvpair_reads_and_repacks_what_the_codec_writes` passes against libnvpair 2.4.1.
  - *Text.* A string that is not UTF-8 is refused, which is conservative and fails closed.
- **The workspace.** In a clean worktree at the head:
  - `cargo fmt --check` is clean.
  - `cargo clippy -p skyzfs-nvlist --all-targets -D warnings` is clean.
  - `cargo test -p skyzfs-nvlist`: 32 passed, 1 ignored.
  - The workspace-wide lint, test and `unit-arm64` of `skyzfs-ci` at the head passed (run 47287900138).

### What I could not verify

- **Anything with a block device.** This container has no loop, ublk or ZFS module. I ran the tool on file-backed pools only. For that run, `is_clone` was patched to compare the inode, and an ASan build was used for 2.
- **Kernel, loop and arm64 behaviour.** I know it only from the logs and artifacts of the trials run 47281971704 and the kernel rig run 47281975636, both at 8275434. Every row there is as the description's table says.
- **The trials and rig at the head.** Neither workflow is on the base: they come with #224. So neither ran at ff46580. The head differs from 8275434 only by the merge of #222, which touches `tests/kernel/cut-record.sh` and `tests/kernel/test_cut_record.sh` and not the tool or the codec, so those runs stand for this code.
- **ZED.** Its reaction to the copied `devid` and `phys_path` (N8) is untested, as the description says.

### CI at the head (ff46580, checked at 07:43 UTC)

- **Failed: the agent rig's `the agent through skyzfsd, rt, ubuntu-26.04`** ([job](https://github.com/skyzfs/skyzfs/actions/runs/47287916567/job/144889062716), exit 1).
  - *The failure.* Every line is ok or CAUGHT but one: `pin_A-old_left: FAILED: the record had skz-20261204T073446Z given up why=- left=-`. The case's `given-up.txt` in the artifact shows the record still at `phase=abandoning`.
  - *The race.* I placed the stamps on one clock: the case's trace (`trace.tsv`) has its own clock, and two `begun_ms` anchors agree on the offset to wall time within about 1 ms. On that clock, the rig saw the line `abandoned skz-20261204T073446Z too-old` 6 ms after the agent's `abandon before` point and about 135 ms before its `abandon after`. So the line was out before the record held the `abandoned` entry. The rig reads the record "once its line is out" (`ret_aold` in `tests/kernel/agent-record.sh`), so its dump caught the step half done.
  - *Not this pull request.* This pull request changes no agent code; the rig ran only because `Cargo.toml` and `Cargo.lock` changed. `rt` passed on the other runs today that completed it (runs 47282046932, 47273617940, 47273537523 and 47269169782).
  - *What it needs.* I read it as a race on the base, in the agent's order of output and record or in the rig's premise. It is for the testing session and the lead, not a verdict on this pull request. The job still needs a rerun (or the lead's ruling) before this can merge.
- **Completed green.** Everything else completed so far, among them:
  - `skyzfs-ci` (lint, test, unit-arm64);
  - `e2e-tier-a`;
  - the control, cache, cut, publish, restore and node B rigs;
  - the agent rig's a1, a2, b, bd, d, f, fz and r;
  - shellcheck, chart-lint, s3-backends and the k3s smokes.
- **Still running.**
  - `coverage`;
  - `ci.yml`'s `test` and `unit-arm64`;
  - the daemon rig (`ubuntu-24.04, daemon`, `ubuntu-26.04, daemon`, `ubuntu-26.04-arm, daemon`);
  - the agent rig's `k`.
- **Base and merge.** The base has moved to 15300fd. The pull request still merges cleanly (`mergeable_state` unstable).

Nothing in this pull request blocks its merge on my side. It can merge once `rt` is green on a rerun (or the lead rules on it) and the running jobs finish green. Finding 1 should reach the lead before the agent's package starts on `read_labels`.

---
_Generated by [Claude Code](https://claude.ai/code)_
