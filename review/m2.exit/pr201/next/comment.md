## Second look at #201, at 71752fec39cce9bb9529b1aec47d864093435336

**Verdict: changes requested.** Four findings block the merge:

- B7: `aboundd`, the new course, did not set up its case on its first run (part `bd`, exit 2, three premises ERROR). It cannot on this pool: ZFS caps a group's dirty data at about 1/24 of the free space, and the course fills the pool on purpose.
- B8: under `ABANDONED_MAP_DROPPED`, the fault `aboundd` exists to catch, the course ends with exit 2. `ctl_handover`'s "not built" is a premise, and the dropped map is exactly the state that makes it "not built".
- B9: the power-cut control is now judged by a path the real prefixes do not take. The fault `ctl_map` models can end a real prefix as "the rig's own error".
- B10: CI is red. `test_cut_record.sh` fails, in `lint` and in three "check's logic" jobs.

B1, B2, D5 and D6 are fixed. B3 is fixed for `abound`; the lead's scope for it (`aboundd`) is not yet shown (B7, B8). B4's three cases are exit 1 now; one path of the same kind remains (D12).

I formed this view from `git diff 3059f35..71752fe`, the product code the pins rest on, and the rigs' artifacts, before I read the answer.

---

### Defects that block the merge

#### B7. `aboundd` did not set up its case on its first run, and cannot on a pool this full

- **Where:** `tests/kernel/bound-record.sh:182-184` and `:230-259` (`rec_aboundd`: the fill, then A in one group).
- **Certainty:**
  - the run's result: certain, from the artifact;
  - the cause: high. The groups' sizes match ZFS's worst-case reservation to within 2% at two points.

**What happened.** Part `bd` on 26.04 (run 47063014482, job 144103000835) ended with "worst exit 2":

| line | verdict | what |
|---|---|---|
| `premise_base` | ok | cut 17 committed and idle before the freeze |
| `premise_one_group` | ERROR | cut 18 names 5033 blocks, fewer than A's 106496 |
| `premise_abandoned` | ERROR | no cut abandoned before the thaw (1, 1 before the freeze) |
| `obs_bound` | INFO | 13 files of 32 MiB written; copies 5922816 bytes, the bound 268435456 |
| `premise_seen` | ERROR | no cut under way before the first commit |
| `pin_published`, `pin_no_mismatch`, `pin_delta`, `pin_nodeb`, `ctl_digest` | ok | |

- The first commit after the thaw was C1 itself: `upload_blocks` went from 290606 to 295639, which is +5033, cut 18's map. Nothing was abandoned, so nothing was handed over.
- `pin_first_after`, `pin_held`, `pin_carried` and `ctl_handover` were never reached.

**Why.** `b/txgs-held.txt` holds the dirty bytes of every group:

- The filler (347 MiB) went into groups 10 to 22. The first held 35.2 MB, and each one after held a little less.
- A and the kept files (about 420 MiB) went into 52 groups, 40 to 91. The first held 20.7 MB, and each one after held about 4% less, down to 1.6 MB.

That is a cap of about free space / 24 per group:

- 815 MiB free / 24 is 35.6 MB;
- about 468 MiB free / 24 is 20.4 MB;
- each group then lowers the next group's cap by 1/24.

24 is `spa_asize_inflation`'s default. `dmu_tx_assign` reserves `spa_get_worst_case_asize()` (the size × 24) against the space available (`dsl_dir_tempreserve_space`). Once the open group's reservations reach the free space, the next write waits for a new group (ERESTART), whatever `zfs_txg_timeout` and `zfs_dirty_data_sync_percent` say.

So, at default settings, ZFS never puts A in one group on a pool filled to A + 52 MiB. One group of 416 MiB needs about 10 GiB free.

The rest follows:

- C1 holds about 20 MiB.
- The copies held for C1 cannot exceed its map: about 20 MiB here, against a bound of 256 MiB. The run held 5.9 MB after its 13 writes.
- The 13 writes end with nothing abandoned.

**What would fix it.** I have not tried these.

- Set `spa_asize_inflation` low with `zfs_tune` for A's write only, beside the two settings the course already tunes. I believe the parameter is writable at run time on 2.4; check.
- Or find another way to give the uploading cut at least 256 MiB of map.

In either case, keep `/proc/spl/kstat/zfs/dmu_tx` before and after A in the artifact. Its `dmu_tx_quota` counts these waits, so the next run will show the cause.

#### B8. Under the fault `aboundd` is built for, the course ends with exit 2, not 1

- **Where:** `tests/kernel/agent_bound_check.py:627-631` (`if not n: j.premise_failed = True`), with `Judge.rc` at `:398-403`.
- **Certainty:** high. This is the code path, and I ran it with stubs.

Under `ABANDONED_MAP_DROPPED`, `abandon()` calls `drop_map` instead of `give` (`state.rs:1969-1973`):

- The heir keeps only its own map.
- `Uploadable.base` is still the committed cut K0, and the row names K0, so `judge` (`check.rs:130-139`) says Delta, with no mismatch.
- U goes up as a delta onto K0 without the blocks only C1 named. snap/T therefore holds the base's content in exactly `only1`.

`ctl_handover` then puts the base's content back in `only1` and changes nothing, so n == 0. The judge calls that "not built" and sets `premise_failed`, and `rc` returns 2 before it looks at `failed`.

I built that state from the `Delta` fixtures:

- snap/T: `UPTO_U - ONLY_C1` holds U's content, and the rest the base's;
- `upload_blocks` lowered by `len(ONLY_C1)`;
- node B failing at files, where the kept files' blocks hold the base's content.

The result:

```
pin_first_after ok      pin_held ok      pin_no_mismatch ok      pin_delta ok
pin_carried FAILED [server] the first commit put 7 blocks, fewer than the 13 the request log changes from cut 1 to cut 3
pin_nodeb  FAILED [kernel and server] node B failed at files
ctl_handover ERROR [rig] not built: no block only the abandoned map names differs from the base
rc 2
```

So the one fault the course exists for is reported as "the rig's own error, not a verdict".

`test_a_control_with_nothing_to_damage_is_not_built` pins this. It builds exactly that image with the pins left whole, a state no daemon produces: a daemon that put every block cannot leave snap/T equal to the base in `only1`.

`test_fewer_blocks_put_than_the_log_changes_fails` gets 1 only because its image still holds U's content in `only1`.

**What would fix it.**

- With `only1` not empty, n == 0 is the dropped map's own signature (A and the kept files are random data). Make it a FAILED line, for example `pin_handover`: "snap/T holds the base's content in every block only C1's map named".
- Keep "not built" (an ERROR, not a premise) only for an empty `only1`. That case is better checked in `premise_one_group`.
- Add a test that builds the three effects together, as above.

#### B9. The power-cut control is judged userland-first, the real prefixes kernel-first: the fault the control shows as CAUGHT ends a real prefix as exit 2

- **Where:**
  - `tests/kernel/powercut_check.py:552-554`: `damaged=ctl, userland_first=ctl`, so a real prefix gets both False;
  - `tests/kernel/nodeb_check.py:404-405` and `:433-437`: an import or a read of the files that does not end is a `RigError`;
  - `powercut_check.py:427-429`: `serve` turns that into the prefix's `rig`;
  - `:590-592`: `LEFT_BEHIND` turns it into `abort`.
- **Certainty:**
  - the path: high, from the code and a stub;
  - how often the real damage parks the kernel: medium. One of the two control images seen so far parked it: 3059f35's, MOS damage in the feature ZAP. This round's controls lost an L1 block of a plain file, which does not park it.

`ctl_map` models a daemon that drops the intent map at a start. Node A's pool is whole; the published cut misses blocks.

- On a real prefix with that fault, node A passes, and node B imports the published image in the kernel first.
- If the damage is in the MOS, as at 3059f35, the import parks: `run()` gives 124 and leaves it behind, and `snapshot_files` raises `RigError('zpool import: rig: import timed out')`.
- From there: the prefix is `rig`, the run aborts, and `judge` gives `pin_every_prefix ERROR "no prefix was judged"`, `rig_prefixes ERROR`, `rig_stopped ERROR` and `ctl_map ERROR "not tried"`. **Exit 2.**

I ran `check_plan` and `judge` with a `make` that does exactly that, and got exit 2.

The control, damaged the same way, is judged by zdb first, which is why it says CAUGHT. The control therefore shows that a path catches the fault, but not the path the real prefixes take.

It also disagrees with the rule this PR sets for node A, where an import that does not end is a verdict (`:478-482`).

**What would fix it.**

- Judge every published cut userland-first: node B's `verify` for real prefixes, and `nodeb_pins` in `agent_bound_check.py:512-515`. The same zdb already runs on every prefix, so this only reorders it.
- Make a zdb abort, or a node B import that does not end, on a published cut a node B verdict, then stop the run, as node A's import does.
- Then the control and the prefixes share one path. A test should pin it: `_steps` calls `verify` with the same `userland_first` for a prefix and for the control.

#### B10. CI is red: `test_cut_record.sh` counts two `CREATE_ARGS` lines in `record()`, and 6b9eb0d adds a third

- **Where:** `tests/kernel/test_cut_record.sh:276-277`, against `cut-record.sh:2223`, the `aboundd)` line.
- **Certainty:** certain. I reproduced it locally, as root and as an unprivileged user.

It fails with `FAIL record() sets the courses' settings: bound's and abound's (the agent rig's bound course): got '3', want '2'`, in these jobs:

- `lint` (ci.yml), job 144102959975;
- "the check's logic (no kernel)" in the agent rig (job 144102913030) and the cut-daemon rig (job 144102912919);
- "the agent's and the check's logic" in the publish rig (job 144102913731).

The answer's "shellcheck in CI's form exits 0" is true. This is a different test that also runs in those jobs.

**Fix:** want 3, and add `is "aboundd: --zero-fill" "$(args_for aboundd)" "--zero-fill"`.

---

### Defects that should be fixed (not blocking alone)

#### D11. The precedence the answer describes is not the code's, and the code's rule hides `pin_nodeb` behind a premise

- **Where:** `agent_bound_check.py:398-403`; `test_agent_bound_check.py:382-387`.
- **Certainty:** high.

The answer to B4, and the reply on the D5 thread, say: "a course's own pin that FAILED beats a failed premise, because those pins (`pin_published`, `pin_held`, `pin_no_mismatch`, `pin_first_after`) judge the daemon whatever the premises say". The code does not do that.

- Only a `course_PIN` line from `verdicts.tsv` beats a premise (`course_failed`).
- `pin_*` lines do not. `test_a_premise_that_fails_makes_the_verdicts_rest_on_nothing` asserts rc 2 with `pin_first_after` FAILED.

The code's rule is the right one for the pins that rest on the set-up: `pin_first_after`, `pin_held`, `pin_delta`, `pin_carried` and `ctl_handover`.

It is wrong for `pin_nodeb` and `pin_published`, which hold for any publish. I ran the `Delta` fixtures with A split, which makes `premise_one_group` ERROR (B7 shows that this is ZFS's doing), and node B failing at import:

```
premise_one_group ERROR
pin_nodeb FAILED [kernel and server] node B failed at import
rc 2
```

That is a published snapshot node B cannot import, reported as the rig's error.

**Suggestion:**

- Let a premise gate only the lines that rest on it.
- Correct the answer's text, which the lead will read.

#### D12. B4's shape remains for an error raised outside `make`: earlier verdicts are dropped and the exit is 2

- **Where:**
  - `powercut_check.py:609`: `pc.reset()` before the control, whose `cp` raises `RigError` (`replay_daemon.py:348-350`);
  - `:763-768`: `main`'s `except`, which writes only the `rig` line.
- **Certainty:** high. I ran it with stubs: prefix 1 failed at files, then the reset raised. The result was `results.tsv` = one line, `rig ERROR`, and exit 2.

`one()` catches a `RigError` from `make` only. The reset before the control, or any other exception in a prefix (an `OSError`, a `KeyError`), reaches `main`. `main` never calls `judge`, so `pin_every_prefix FAILED` is lost. A full disk is the likely way in, and this project's runners have filled their disks before.

**Fix:**

- In `main`'s `except`, call `judge(results, ctl, counts, premises)` and add the `rig` line to what it returns.
- Or catch around `pc.reset()` in `check_plan` and set `abort`.

#### D13. `run()` no longer waits for a grandchild, and nothing records one

- **Where:** `replay_check.py:1236-1265`.
- **Certainty:** medium. I found no caller today that leaves a grandchild running.

With the output in a file, `run()` returns once the direct child ends. A grandchild that it started is neither killed nor counted in `LEFT_BEHIND`, so the power-cut rig would not stop for it. Before, such a grandchild held the rig on the pipe, which was visible.

**Suggestion:**

- `start_new_session=True`, and `os.killpg` at the limit.
- Before returning, check that the group is empty, and add it to `LEFT_BEHIND` if it is not.

---

### Gaps in the unit tests

I planted 43 single changes in the judges and in `run()`, one at a time, ran their tests, and restored each. 33 were caught. These 10 survived:

- `powercut_check.py:478` and `:498`: node A's import or files read that does not end, as a verdict. Make either the rig's again, and nothing fails.
- `powercut_check.py:552-554`: the control's `damaged=ctl` and `userland_first=ctl`. Set either to False for the control, and nothing fails. These are the fixes for B1 and D6, and nothing pins them.
- `agent_bound_check.py:638-639`: `ctl_handover` caught at refs or content, which should be a `RigError`. No test.
- `judge_delta`: the rule check and the whole count are each untested alone. `test_a_whole_commit_after_the_base_fails` changes both.
- `aboundd`'s `pin_no_mismatch` over the reads after the thaw. Judge only `status-frozen.txt`, and nothing fails; `abound`'s is pinned.
- `run()`'s bounded wait after SIGKILL. `p.wait()` with no limit passes, because the fake's `wait` raises whatever the timeout.
- `FILES_S` passed as no limit: survives (minor).

The first review's surviving plants each have a test now, and each is caught:

- a file that differs alone;
- `s3_reset`;
- a boot id reused;
- `obs_rules`' count;
- `ctl_digest` caught anywhere.

---

### Answers to what was asked

**(1) Does `aboundd` show the abandoned map's handover to a delta, and can a premise hide a verdict?**

On paper, the design does, with two fixes:

- `pin_carried`'s count (blocks put since the base ≥ |C1's map ∪ every block changed after it up to U|) fails for a dropped map, because the heir's delta lacks `only1`.
- `ctl_handover` builds exactly the dropped map's image.

The mutant reasoning, against the product code:

- `drop_map` leaves a delta onto K0 with no mismatch, so `pin_no_mismatch`, `pin_delta`, `pin_held` and `pin_first_after` all pass.
- `pin_carried` and `pin_nodeb` fail: the kept files' blocks are in `only1`.
- **But a premise hides the verdict: exit 2 (B8).**

Two smaller points:

- `pin_carried` compares counts, not sets. A daemon that uploads trimmed ranges as zero blocks could make up the difference. A comparison of the sets from `uploaded-blocks.tsv`, if it names blocks, would be immune.
- `premise_seen` failed in the real run because the status names `upload_cut 0` in backoff, and the commit came between two reads, 3 s and 4 s after the thaw. With a 416 MiB heir the upload is slower, so this is likely to hold once B7 is fixed.

In practice the course has not yet run its case (B7).

**(2) The exit precedence.**

- A failed premise stays 2, except for `course_PIN` lines. That is right for the pins that rest on the set-up, and wrong for `ctl_handover`'s "not built" (B8) and for `pin_nodeb` and `pin_published` (D11).
- The answer's description of the exception does not match the code (D11).
- B4's three cases in `powercut_check.py` are exit 1 now:
  - every prefix failed, so no control: `test_every_prefix_failed_and_so_no_control_is_still_a_verdict`;
  - a control NOT BUILT beside a failed prefix: `test_a_failed_prefix_beside_a_control_not_built_is_a_verdict`;
  - a later `rig:` failure in `make`: `test_a_later_rig_error_does_not_hide_an_earlier_verdict`.

  Planting `ERROR` before `FAILED` in `exit_code` breaks all three.
- An error raised outside `make` still drops the verdicts (D12).

**(3) `run()` leaves a child behind 10 s after SIGKILL.**

- **Leak.** Yes, by design: a process asleep in the kernel cannot be reaped. CPython's `Popen` keeps the object and reaps it at a later `Popen`, so no zombies pile up.
- **Who stops for it.** Only the power-cut rig reads `LEFT_BEHIND`, and it stops.
  - The agent rig and node B's rig get a `RigError` from `nodeb_check` at the step that timed out, and the course's judge ends there. A later course on the same machine meets the parked import as further timeouts, which are rig errors, not verdicts.
- **The replay rig.** Every 124 from `run()` is a rig stage there (`RIG_RC`, `stage()`), never a verdict or a pass.
  - `leftover()` turns a pool that is still there, or a `zpool list` that times out, into a rig error on the next prefix.
  - The main pass stops at 25 failures.
  - So a parked kernel thread costs at most about 25 × (the limit + 10 s) of rig errors and ends with exit 2, where before it hung the job to its limit.
  - `replay_daemon.py` reads the device through its own `read_bounded`, so the change does not touch the reads the daemon jobs judge.
  - It cannot turn a failure into a pass. A command killed and reaped within 10 s is still 124, a rig stage, as before.
- **Hidden hang.** A hang is no longer silent: the 124 carries the child's state, wchan and kernel stack.
  - What it hides is a grandchild (D13).
  - It also brings a new false stop: a child that takes more than 10 s to exit after SIGKILL, for example one flushing I/O, counts as left behind and stops the power-cut run as the rig's error. That is a stop, never a verdict.

**B1, B2, D5, D6.**

- **B1: fixed as a hang.**
  - The full dispatch (run 47063294870) ended on both images in 9 and 7 minutes.
  - Each control was judged by zdb first, CAUGHT at copies, and not imported.
  - `dmesg.txt` is in the artifact and shows no VERIFY, panic or hung task.
  - Node B's kernel steps have bounds now. `run()` with `KILL_WAIT_S` plays the part of `lim`.
  - See B9 for the real prefixes.
- **B2: fixed.** The `shellcheck` job is green. Locally, `git ls-files '*.sh' | xargs -r shellcheck` with 0.11.0 exits 0, and `bash -n` passes on every script.
- **D5: fixed.** `premise_seen` is INFO with no commit. `test_no_commit_after_the_thaw_fails_without_the_control` and `test_t_not_named_published_fails` catch the old rule.
- **D6: fixed.** `damaged=True` for the control, and CAUGHT only at a stage of the image. It is not pinned by a test (see the gaps).

---

### How I checked

- Read `git diff 3059f35..71752fe`, and the product code the pins rest on:
  - `state.rs` `abandon`, `drop_map`, `map_from`;
  - `check.rs` `judge`;
  - `driver.rs` `uploaded`, `read`.
- Ran the unit tests as root and as uid 1000, with `PYTHONDONTWRITEBYTECODE=1`:
  - `test_powercut_check`, `test_agent_bound_check`, `test_agent_check`, `test_nodeb_check`, `test_replay`, `test_agent_fail_check` and `test_agent_retain_check` all pass;
  - `test_bound_record.sh` passes;
  - `test_cut_record.sh` fails (B10);
  - `test_agent_record.sh` passes as root. As uid 1000 it failed only on a socket path too long for my long temporary directory; the PR does not touch it.
- Ran shellcheck 0.11.0 in CI's form, and `bash -n`.
- Built the stub states of B8, B9, D11 and D12 from the PR's own test fixtures.
- Ran 43 plants (above).
- Read the artifacts of the power-cut dispatch and of agent rig parts `b` and `bd`. I read the tables, not the colour.

### CI on the head (the tables, not the colour)

**The power-cut dispatch (run 47063294870, budget full).** Both images: "every line holds".

| image | prefixes | flush boundaries | ctl_map |
|---|---|---|---|
| 26.04 (job 144106869292, 9 min) | 17, each ok | 14 of 14 | CAUGHT at copies: 10 of 180 copies fail, in 5 blocks of a plain file's L1; not imported |
| 26.04-arm (job 144106869502, 7 min) | 16, each ok | 13 of 13 | CAUGHT at copies: 12 of 176, in 6 blocks; not imported |

- Each run rests on one run per image.
- This round's control damage was in file metadata, not in the MOS. So these runs do not show what 3059f35's control image would do now. The unit tests do.

**The agent rig (run 47063014482).**

- Part `b` (`abound`): every line holds. `pin_first_after` names cut 40, `pin_held` has 40 of 48, and `pin_no_mismatch` and `pin_nodeb` are ok, the latter with 2052 blocks and 2197 copies. `pin_whole` saw two commits in the first read.
- Part `bd` (`aboundd`): exit 2, as in B7.
- Parts a1, a2, d, f, fz, k, r and rt: green. Of those I read only `b`'s and `bd`'s tables.

**The other rigs.**

- The replay rig through skyzfsd, 24.04 and 26.04: exit 0, with 119 of 2036 and 120 of 2062 prefixes (the pull request's budget). The controls `withheld` and `stuck` are caught.
- The replay reference, whole-pool and product layouts: every checked prefix imported and verified. Every control is "as expected".
  - Busy exports: 3 and 5, against 6 and 8 at 3059f35, so the change to `run()` shows no effect there.
- The hole rig: green.
- The daemon rig, five jobs (24.04 and 26.04, each daemon and stand-in, and 26.04-arm daemon): 87 of 87 lines as expected in each. `pin_failed_volume_while_a_request_is_held` is WAITING, as the table expects.
- The cut rigs: green.

**Red:** `lint`, and three "check's logic" jobs (B10).

**Codex:** I found no comment from Codex on this pull request.

---
_Generated by [Claude Code](https://claude.ai/code)_
