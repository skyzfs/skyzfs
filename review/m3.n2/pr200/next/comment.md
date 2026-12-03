## Review of #200 (M3 N2: the restore rig) at 8ed75a9

This look covers `e21e193..8ed75a9`: ea32c71, 22afd50, 2b05841, a416cd8, the merge 49bedf4 (which brings in only the lead's notes, f8b0b0d) and 8ed75a9. As before, I formed my view from the diff and the lead's ruling in `docs/skyzfs-m3-notes.md` before I read the description and the thread. Every plant was made on a scratch copy, one at a time, and the file was restored after each.

**Verdict: can merge.** Nothing blocks.
- F1, F2, F3, F5, F6, F7, F8 and F9 are fixed.
- F4 is settled by the lead's ruling that all of the rig's inputs are exit 2. The workflow header (`skyzfs-restore-rig.yml:35-42`) and the check's docstring (`restore_check.py:33-37`) now say so.
- The restore rig's kernel run on the head shows criterion (d) on both images. Every `d_` line is ok, each of the six controls is caught by exactly its `EXPECTED` lines, and the exit is 0.
- My new findings, N1 to N4, are low or suggestions. N1 is the one I would take before the merge: it is text only, plus one default in the fake.

### The kernel tables (run 47020239065)

The jobs are 143960006109 (ubuntu-26.04) and 143960006127 (ubuntu-26.04-arm), both on ZFS 2.4.1. I read the tables in the artifacts, not the colour of the jobs.

| line | 26.04 | 26.04-arm |
|---|---|---|
| `cut_holds_t` | ok: cut at 49, T at 25 | ok: cut at 48, T at 25 |
| `premise_later_cut` | ok: newer snapshot at 43, hold synced by 47 | ok: the same |
| `manifest_members` | ok, 7 members | ok, 7 members |
| `d_restore_*`, all 11 | ok; content 7 of 7 | ok; content 7 of 7 |
| `d_browse_*`, all 7 | ok | ok |
| `info_local_accepted` | `canmount=on` on all 7; `skzr/a/b` `quota=0` | the same |
| `info_mount` | 7 mounted: 0 by setting canmount, 7 by `zfs mount` | the same |
| the six controls | each CAUGHT by its `EXPECTED` lines | the same |
| recording | `checked exit 0` | `checked exit 0` |

In `restore.out` on both images:
- `canmount_off 7`;
- `properties set 4 inherited 3`, of which one set is `quota=none` on `a/b`;
- `unmounted_early 0`;
- `mounted_early 0`;
- `mounted 7 by_canmount 0 explicit 7`;
- `logs_removed 1` (node A's log device);
- `log_added`.

The snap row's cut number is 37 and its group is the nudge's last `cut_group` (49 on 26.04, 48 on arm), so the cut that published T is the newest one at the thaw.

### The four questions

**(1) Does the stand-in follow the ruling? Yes, in every point the ruling makes.**
- **`canmount=off` first.** `members()` sets `canmount=off` on every filesystem member before anything else changes a property (`restore_agent.py:479-485`). The kernel shows `canmount_off 7`.
- **Properties set with `-u`, the others inherited** (`:535-549`). Every `zfs set` carries `-u`, and the stand-in looks at the mount table after each `zfs set` and each `zfs inherit` (`:540-545`).
- **The four properties that cannot be inherited.** `property_plan` (`:253-268`) sets `quota`, `refquota`, `reservation` and `refreservation` to `none` where the manifest lacks them, and leaves `canmount` to the mount step. On the kernel, `a/b`'s quota from after T comes back as `quota=0`. This is the case the ruling listed as "not driven on a kernel yet"; it is driven now.
- **The mount step** (`:565-593`). It sets each member's `canmount` to the manifest's value (`on` where the manifest has none), then runs `zfs mount` on each member that should be mounted and is not. It does those that do not mount first, then the shallowest mountpoint first.
- **On the kernel the explicit mount is what does the work:** 0 of 7 mounted by the set, 7 by `zfs mount`. That is the lead's correction 80dce71 on `zfs-topology`.

**(2) Is `local_as_restored` too lenient? No.**
- It drops two things, and only where T has no local value:
  - a local `canmount=on`;
  - a local `0` or `none` of the four properties above (`restore_check.py:359-371`).
- Neither property can be inherited, so where T has no local value, T's value is the default: `on` for `canmount` and 0 for the other four. What the line accepts therefore has T's effective value; only the source column differs.
- Any other value is still flagged, and so is any value where T had one of its own. `test_local_as_restored` pins each of these cases, and three plants on the function were caught (Q11 to Q13 below).
- `ctl_properties` still fails `d_restore_local` on the kernel, with `a/b` at the cut's `quota=1G` among the differences.
- What the restore leaves is a local source where T had a default. A later publish of the restored pool would record it in its manifest. The values are the same, and the ruling accepts it.

**(3) The nudge wait and the premise.** The nudge is not the guard. `premise_later_cut` is the guard, and the nudge is what makes the premise hold. Both work in the right direction:
- **The nudge** (`restore-record.sh:168-176`) writes and syncs until the daemon's newest `cut_group` is at or past `later.tsv`'s third field. That field is the last group committed after the hold's `zpool sync`, so it is at or past the hold's group.
- **The guard.** `judge_cut` (`restore_check.py:221-240`) then holds the published row against that group. It errs only towards exit 2, never towards a false ok.
- **The guard on a kernel, run 47019183735 at 2b05841.** This was before the nudge. On 26.04-arm (job 143956332969) the row was at 44, the hold synced by 46, `premise_later_cut` was ERROR, the restore did not run, and the recording read `checked exit 2`.
- **The nudge on a kernel, at 8ed75a9.** The rows are at 49 and 48 against 47.
- **The nudge's own writes** (`n0` to `n7` in the root) come after T. The root's rollback removes them, and `ctl_rollback` would see them through `d_restore_content`.
- **Its `|| rig_error`** is the one plant that survived (Q24). This is harmless: without it, the check's guard still ends at exit 2.

**(4) `ctl_early`'s `EXPECTED`.**
- **The table is right for the control as run.** With `--mount-early --skip properties`, the kernel gives exactly `d_restore_early`, `d_restore_local` and `d_restore_mounts`, and `ctl_early.out` names only `skzc4=import`.
- **The comparison is exact in both directions** (`restore_check.py:243-255`). `d_restore_early` is left out of the other controls only.
- **The `--skip properties` is no longer needed,** and N2 suggests dropping it.

### The earlier findings

| | status at 8ed75a9 |
|---|---|
| F1 | Fixed. The restore exits 0 on both images, all 13 steps run, nothing is mounted early, and every control runs. `ctl_head` names the places it cannot make (`browse_unplaced`) and is caught by its three lines. |
| F2 | Fixed. The altroot is under each test's own directory. 58 tests pass as an unprivileged user with `/alt` unwritable and hidden. The restore rig's unit job (143959808060), `lint` (143960009317) and `unit-arm64` (143960009326) are green. |
| F3 | Fixed. `r/verdicts.tsv` is read, and each line becomes `course_<pin>` ERROR, exit 2 (`restore_check.py:309-320`, `:605-606`). `MainTests` drives it. |
| F4 | Settled by the lead's ruling, as the author reports in comment 7364539047. Everything the restore's verdict needs as input is exit 2, including a cut below T (`cut_holds_t`, which now holds the row against T's own `createtxg`). The header and the docstring say so. |
| F5 | Fixed. `EXPECTED` is judged in both directions. `judge_cut`, `judge_control` and `Report` are factored out and tested both ways, and the controls are run against `EXPECTED` on the fake pool. |
| F6 | Fixed. The pool has a local log device. The kernel shows `logs_removed 1` (node A's) and one log device of the restore's own (`d_restore_log`). |
| F7 | Fixed. The content line says "7 of the 7 members with a place compared". |
| F8 | Fixed. The threshold is the group committed after the hold's sync. |
| F9 | Fixed. The fake refuses a rollback or destroy without `-r`, a rename without `-u`, and a mount of a mounted dataset, and it mounts on a mountpoint change unless `canmount` is off or `-u` is given. |

### New findings, most severe first (none blocks)

**N1 (low; I would take it before the merge). The PR's texts and its fake still say that setting `canmount=on` mounts. The kernel and the lead's correction say it does not.**
- **What the kernel shows** (both images): `info_mount` gives 0 by setting canmount and 7 by `zfs mount`. The lead recorded this in 80dce71 on `zfs-topology`: "`zfs set canmount=on` does not mount a dataset that is not mounted".
- **Where the PR still says otherwise:**
  - `restore_agent.py:27` and `:566-567` say "which mounts it";
  - `skyzfs-restore-rig.yml:26` says "canmount set back after the rollback, which mounts";
  - `test_restore_check.py:66-68` (`canmount_mounts = True`, "the lead's ruling says so") and `:391-392` say the same.
- **The fake's default is the opposite of the kernel.** The default-path tests assert it: `:412` expects `by_canmount 7 explicit 0`, and `:502` expects `'7 mounted: 7 by setting canmount, 0 with zfs mount'`. The kernel's path (`explicit 7`) is covered only by `test_mount_step_mounts_what_canmount_did_not`.
- **Fix:**
  - make `canmount_mounts = False` the fake's default, keep `True` as the variant, and swap the two assertions;
  - reword the four texts after 80dce71.
- **Certainty:** high. The kernel tables show it.

**N2 (suggestion). `ctl_early` no longer needs `--skip properties`, and no kernel control exercises the looks after each `zfs set` and `zfs inherit`, which are the pin the ruling asks for.**
- **Why the skip is not needed.** `--skip properties` was added at 2b05841 because the properties step then mounted on its own. Under `canmount=off` it does not: the main restore shows `mounted_early 0` on both images.
  - **What the skip costs now.** It makes `ctl_early` a superset of `ctl_properties` (`restore_check.py:105`, `:123`).
  - **What the control exercises.** Only `look('import')`. The looks after each `zfs set` and `zfs inherit` (`restore_agent.py:540-545`) are pinned only on the fake (`test_a_zfs_that_mounts_regardless_is_named_and_undone`; plants Q03 and Q04 were caught there).
- **Suggestion, either or both:**
  - drop `--skip properties`, so that `EXPECTED['ctl_early']` is `('d_restore_early',)` alone;
  - add a control that undoes the ruling (no `canmount=off`, `zfs set` without `-u`). Run 47012872868 at 22afd50 says its `EXPECTED` would be `d_restore_early` alone, named by `set:mountpoint:…/m` and `inherit:mountpoint:…/m/i`. That would show the looks after each command on a kernel, on exactly the failure the ruling is about.
- **Certainty:** high for what the kernel shows. The second control's table is inferred from 22afd50's run, not driven.

**N3 (suggestion, for when the real agent replaces the stand-in). `d_restore_early` rests on the restore's own report.**
- **What the line reads.** The check reads `fact mounted_early` from the restore's output (`restore_check.py:269-275`, `:623`). It cannot see the mount table during the restore. For the stand-in, that is the rig pinning itself, which is fine.
- **The risk with the real agent.** `skyzfs-agent restore` would be judged on its own word: an agent that mounts early and does not say so passes.
- **Suggestion.** The check could watch the mount table itself while the restore runs, for example with a thread that polls `/proc/self/mountinfo` for `POLLPRI`, or with `findmnt --poll` around the call.

**N4 (low, the description). The description names the images of run 47019183735 the wrong way round.**
- The description says: "on 26.04 the premise was an ERROR … On 26.04-arm every line was as expected".
- The artifacts show the reverse:
  - **26.04-arm** (job 143956332969): `premise_later_cut` ERROR, cut 44 against 46, `checked exit 2`;
  - **26.04** (job 143956333032): premise ok (47 against 46), and `d_restore_early` FAILED as expected before the ruling, `checked exit 1`.

### Gemini's note on `FakeZfs` and `canmount=off` (comment 7366376262): the answer holds

Gemini wrote that `canmount=off` does not unmount a mounted dataset. The kernel says it does.
- **The facts** are the same on both images (`ctl_early.out`):
  - the root was mounted at the import (`mounted_early 1 skzc4=import`);
  - the members step set `canmount=off` on all 7;
  - by the time the stand-in looked, after the renames, nothing was mounted (`unmounted_early 0`).
- **Nothing else could have unmounted the root.** Between the import and that look come `zpool add log`, `zfs release`, the renames aside and back (`zfs rename -u` of the children only) and `zfs destroy -r` of non-members. None of these unmounts the root, and the properties step is skipped in this control.
- **This also fits libzfs, as I recall it.** `zfs_prop_set_list` gathers a change list for `canmount` only when the new value is `off` and the dataset is mounted, so the prefix unmounts it, and the postfix remounts only where `canmount` is `on`. Setting `canmount=on` gathers no change list, which matches `info_mount`'s 0 of 7.
- **Certainty:** high for the kernel facts; medium-high for the libzfs detail, which I did not check against the source.
- **So the fake's `canmount=off` behaviour is right.** Its `canmount=on` default is not (N1).

### Local checks

- `python3 tests/kernel/test_restore_check.py`:
  - **As an unprivileged user,** in a private mount namespace with `/alt` hidden by an empty read-only directory: 58 tests, OK. Nothing was left in the temporary directory.
  - **As root, on a machine where e21e193's tests had left `/alt/skzcut` behind:** `test_restore_brings_back_t` fails on its new guard ("nothing outside the test's altroot"). That is the guard working. With the leftover hidden, all 58 pass as root too.
- `bash tests/kernel/test_restore_record.sh`: all passed.
- `bash -n` and `shellcheck` 0.9.0 on `restore-record.sh` and `test_restore_record.sh`: clean.
- No Rust changed, so I did not run fmt or clippy.
- **Plants: 26, one at a time, each file restored after.** Each was run against `test_restore_check.py` and `test_restore_record.sh`. 25 were caught; Q24 survived.
  - The stand-in, Q01 to Q10: no `canmount=off`; `zfs set` without `-u`; no look after a set; no look after an inherit; the four properties inherited instead of set to none; no `zfs mount` fallback; children mounted first; canmount always `on`; `look` blind; no `unmount_early`.
  - The check, Q11 to Q22: `local_as_restored` taking any canmount, any value of the four, or also what T has; `judge_control` satisfied by a superset; `d_restore_early` judged for every control; `EXPECTED['ctl_early']` changed; `ctl_early` without `--skip properties`; the premise held against the snapshot's group instead of the hold's; course verdicts as INFO; `verdicts.tsv` not read; a missing `mounted_early` fact read as none; `d_restore_early` neutered.
  - The course, Q23: the nudge waiting for group 0.
  - The check's exit, Q25: a FAILED line not winning over an ERROR line.
  - The mount step, Q26: mounting `noauto` members.
  - Q24 survived: the nudge's `|| rig_error` replaced by `|| true` (see (3)).
- **A note on the method, in case it touches your own plant runs.** A plant and the file restored after it can have the same size within the same second. Python then reuses the planted file's `.pyc`, and the next run is judged on the wrong code. My first pass hit this. I re-ran every plant with no bytecode cache read or written, and the results above are from that run.

### CI on 8ed75a9 (read at 03:25 UTC)

Every check run on the head has completed. All are green except:
- one cancelled restore-rig job, from the push run 47020231402, which the pull request's run superseded;
- four `skipped` jobs:
  - `Publish badges` in `coverage`;
  - `lint`, `test` and `unit-arm64` in run 47020231439. Those three ran green in `ci` 47020239053.

The green runs:
- the restore rig: the unit job and both kernel jobs;
- `ci`: `lint`, `test`, `unit-arm64`, `shellcheck` and `s3-backends`;
- `coverage` and `e2e-tier-a`;
- the daemon rig: the daemon on three images, and the stand-in on 24.04 and 26.04;
- the agent rig: all eight parts;
- the cut rig: four images, plus the daemon jobs;
- the replay rig: both layouts and the daemon jobs;
- the publish rig, the node B rig and the kernel probe.

`zfs-topology` has moved past the base this PR last merged, `f8b0b0d`, but only in docs and `CLAUDE.md`, and it merges cleanly. Nothing the rigs build has changed.

---
_Generated by [Claude Code](https://claude.ai/code)_
