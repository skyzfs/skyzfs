## Third look at #201, at d351d2050b5bde3802716a1962075b36a9fb6416

**Verdict: nothing blocks the merge.** Every blocking finding of the second look (B7, B8, B9, B10) is fixed and shown, on CI and by plants. So are D11, D12 and D13. What is left is five points that do not block: four test gaps and one guard (N1 to N5, below). None of them changes a verdict the rigs give today.

I formed this view from `git diff 71752fe..d351d20` before I read the answer. That diff is d1c1f33 and the merge of zfs-topology 410feea, which touches `docs/skyzfs-m3-notes.md` only. I also read the rigs' artifacts. Then I checked the answer's claims against both. Its tables match the artifacts.

---

### The second look's findings: settled

#### B7. `aboundd` now puts A in one group: fixed and shown

- **Where:** `tests/kernel/bound-record.sh:255-270`.
- **The fix:** `zfs_tune spa_asize_inflation 1` for the kept files and A only. The `dmu_tx` kstat is read before and after.
- **Certainty:** certain, from the artifact of part `bd`: [run 47074831179](https://github.com/skyzfs/skyzfs/actions/runs/47074831179), job 144146254851, 26.04, one run.

**What the run shows.**

- **`premise_one_group` is ok.** Cut 19's map has 107670 blocks; A has 106496.
- **`b/txgs-held.txt`.** Group 41 has 442287616 dirty bytes and 441139200 written. That is A and the kept files in one group.
- **The cap B7 named shows in the same file, before the tune.**
  - The filler, written at the default of 24, took 13 groups: 12 to 24.
  - Each group's size fell from 36865536 to 20463616 dirty bytes. The pool had 855072768 bytes available, and 855072768 / 24 is 35.6 MB.
  - Once tuned, A's 416 MiB went in one group.
- **The `dmu_tx` kstat** (`b/dmu_tx-before.txt`, `b/dmu_tx-after.txt`):
  - `dmu_tx_assigned` went from 3091 to 6498, that is 3407 transactions.
  - `dmu_tx_quota` stayed at 12. Those 12 waits are the filler's, counted before the tune.
  - Every other wait counter is 0.
  - `obs_dmu_tx` says "3407 transactions assigned; no wait counted".
- **Every line of `aboundd/results.tsv` holds.** That includes `pin_handover`, which finds 42309 of 42309 blocks differing, and `ctl_handover`, caught at copies (zdb aborted on the damaged image, which was not imported).

**The answer's weakness is real but small.** The first read after the thaw counted two commits, so `pin_delta` judged only `uploaded_whole`. That counter was unchanged across both commits, so U did not go up whole. `pin_handover` shows the handover from the published content. All of this rests on one run.

#### B8. The dropped map is a verdict now: fixed

- **Where:** `tests/kernel/agent_bound_check.py:697-711`.
- **Certainty:** certain, by reading and by plants 7 to 12.
- **What changed:**
  - `pin_handover` (server) is FAILED when snap/T holds the base's content in every block of `only1`.
  - `ctl_handover` is then INFO "not built", and not a premise.
  - "Not built" is an ERROR only when `only1` is empty.
- **The scenario of the second look.** `ABANDONED_MAP_DROPPED` gives `pin_handover` FAILED, `pin_carried` FAILED and exit 1. The test `test_a_snapshot_with_the_base_in_every_block_only_c1_named_fails` pins it. Four of the plants fail it: `pin_handover` never failing, `not only1` turned back into `not n`, the INFO made a premise again, and the control built although `n` is 0.

#### B9. One node B path: fixed

- **Where:**
  - `tests/kernel/powercut_check.py:457-470` (`PowerCut.nodeb`);
  - `tests/kernel/agent_bound_check.py:564-582` (`nodeb_pins`);
  - `tests/kernel/nodeb_check.py:383-400` and `:402-487`.
- **Certainty:** certain, by reading, by plants 13 to 29, and by the dispatch run.

**What the code does now.**

- A real prefix and the control both take zdb first.
- A zdb abort is the copies stage's failure on either one.
- A kernel step that does not end is the failure of its stage (`Seen.hung`), and the pool is not touched again: no umount, no export. In the power-cut rig, `pc['abort']` then stops the run, and the prefix fails at `node B`, which is exit 1.
- In the agent rig, `pin_nodeb` FAILED is a free pin (D11), so exit 1. `ctl_digest` and `ctl_handover` are ERROR "not tried".

**The power-cut dispatch** ([run 47074959493](https://github.com/skyzfs/skyzfs/actions/runs/47074959493), full budget, one run per image):

| image | prefixes | `pin_every_prefix` | `ctl_map` |
|---|---|---|---|
| 26.04 (job 144152122148) | 21: 18 of 18 flush boundaries, 2 syncs, the end | ok | CAUGHT at copies (6 of 176 copies fail, in 3 blocks; not imported) |
| 26.04-arm (job 144152122258) | 16: 13 of 13 flush boundaries, 2 syncs, the end | ok | CAUGHT at copies (10 of 180 copies fail, in 5 blocks; not imported) |

- Every prefix in `prefixes.json` has `nodeb_stage` null.
- `dmesg.txt` on both images has no hung task, BUG or oops.

**A trade-off to note, not a finding.** A zdb abort on a published image is now a verdict against the daemon. A zdb bug on a whole image would read the same way. This follows the replay rig's rule for `ZDB_ABORT`, and it is what B9 asked for.

#### B10. `test_cut_record.sh`: fixed and green in CI

- **Where:** `tests/kernel/test_cut_record.sh`.
- **The lint job's log** (job 144146188955) has these lines, then "all passed":
  - "ok record() sets the courses' settings: bound's, abound's and aboundd's"
  - "ok aboundd: --zero-fill"
- **Plant 50:** dropping `--zero-fill` from `aboundd` in `cut-record.sh` fails it.

#### D11. The precedence: fixed

- **Where:** `tests/kernel/agent_bound_check.py:150` (`FREE_PINS`), `:430-431` (`rc`) and `:445` (`holds`).
- **Certainty:** certain, by reading and by plants 1, 2, 4, 47 and 48.
- **The rule now:**
  - `course_PIN` and the three free pins beat a failed premise.
  - The other pins rest on the premises.
  - The module's docstring states it.
- **Test gaps:** N1.

#### D12. An error outside `make` keeps the earlier verdicts: fixed

- **Where:** `tests/kernel/powercut_check.py:614-631` (`check_plan`), `:700-713` (`judged_so_far`) and `:802-807` (`main`).
- **Certainty:** certain, by reading and by plants 30 to 34.
- **How it works:**
  - A reset that fails before the control is the control's error, with `abort` set.
  - `control_verdict` reads it as NOT BUILT, because `ctl_bits` is absent. So `ctl_map` is ERROR and `rig_stopped` is ERROR, and a failed prefix still gives exit 1.
- **One guard is missing:** N3.

#### D13. `run()` kills the process group at the limit only: fixed

- **Where:** `tests/kernel/replay_check.py:1236-1250` (`group_left`) and `:1253-1300` (`run`).
- **Certainty:** certain, by reading and by plants 35 to 40 and 51.
- **What it does:**
  - The child leads its own group. `os.killpg` is sent only on `TimeoutExpired`.
  - The wait for the rest of the group ends at the same `end` as the child's wait.
  - Survivors go into `LEFT_BEHIND` with their state.
- **A command that ends by itself is not touched.** Plant 51 sends the group a kill after a normal end, and it fails `test_run_leaves_alone_what_a_command_that_ended_started`.
- **A pid cannot be reused while the group lives.** While a group member is alive, the kernel keeps the pgid's struct pid, so `group_left` cannot match an unrelated process.
- **A job cancelled from outside.** A signal sent to the step's process group no longer reaches `run()`'s children. This changes nothing that a judge reads, and `ZDB_ABORT`'s reasoning ("the rig never sends SIGABRT") still holds.
- **Test gap:** N2.

---

### Not blocking

#### N1. Two of the three free pins, and the gated pins of `aboundd`, are not pinned by a test

- **Where:** `tests/kernel/test_agent_bound_check.py:376-391`.
- **Certainty:** certain, from plants 3, 5, 6 and 49.
- **The gap.** Only `pin_nodeb` is tested as free, and only `pin_whole` and `pin_first_after` as gated. Each of these changes to `FREE_PINS` passes every test:
  - taking out `pin_no_mismatch`;
  - taking out `pin_published`;
  - adding `pin_delta`;
  - adding `pin_carried` or `pin_handover`.
- **The scenario.** A later edit drops `pin_published` from `FREE_PINS`. Then a publish that fails beside a failed premise reads as exit 2 (the rig's error), and nothing fails.
- **Suggestion:** one table-driven test, with each free pin FAILED beside a failed premise (exit 1) and each gated pin of each course FAILED beside one (exit 2).

#### N2. The wait for the rest of the group after the kill is not tested

- **Where:** `tests/kernel/replay_check.py:1287-1290`.
- **Certainty:** certain, from plant 40. With `while False:` in place of the loop, every test passes.
- **The scenario.** Without the loop, a member of the group that is still exiting when the child is reaped is recorded as left behind. That stops a power-cut run as "the machine is not clean" when it is clean.
- **The code is right today.** The tests do not hold it there.

#### N3. `judged_so_far` passes on an exception from `judge()`

- **Where:** `tests/kernel/powercut_check.py:707`, called from `:804` and `:807`.
- **Certainty:**
  - that it passes the exception on: certain. With `judge` stubbed to raise `KeyError`, `judged_so_far` raised `KeyError`.
  - that it can happen in a run: low. I found no result of `one()` that makes `judge()` raise.
- **The scenario.** A fault in `judge()` raises in `main`'s last `judge` call. The handler calls `judge()` again and the same fault raises again. `main` then ends in a traceback:
  - Python exits 1, which reads as "a verdict against the daemon";
  - neither `results.tsv` nor `summary.md` is written.
  - At 71752fe the same fault gave exit 2 with a `rig` line.
- **Suggestion:** call `judge()` inside `judged_so_far` under `try`/`except Exception`, and fall back to the `rig` line alone.

#### N4. `pin_handover` could require every block of `only1`

- **Where:** `tests/kernel/agent_bound_check.py:705-708`.
- **Certainty:** that the stricter pin would hold: high. The run had 42309 of 42309, and these blocks are random data.
- **The gap.** "At least one block differs" lets a partly handed map pass when the blocks it lost are A's, which are free in T.
- **What still catches a loss that matters.** A lost block of a kept file would still fail `pin_nodeb`, at copies or at files.
- **Suggestion:** require `n == len(only1)`. Optional.

#### N5. The early return after a hang in `verify_userland_first`

- **Where:** `tests/kernel/nodeb_check.py:397-398`.
- **Certainty:** certain, from plant 20.
- **Effect: none on a verdict.** Removing the return adds a "copies ok" line beside the stage that hung, and zdb had found the copies whole. No test is needed. I note it only because the plant passes.

---

### CI on d351d20, job by job

- **Totals:** 80 check runs: 68 success, 4 skipped, 8 cancelled.
- **The 8 cancelled jobs** belong to the push-event runs that the pull request's own runs superseded (they make `mergeable_state` read "unstable"):
  - 47074819754: agent;
  - 47074819763: power cut;
  - 47074819829: node B;
  - 47074819795: cut.

  Each has a green twin: the pull request's run, or for the power cut the dispatch 47074959493.
- **The 4 skipped jobs** are `skyzfs-ci.yml`'s push-only jobs and "Publish badges".

| what | run | jobs | table |
|---|---|---|---|
| lint, shellcheck, test, unit-arm64 | 47074831192 | 144146188955, 144143235735, 144146189114, 144146189032 | green; `test_cut_record.sh` "all passed" |
| agent rig, ten parts, 26.04 | 47074831179 | a1, a2, b, bd, d, f, fz, k, r, rt | every `results.tsv`: no FAILED, ERROR or MISSED; every control CAUGHT |
| power cut, full budget, dispatch | 47074959493 | 144152122148, 144152122258 | every line holds (above) |
| replay rig | 47074831161 | both layouts, both "through skyzfsd" jobs, both holes | every checked prefix verified; negative controls caught; the daemon jobs say "Exit 0: passed" (pull-request budget, 119 of 2084 and 120 of 2098 prefixes: not design §9's full run) |
| daemon rig | 47074830995 | 24.04 and 26.04 daemon and stand-in, 26.04-arm daemon | "Every pin and every control is as the table `EXPECTED` has it", all five |
| cut, cut-daemon, node B, publish, restore rigs; kernel probe; e2e, coverage | 47074831034, 47074831097, 47074831205, 47074831072, 47074831058, 47074831272, 47074831115, 47074831244 | all | green |

### Local, on d351d20

- **As root:**
  - `test_powercut_check` (66 tests), `test_agent_bound_check` (73), `test_agent_check` (118), `test_nodeb_check` (46), `test_replay` (68), `test_agent_fail_check` (63) and `test_agent_retain_check` (222): OK.
  - `test_bound_record.sh`, `test_cut_record.sh` and `test_agent_record.sh`: "all passed", exit 0.
- **shellcheck 0.11.0** on `git ls-files '*.sh'`: exit 0. `bash -n` is clean on every file.
- **Not as another user.** I did not run these as a user other than root here. CI's jobs run them as the runner's user, and they are green.

### Plants

I planted 52 changes one at a time, each restored before the next. 46 are caught.

| fix | plants | caught | not caught |
|---|---|---|---|
| B7 (tune and kstat order, `dmu_tx` reading) | 41-46 | 6 | |
| B8 (`pin_handover`, `only1`, the INFO, the control caught too early) | 7-12 | 6 | |
| B9 (one path, hang as a stage, no export after a hang, zdb abort on a published image) | 13-29, 52 | 17 | 20 (N5, no effect) |
| B10 (`--zero-fill` for `aboundd`) | 50 | 1 | |
| D11 (`FREE_PINS`, `rc`, `holds`) | 1-6, 47-49 | 5 | 3, 5, 6, 49 (N1) |
| D12 (reset caught, `judged_so_far`) | 30-34 | 5 | |
| D13 (new session, `killpg`, survivors, zombies, group field, normal end) | 35-40, 51 | 6 | 40 (N2) |

Codex had posted no finding on d351d20 when I read the threads.

---
_Generated by [Claude Code](https://claude.ai/code)_
