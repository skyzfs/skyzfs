# Design review: design §5.4, "The offline session can open the clone and nothing else" (691761ab)

**Subject.** `docs/skyzfs-design.md` §5.4 at 691761ab: the bullet "The offline session can open the clone and nothing else" (line 382), read with "The log device goes first" (381), "`-f`, and no `-m`" (384), the footnotes, N4 in `docs/skyzfs-m3-notes.md` (323-430) and "N4: the M3.4 spike's first results" (564). I checked it against the OpenZFS 2.4.1 source, the pinned release. Line numbers below are 2.4.1's. I ran no ZFS.

**Status at the tip.** 7a131d17 amends the same bullet and has its own comment. At the tip:

- Finding 1 is resolved in substance. Its residuals are N3 of that comment.
- Findings 2 and 3 still apply to the text. They no longer block, because the tool's resolver now refuses the paths they leave open.
- S1 and S3 to S6 still apply.
- S2 is superseded by the resolver.

**Verdict.** The lead asked whether the rule is sufficient with the namespace as the second guard.

- **For the offline session's own opens, yes.** Case D shows it, and the source agrees. In userland libzpool every leaf is opened by its path through `zfs_file_open` (`vdev_file.c` 154; userland disk leaves use the same file ops, 343). A path that does not exist in the namespace cannot be opened.
- **For the rule as a whole, no.** The guard ends with the session, but the clone's MOS lives on. The first guard is also built on top-level devices, while ZFS matches leaves.

Three findings block at 691761ab:

1. **Cache and spare devices.** They are not top-level devices, and the first guard cannot reach them. The clone's MOS keeps their lists, and the kernel import that follows the session has no namespace. That import opens and writes the original's cache and spare.
2. **The first guard names top-level devices; ZFS matches leaves.** A mirrored log defeats it, and the manifest version would freeze a record that cannot describe one.
3. **The rule calls the first guard required, yet it can be lost without notice.** A stale manifest or a missing one loses it, and the text contradicts itself on whether it is required.

## Blocking (as of 691761ab)

### 1. Cache and spare: the first guard cannot reach them, and the second ends with the session (lines 381, 382)

**The rule.** Line 382: "for every other top-level device of the pool (log, cache, spare), adds a leaf with the GUID and the vdev type [...] A recovery point with no manifest has only the second guard." Line 381: the session "removes the log device from the pool, and any cache or spare device the pool names". Line 384: the kernel import "has nothing to miss and nothing of the original's to find".

**What ZFS does.**

- **They are not top-level devices.** Cache and spare devices have no top-level id. The MOS holds them in two lists (the `spares` and `l2cache` objects). An import configuration carries them as `spares` and `l2cache` arrays beside the root's children, not among them. A leaf for one of them among the children is a top-level vdev that the pool does not have.
- **`spa_load` opens the MOS lists itself.** `spa_ld_open_aux_vdevs` (`spa.c` 5447, called at 6078) runs `spa_load_spares` (`vdev_open` at 2528) and `spa_load_l2cache` (`vdev_open` at 2641, `l2arc_add_vdev` at 2647). Only after that does `spa_import` look at the given configuration's lists (7443-7477). Nothing the agent writes in the configuration changes which paths those opens use.
- **The MOS lists survive the session.** After the load, `spa_import` drops the lists in memory (7411-7422) and replaces them only with lists that the given configuration carries. It does not touch the MOS objects. So "removes [...] any cache or spare device the pool names" finds nothing to remove: the lists in memory are empty. The MOS still names the original's devices.
- **The kernel import then opens them.**
  - The agent's import goes through `spa_tryimport`, which adds the MOS lists to the configuration it returns (7629-7630; `spa_add_spares` 6599).
  - An import from a given configuration uses that refreshed one (`zutil_import.c` 1633, 1788).
  - The override in `spa_import` attaches the devices and sets `sav_sync` and `sav_label_sync`.
  - On Linux every leaf is opened by its path alone (`vdev_disk.c` 393), with the single static holder that ZFS uses for every pool (89). So the exclusive open succeeds even though the original holds the device.

**Failing scenario.**

1. Node A holds `tank`: data on V1, log L, cache C, spare S, imported and in use. The premise allows a log, a cache and a spare.
2. A restore of `snap/t` on A clones V2 from the cut. The offline session runs in its namespace and cannot open C or S. It removes the log, changes the GUID and exports. The clone's MOS still lists C and S by the original's paths.
3. The agent imports the clone (`zpool import -f -N -R ...` by the new GUID). The kernel's load opens C and S by path.
4. `spa_import` attaches them to the clone:
   - `l2arc_rebuild_dev` (`arc.c` 9891) reads C's device header. Its `dh_spa_guid` is `tank`'s, not the clone's new GUID (10543), so the header is invalid. It is zeroed and rewritten (9964). From then on the clone's L2ARC writes into C while `tank`'s does too. `tank`'s persistent L2ARC is lost. Reads from a cache are checksummed, so `tank`'s data stays correct, but its cache does not.
   - `sav_label_sync` rewrites the labels of C and S (`vdev_label.c` 1985-2001).
   - S is now a spare of both pools. ZFS allows this by design, since spares are shared between pools. A fault in the clone lets the clone take `tank`'s spare.

**Severity.** These are writes on the original's devices, on the node that holds the original, made by the step that line 384 says "has nothing of the original's to find". The M3 test as written checks only the offline session, so it does not see them.

**How sure.** High on the order of the calls, read in the 2.4.1 source. The open with one holder and the rewrite of the header I read in the source and did not run.

**Change.**

- Strike cache and spare from the first guard, and say that they are not top-level devices.
- The session leaves the clone's MOS with empty cache and spare lists.
- The agent makes no kernel call that loads the clone, a tryimport included, before that has happened.
- One way to empty the lists: give the configuration empty `spares` and `l2cache` arrays.
  - The override in `spa_import` then installs lists with no device. `spa_load_spares` returns at zero (2482).
  - The override sets `sav_sync`, and the next sync writes the lists empty (`spa_sync_aux_dev`, 10116-10119).
  - `spa_import` does not call `spa_validate_aux`, which would refuse an empty array (6862).
  - I read this path and did not run it.
- Line 384 says the clone also has no cache or spare device.
- The M3 test covers the kernel import, with a cache and a spare on the original.

**At the tip.** 7a131d17 adopts this. The tool marks both lists for sync, and the trials import each finished clone again and require that none of the original's files is opened. The residuals are in N3 of the comment on 7a131d17.

### 2. The first guard names top-level devices; ZFS matches leaves (line 382)

**The rule.** The agent "adds a leaf with the GUID and the vdev type the pool's own configuration gives it", and "the publish manifest records each such device's id, GUID and type".

**What ZFS does.**

- **The tree is rebuilt from the MOS.** `spa_ld_trusted_config` rebuilds the vdev tree from the MOS. It then copies paths from the given tree into it with `vdev_copy_path_relaxed` (`vdev.c`).
- **The copy matches leaves.** It goes by top-level index. Within each top-level vdev, it looks for a given leaf with the same GUID and the same vdev ops for each leaf of the MOS tree. It copies onto leaves only.
- **Only present fields are copied.** `vdev_update_path` copies path, devid and physpath only where the given leaf has them.
- **What protects a log is therefore a leaf.** It must sit at the right top-level index and carry each leaf's GUID and type. A top-level device's GUID matches a leaf only when that top-level device is itself a leaf.
- **The given tree also has a shape.**
  - In a load, `vdev_alloc` requires each top-level vdev's `id` to equal its index (`vdev.c` 848), so the id is a position.
  - The root needs `vdev_children` children, with holes where `hole_array` puts them.
  - A top-level log leaf needs `is_log`. Without it, `vdev_root_open` counts the log's failure to open (`vdev_root.c` 102) and the untrusted open fails. That fails closed, but the restore fails with it.

**Failing scenario.**

1. `tank` has `log mirror L1 L2`. The premise only counts log devices (`crates/skyzfs-agent/src/zfs/cli.rs` 1377-1379), so `tank` publishes.
2. The manifest records the log's id, GUID M (the mirror's) and type `mirror`.
3. At the restore the agent writes a leaf with GUID M. Whatever its type, no leaf of the MOS tree has GUID M.
4. L1 and L2 keep the MOS's paths, and libzpool opens both, as case A did with a single log. Only the namespace stands between the session and `tank`'s log.

Two other layouts behave the same way:

- a log being replaced (`zpool replace` on a log gives a `replacing` vdev with two leaves);
- a log whose leaf type the agent reads wrongly. The agent takes the kind from `stat` of the path (`cli.rs` 1328-1341), and a path that does not stat reads as `disk`. That is the host's view, not ZFS's vdev type.

**Severity at 691761ab.** The first guard is "required", yet it does nothing for a mirrored log and no one is told. The manifest's new version would fix in a format a record that cannot describe a mirrored log, and a correct one would need yet another version.

**How sure.** High. I read the copy in the source, and case B shows the type rule with one leaf.

**Change.** For each log top-level vdev, record:

- its index;
- `is_log`;
- its whole subtree: each interior vdev's type and GUID, and each leaf's GUID and type.

Record also the pool's `vdev_children` and `hole_array`, so that the given root is complete. Take all of it from the log device's own label, which holds its top-level vdev's whole subtree (`vdev_label.c` 756, `spa_config.c` 391-432). Do not take it from `zpool status` and `stat`.

The alternative is to refuse a publish whose log is not a single leaf, in the premise, and to say so. `zpool` accepts a log only as a single device or a mirror (`zpool_vdev.c` 1598-1605).

**At the tip.** The text still applies ("records the id, GUID and type of each log device"). It no longer blocks, because the resolver refuses the MOS paths (case G). See N2 of the comment on 7a131d17.

### 3. The rule calls the first guard required, yet it can be lost without notice (line 382)

**The rule.** "Two things prevent it, and both are required." Then: "A recovery point with no manifest has only the second guard."

**The problems.**

- **The two sentences contradict each other.** Either a restore with no manifest is refused, or the first guard is not required. An implementer cannot follow both. The lead has to say which is meant.
- **A manifest can be stale.**
  1. The manifest is read at the take. The cut that carries the snapshot can be later: the first cut at or after `createtxg` (§5.2).
  2. The premise allows the log to change in between (`zpool add ... log`, `zpool remove`, `zpool replace` on a log).
  3. The clone's MOS then names a log that the manifest does not. The agent writes a leaf with the old GUID, no leaf of the MOS tree matches it, and the new log's MOS path stays in force.
  4. The session reports nothing. The import succeeds as in case A.

**A cheap check.** The given tree names every vdev of the pool exactly when the pool GUID plus the GUIDs of all its other vdevs equals the selected uberblock's `ub_guid_sum`.

- The sum covers interior vdevs and leaves. A hole or a `missing` placeholder counts 0.
- This is the sum that ZFS itself checks against the MOS tree (`spa.c` 5100).
- The tree's `vdev_children` and `hole_array` must also agree with the clone's label.

The agent can compute both from the labels it reads through the daemon, before it starts the tool. Where they disagree, it refuses, or it goes on with the second guard alone and says so in the report.

**How sure.** High on the contradiction and on staleness. Medium-high on the sum's composition, from source.

**At the tip.** The contradiction remains, now with three exceptions: cache and spare, no manifest, and a log the record cannot describe. The staleness check applies if the manifest version is kept. Neither blocks at the tip.

## Suggestions

**S1. devid and phys_path.**

- The spike removes `devid`, `phys_path` and the enclosure path from the leaves it writes. `vdev_update_path` keeps the MOS's value wherever the given leaf has none, so the clone's leaves keep the original's devid and phys_path (the enclosure path is cleared).
- No open follows from them: opens are by path on Linux (`vdev_disk.c` 393) and in userland (`vdev_file.c` 154).
- ZED and libzfs do match devices by devid and phys_path for auto-online and auto-replace. I did not check whether an event on the original's device can act on the clone's leaf, or the other way round.
- Worth one line in the design, and a look in M3.

**S2. The placeholder convention.** "A path that cannot resolve" should be a path that the agent chooses and checks:

- absolute;
- under a directory that the agent owns and has checked to be absent;
- never a name that a later device could take.

At the tip this is superseded by the resolver. N1 of the comment on 7a131d17 takes its place.

**S3. The codec (N4, lines 376-385).**

- Add `hole_array` and `vdev_children`.
- Write each top-level `id` as its index.
- Carry `is_log` on a log; without it the untrusted open fails (`vdev_root.c` 102), which fails closed.
- Take id, type, `is_log` and the subtree from the log's own label (finding 2).

**S4. The manifest's new version.** This answers the lead's question about what it must carry.

*It must carry:*

- for each log top-level vdev, the record of finding 2;
- the inputs to the check of finding 3.

*Read the log layout at the cut, not at the take,* or check it at the restore with the sum of finding 3. A change between the take and the cut is outside the take's bracket.

*Old manifests:*

- A v2 agent still decodes v1. Today any other version is refused (`crates/skyzfs-agent/src/manifest.rs` 208).
- A v1 manifest restores with the second guard alone, and the restore says so.
- The canonical form and the size bound apply unchanged.
- An agent that knows only v1 refuses a v2 manifest. That is the right direction.

*It need not carry:*

- **Cache and spare, or their order.** ZFS opens them from the MOS whatever the configuration says. The override in `spa_import` replaces a list whole, so order plays no part.
- **`ashift`, `asize`, `whole_disk`.** The path copy does not use them.
- **draid, raidz and indirect vdevs, or a spare in use.** The premise refuses them in the data class. A spare cannot replace a log, dedup or special vdev (`spa.c` 8241-8244), so a spare in use never sits under a log. `zpool` does not make raidz or draid logs (`zpool_vdev.c` 1598-1605).
- **`replacing` under a log.** That can occur, and the subtree record of finding 2 covers it.

**S5. The pin.** The rule rests on 2.4.1 internals:

- the leaf match in `vdev_copy_path_relaxed`;
- the drop and override in `spa_import`;
- the auxiliary opens inside `spa_load`.

A footnote with these source lines would help, as would naming the M3 rig as the gate for any change of the pin.

**S6. The smallest CI check (at 691761ab).** Run the spike's userland trials with a mirrored log, and add the kernel import of the finished clone beside an original that has a log, a cache and a spare. The comment on 7a131d17 gives the full proposal.

## Could not verify

- I ran no ZFS. Every statement about ZFS is from the 2.4.1 source.
- That a running kernel opens the original's cache and spare in the clone's import with the single holder.
- The L2ARC header rewrite and what it does to `tank`'s persistent L2ARC.
- Whether ZED acts on the shared spare, or on a copied devid or phys_path.
- macOS and Windows, which have no mount namespace.

---
_Generated by [Claude Code](https://claude.ai/code)_
