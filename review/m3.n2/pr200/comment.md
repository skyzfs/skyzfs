## Review of #200 (M3 N2: the restore rig) at e21e193

Reviewed as `9e99756..e21e193`, the package's one commit. Its base is the tip of `zfs-topology`.

**Verdict: not yet.** F1, F2 and F3 block the merge. F4 blocks unless the lead rules otherwise; it is a question of what this rig may call a verdict.

- **F1.** The rig's own kernel run fails on both images, and it fails in the stand-in, not in the daemon. The restore's properties step mounts datasets, so its mount step then fails. Four of the five controls never ran. Nothing on this head shows criterion (d) or the controls on a kernel.
- **F2.** The unit job is red. The browse tests write to a real `/alt`.
- **F3.** A daemon that ends wrongly at the course's end is written as a verdict to a file that no one reads, and the job exits 0.
- **F4.** A failed publish reads as the rig's own error (exit 2), and so does a cut below T. The workflow's header says exit 1 is a verdict against the publish.
- **F5 to F9** do not block. F5 is the one I would most like taken in this package: the controls are judged "caught by any line", there is no `EXPECTED` table, and the judge of the controls and of the premise has no test.

I formed my view from the diff and design §5.2, §5.4 and §9 before I read the description. Plants and probes were made on scratch copies, one at a time, and nothing from them is pushed.

### What held up

- **(1) The premise mechanism works as described.** The kernel run on 26.04 shows it (artifact `restore-rig-ubuntu-26.04`):
  - `freeze-r` at 407.1 s, the agent's `take` at 409.37 s, `asked:after` at 409.64 s, the thaw at 415.8 s, `done` at 417.2 s;
  - the manifest's `createtxg` is 25, `skz-later`'s is 43, and snap/T's row names the cut at group 45;
  - `fact holds_released 16`: 7 on `@T` (the agent's) plus 9 on `@skz-later` (the rig's). So the newer snapshot's hold was in the cut.
  - 26.04-arm has the same groups (25, 43, 45) and the same 16 holds.

  The uploader retries a failed step on the same cut (`crates/skyzfs-upload/src/uploader.rs`, item 2), so the cut it holds while the store is down is from before T. The cut that publishes T is the newest at the thaw. The guard can only err towards exit 2, never towards a false `ok`. The way it fails is F4.
- **(2) The stand-in's order is design §5.4's.** It goes: holds, members by `@T`'s GUID, aside deepest first, destroys, renames parents first, properties (set, then `zfs inherit`), `zfs rollback -r`, mount.
  - Lexical order of the manifest's names does put every parent before its children.
  - The kernel facts agree:
    - `aside 6`;
    - `destroyed 2 skzr/new skzr/skz-restore-4/c`, so `a/c` went aside with `a` and was destroyed there;
    - `renamed 6`;
    - `properties set 3 inherited 3`;
    - `rolled_back 7`.
  - The browse mounts each member's `@T`, found by GUID, read-only, under the altroot, after an import with `-N` and `readonly=on`. Nothing live is mounted.
  - Every `d_browse_*` line is `ok` on both images.
- **(3) The controls aim at the right steps.** The one control that ran on a kernel, `ctl_properties`, is `CAUGHT by d_restore_local d_restore_mounts`. That is what its omission should break (but see F5).
- **Local checks:**
  - `bash -n` and `shellcheck` pass on the new shell files (CI's `shellcheck` job is green).
  - `test_restore_record.sh`, `test_cut_record.sh` and `test_agent_record.sh` pass.
  - `test_restore_check.py` passes only as root (F2).
  - No Rust changed, so I did not run fmt or clippy.

### Findings, most severe first

**F1 (defect, blocks the merge). The restore fails at its mount step on both images, because the properties step has already mounted `m` and `m/i`. `ctl_head` cannot run either. The rig reads exit 1, and four of its five controls are ERROR.**

- **The kernel tables** are from run 47006739143, jobs 143915701626 (26.04) and 143915701731 (26.04-arm). Both have ZFS 2.4.1 and the same lines:
  - **`premise_later_cut` ok:** group 45 against 43.
  - **`manifest_members` ok.**
  - **`d_restore_exit` FAILED:** `zfs mount skzr/m: … cannot mount 'skzr/m': filesystem already mounted`.
  - **`d_restore_steps` FAILED:** no `mount` step.
  - **`d_restore_mounts` FAILED:** `skzr`, `skzr/a`, `skzr/a/b`, `skzr/r` and `skzr/v` are `at None`. `m` and `m/i` are not in that list: they were mounted, at their places at T.
  - **The browse:** every line ok.
  - **The controls:**
    - `ctl_rollback`, `ctl_destroys` and `ctl_renames` are ERROR with the same `already mounted` (for `ctl_renames` it is `skzc2/skz-restore-5`, which is `m` set aside);
    - `ctl_head` is ERROR, with exit 1 from a Python traceback;
    - `ctl_properties` is `CAUGHT`.
  - **Exit:** `worst exit 1`.
- **The cause (certainty high for what happened; medium-high for the libzfs detail).**
  - `properties` (`tests/kernel/restore_agent.py:421-432`) runs `zfs set mountpoint=/skz-m skzr/m` (`:427`) and `zfs inherit mountpoint skzr/m/i` (`:429`).
  - When a filesystem's `mountpoint` changes and `canmount=on`, libzfs's change list mounts it, whether or not it was mounted before. `zpool import -N` does not prevent that.
  - `mount` (`:439-452`) then runs `zfs mount` on every member, place by place. `skzr/m` (`…/skz-m`) sorts first and fails, so nothing else is mounted.
  - The evidence:
    - exactly the two datasets whose mountpoint the step changes are mounted;
    - `ctl_properties`, which skips the step, mounted all seven (`fact mounted 7`);
    - in `ctl_renames`, it is `m`'s aside name that fails.
  - `FakeZfs.zfs('set'/'inherit')` (`tests/kernel/test_restore_check.py:202-208`) does not model this, which is why the unit tests passed.
- **It also breaks design §5.4's "before anything is mounted".**
  - `m` is mounted, with the cut's content, before the rollback. It is under the altroot, but it is mounted.
  - This is for the lead as well as for the stand-in, since the real agent's property step meets the same thing.
  - As I recall, `zfs set -u` (OpenZFS 2.2 and later) sets a mountpoint without mounting. I did not check it on the runners. I know of no such option for `zfs inherit`.
  - Candidate fixes for the stand-in:
    - `zfs set -u` where it applies, with an unmount after an inherit;
    - or unmount, before the rollback, every member the step mounted, so that the mount step runs on unmounted datasets as §5.4 means.
  - Either way, `FakeZfs` should mount on a mountpoint change, so that the unit tests see this.
- **`ctl_head`** (`restore_agent.py:454-468`).
  - `--head` mounts the live `m` at `…/alt-ctl_head/skz-m` and then runs `os.makedirs(…/skz-m/i)` inside that read-only mount. This gives `OSError: [Errno 30] Read-only file system`.
  - At the cut the live `m` has no directory `i`: when `m/i`'s mountpoint moved to `/skz-i`, ZFS removed its old mount directory.
  - The uncaught `OSError` exits 1, which the stand-in's doc defines as "refused" (vicaya's point 7, seen here). The check turns any nonzero exit of a control into ERROR.
  - So with F1's restore fixed, `ctl_head` still cannot run. The description's "Not done" names this limit for `@T`, but not for the control.
  - Candidate fix: under `--head`, skip a target that cannot be made, and let `d_browse_mounts` say "nothing at …", which still catches it. Also catch `OSError` in `main` as exit 2.

**F2 (defect, blocks the merge). The stand-in's browse tests use a real `/alt`. They fail on every non-root runner, and as root they leave `/alt` behind.**

- **Where.** `tests/kernel/test_restore_check.py:242` gives `'altroot': '/alt'`, and `browse_mount` runs `os.makedirs(target)` on the real file system (`restore_agent.py:460-461`).
- **Seen.**
  - The job "the stand-in's and the check's logic (no kernel)" failed on the head (143913780663, and 143913467591 in the push run): `PermissionError: [Errno 13] Permission denied: '/alt'` in `test_browse_mounts_each_t_read_only_at_its_place` and `test_browse_head_mounts_the_live_datasets`.
  - `lint` in `ci.yml` (143915498886) failed the same way at its `test_restore_check.py` step: the same two `PermissionError`s, `FAILED (errors=2)`.
  - As root the suite passes, and it leaves `/alt` behind with seven empty directories in it.
- **Fix** (vicaya's too): put the altroot under the test's `self.work` and pass it to `FakeZfs` (`:194`, `:201`).
- **Certainty:** high. The CI log shows it.

**F3 (defect, blocks the merge). A daemon that ends wrongly at the course's end is recorded as a verdict that nothing reads. The job exits 0.**

- **Where.**
  - `rec_rlater` sets `ON_DAEMON_WRONG=agent_daemon_wrong` (`tests/kernel/restore-record.sh:120`).
  - `end()` calls `end_daemon` before it clears the hook and runs the check (`tests/kernel/cut-record.sh:661-681`).
  - `end_daemon`'s three `daemon_wrong daemon_stopped` cases (`cut-record.sh:620-633`): ended before SIGTERM, no end 60 s after it, a nonzero status on it. They go to `agent_daemon_wrong` (`tests/kernel/agent-record.sh:949`), which appends to `r/verdicts.tsv` and returns.
  - `restore_check.py` never opens `verdicts.tsv`. Nor do `cut_summary.py` or `recordings.tsv`.
- **Scenario.** The daemon exits 3 on SIGTERM after the export. `r/verdicts.tsv` gets `daemon_stopped …`, the check judges the restore, and the recording reads `checked exit 0`. Without the line at `:120`, the same thing would be the rig's error (exit 2).
- **Fix:** `restore_check.py` turns each line of `r/verdicts.tsv` into a FAILED line (exit 1).
- **Certainty:** high. `test_agent_record.sh`'s own `daemon_wrong: in a case, its verdict` shows the hook "went on". Vicaya found it too.

**F4 (defect; blocks unless the lead rules that this rig leaves publish verdicts to the agent rig). A failed publish, and a cut below T, read as the rig's own error.**

- **What the workflow says.** Its header (`.github/workflows/skyzfs-restore-rig.yml:27-29`) says: "Exit 1 is a verdict (against the publish, the cut or the restore), exit 2 the rig's own error, among them a cut that was not later than T".
- **What the code does:**
  1. **The publish fails.** `restore-record.sh:143-144`: the agent's publish ends nonzero, or does not end in 600 s. In the second case `await_agent` writes a `publish_ended` verdict to `verdicts.tsv`, which nothing reads (F3). Either way it is `rig_error`, exit 2.
  2. **The ref is missing.** `restore-record.sh:145`: the publish returned 0 and node B has no `snap/T`. That is `rig_error`, exit 2.
  3. **The cut lacks T.** `restore_check.py:412-416`: the guard is `g is None or g < later_txg`. It does not tell apart two different cases:
     - `createtxg(T) <= g < later_txg`: the course's premise was not met. That is the rig's, as intended.
     - `g < createtxg(T)`, or a ref with no readable row: the daemon published, as `snap/T`, a cut that lacks T, which is §5.2's rule broken. That is a verdict.

     Both are ERROR and exit 2. The text also says "the course did not publish from a cut later than T", which sends the reader the wrong way.
- **Fix for (3).** `restore_facts` records `zfs get -Hp createtxg $POOL@$t`, or the check reads it from the manifest. Below it, or no row, is FAILED (exit 1). Between it and `later_txg` stays ERROR.
- **Fix for (1) and (2).** Either give the course an `ON_RIG_ERROR` that runs the check, so it reads `verdicts.tsv` and the publish's status as the agent courses do, or have the header say these are exit 2 and point to the agent rig.
- **Certainty:** high, from reading. Not driven: it needs a defect in the daemon or the agent.

**F5 (defect, does not block; I would take it here). The controls are judged "caught by any line". There is no `EXPECTED` table, and the judge of the controls and the premise guard have no test.**

- **Where.** `restore_check.py:460-472`: `caught` is any line with something wrong, and `CAUGHT` needs only one.
- **The lines overlap.** By the kernel's facts and my reading, each control trips two lines or more:

  | Control | Lines it trips |
  |---|---|
  | `ctl_rollback` | `d_restore_content`, `d_restore_snapshots` |
  | `ctl_destroys` | `d_restore_names`, `d_restore_snapshots` |
  | `ctl_renames` | `d_restore_names`, `d_restore_snapshots` |
  | `ctl_properties` | `d_restore_local`, `d_restore_mounts` (the kernel's own line) |
  | `ctl_head` | `d_browse_live`, `d_browse_mounts`, `d_browse_content` |

  So no control shows that the line it is named for works.
- **Probe.** I fed `judge_restore` the outcomes of `ctl_rollback` and `ctl_properties`, built as the kernel gives them, with one line neutered at a time. Each control stays CAUGHT:
  - `d_restore_content` neutered: `ctl_rollback` still `CAUGHT by d_restore_snapshots`;
  - `d_restore_snapshots` neutered: still `CAUGHT by d_restore_content`;
  - `d_restore_local` neutered: `ctl_properties` still `CAUGHT by d_restore_mounts`;
  - `d_restore_mounts` neutered: still `CAUGHT by d_restore_local`.
- **The judge's logic is in `main()`, which no test reaches.** Textual plants, one at a time, against `test_restore_check.py`, all survived:
  - the guard removed (`if g is None:`);
  - the guard made a verdict;
  - every control read `CAUGHT` (`elif True:`);
  - a FAILED control not setting the exit;
  - an ERROR control not setting the exit;
  - `d_restore_exit` ignored.

  The first, the third and the fourth would also pass a kernel run of a correct stand-in.
- **Fix.**
  - Add an `EXPECTED` table of the lines each control must fail, judged in both directions, as the replay rig and the control rig are.
  - Factor the premise and the control verdicts out of `main()` and test them both ways.
- **Certainty:** high (probe and plants).

**F6 (gap, does not block). The course's pool has no log device, so the restore never removes one.**

- `create_pool` (`cut-record.sh:301`) makes the pool on the volume alone, and the kernel run says `fact logs_removed 0` on both images.
- The product layout has a local log device (§6.1). §5.4 says the log device "goes first" and that "that it works in this session is for M3 to prove".
- The stand-in's `-m` import, its `zpool remove` and `log_devices` are only unit-tested.
- Suggest a course with a log device beside the pool, as the cut rig's `slog` course has, so that (d) is shown on the product's layout.

**F7 (low). `d_restore_content` reads `ok` when most members were not compared.**

- `judge_restore` skips a member's content when it is not mounted at its place (`restore_check.py:229-231`).
- On the kernel, with five of seven members unmounted, the line said `ok: as at T` with only `m` and `m/i` compared. `d_restore_mounts` FAILED, so the run's exit was right, but the content line overstates.
- Say how many members were compared, or list those not compared.

**F8 (low). The premise threshold is the newer snapshot's `createtxg`, not the group of its hold.**

- The hold is taken in a later group (`restore-record.sh:109-112`), so a cut at exactly `later_txg` passes the guard without the hold that §5.4's list asks for.
- In this run the hold was in the cut (`holds_released 16`), and the cut is the newest at the thaw, so this is about what the line promises.
- Record the group after the hold, or have the check require `holds_released` above the member count.

**F9 (low). `FakeZfs` accepts what ZFS refuses.**

- `zfs rollback` without `-r` and `zfs destroy` without `-r` both pass the unit tests (plants survived), and so does a mountpoint change that mounts (F1).
- The first two are caught on a kernel by `d_restore_exit`. F1 shows the cost of the third.

### For the lead (design §5.4), not this package's defects

- **Setting properties mounts** (F1). §5.4's "makes their locally set properties those of the manifest … and only then rolls each back" mounts every member whose mountpoint changes, before the rollback, unless done with an option that does not mount. The text, and what M3's agent does, need a ruling.
- **`zfs inherit` cannot clear every local property.** It refuses a property that is not inheritable: `quota`, `refquota`, `reservation` and `refreservation` (ZFS's message says to use `none`), and `canmount`. A quota set on a member between t and the cut makes a restore by §5.4's rule fail. Certainty: high for the quotas, medium-high for `canmount`; not run.
- **Where the stand-in differs from §5.4,** stated nowhere:
  - It refuses any hold of another tag (`restore_agent.py:350-353`). Only a hold on a snapshot later than T blocks `rollback -r`.
  - It refuses when a member's `@T` is missing (`:365-366`), where §5.4 says the restore goes on and "lists the datasets it found `@t` on".
  - It adds no local log device after the import, which is a step of §5.4's diagram.
  - The browse imports by the original GUID with no rewrite (`:327-329`). The docstring and `rec_c` speak of the rewrite only for the restore.

### On vicaya's (Gemini's) findings

- **Agree, and in my findings above:** `/alt` (F2) and `verdicts.tsv` (F3).
- **Agree, low:**
  - `aside` should not be in `SKIPPABLE` (`restore_agent.py:81`).
  - `parse_manifest` converts `pool_guid` and `createtxg` outside its `try`.
  - An uncaught `OSError` exits 1, which is "refused". F1's `ctl_head` shows it.
  - `digest_dir` stays in the mount when it raises.
  - `judge_browse` does not flag an extra snapshot mount.
  - `seen_restore` ignores snapshot mounts.
  - The containment of a manifest's mountpoint under the altroot: low for a stand-in. The real agent must check it, since a pool's administrator sets those values and a restore runs as root elsewhere.
- **Disagree: mirrored log vdevs** (`restore_agent.py:531`). As far as I know, `zpool status -g` prints every vdev as its GUID, interior vdevs included: `zpool_vdev_name` takes its GUID branch before it falls back to the type name, so a mirror is a number there too. Certainty: medium; not run. The product's layout has one log device anyway.

### CI on e21e193 (read at 01:15 UTC)

- **Red, from this package:**
  - the restore rig's two kernel jobs, read from their tables (F1);
  - the restore rig's unit job, and `lint` in `ci.yml` (F2).
- **Green:**
  - `shellcheck`;
  - the cut rig's upload job;
  - the node B rig on both images;
  - the publish rig on 26.04;
  - the agent rig's `d` and `fz`;
  - `e2e-tier-a`.
- **Still running:** the other agent rig parts, the cut rig on the daemon, the replay rig and the daemon rig. I did not wait for them: nothing in this package changes what they drive except `cut-record.sh`'s wiring, and the parts that ran agree.

---
_Generated by [Claude Code](https://claude.ai/code)_
