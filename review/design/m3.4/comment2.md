# Design review: design §5.4, the tool's resolver, cache and spare devices, and the cache file (7a131d17)

**Subject.** `docs/skyzfs-design.md` §5.4 at 7a131d17, the tip of `zfs-topology` when read. I read the bullet at line 382 together with 381 and 384, and with "N4: the M3.4 spike's second results" in `docs/skyzfs-m3-notes.md` (568).

- **Evidence.** The spike on `skyzfs-coding-m3.4` at 30ff635: `contrib/skyzfs-reguid/skyzfs-reguid.c`, `build.sh` and `trials.sh`. I read it and did not run it.
- **OpenZFS.** Everything else is checked against the 2.4.1 source, and line numbers are 2.4.1's.
- **Finding numbers.** Findings 1-3 and S1-S6 named "of 691761ab" are those in the comment on 691761ab.

**Verdict.** The second guard is sound for every path it refuses, and emptying the cache and spare lists closes finding 1 of 691761ab. The rule is still not complete. Both means of the second guard decide which paths can be opened, and nothing checks that the one path they allow leads to the clone.

One finding blocks:

1. **Before the GUID changes, ZFS cannot tell the clone from the original's data device.** If the node at the clone's path is the source volume's device, the tool imports the live original read-write and changes it, and nothing in the session can tell.

**Findings of 691761ab at the tip.**

| Finding | Status |
|---|---|
| 1 | Resolved. Its residuals are N3 below. |
| 2, 3 | Still apply to the text. No longer block. |
| S1, S3-S6 | Still apply. |
| S2 | Superseded by the resolver. N1 takes its place. |

**The lead's questions in short.**

| Question | Answer |
|---|---|
| Is the second guard sound? | Yes, for what it refuses. |
| Is it complete? | No. See finding 1. |
| Do empty cache and spare lists break later imports of the lineage? | No. See N4. |
| Does the resolver resolve a leaf path deterministically? | The match is an exact string compare. What the path leads to is up to the namespace. See finding 1 and N1. |
| Does "no cache file" prevent auto-discovery? | It is enough for the tool. Discovery happens outside it. See N5. |
| What does a log device missing from the manifest do? | With the resolver, no harm. See N2. |
| What does each trial show? | See the table near the end. |

## Blocking

### 1. Only the clone's path identifies it (line 382)

**The rule.** "the session can open only the clone, by two independent means":

- the resolver "refuses every path that is not a leaf path of its configuration";
- the namespace holds "the clone's device node".

Both decide which paths can be opened. Neither checks what the allowed path is.

**Why this matters.**

- **The clone and the original look the same to ZFS.** The clone is a copy of the original's data device. Until the GUID changes, its labels carry the original's pool GUID, leaf GUID and pool name. The tool's "expected pool GUID" argument matches the original as well.
- **Nothing in the tool's import path refuses a pool that is imported elsewhere.** The tool calls `spa_import` directly.
  - The premise requires `multihost=off`. The uberblock then carries no MMP delay, and the activity check is skipped (`spa_activity_check_required`, `spa.c` 3821 ff.).
  - `spa_verify_host` runs only for `SPA_LOAD_OPEN` (4936).
  - The "pool may be in use" check belongs to libzfs's `zpool_import`, which the tool does not use.
- **The import is writable.** Whatever node the namespace holds as the clone is imported read-write. Its log is removed, its GUID is changed, and its labels and uberblocks are rewritten.

**Failing scenario.**

1. Node A holds `tank` on V1 (`/dev/ublkb3`), imported and writing.
2. A restore clones V2 from a cut, and the daemon serves it as `/dev/ublkb5`.
3. The agent places the wrong node at `/dev/clone`: V1's. Possible causes:
   - a fault in its lookup;
   - a ublk id reused after a failed attempt's clone was deleted (N5 of the notes leaves a failed clone to be deleted, which frees its id);
   - a path kept from an earlier attempt.
4. The resolver allows `/dev/clone`, since it is the configuration's leaf path, and the namespace holds it. libzpool loads `tank`'s current state from V1. `ZFS_IMPORT_MISSING_LOG` lets the import go on without `tank`'s log. The tool removes the log from the configuration, changes the GUID and exports.
5. The kernel's `tank` and the tool have written one pool's labels, uberblocks and MOS at the same time. What `tank` is afterwards cannot be predicted: labels with a GUID that is not `tank`'s and a MOS that does not name its log are the likely start. The tool's report reads as a success.

**Why the M3 test does not catch it.** The trials, and the planned kernel step, place the right node. A wrong node would be a fault in agent code that does not exist yet, and the design names no check that would refuse it.

**How sure.** I am highly confident that the tool's import makes no in-use check; I read it in the source. How likely a wrong node is depends on agent code not yet written. The cost is the original pool, on the node that holds it.

**Change.** This is cheap, since the premise already identifies the source leaf by `st_rdev` against the daemon's `/dev/ublkbN` (`crates/skyzfs-agent/src/zfs.rs` 12-14).

- The agent makes the node from V2's device number as the daemon reports it, not from a name.
- The daemon holds V2 for the whole session, so its id cannot be reused.
- The agent refuses a node whose `st_rdev` is a leaf of any imported pool.
- The tool takes the expected device number as an argument. Its `zfs_file_open` wrapper checks the opened file with `fstat` and refuses on any difference.
- A weaker extra check, optional: the tool also takes the cut's txg and refuses when the best uberblock is later. An idle original can sit at the cut's txg, so this cannot replace the device check.
- The trials get a negative control: the configuration names a file that is not the expected device. The tool must refuse before `spa_import`, and nothing may be touched.

## Not blocking

### N1. The allow-list holds every leaf path, the log's placeholder path included

`allow_leaves` adds every leaf that has a path, and skips only `missing` and `hole`. So the log leaf's "path that cannot resolve" is allowed, and only the namespace keeps it from opening something.

- In G and R the configuration had no log leaf.
- The production form, a log leaf with the resolver and the namespace, is not among the cases.

**Change.** Allow the clone's path alone. It is the only leaf the tool should open. Then nothing ever opens the log leaf's path, and the placeholder convention (S2 of 691761ab) stops mattering. Add the production form as a trial case.

### N2. The first guard is now redundant with the resolver: the lead should decide whether to keep it

**What the trials show.** G (placeholders, resolver, host) and R give the same result as C: nothing of the original was opened. With the resolver, a configuration without the log leaf is as safe as one with it. The log leaf has one use left: it covers a log open that the link-time wrap does not see (N7).

**Two options for the lead.**

- **(a) Drop it.** Drop the manifest version and the log leaf. State the second guard as two independent means, each sufficient alone: G shows the resolver alone, N the namespace alone.
- **(b) Keep it as a third layer.** Then findings 2 and 3 of 691761ab apply to the record before the codec is written: each log's subtree, `hole_array`, `is_log`, the id as a position, and the sum check against staleness. A v2 that cannot describe a mirrored log means a v3 later.

**The text needs these fixes in either case.**

- The bullet's first sentence still lists "(log, cache, spare)", although the next sentences say cache and spare cannot be guarded that way.
- "Two things prevent it, and both are required" is now false three times: for cache and spare, for no manifest, and for a log the record cannot describe.

**What a log device missing from the manifest does.**

- **With the resolver:** no more than a placeholder. Its MOS path is refused, the log is missing, `ZFS_IMPORT_MISSING_LOG` lets the import go on, and the tool removes the log.
- **Without the resolver:** case A.

**Is the GUID and the type enough?**

- **A single-leaf log:** yes (case C).
- **A mirror, or a `replacing` under a log:** no. These need the subtree (finding 2 of 691761ab).
- **Special and dedup vdevs:** the premise refuses them (`zfs.rs` 186).
- **raidz and draid:** `zpool` makes no raidz or draid log (`zpool_vdev.c` 1598-1605), and the premise refuses them in the data class.

### N3. What is left of finding 1 of 691761ab

**"Removes" should read "empties".**

- Line 381 still says the session "removes the log device from the pool, and any cache or spare device the pool names". N4's "What the tool does" (387-392) says the same.
- The session removes nothing. After the drop in `spa_import` (7411-7422) the lists in memory are empty.
- The spike's `remove_aux` loops while `sav_count > 0`, so it never runs.
- Both texts should say that the tool empties the clone's cache and spare lists.

**The tool relies on a private structure.** `empty_aux_list` reaches into `spa_aux_vdev_t`, from a private header, and sets `sav_sync`. It works: `spa_sync_aux_dev` writes an empty list (10116-10119).

The alternative from 691761ab's finding 1 needs no private structure:

- Give the configuration's vdev tree empty `spares` and `l2cache` arrays.
- The override in `spa_import` (7443-7477) installs them, loads no device (`spa_load_spares` returns at zero, 2482) and sets `sav_sync`.
- `spa_import` does not call `spa_validate_aux`, which would refuse an empty array (6862).
- I read this path and did not run it.

**Verify, and report.**

- Before it exports, the tool reports the number of entries the MOS lists hold after the last sync. One more guarded import in the same process would do.
- The agent makes no kernel call that loads the clone unless both numbers are zero. A tryimport counts: a kernel tryimport of a clone whose lists were not emptied would open the original's cache and spare too.
- The trials' `second_import_opens` is this check in userland. The production path needs its own.

### N4. Empty cache and spare lists and the lineage (answer)

**What the emptying changes.** Two MOS objects, the packed `spares` and `l2cache` lists, in the same transaction groups as the log removal and the GUID change.

It does not change:

- the pool GUID or any vdev GUID;
- `ub_guid_sum`, because cache and spare devices are not in the root tree whose sum it is;
- any label beyond what the GUID change writes anyway. `empty_aux_list` does not set `sav_label_sync`, and with no devices there is no cache or spare label to write.

**Later imports of the clone.** They are unaffected, and the trials' second import is one of them, in userland. A kernel tryimport finds empty lists and adds nothing to the configuration (`spa_add_spares` adds only when the list is not empty, 6598).

**Later cuts of the clone, once it is taken into use and published.** The clone passes the premise: one data leaf, no cache or spare, and a hole at the log's id. A removed log leaves a hole and no indirect vdev, so `zpool status` shows no `remove:` line. I took that from the source and did not run it. A restore of such a cut must give `hole_array` (S3 of 691761ab).

**The source's lineage.** Once finding 1 is fixed, the tool never writes V1. Later cuts and snapshots of the original are not affected.

**A clone left by a failed session.** If the session failed before the GUID change was synced, the clone still carries the original's pool GUID and leaf GUID. Until it is deleted, a scan import would see two devices with `tank`'s leaf GUID. I did not check which one it picks. The deletion (the notes' N5) should come before anything on the host can scan, at the agent's start and before the host's import services after a reboot.

### N5. "No cache file", and discovery at import

**For the tool, the rule is right and needed.**

- With an empty `spa_config_path`, no open, write or unlink reaches `/etc/zfs/zpool.cache`.
- The altroot and `cachefile=none` keep the new pool out of every cache list.
- The spike found that without this, the host's cache file was truncated or removed.

**"Before any stat or open" overstates what the resolver does.**

- `spa_config_load` reads `spa_config_path` and then `/boot/zfs/zpool.cache` (`kernel.c` 875-877). It sits in the same translation unit as `zfs_file_open` (1178), so the linker's wrap does not see it.
- `/dev/random` and `/dev/urandom` are opened with `open(2)` (781-782).
- The notes (568) and the spike's own comment say this. The design should say it too: the resolver covers leaf opens, and the namespace covers libzpool's own file reads.

**Discovery inside the tool.** There is none. The tool never scans, and `spa_import` takes only the given configuration. A cache file read at `kernel_init` would only add names to the tool's own pool list (`spa_add`), and those are never opened. "No cache file" is enough there.

**Outside the tool**, on the same path but not this rule's:

- The kernel import with `-R` implies `cachefile=none` (`zpool_main.c` 4418-4421). The clone never enters the host's cache file, and an import from the cache at boot does not bring it in.
- A scan import does see the clone: `zpool import -a`, or the scan service at boot on a host with no cache file. Such an import has no `-R`. If the datasets are then mounted, they mount at their own mount points, over the original's.
- I did not verify this. It is for the package that defines what a reboot does to a clone, and worth one line in §5.4's bullet on mounts.

### N6. `zfeature_checks_disable` must not stay in the tool

The spike sets it around `spa_import`.

- 2.4.1's own comment marks it "Set for testing only" (`zfeature_common.c` 49-52), and it makes every feature read as supported (101).
- A libzpool build of 2.4.1 already supports all of 2.4.1's features. So the flag only changes something for a pool with features that 2.4.1 does not know, for example one made by a newer kernel module on the host.
- There it lets the tool write into a format it does not understand: the log removal and the GUID change. The clone is then damaged instead of refused, which is the opposite of what N4's own reasoning asks.

**Change.** Remove it from the tool, or refuse unknown active features explicitly before the import.

### N7. How far the link-time wrap can be trusted

`--wrap` redirects only calls that cross object files. It misses:

- calls inside the translation unit that defines the function (`kernel.c`);
- calls that a link-time optimisation inlines or makes local;
- a leaf open that a later release makes without `zfs_file_open`.

In 2.4.1 every leaf open goes through it (`vdev_file.c` 154; userland disk leaves 343). The trials ran on amd64, and the arm64 build is untested.

**Change.** Make case G (the resolver alone, on the host) the gate for every change of the pin and for arm64. Optionally, add a symbol check of the linked tool: every call to `zfs_file_open` from outside `kernel.c` goes to `__wrap_zfs_file_open`.

### N8. devid and phys_path

S1 of 691761ab still applies, now to the clone's own data leaf. The configuration removes these fields, and `vdev_update_path` keeps the MOS's values, so after the import the clone's leaf carries the original's devid and phys_path. I did not verify whether ZED or libzfs acts on that.

## What each trial case shows

| Case | Configuration, build, where | Shows | Does not show |
|---|---|---|---|
| A | placeholders, no resolver, host | Negative control: the trial sees an open of the original. The MOS's log path is used when nothing replaces it. | |
| B | log leaf of another type | The path is copied only when the type matches too (`vdev_copy_path_relaxed`). | |
| C | log leaf of its type, no resolver, host | The configuration protects a single-leaf log of type file at id 1. | A mirror or a `replacing` vdev, a log of type disk, a hole before the log, two logs. |
| E | C plus a cache and a spare | Negative control: cache and spare are opened from the MOS during the load, whatever the configuration says. Its second import (no opens) shows that emptying the lists works. | The kernel import that the emptying protects. |
| G | placeholders, resolver, host | The resolver alone: nothing of the original is even named. | An allowed path that resolves (N1). Behaviour on arm64. |
| N | placeholders, no resolver, new root | The namespace alone. | |
| R | placeholders, resolver, new root | Both. | The production form, with a log leaf. |

No case shows:

- the production form (N1);
- a vdev of type disk, or block devices: every case uses files;
- an original imported by the kernel and writing, which the design says M3 tests;
- the kernel import of the finished clone. The second import runs in userland, so the kernel's opens of cache and spare devices, its holder and the L2ARC rebuild are not exercised;
- mirrored or several logs, or holes;
- arm64;
- a pool made by the host's kernel module (N6);
- the identity control (finding 1);
- a stale manifest (finding 3 of 691761ab).

## The smallest CI check

**1. In `trials.sh`** (userland, minutes, no kernel). Run it in `skyzfs-ci.yml` on changes to `contrib/skyzfs-reguid/`, on amd64 and arm64. Add these cases:

- **P, the production form:** a log leaf, the resolver and a new root. Untouched.
- **I, the identity control:** the configuration names a file other than the expected device. The tool refuses before `spa_import`. Untouched.
- **M:** a mirrored log, with a hole before it, under the resolver. Untouched, and the clone's tree as expected.
- **A placeholder path that resolves on the host:** with the allow-list narrowed (N1), untouched.

**2. The kernel step, in a dispatch workflow from testing** (it needs the module).

*Setup:*

- The original sits on loop devices (data, log, cache, spare), imported, with a writer.
- The tool runs in its namespace on a copy of the data device.
- `zpool import -f -N -R` imports the clone by its new GUID.

*Checks:*

- The original's spare is unchanged by hash.
- `zdb -l` on its log, cache and spare shows the same labels as before.
- The cache's L2ARC device header still carries `tank`'s GUID.
- The clone lists no log, cache or spare device.
- A scrub of the original is clean.

## Could not verify

- I ran no ZFS. Every statement about ZFS is from the 2.4.1 source.
- The empty-array alternative in N3.
- A scan import of a clone after a reboot (N4, N5).
- What ZED does with a copied devid or phys_path.
- The build and the wrap on arm64.
- macOS and Windows, where there is no mount namespace and the resolver would stand alone.

---
_Generated by [Claude Code](https://claude.ai/code)_
