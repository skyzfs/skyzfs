## Review of #200 (M3 N2: the restore rig) at 40e6db6

This review covers `8ed75a9..40e6db6`, the one commit 40e6db6. I read the diff before I read the answer (comment 7366868049).

**Verdict: can merge. Nothing blocks.**
- N1, N2, N4 and the surviving plant Q24 are taken.
- N3 is deferred to the change that swaps in `skyzfs-agent restore`, with a control whose agent mounts early and does not say so. I agree with that place for it.
- Two new points below are low and need no change before the merge.
- CI has completed on the head and every check that ran passed; see the last section.

### The kernel tables (restore rig run 47028626800)

The two jobs are 143987818907 (ubuntu-26.04) and 143987818981 (ubuntu-26.04-arm), both on ZFS 2.4.1. I read the tables in the artifacts, not the colour.

| line | 26.04 | 26.04-arm |
|---|---|---|
| `cut_holds_t` | ok: cut at 48, T at 25 | ok: cut at 51, T at 25 |
| `premise_later_cut` | ok: newer snapshot 43, hold synced by 47 | ok: the same |
| `manifest_members` | ok, 7 members | ok, 7 members |
| `d_restore_*`, all 11 | ok; content 7 of 7 | ok; content 7 of 7 |
| `d_browse_*`, all 7 | ok | ok |
| `info_mount` | 7 mounted: 0 by setting canmount, 7 by `zfs mount` | the same |
| `info_local_accepted` | `canmount=on` on all 7; `a/b` `quota=0` | the same |
| `ctl_rollback` | CAUGHT by `d_restore_content d_restore_snapshots` | the same |
| `ctl_destroys` | CAUGHT by `d_restore_names d_restore_snapshots` | the same |
| `ctl_renames` | CAUGHT by `d_restore_mounts d_restore_names d_restore_snapshots` | the same |
| `ctl_properties` | CAUGHT by `d_restore_local d_restore_mounts` | the same |
| `ctl_early` | CAUGHT by `d_restore_early` | the same |
| `ctl_unguarded` | CAUGHT by `d_restore_early` | the same |
| `ctl_head` | CAUGHT by `d_browse_content d_browse_live d_browse_mounts` | the same |
| recording | `checked exit 0` | `checked exit 0` |

The control facts are the same on both images:
- **`ctl_unguarded`:**
  - `canmount_off 0`;
  - `mounted_early 2 skzc5/m=set:mountpoint:skzc5/m skzc5/m/i=inherit:mountpoint:skzc5/m/i`;
  - `unmounted_early 2 skzc5/m/i skzc5/m` (the deepest first);
  - `mounted 7 by_canmount 0 explicit 7`.
- **`ctl_early`:** `canmount_off 7`, `mounted_early 1 skzc4=import`, `unmounted_early 0`. Its properties step now runs too, so this shows again that `canmount=off` unmounts the root.

On arm the published row is cut 38 at group 51, newer than the nudge's last status (37 at 48): the uploader took a newer cut at the thaw. The premise holds either way.

### The three questions

**(1) `--unguarded` in `restore_agent.py` does what it says, and only that.**
- **`members()`** (`:486`) sets `off = []`, so no member gets `canmount=off`. The step still writes `fact canmount_off 0`.
- **`properties()`** (`:542`, `:546`) runs `zfs set` without `-u`. The looks after each command stay in place, so the control is caught by exactly the looks it was made to show.
- **`parse`** (`:747-749`) takes the flag for `restore` only, and refuses it for `browse` (tested).
- **On the kernel** it reproduces 22afd50's failure exactly:
  - `m` is mounted by `zfs set mountpoint` and `m/i` by `zfs inherit mountpoint`;
  - `unmount_early` undoes both before the rollback;
  - `d_restore_early` is the only line that fails.
- **Which guard carries the weight.** The control removes both guards at once. Taken together with the main restore, the kernel shows that `canmount=off` is what keeps `m/i`'s `zfs inherit` from mounting, since `inherit` has no `-u`. Under `canmount=off` the `-u` is a second guard the kernel cannot tell apart from the first. The ruling asks for both, and the unit test pins the `-u` on every set (plant R03 below).

**(2) `EARLY_CONTROLS` in `judge_control` is right as written.**
- **What it does** (`restore_check.py:129-130`, `:252`): `d_restore_early` is judged for `ctl_early` and `ctl_unguarded` and left out of the other four restore controls.
- **Both directions are tested:** a missing early line, an extra line, and each of the two names taken out of the tuple (plants R06 to R08).
- **The exclusion now hides nothing** (L1 below).

**(3) The fake's default, the swapped assertions and the reworded texts match the kernel.**
- **The default.** `canmount_mounts = False` is now the default (`test_restore_check.py:66-69`), as on ZFS 2.4.1.
- **The default path asserts the kernel's split.** It expects `by_canmount 0 explicit 7` (`:414`) and `'7 mounted: 0 by setting canmount, 7 with zfs mount'` (`:517`). It also pins the order of the step's `zfs mount` calls, parents first (`:415-418`).
- **The other behaviour is a named variant:** `test_a_zfs_whose_canmount_mounts_leaves_the_mount_step_nothing`. It also checks that no `zfs mount` is run in that case.
- **The texts.** `restore_agent.py:24-30` and `:571-574`, the workflow header (`:26-27`) and the fake's comments now say that setting `canmount=on` mounts nothing on ZFS 2.4.1, as the lead's 80dce71 does. No text in the rig still says it mounts.

### New points (both low, neither blocks)

**L1 (low, suggestion). The `d_restore_early` exclusion for the other controls is no longer needed.**
- It came in at 22afd50, when the properties step mounted `m` and `m/i` in every restore.
- Under the guards, every restore control other than the two early ones shows `mounted_early 0` on both images:
  - `ctl_rollback`;
  - `ctl_destroys`;
  - `ctl_renames`;
  - `ctl_properties`.
- So if `d_restore_early` were judged for every control, `EXPECTED` would not change, and every control would be exact on every line. The docstring's "a control that one line fewer or one line more catches is a FAILED line" would then hold without a carve-out.
- Taking it means deleting `EARLY_CONTROLS` and its filter, and the one assertion that pins the exclusion (`test_judge_control_both_ways`, the `ctl_rollback` with `d_restore_early=['x']` case).
- It can wait for the next change to the rig.

**L2 (low, the fake's fidelity). `FakeZfs`'s `zfs mount` mounts a dataset whose `canmount` is `off`. ZFS refuses that.**
- **The fake** (`test_restore_check.py:294-297`) mounts it.
- **ZFS** gives an explicit `zfs mount` of such a dataset an error, "'canmount' property is set to 'off'", with exit 1. That is from `zfs_main.c`'s table for an explicit mount, as I recall it; I did not run it.
- **What this hides.** A stand-in that forgot to set `canmount` back would get past the fake's mount step. The kernel would stop it at `zfs mount`, with exit 2.
- **It is caught anyway.** The plant that drops the `zfs set canmount=` of the mount step (R14) is caught by other assertions, so nothing is uncovered today.
- **Fix:** a one-line refusal in the fake.

### Gemini

Gemini's review of 40e6db6 found nothing to fix, and I found no defect it missed. L1 and L2 above are the only points I add.

### Local checks

- **`python3 tests/kernel/test_restore_check.py`: 58 tests, OK.**
  - As an unprivileged user, in a private mount namespace with `/alt` hidden and unwritable. Nothing was left in the temporary directory.
  - As root, with no bytecode cache read or written.
- **`bash tests/kernel/test_restore_record.sh`:** all passed. It includes the new check that pins the nudge's `|| rig_error`.
- **`bash -n` and `shellcheck` 0.9.0** on `restore-record.sh` and `test_restore_record.sh`: clean.
- **Plants: 24, all caught.** Each was made one at a time on a scratch copy. After each, the file was restored and the unit and textual tests were run with no bytecode cache.
  - `--unguarded` and its guards (R01 to R05):
    - R01: the flag keeps `canmount=off`;
    - R02: the flag keeps `-u`;
    - R03: `-u` dropped always;
    - R04: `canmount=off` dropped always;
    - R05: the flag taken by `browse`.
  - The judge and the controls (R06 to R11):
    - R06: `EARLY_CONTROLS` without `ctl_unguarded`;
    - R07: `EARLY_CONTROLS` empty;
    - R08: `d_restore_early` judged for every control;
    - R09: `ctl_unguarded`'s `EXPECTED` widened;
    - R10: `ctl_unguarded` run without its flag;
    - R11: `ctl_early` back to `--skip properties`.
  - The fake's default flipped back (R12).
  - The mount step (R13 to R15):
    - R13: no `zfs mount`;
    - R14: `canmount` not set back;
    - R15: children first.
  - The looks after each set and inherit removed (R16, R17), and `look` blind (R24).
  - Earlier plants, re-anchored to the new code (R18 to R23):
    - R18: the nudge's `|| rig_error` replaced by `|| true`, Q24 last time, now caught by `test_restore_record.sh`;
    - R19: the four non-inheritable properties inherited;
    - R20: `local_as_restored` taking any `canmount`;
    - R21: `judge_control` satisfied by a superset;
    - R22: the premise held against the snapshot's group instead of the hold's;
    - R23: course verdicts as INFO.
- No Rust changed, so I did not run fmt or clippy.

### CI on 40e6db6

At 04:16 UTC all 67 check runs on the head had completed. None failed: 62 succeeded, 4 were skipped and 1 was cancelled.

- **Cancelled:** the restore rig's push run 47028620826. The pull request's run 47028626800 replaced it.
- **Skipped:**
  - `Publish badges` in `coverage`;
  - `lint`, `test` and `unit-arm64` in `skyzfs-ci` (47028620844). All three ran green in `ci` (47028626662).
- **Green, every job:**
  - the restore rig 47028626800, with the unit job and both kernel jobs;
  - `ci` 47028626662;
  - `coverage` 47028626721;
  - `e2e` 47028626834;
  - the daemon rig 47028626782;
  - the agent rig 47028626691;
  - the cut rig 47028626671;
  - the cut rig through the daemon 47028626770;
  - the replay rig 47028626791;
  - the publish rig 47028626653;
  - the node B rig 47028626622;
  - the kernel probe 47028626668.

Of the rigs, I read only the restore rig's tables. For the others I read only that every job succeeded. Nothing in this commit touches what they drive.

`zfs-topology` has moved past the base this PR last merged (`f8b0b0d`), but only in docs and `CLAUDE.md`, and it merges cleanly. Nothing the rigs build has changed.

---
_Generated by [Claude Code](https://claude.ai/code)_
