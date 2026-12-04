# Design review: design §5.4 and the N4 ruling after the vets (fe5853e3)

**Subject.** `docs/skyzfs-design.md` §5.4 at fe5853e3: lines 381 and 382, rewritten. I also read the new paragraph "N4: ruling after the design vet of 691761ab and 7a131d17" at the end of `docs/skyzfs-m3-notes.md`.

- I read the text once, against the OpenZFS 2.4.1 source I read for the earlier vets and against the spike at 30ff635. I ran nothing.
- The numbers N1-N8 refer to the comment on 7a131d17, and "2" and "3" to the findings of the comment on 691761ab.
- Only what is new is here.

**Verdict.** No finding blocks. The device-number identity closes the earlier blocker, and dropping the log leaf leaves no gap for logs. One item should be settled before case I is written (item 1 below); without it, the identity check could pass untested or test nothing. The rest is wording and stale notes.

## Not blocking

### 1. Case I cannot test the production check on files, and "device number of a file" can be read two ways

**Two readings.** The text says "the tool refuses a file whose device number is not the one it was given".

- For a block device, the identity is `st_rdev`. This project uses "device number" in that sense: `crates/skyzfs-agent/src/zfs.rs` 12-14 says "its device number, `st_rdev`".
- `st_dev` is a file's "device number" in the POSIX sense. For the clone's node it is the device of the namespace's tmpfs, the same for every node there. A check on `st_dev` would pass any node.

**What files can show.**

- Every regular file has `st_rdev` 0. So a case on files cannot tell the right clone from a wrong one through `st_rdev`.
- If the tool learns a fallback for regular files (`st_dev` and `st_ino`), case I tests that fallback and not the production path.

**"Before `spa_import`".** The ruling's case I must be refused "before `spa_import`". A check in the `zfs_file_open` wrapper fires inside `spa_import`, at the first open in `spa_load`. "Before" means a separate check in the tool, before it calls `spa_import`.

**Change.**

- Word the rule as: "a file that is not a block device, or whose `st_rdev` is not the number it was given, is refused".
- The tool checks this once before `spa_import`, with a clear refusal line. Its wrapper checks it again at every open.
- Run case I, and case P, on loop devices. The clone is one loop device; the "wrong node" is a second loop device holding a copy of the same pool. `trials.sh` already runs as root on the GitHub runners. Loop devices do not exist in cloud containers, so case I runs in CI only.
- Case I passes when two things hold:
  - the refusal line names the identity check;
  - no system call opens the wrong device read-write.

### 2. What the wrapper's `fstat` covers in 2.4.1 (answer to the lead's question 1)

**Covered: every leaf open libzpool makes.**

- In userland every leaf, disk or file, is opened through `vdev_file_open`, which calls `zfs_file_open` (`vdev_file.c` 154 and 343). `vn_openat` no longer exists in 2.4.1.
- A reopen keeps the first open's descriptor: `vdev_file_open` skips the open when `vdev_tsd` is set. Each new open goes through the wrapper again.
- Labels, data, flushes and trims all use that descriptor through the vdev's I/O. No `zio_*` code opens a file by itself.
- Cache and spare devices are opened through `vdev_open` like any other leaf, so they reach the wrapper. The allow-list then refuses them, because their MOS paths are not the clone's.

**Not covered.** None of these opens a leaf.

- **`kernel.c`'s own reads.** `spa_config_load` reads the cache files at 875-877, and the random devices are opened with `open(2)` at 781-782. These calls are inside the translation unit that defines `zfs_file_open`, so `--wrap` does not see them. Only the namespace covers them.
- **The cache-file writes in `spa_config.c`.** These are in another translation unit, so they reach the wrapper, which refuses them now. `zfs_file_unlink` and `zfs_file_rename` are not wrapped; they get the empty `spa_config_path`.
- **The tool's own label read.** The spike's `config` subcommand uses `open(2)` and `zpool_read_label` (lines 274-276) and is outside the wrapper. §5.4 has the agent read labels through the daemon. So the production tool should not keep that subcommand, or should check it the same way.
- **`zpool_find_import` and the libzfs label reads.** The tool calls neither, and `build.sh` does not link libzfs.

**Mechanics.** The wrapper needs the descriptor: `f_fd` of the userland `zfs_file_t`. That layout is fixed by the pinned release, like `spa_aux_vdev_t`. A `stat` of the path just before the real open does the same job inside the namespace.

### 3. Logs with no leaf (answer to the lead's question 2)

**What the tool does with a log.** This is sound.

- The configuration has the clone's leaf and `missing` at the other ids. `vdev_copy_path_relaxed` finds no given leaf with the log's GUID, so the log keeps its MOS path.
- The open of that path reaches the wrapper and is refused. Inside the namespace the path does not exist either.
- The log is `CANT_OPEN`. With `ZFS_IMPORT_MISSING_LOG`, `spa_check_for_missing_logs` drops the ZIL and lets the import go on.
- The tool then removes the log. This is case G.
- The original's log is never opened, so nothing can rewrite its labels. In case A the removal rewrote all four labels only because the log was open.

**Mirrored or replacing logs.** These take the same path. Every leaf is refused, the top vdev is `CANT_OPEN`, and `spa_vdev_remove` takes the `is_log` top vdev. I read this in the source; nothing tested it. Case M covers a mirror. A `replacing` vdev under a log exists only while a resilver runs, and the premise refuses that.

**Two small additions.**

- **The tool reports the log count too, after the last sync.** The agent loads the clone in the kernel only when the logs, cache devices and spares all number zero.
  - Without a log leaf, a tool that failed to remove the log leaves the log in the MOS. The kernel import would then open the original's log by its MOS path, as it would open a cache device (finding 1 of 691761ab).
  - That import fails without `-m`, because the label's pool GUID is not the clone's. But the open has already happened.
- **Keep the clone's path in the namespace a fixed name that no host path can have**, as the spike's `/dev/clone` is.
  - A MOS path that happened to equal the clone's path would pass both the allow-list and `fstat`.
  - The label's GUID check would then reject it as a log. Even so, the case is better kept impossible.

### 4. Wording in line 382

- **"Each sufficient alone"** is true for the original's devices, which are reached only by leaf opens. It is not true for "can open the clone and nothing else": the resolver does not cover libzpool's own reads, as the next sentence says. Say "each alone keeps every device but the clone closed", and leave libzpool's own reads to the namespace.
- **"It stats a cache file at start."** `spa_config_load` reads `/boot/zfs/zpool.cache` when it exists, not only stats it. The pools it names are added to the tool's own pool list and never opened.
- **"[...] guards a single-leaf log, but not a mirrored one."** A configuration that names the mirror's whole subtree would guard it (finding 2). The notes' ruling says exactly that ("would have needed each log's whole subtree"). Say "guards a log only if it names every leaf of it, which the agent would have to record at the cut".

### 5. "Deleted before anything on the host can scan, at the agent's start"

The two halves of that sentence may not hold together.

- The original's data device is a daemon volume. So at boot the daemon has to start before ZFS's import services.
- If the daemon serves every volume at its start, a clone left by a failed session is a block device while those services run. The agent starts later.
- That clone still has `tank`'s pool GUID and leaf GUID. Which device a scan would choose for that leaf I did not check (N4, N5).

**Change.** Either the daemon does not serve, at its start, a volume whose restore did not finish, or the deletion is ordered before ZFS's import services. I did not check what the daemon serves at start.

### 6. The agent's check "not a leaf of any imported pool"

- This is the only identity check that does not rest on the daemon's report. It would catch the dangerous case (V1, imported) even if the daemon named the wrong volume.
- The agent can only build it the way the premise does: `zpool status -P` for every pool, then `stat` of each leaf's path. A leaf whose path does not stat has no known number (`cli.rs` 1328-1341).
- Say that the agent refuses, rather than skips the leaf, when any leaf of an imported pool has no known device number.

### 7. Stale statements in the N4 notes

The ruling paragraph supersedes these, but the N4 body that the coding session works from still says:

- "the publish manifest should record the pool's leaf GUIDs ([...] a new version)" and "The design's 'both are required' stands";
- "What the tool does": "removes the log device and any cache or spare";
- "Touches": "`manifest.rs` (leaf GUIDs)";
- the second results: "The manifest's new version therefore records [...] each *log* device", and under "Open": "the manifest version".

The codec's reason, "§5.4's first rule is that ZFS is never given a configuration the agent did not write", names a rule that §5.4 no longer has. The codec is still needed for the kernel import ("Labels are read through the daemon").

A line at the head of N4 that points to the ruling would do.

## Checked and found consistent

- Line 381 ("empties the clone's cache and spare lists") and "`-f`, and no `-m`" agree with the tool as ruled.
- With the aux lists emptied and the log removed, the kernel import has nothing of the original's to find, provided the agent gates on the counts (item 3).
- Leaving `zfeature_checks_disable` out, and refusing an unknown active feature, closes N6.
- Case G as the gate for a pin change and for arm64 (N7) is the right case, now that the allow-list holds the clone's path alone.

---
_Generated by [Claude Code](https://claude.ai/code)_
