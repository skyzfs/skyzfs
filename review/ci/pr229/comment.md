## Review of #229 at 158fadb026d661218fcc789fcd59889a17e0c4f5

**Verdict: nothing I found blocks the merge. It can merge once the author has answered the two P2 findings of the automated review already on the pull request. I would fix the first of them here (D1).**

- **CI is complete and green at this head, and I read the tables, not the colour.** See "CI at 158fadb" at the end.
  - The cut rig: four of four record jobs. Every recording passes, nothing is excused, and every control is as `EXPECTED`.
  - The cut rig on the daemon: three of three jobs.
  - `ci`, `coverage` and `e2e`.
  - No kernel run at this head excused a group. The new path has run only in the tests and in my replay of the failing run's recordings.
- **The proxy holds where it matters.** If a group wrote its uberblock, ZFS's count for that group is at least 4, unless some of those writes failed. So excusing a group cannot hide a missed cut. If the proxy is wrong, the result is a false FAIL (`sessions` fails when nothing is wrong), the same as before this pull request. Details in part 1.
- **The P2 findings already posted.** I confirm both on the real recordings. I would fix the first one (D1) in this pull request: it is a few lines. Neither blocks on its own.
- **My own findings** are low (D2, D3), plus suggestions.
- **The head did not move while I reviewed.** It is 158fadb, one commit on `zfs-topology` at 6281974, which is still that branch's tip.
- **How I reviewed.** I read the diff, the check and the design before the description. I checked the reasoning against the ZFS 2.4.1 source (tag `zfs-2.4.1`). I counted writes per group on 14 real recordings. I planted faults on those recordings' fixtures and in the code, one at a time.

---

### 1. Is "4 writes or more" a sound proxy for "an uberblock was written"?

**How ZFS 2.4.1 fills the `writes` column of the `txgs` kstat:**

- **The window.** The column counts the leaf writes that completed between just before `spa_sync` and just after it, over every vdev in the pool, the log device included (`txg.c:600-604`, `spa_stats.c:423-442`).
- **What counts as one write.** A write counts only if it succeeded (`io_error == 0`, `vdev.c:5064`). A write that the queue merged into an aggregate is not counted; the aggregate counts once (`ZIO_FLAG_IO_BYPASS`, `vdev.c:5084`). Only writes of a queued priority count (`vdev.c:5132`).

**When a group writes an uberblock, and where:**

- **When.** Only if the root block pointer changed, the configuration is dirty, or multihost is on (`vdev_label.c:2071-2076`).
- **How many writes.** Every writable leaf of the chosen top-level vdevs gets one write per label: 4 (`vdev_label.c:1791`). They go at `ZIO_PRIORITY_SYNC_WRITE`, so they are counted. Their slots are 252 KiB apart, so no aggregate holds two of them.
- **Which vdevs.** With a clean configuration, up to three random top-level vdevs that are not logs (`spa.c:10753-10776`). With a dirty configuration, every top-level vdev, the log device included (`spa.c:10778`).

**What that gives:**

- **A group that wrote its uberblock shows at least 4 writes.** It shows 8 or more on a mirror, or when a dirty configuration also sends the uberblock to the log device. It can show fewer only if some of its uberblock writes failed: ZFS accepts the group after one good write (`vdev_label.c:1853`).
- **There is no layout with logs only.** A pool always has a data vdev.
- **A group with no uberblock shows whatever else finished in its window.** That means intent-log blocks (on the log device, or on the data device when the pool has none) and MMP writes. MMP writes come only with multihost, and there every group writes an uberblock anyway.

**What the real recordings show.** I read 14 jobs' recordings: all four images of runs 47311708750, 47303345863 and 47297456501, and the two images 47320198961 had finished.

- **6617 committed groups wrote something.**
- **Every group with a cut in its session made 4 writes or more.**
  - Exactly 4: only in `multihost`, 431 groups, each 16384 bytes, which is an uberblock alone.
  - Outside `multihost` the lowest counts are: `autotrim` 19, `life` 20, `full`/`rewind`/`rewindf`/`rewindsync` 21, `config` 22, `slog`/`stray` 23.
- **Exactly one group wrote and has no cut:** `slog` on ubuntu-24.04 in 47311708750, group 40, with 1 write.
- **The description's figures for 47311708750 match** (1886 groups, 122 with exactly 4, one under 4).
- **So the floor fits the data.** Outside multihost it sits well between 1 and 19. In multihost it equals the exact count, which part 2 shows still catches a missed cut.

**When the proxy is wrong, and what follows:**

- **(a) A group with no uberblock that shows 4 writes or more counts as committed.** `sessions` then fails, as it did before this pull request. It never passes because of this (plant F8 below).
  - In `slog` the writer makes one `O_SYNC` write of 4 KiB, then sleeps 5 ms.
  - An empty group's sync took 0.12 ms (group 40's `stime` is 119248 ns). Four intent-log writes inside one such window are unlikely.
  - This is the description's weak case, and it is the safe direction.
- **(b) A group that wrote its uberblock but shows under 4 writes is excused.** That needs ZFS's own count to be under 4, so some uberblock writes must have failed.
  - A write that dm-log-writes or the daemon's request log lost does not change the kstat, which is ZFS's own count. The missing cut is still caught (F1).
  - No course fails writes while a pool is imported. The `failed` course fails the volume after the pool is exported.

---

### 2. Can an excused group hide a real failure of `sessions`?

**How I tested it.** I planted each fault alone and ran the head's `session_verdicts` and `outside_kstat` on real recordings:

- the fixture's records and marks;
- the reference's cuts, rebuilt with `cut_ref` (they equal `cuts.tsv` in every recording);
- the job's `txgs-K.txt`.

| plant | recordings | `sessions` |
|---|---|---|
| F1: the reference misses the cut of a group in the middle of the window | slog, life and multihost from 47311708750 (24.04) and 47303345863 (26.04) | FAIL |
| F4: the window's last cut is missed | the same | FAIL |
| F6: the cut of a multihost group with exactly 4 writes is missed | multihost, both runs | FAIL |
| F7: an extra cut at the excused group 40 | slog, 24.04 | FAIL |
| F8: group 40 shown with 4 writes (the weak case) | slog, 24.04 | FAIL, as before this pull request |
| F2/F5: a cut missed, and the kstat lowered to 3 (or 2) writes for that group | all six | PASS, with the group named |
| the window's first or last group lowered to 1 write, with its cut kept | slog, life, multihost (10 cases) | PASS (D1) |

**Only F2/F5 hide a missed cut.** They need ZFS to count fewer than 4 successful writes for a group that wrote its uberblock, which (b) above says takes failed writes.

**The controls.**

- **`EXPECTED` is unchanged.**
- **Two controls do read the kstat**, against what the description says (D3). `ctl_txg-alone` and `ctl_count-repeats` are judged with `session_verdicts` on the same filtered kstats (`cut_check.py:907-911`).
- **Their verdicts are the same at base and head** on all 14 recordings:
  - `txg-alone` is caught in `rewind` (by the sessions) and in `rewindf` (by `dropped_states`);
  - `count-repeats` is caught in `multihost` and `stray` (by the sessions);
  - both are `same` elsewhere.
- **The cut rig on the daemon.** Its controls compare lists and do not read the kstat. Its run at this head has no `DIFFERS`, `MISSED`, `FAIL` or `ERROR` line.

---

### 3. The wiring tests of both `main`s

**What they pin.**

- One call `kstat_groups(f.read())`, and no `committed_txgs`.
- One `excused_line(excused)`, inside exactly one `put`.

**Where they run.** In `ci`'s `lint` (which ran, since the pull request touches code), in `skyzfs-ci`, and in the rigs' jobs with no kernel.

**Plants, one at a time, with the plant restored after each:**

- **Caught.** These were all caught by `test_cut_check.py`, `test_cut_daemon_check.py` or `test_cut_daemon_main.py`:
  - in `kstat_groups`: a floor of 1, 3 or 5; `>` for `>=`; the old rule; the excused groups not returned;
  - in `cut_check.main`: the line not put; the old reader;
  - in `cut_daemon_check.main`: excused groups never filled; the line not put; the old reader; the excused groups judged after all; the line put only when a group is excused.
- **Not caught in `cut_check.main`** (`test_cut_check.py` passes with each):
  - `kstats[...], _ = kstat_groups(f.read())`: the line then always says "none";
  - the line put only when a group is excused;
  - the excused groups added back to `kstats` before `session_verdicts`, which undoes the change in the very rig that failed;
  - only the first session's excused groups kept.
- **Why the daemon check catches these and the cut rig does not.** In the daemon check, `test_cut_daemon_main.py` drives `main` end to end. In the cut rig, the source test pins the shapes of the calls and not where their values go (S2).

---

### Findings, most severe first

**D1 (defect, low to medium; I would fix it here; it does not block alone). A cut at an excused group passes at the window's edges and fails inside it.**

- **This is the automated review's first P2, already posted on `cut_check.py:821`.** I confirm it on real recordings, not only on the daemon fixture.
- **Where:**
  - `session_verdicts` (`cut_check.py:268`) takes the window from `min(want)` and `max(want)`, and `want` no longer has the excused groups;
  - both `main`s pass the filtered list (`cut_check.py:816-823`, `cut_daemon_check.py:2307-2318`).
- **Scenario.**
  - Lower the first or last group of a session to 1 write and keep its cut. `sessions` passes in 10 of 10 cases: `slog` and `life` sessions 1 and 2 (47311708750, ubuntu-24.04), and `multihost` (47303345863, ubuntu-26.04).
  - The same at group 40 (inside the window) fails (F7).
  - So the kstat and the reference contradict each other, and the result depends on where the group falls.
- **Risk.** Low: it needs the kstat to under-count, as F2 does. It hides a contradiction, not a missed cut. It is still an inconsistency in a judge, and cheap to remove.
- **Fix.** Take the window from every committed group that wrote (committed plus excused), and keep `want` as the committed ones. Then a cut at an excused group fails wherever it falls, and the rest is unchanged.
- **I tried that fix in a scratch copy** (`session_verdicts` given the wider window). The results:
  - the 10 boundary cases fail;
  - the same groups excused with their cut absent still pass;
  - `slog` from 47311708750 as recorded passes;
  - the three changed suites pass.
- **Certainty:** high.

**D2 (low). The stated reason for 4 is wrong for a dirty configuration.**

- **Where:** `cut_check.py:183-184` and the description.
- **The text says** a group writes its uberblock "to the four labels of a data leaf (vdev_config_sync; a log device is never chosen)".
- **ZFS 2.4.1 does otherwise.** It skips log vdevs only when the configuration is clean. With a dirty configuration it writes labels and uberblocks to every top-level vdev, the log device included (`spa.c:10753-10778`). In `slog` that is the first group after the create and after the import.
- **The floor is still right:** the data device still gets its 4. Only the sentence should change, for example: "at least the four labels of each leaf it is written to; with a clean configuration a log device is skipped".
- **One more phrase.** "Every other one made 4 writes or more" (`cut_check.py:185`) reads as "every second one". "All the others" would say what is meant.

**D3 (low; the description). "The controls do not read the kstat" is wrong for two of the five.**

- **Where:** `cut_check.py:907-911`. `txg-alone` and `count-repeats` are judged by `session_verdicts` and `outside_kstat` on the filtered kstats.
- **The conclusion still holds.** Their verdicts are unchanged on the 14 recordings (part 2). The reason given for it should change.

**S1 (suggestion; agrees with the automated review's second P2, on `cut_check.py:199`). A malformed row should be the rig's error.**

- **What happens now.**
  - A committed row with fewer than 8 columns is dropped without a word (`cut_check.py:195`).
  - A row whose `writes` is not a number is excused as "? writes" (`cut_check.py:198-199`).
- **No test covers it.** Changing the guard back to `len(f) >= 6` survives every test, since no fixture has a short row.
- **It cannot happen on 2.2 to 2.4,** whose rows have 12 columns.
- **But a judge should not turn missing evidence into an excuse.** `publish_check.written_groups` already raises `RigError` on a `nwritten` that is not a number (`publish_check.py:1013-1014`).

**S2 (suggestion). Pin the cut rig's `main` by what it does, not by the shape of its calls.**

- **The problem.** The six lines that read the kstats are the same in both `main`s. The source test of `cut_check.main` lets through the four plants in part 3.
- **The fix.**
  - Put the six lines into one function in `cut_check` (for example `read_kstats(rdir) -> (kstats, excused)`), and call it from both `main`s.
  - Test it with files: a kstat with an excused group gives that group in the line and leaves it out of `kstats`.
  - The source test then only needs to see `read_kstats(rdir)` and `put(*excused_line(excused))`.

**S3 (suggestion; a decision for the lead, whose terms these are). Make "a repeat outside `slog` is a finding" mechanical.**

- **The description promises more than the code does.** It says a group excused in a recording with no separate log device "would be reported, not excused again". The code excuses it in every recording alike: an INFO line, and `sessions` passes. Someone has to read that line in each recording of each image.
- **The rig already has this shape for stale cuts.** See `EXPECTED_STALE` (`cut_check.py:131`, `809-813`): `none` everywhere but `multihost`, and anything else is `DIFFERS` with exit 1.
- **The same rule for excused groups:** `none` everywhere but `slog` (`any`), and likewise in the daemon check. That would turn the promise into a verdict.
- **One correction to the promise's reasoning.** A pool with no log device writes its intent-log blocks to the data device. So a synchronous writer there would give the same excusal as group 40. That is not something "the proxy assumes away". Today no recording but `slog` has such a writer.

**N1 (nit).** `test_cut_daemon_check.py:2376`: one blank line before `if __name__` (flake8 E305). CI runs no Python linter.

**N2 (note).** Two other places keep "wrote" as `nwritten > 0`: `publish_check.written_groups` (`publish_check.py:1005-1020`) and `cut-record.sh`'s `groups_written` (`cut-record.sh:816`). Only `rec_slog` has a log device, and none of their courses has a synchronous writer, so nothing changes for them now.

---

### What I ran

- **The tests at 158fadb,** with Python 3.13: `test_cut_check.py` (45), `test_cut_daemon_check.py` (105), `test_cut_daemon_main.py` (45), `test_cut_ref.py`, `test_publish_check.py`, `test_agent_check.py`, `test_agent_bound_check.py`, `test_agent_retain_check.py`, `test_nodeb_check.py`, `test_powercut_check.py` and `test_cache_check.py`: OK.
- **One failure that is mine, not this pull request's.** `test_restore_check.py` fails one test here only because a directory left by an earlier run sits in my container (`/alt/skzcut`). `ci`'s `lint` ran it green.
- **No shell script changed.** CI's `shellcheck` is green.

### What I could not verify

- **The ZFS reasoning is from the upstream `zfs-2.4.1` source.** I did not read the Ubuntu package's patches (2.4.1-1ubuntu5.1). The recordings agree with it on every image.
- **I ran no kernel.** Part 2's plants run the judge on recorded fixtures and kstats.

### CI at 158fadb

Times are UTC on 2026-12-04. I read the tables as each job ended, the last at 11:57. At 11:57 no check run at 158fadb was still running or had failed.

- **Cut rig on the daemon, [run 47323899157](https://github.com/skyzfs/skyzfs/actions/runs/47323899157): green.**
  - ubuntu-26.04: 11:21-11:28.
  - ubuntu-26.04-arm: 11:23-11:31.
  - ubuntu-26.04-upload: 11:21-11:31.
  - `sessions` PASS in every recording: `life` through `failed` in the 26.04 and arm jobs, and `life` plus the seven upload courses in the upload job.
  - `obs_sessions_excused` says "none" in each recording.
  - `takeover` leaves out its no-flush groups as before.
  - Not one `FAIL`, `MISSED`, `DIFFERS` or `ERROR` line. The worst exit is 0.
  - `slog` on the daemon excused nothing in this run.
- **`ci`, [run 47323899154](https://github.com/skyzfs/skyzfs/actions/runs/47323899154): green.** `lint` 11:24-11:37, `test` 11:24-11:37, `unit-arm64` 11:20-11:37, `s3-backends`, `shellcheck`, `chart-lint`.
- **`e2e`: green** (`e2e-tier-a` 11:22-11:26).
- **Cut rig, [run 47323899205](https://github.com/skyzfs/skyzfs/actions/runs/47323899205).** The job with no kernel was green at 11:20.
  - **ubuntu-26.04: green, 11:19-11:48.**
    - In all ten recordings: `cuts` PASS, `sessions` PASS and `import_syncs_before_return` PASS, with `obs_sessions_excused` "none".
    - Every `ctl_*` line is as `EXPECTED`: no `DIFFERS`, `MISSED`, `FAIL` or `ERROR`. `txg-alone` was caught in `rewind` and `rewindf`; `count-repeats` in `multihost` and `stray`.
    - The worst exit is 0.
    - This image's `slog` excused nothing.
  - **ubuntu-24.04, the image that failed in 47311708750: green, 11:19-11:52.**
    - The lines are the same as on 26.04: every recording PASS with "none" excused, every control as `EXPECTED`, and the worst exit 0.
    - Its `slog` excused nothing this time.
    - So no kernel run at this head has excused a group yet. The new path has run only in the unit tests and in my replay of 47311708750's recordings, where group 40 is the one group excused and `sessions` passes.
  - **ubuntu-26.04-arm: green, 11:23-11:54.** The same: ten of ten recordings with `cuts`, `sessions` and `import_syncs_before_return` PASS and "none" excused, the same controls caught, nothing differs, and the worst exit 0.
  - **ubuntu-24.04-arm: green, 11:18-11:56.** The same as ubuntu-26.04-arm.
- **`coverage`: green** (11:23-11:44).
- **The other rigs were cancelled by the author, and that is justified.** The description names them. I checked that none of their checks calls `committed_txgs`, `kstat_groups`, `session_verdicts` or either changed `main`. Their tests with no kernel pass locally, except for the restore check's one failure from my container (above).

---
_Generated by [Claude Code](https://claude.ai/code)_
