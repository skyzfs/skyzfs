## Review of #215 at 2f4879dd438b1848f6706b542b31a1644d31907d

**Verdict: nothing blocks the merge.** I found no defect. There are two suggestions (S1, S2) and three nits, and none of them blocks.

- **The turn works, and works for the reason given.** In all nine kernel runs I read (the eight dispatches and this head's own run), the group that was open at the raise closed empty on the old timer: 5.12 s open, 0 bytes written, no cut. C1 is the very next group, and it holds A and the kept files (about 441 MB).
- **The wait cannot hide a split.** `premise_one_group` is computed from the request log alone, and nothing reads `txg-turn.txt`. A split after the turn still reads ERROR, exit 2. The ERROR / FAILED split is unchanged.
- **#206's S1, S2, S3 and the nit are done.** Each plant that passed in that review now fails a test, and so do my plants of the new checks. Three plants of the turn's step pass its tests; they are small and listed under N1.
- **`.55` is right.** On this machine it moves the made-up server's end from about 75 ms to about 175 ms before `serve_wait`'s eighth look, and the early stop is still read as early. Both plants of the early bound are caught.

**How I formed this view.**
- The base is `zfs-topology` at 5c2a754. The branch merged a057245 at ea965ff, and 5c2a754 changes only the notes. The diff `a057245...2f4879d` is three commits and a merge, across 5 files in `tests/kernel/`, with no product code.
- I read the diff, the sync thread of OpenZFS 2.4.1 (the runners' `zfs-2.4.1-1ubuntu5.1`), ran the suites and the plants, and read the artifacts of twelve `bd` runs, all before I read the description.

---

### Findings

**Defects:** none.

#### S1 (suggestion). `txg_turn` reads "the group open now" after the raise, so a turn in between is missed, and the course ends as the rig's error

- **Where:** `tests/kernel/bound-record.sh:215-228`, called at `:293-294`, after the three `zfs_tune` at `:280-287`.
- **The mechanism.** The sync thread reads `zfs_txg_timeout` at the top of each pass of its loop (`txg.c:533` in 2.4.1). The next group opens in `txg_quiesce` (`:402`, `:416`), before the closing group is synced (`:601`). So the group that is open when the timeout is raised still closes on the old timer, as the comment says, and every group whose wait starts after the raise waits on 600 s.
- **The failing scenario.** The open group's old timer runs out after `zfs_tune zfs_txg_timeout 600` and before `txg_turn`'s first `awk` has read the kstat. `txg_turn` then reads the next group as `g0`. That group already waits on 600 s, so no turn comes within `TXG_TURN_S`, and `rig_error` ends `bd` with exit 2: "did not give way to the next 30 s".
- **How likely.** Between the raise and the read are two more `zfs_tune` and the `awk | tail` pipeline. With the same commands on plain files I measured 4.5 to 5.7 ms here, against a cycle of 5.12 s: about 1 run in 1000.
  - A second window, the raise landing while the previous empty group is being synced, is about 75 µs by the kstat (qtime + wtime + stime of an empty group). It ends the same way and is negligible.
- **What it costs.** A spurious exit 2 with a clear message, and 30 s. It cannot pass a split (see (1) below), and it replaces a failure of 1 run in 6. So this does not block.
- **A fix that has no window, if wanted.** After the three `zfs_tune`, run `z 60 zpool sync "$POOL"` instead of waiting.
  - `zpool sync` (without `-f`) is `txg_wait_synced(dp, 0)` (`zfs_ioctl.c:7213`), which syncs the open group and the two after it (`txg.c:714-717`). Each of those passes starts after the raise, so the group open after the sync waits on 600 s, every time, with no wait.
  - On an idle pool the groups it forces write nothing and make no cut (`vdev_label.c:2063-2077`; `-f` would dirty the configuration and write labels). The rig's own `zpool sync` after A shows this in every run: in run 47196017454, groups 43 and 44 wrote 0 bytes, and cut 20 is of group 45.
  - `txg-turn.txt` can still record the open group before and after the sync.
  - Another way: keep `txg_turn`, and take "no turn within the old timer plus a margin" to mean that the open group already waits on the new timer.
- **Certainty:** certain of the mechanism, from the source. The rate is an estimate from a local measurement, not from a runner.

#### S2 (suggestion). `premise_one_group` passes a C1 whose map is empty, and the turn is not in the check's output

- **Where:** `tests/kernel/agent_bound_check.py:684`, `if m1 and len(m1) < a_blocks:`.
- **Why it matters now.** This pull request closes a group on purpose between the freeze and A. The premise therefore rests on "an empty group makes no cut".
  - That holds. ZFS writes no label and no uberblock for a group that changed nothing (`vdev_config_sync` returns early, `vdev_label.c:2063-2077`, unless the pool is multihost), and all nine runs show it.
  - If it ever failed with an uberblock and labels written, the premise would still catch it: a few blocks is fewer than A's.
  - Only a cut with no write in it at all gets through.
- **The failing scenario.** I built that log from the test's fixture: cut 2 is a flush with nothing written before it, and A is in the next cut. The check then reads `premise_one_group: ok` ("cut 2 after the freeze"). The run still ends 2, at `ctl_handover: ERROR` ("not built: no block of cut 2's map was left unchanged by the later writes"). So it is no false pass, but the ERROR names the wrong cause.
- **Suggestions.**
  - Refuse an empty map once `c1` exists. The guard on `m1` seems to be there for `handover_blocks`' early returns, where a fault is already set.
  - Read `txg-turn.txt` into the premise's text, and check that C1's group (the cut line's group, which `records_of` already parses as `txg`) is the second group of the turn.
  - Today the turn is only in the artifact. No line of the check's results shows it, and so neither the job log nor the summary does; I read it from the artifacts.
- **Certainty:** certain, from the made-up log.

#### Nits

- **N1.** When `txg_turn` returns 1 at once (no open group, or an unreadable kstat), the rig's error still says "did not give way to the next 30 s".
  - The test "no open group is 1 at once" does not time it: with the guard on `g0` removed, it passes, 5 s later.
  - Also not pinned by any test: the `|| rig_error` on the call (`|| log` passes every test) and the value of `TXG_TURN_S` (0 passes).
- **N2.** `test_agent_bound_check.py:718` says "a write or a discard". In the records, the flag `discard` is a write-zeroes. A discard is `trim` and changes nothing, as `changed()`'s docstring says.
- **N3.** `bound-record.sh:164-165`: the header breaks its line after "its cut, C1, is the first after".

#### On the description

- **S3** "requires `upload_rule delta` on each commit from the first to the last": the check reads the read's `upload_rule`, which names the last commit. "Each" follows from `uploaded_whole` not moving, as the new note says.
- **#213's S1** "so a slow runner cannot carry it over the limit": the margin is to `serve_wait`'s eighth look, and it is wider, not absolute. "Less likely to" would be exact.
- **"A comment lists the run"**: there is no comment on the pull request yet.
- **The replay rig and the kernel probe** were cancelled about 40 s in, which the description does not say. Neither workflow runs or sources a changed file, so nothing is lost.
- **The eight dispatches** ran abb23bd, before the check's changes in 35e6efe. This head's own run covers those: `pin_delta` printed the new note on the kernel.

---

### The questions I was asked to judge

#### (1) Can waiting on the idle pool's turn hide a split of A?

**No.**

- **What the premise reads.** `premise_one_group` compares cut K0+1's map with A's blocks. The map is every block the request log writes between K0's cut and C1's (`handover_blocks`, `:363`, and `:684`). It reads only the request log, the marks and `fill.txt`. Nothing reads `txg-turn.txt`. So the wait changes when A is written, and not what the premise can see.
- **A split after the turn is still caught.** A split by the dirty data, by a sync from elsewhere or by the quota leaves C1 short of A's blocks: ERROR, exit 2, as before. A group that closed with something written in it would be C1, with a few blocks: ERROR.
- **What `txg-turn.txt` records:** `g0 g s`. That is the group read as open, the first later group seen, and `$SECONDS` between them. The time is in whole seconds, so 0 means under one second.
- **When the turn never comes.** `txg_turn` returns 1 after `TXG_TURN_S`. `rig_error` ends the course 2 with its reason in `recordings.tsv`, and the cleanup puts the three parameters back (`cut-record.sh:375`). The one way a correct pool gets there is S1.
- **On the kernel**, from the artifacts. `g0` is the group read as open, `g` the next, and "C1" the group of cut 19 in the request log.

| run | `txg-turn.txt` | `g0` in the kstat | `g` in the kstat | C1's group | `premise_one_group` |
|---|---|---|---|---|---|
| 47196017454 | 41 42 4 | 0 B, open 5.120 s | 441151488 B | 42 | ok, 107670 blocks |
| 47196099278 | 42 43 3 | 0 B, 5.120 s | 441151488 B | 43 | ok, 107673 |
| 47198001679 | 42 43 5 | 0 B, 5.120 s | 441126912 B | 43 | ok, 107670 |
| 47200753319 | 40 41 1 | 0 B, 5.120 s | 441114624 B | 41 | ok, 107667 |
| 47203532901 | 42 43 3 | 0 B, 5.120 s | 441151488 B | 43 | ok, 107670 |
| 47204314051 | 42 43 5 | 0 B, 5.121 s | 441163776 B | 43 | ok, 107673 |
| 47205297915 | 40 41 0 | 0 B, 5.119 s | 441151488 B | 41 | ok, 107673 |
| 47206261754 | 41 42 5 | 0 B, 5.120 s | 441139200 B | 42 | ok, 107670 |
| 47209684703 (this head) | 42 43 4 | 0 B, 5.120 s | 441163776 B | 43 | ok, 107670 |

  A's 416 MiB is 106496 blocks. No turn timed out, and every wait is within the old timer.

- **Before the fix**, the same columns show the diagnosis. In each failing run, the group open at the raise closed on the old timer (5.12 s) with part of A in it:

| run | the group open at the raise | the next | `premise_one_group` |
|---|---|---|---|
| 47184130842 | 39: 44507136 B | 40: 397053952 B | ERROR, cut 18 names 10830 blocks |
| 47184577357 (#212) | 41: 118947840 B | 42: 322568192 B | ERROR, cut 19 names 29013 |
| 47198287575 (#210) | 41: 150482944 B | 42: 291033088 B | ERROR, cut 19 names 36709 |

#### (2) Is the premise's ERROR (exit 2) against FAILED (exit 1) kept?

Yes. The pull request does not touch `Judge.premise`, `Judge.rc` or how the premises are called.
- A split A still gives `premise_one_group: ERROR` and exit 2 (`test_a_split_a_is_the_rigs_error`, and the dmu_tx test).
- S3's new fault goes through `holds('pin_delta', ...)`, which is gated: FAILED, exit 1, unless a premise failed.
- The turn's own failure is `rig_error` in the recording: exit 2.

#### (3) #206's S1 to S3 and its nit

Each plant from that review that passed then now fails a test. Every new check also fails its own plants.

- **S1.** The two fixture texts are asserted literally (`test_agent_bound_check.py:635-637`, `:661-662`). `test_last_writes_gives_the_size_of_the_last_write` pins "last", the size, the range and the write-zeroes.
  - Plant 26 of #206 (first write kept) and plant 27 (offset kept) now fail.
  - The fixture alone would still pass plant 26, since each block of cut 2 is written once there. The unit test is what pins it, which is enough.
- **S2.** Against `FreePins` alone, each spelling is now caught statically: `fr'pin_{name}'`, `rf'...'`, `F'...'`, `'pin_' + name`, `'pin_{}'.format(name)`, `'pin_%s' % name`, `'pin_A'`, `"ctl_Z9"`, `'FAILED'` through a module constant, a second `'FAILED'` in a `put()`, and `j.failed = True` outside `holds()`.
  - `setattr(j, 'failed', True)` and `j.failed |= True` still get past the static test. Course tests catch them only because my plant sat on a tested path. These are deliberate ways round, as the last review said, not slips.
- **S3.** The rule is read whatever the count, and the text says first or last. Three plants fail the new test: the rule read only for one commit (the old code), "first" always, and `== 'whole'` instead of `!= 'delta'`.
  - On the kernel, `pin_delta` judged two commits with the new note: "uploaded_whole unchanged across it and the last by rule delta".
- **Nit.** The slice is taken once, inside `equal_said`. Fixing the looked-up slice at five, the said slice at five, or the ellipsis at five each fails the new test.

#### (4) Is `.55` right?

Yes.
- **On this machine**, with the harness's own made-up server and `serve_wait`, timed from the TERM, 30 runs at each value:

| sleep | the server ended | `serve_wait` read it at | margin before that look |
|---|---|---|---|
| `.65` (before) | 1685 to 1693 ms | 1763 to 1767 ms (the eighth look) | 72 to 80 ms |
| `.55` (this head) | 1584 to 1591 ms | 1763 to 1768 ms (the eighth look) | 173 to 180 ms |

- **The other side.** The seventh look comes at about 1513 ms, about 70 ms before the server ends. If a run ever reaches it, the stop is read near 1.5 s, still early, and both of the harness's checks still pass.
- **Still caught when planted.** Over 10 runs each of the early scenario:
  - the rig's lower bound (`ms >= limit`) replaced by `true`: the early stop read as PASS 10 of 10, so the harness line fails every time;
  - the old 250 ms slack put back: read as PASS 10 of 10, also caught.
- **The loop.** `bash tests/kernel/test_daemon_forced.sh`, ten runs in a row: 10 of 10 "all passed", about 215 s each, and "a stop that ends just under its limit fails" and "under the limit" ok in every run.
- **Under load** (four busy loops on four CPUs, load average 4), 30 runs at each value:

| sleep | the server ended | read at | margin before that look |
|---|---|---|---|
| `.65` | 1675 to 1704 ms | 1778 to 1796 ms (the eighth look, 30 of 30) | 76 to 117 ms |
| `.55` | 1559 to 1607 ms | 1780 to 1788 ms (the eighth look, 30 of 30) | 176 to 229 ms |

  No run reached the seventh or the ninth look, and the early stop was read as early 60 of 60. Under load the end spread over 48 ms, and the margin at `.55` stayed above 170 ms. This machine is not a runner, so the rate on CI is not measured here.
- **On CI**, the daemon rig's no-kernel job ran the harness at this head: "a stop that ends just under its limit fails" ok, "under the limit" ok, all passed.

---

### CI on 2f4879d, job by job

75 check runs: 32 success, 1 skipped ("Publish badges") and 42 cancelled. I read the job logs, as the summaries are not served by the API.

**Agent rig 47209684703 (pull request), every part on ubuntu-26.04:**

| part | lines | FAILED / ERROR / MISSED / NA | worst exit |
|---|---|---|---|
| a1 | ok 151, INFO 40, the three controls caught | 0 | 0 |
| a2 | ok 148, INFO 38, the controls caught | 0 | 0 |
| b | ok 10, INFO 3 | 0 | 0 |
| bd | ok 14, INFO 4 | 0 | 0 |
| d | ok 96, INFO 15, the controls caught | 0 | 0 |
| f | ok 21, INFO 8 | 0 | 0 |
| fz | ok 21, INFO 8 | 0 | 0 |
| k | ok 1077, INFO 114, the controls caught | 0 | 0 |
| r | ok 99, INFO 10, the controls caught | 0 | 0 |
| rt | ok 131, INFO 3, CAUGHT 3 | 0 | 0 |

- In `bd`: `premise_one_group` held with 107670 blocks in cut 19's map against A's 106496; `txg-turn.txt` reads `42 43 4`, and cut 19 is of group 43 (the table under (1)).
- `pin_delta` judged two commits with the new note; `pin_carried` held with 118133 blocks put against 116429 changed; `pin_handover` held at 42487 of 42487; `ctl_handover` was caught at copies.
- The logic job ran `test_agent_bound_check.py` (80 tests) and `test_bound_record.sh`, both green.

**Daemon rig 47209684682.** "the table and its judge (no kernel)" passed, and it runs `test_daemon_forced.sh`. The five kernel jobs were cancelled once it had passed, as the description says. This pull request changes no step of the rig itself, only its harness, so nothing is lost.

**Cancelled, and why that is harmless.**
- The replay rig 47209685018 and the kernel probe 47209684626 were cancelled about 40 s in. Neither runs nor sources a file this pull request changes.
- The eight push runs of the branch (47209538953 to 47209539397) were cancelled. For the agent and cache rigs, the pull request's own runs cover the same tree.
- The cut, cut-daemon, publish, restore and node B rigs source `bound-record.sh` through `cut-record.sh` on every course, but their pull-request paths list `cache-record.sh` and not `bound-record.sh`, so none ran here. This change adds only a constant and a function at the file's top level, and nothing runs when the file is sourced. The cache rig, which does list it, ran and passed on both images. The gap in those path lists is older than this pull request; it may be worth one line each some day.

**Others:** ci (lint, shellcheck, test, unit-arm64, chart-lint, s3-backends), coverage and e2e-tier-a are green.

**On GitHub:** #215 has no review and no comment yet, and no Codex finding.

---

### Run locally on 2f4879d

- **Python:** every `tests/kernel/test_*.py`, 26 files, each run by its exit code.
  - 25 exit 0, among them `test_agent_bound_check.py` (80 tests) and `test_agent_check.py` (118).
  - `test_restore_check.py` fails one test, only because this shared machine has a stray `/alt/skzcut`, as in the last reviews. This pull request does not touch restore.
- **Shell:** these all passed: `test_bound_record.sh` (with its five new lines), `test_agent_record.sh`, `test_cut_record.sh` and `test_cache_record.sh`, which source or cut from `bound-record.sh`.
- **shellcheck 0.9** on the three changed shell files: info-level notes only, on unchanged lines of `test_daemon_forced.sh`. CI's shellcheck is green.

### Plants

Each plant was applied alone in a separate worktree and restored, with no bytecode cache written, and the tree was clean after each.

| # | plant | result |
|---|---|---|
| 1 | `last_writes` keeps the first write (#206's plant 26) | caught: the new unit test |
| 2 | `last_writes` keeps the offset (#206's plant 27) | caught: the unit test and both handover tests |
| 3 | `last_writes` ignores write-zeroes | caught: the unit test |
| 4 | `last_writes` from LO, not LO+1 | caught: the unit test |
| 5 | `last_writes` to HI-1 | caught: the unit test |
| 6 | the caller's range over cut 2 to U | caught: both handover tests |
| 7 | the looked-up slice fixed at five (the nit) | caught: the unit test |
| 8 | the said slice fixed at five | caught: the unit test |
| 9 | the ellipsis at five | caught: the unit test |
| 10 | the rule judged for one commit only (S3 reverted) | caught: the two-commit test |
| 11 | the text says "first" always | caught: the two-commit test |
| 12 | the rule tested `== 'whole'` | caught: the two-commit test |
| 13-20 | a new pin spelled `fr''`, `rf''`, `F''`, `+ name`, `.format`, `%`, `'pin_A'`, `"ctl_Z9"` | caught by `FreePins` alone, and by 12 course tests in the whole file (the refusal) |
| 21 | `'FAILED'` through a module constant | caught by `FreePins` alone |
| 22 | a second `'FAILED'` through `put()` | caught by `FreePins` alone |
| 23 | `j.failed = True` outside `holds()` | caught by `FreePins` alone |
| 24 | `setattr(j, 'failed', True)` | passes `FreePins`; caught by course tests (a deliberate way round) |
| 25 | `j.failed \|= True` | as 24 |
| 26 | `txg_turn` compares with `-ge` | caught: two `txg_turn` lines |
| 27 | `txg_turn` reads state C for O | caught: two `txg_turn` lines |
| 28 | the turn taken before the raise | caught: the order line |
| 29 | `txg_turn` without its time limit | the test hangs (killed at 300 s): caught, if slowly |
| 30 | the guard on `g0` removed | **passes**, 5 s slower (N1) |
| 31 | `\|\| rig_error` on the call made `\|\| log` | **passes** (N1) |
| 32 | `TXG_TURN_S=0` | **passes** (N1) |
| 33 | the rig's early bound `ms >= limit` removed | caught 10 of 10 by the early scenario |
| 34 | the early bound's old 250 ms slack put back | caught 10 of 10 |

---
_Generated by [Claude Code](https://claude.ai/code)_
