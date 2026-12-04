## Review of #229 at 6ce14affa3c5a5fc932b91723ba421d2cf803fb4

### Verdict

- **Nothing in the diff blocks, and it can merge as far as the code goes.** D1, D2, D3, S1, S2, S3 (by the lead's ruling) and N1 are done at 6ce14af. I checked each one against the code, with planted faults, and D1 also on real recordings.
- **The head moved while I reviewed.** be2a66d was pushed at 12:52 UTC. It answers the automated review's two findings at 6ce14af. I read it, ran its tests and planted four faults in it, all caught. It is right, so the verdict carries over to be2a66d. Its CI was still running at 13:01 (see "CI").
- **CI at 6ce14af is green where it finished.** I read the tables of the jobs that ended. The push of be2a66d cancelled two cut rig jobs at 12:52. One of them, ubuntu-24.04-arm, had already written a FAIL line: in `multihost`, the line `cuts` failed on cut 55.
  - That line comes from code this pull request does not touch, and it is no verdict on #229. See O1.
  - Had the job finished, it would have exited 1.
  - Whether it comes back at be2a66d is open.
- **For the lead:** no new decision for #229. O1 is a separate matter for the cut rig.

### 1. The daemon check's window and the no-flush groups

- **What the code does.** In `cut_daemon_check.main`, `noflush_kstats` removes the uncut no-flush groups from `kstats` only. `wrote` keeps them, so they still bound the window (`cut_daemon_check.py:2307-2320`).
- **This cannot add a cut that a correct reference would place.**
  - `noflush_kstats` leaves out only groups that no reference cut has (`left = ... - cut`, `cut_daemon_check.py:1346-1347`). So no cut can sit at a left-out group.
  - The wider window takes in only three kinds of groups:
    - left-out ones;
    - excused ones, where a cut must fail;
    - ones that wrote nothing, where a cut means the kstat or the reference is wrong.
- **On the real recording it changes nothing.** I took `takeover` from the run at this head (ubuntu-26.04 artifact).
  - Session 1's window is 5..284 with the no-flush groups, and 5..281 without them.
  - Groups 282 and 283 wrote nothing, and 284 is a no-flush group.
  - The cuts compared are the same either way, and 103 cuts are covered either way.
  - The other 14 recordings have no no-flush group, and their windows are the same either way.
- **No test pins it.** Trimming `wrote` as well survives every test (plant D4). By the argument above, no verdict depends on it, so I would not add a test.

### 2. Can `takeover` and the upload courses excuse a group, and would a DIFFERS there be false?

ZFS counts a committed group's successful leaf writes. A committed group is excused only if it shows 1 to 3 of them. There are two known ways to get that.

**(a) A synchronous writer's intent-log blocks** land alone in the sync of an otherwise empty group. That was slog's group 40. With no log device, these blocks go to the data device. So any recording with an `fsync` or `O_SYNC` writer through the pool could show it.

- **No course but `slog` has such a writer** (`cut-record.sh:917`).
- **The other writers are `dd` without a sync flag, plus `zpool sync`.** That holds for `bound`, `edges` and `takeover` (`cut-record.sh:1023-1180`), and for the upload courses.
- **`stray`'s `fsync`** is on the raw device, outside ZFS, and is not counted.
- **`ufailed`'s `dd ... conv=fsync`** writes the device directly, not through the pool.

**(b) Failed writes**, which ZFS does not count.

- **A kill or take-over fails nothing.** skyzfsd asks for `UBLK_F_USER_RECOVERY_REISSUE` (`crates/skyzfs-ublk-sys/src/lib.rs:110`), so a `kill -9` or a take-over requeues the requests in flight.
- **`failed`** fails the volume after the pool is exported.

**So a DIFFERS in those courses would not be false.** It would mean the proxy met a case that nothing known explains.

**The run at this head agrees.** In the cut rig on the daemon, `sessions_excused` is 0 in all 38 recordings of its three jobs, `takeover`, `failed` and the seven upload courses included.

**One point for the lead, no change asked.** In the cut rig on the daemon, exit 1 reads as "a verdict against the daemon". For this line that is exact only in case (b), the daemon failing writes.

### 3. S3: `EXPECTED_EXCUSED`

- **The table.** `EXPECTED_EXCUSED = dict({r: 'none' for r in RECS}, slog='any')`, with `ok = not named or want == 'any'` (`cut_check.py:176`, `254-255`).
  - Under `none`, an excused group gives `DIFFERS`, and each `main` exits 1.
  - Under `none` with no excused group, and under `any` either way, the line is as expected.
- **It is one-sided, as `EXPECTED_STALE` is, and that is right.** Group 40 came once. It did not come in the 40 recordings at 158fadb, nor in any recording that ended at this head. Requiring it in `slog` would fail most runs.
- **In `slog`, an excusal still cannot pass a cut at the excused group.** Since D1 such a cut fails `sessions` wherever it falls. What `slog` still accepts is the case the description names: a group whose uberblock writes partly failed. `slog` fails no writes.
- **Recordings outside the cut rig's `RECS`** (`takeover`, the upload courses) get `none` through `.get(name, 'none')`. The test pins `takeover`.
- **Plants E1-E7 were all caught** (part 5).

### 4. S1: a malformed row is the rig's error

- **The rule.** `kstat_groups` raises `RigError` on a row in state C with fewer than 8 fields, or with an `nwritten` or `writes` that is not a number (`cut_check.py:209-212`).
- **`read_kstats` prefixes the file name.**
- **Both `main`s call `read_kstats` inside their `try`.** Its `except RigError` writes the error line and sets exit 2 (`cut_check.py:966-968`, `cut_daemon_check.py:2361-2363`).
- **Other rows are not read.** Rows in other states and the kstat's header are skipped, and a test pins that.
- **No false error on real kstats.** Rows on ZFS 2.2 to 2.4 have 12 fields. Every kstat in the artifacts I read parses: 15 recordings of the daemon run at this head, and the 10 of the cut rig at 158fadb on ubuntu-24.04.
- **One weak spot (S4 below).** The daemon test of a short row cannot tell its error from the next one.

### 5. Do the tests fail when the reading or the wiring is broken? Plants, one at a time

**35 plants at 6ce14af: 32 caught and 3 survived.**

Caught:

- **`read_kstats`**, seven plants:
  - `wrote` without the excused groups;
  - `wrote` unsorted;
  - the file name matched by prefix (`txgs-1.txt.bak` read);
  - the error without its file name;
  - a bad file skipped;
  - the session's key kept as text;
  - excused groups put under session 1.
- **`kstat_groups`**, five plants:
  - a short row skipped;
  - only `writes` checked;
  - only `nwritten` checked;
  - a threshold of more than 4;
  - groups that wrote nothing not skipped.
- **`excused_line` and the table**, seven plants:
  - `ok` always true;
  - `ok` only with no excused group;
  - `ok` only under `any`;
  - an unknown name given `any`;
  - `slog` given `none`;
  - `multihost` given `any`;
  - `DIFFERS` left out of the words.
- **`cut_check.main`**, five plants:
  - DIFFERS not failing the check;
  - a fixed name in place of the recording's;
  - `session_verdicts` without `wrote`;
  - the controls' `session_verdicts` without `wrote`;
  - the controls' `outside_kstat` without `wrote`.
- **`cut_daemon_check.main`**, four plants:
  - the same first three as in `cut_check.main`;
  - `wrote` replaced by the trimmed `kstats`.
- **The window**, four plants:
  - taken from the committed groups only;
  - its low end from the committed groups only;
  - its high end from the committed groups only;
  - `outside_kstat` ignoring `wrote`.

Survived:

- **M6: `rc` set back to 0 after the `if not excused_ok`.** This one is contrived. A source test cannot follow every assignment.
- **D4: no-flush groups trimmed from `wrote` too.** It is harmless (part 1).
- **D6: the daemon `main` swallows the read error.** See S4.

**On real recordings:** run 47311708750's ten recordings on ubuntu-24.04.

- **The plant.** In each session I made the first, the middle and the last committed group excused, by setting its `writes` to 1.
- **With the cut kept,** `sessions` fails in 45 of 45 cases. At 158fadb the first and the last passed (D1).
- **With the cut removed,** it passes in 45 of 45, as designed. Outside `slog`, `sessions_excused` then DIFFERS.
- **As recorded,** all ten pass, and only `slog` has an excused group (40).

**Tests at 6ce14af:** `test_cut_check` (49), `test_cut_daemon_check` (105), `test_cut_daemon_main` (47) and `test_publish_check` (48): OK, 249 as the description says.

- `test_cut_ref`, and the tests of the agent, agent bound, agent retain and node B checks: OK. Those checks import `cut_check` for `RigError` and `POOL` only.
- `flake8` finds no new problem in the changed lines.

### 6. The newer head, be2a66d

It answers the automated review's two findings at 6ce14af. I checked both against 6ce14af first.

**The P2: a session whose every group was excused.**

- **At 6ce14af** such a session was the rig's error (exit 2) before any comparison. I reproduced that. So it could not pass; it only gave the wrong exit code.
- **be2a66d** takes the window from `wrote`. The session is the rig's error only when no group wrote at all. A cut in an all-excused window fails, and no cut passes.
- **No cut cannot pass the whole check.** A session with no cut still fails `import_syncs_before_return`, so an all-excused session with no cut cannot pass the check as a whole.

**The P3: DIFFERS cut off in the summary.**

- **I had found it too.** `cut_summary.py` shows 400 characters of a detail. At 6ce14af, seven excused groups of the usual size pushed `(expected: none; DIFFERS)` past that, and the verdict column held only the count.
- **be2a66d** puts the expectation first, and a test pins eight groups.

**What I ran at be2a66d.**

- **The suites:** `test_cut_check` (50), `test_cut_daemon_check` (105), `test_cut_daemon_main` (47), `test_publish_check` (48) and `test_cut_ref` (41): OK.
- **Four plants, all caught:**
  - the empty check put back on the committed groups;
  - no empty check at all;
  - the expectation moved back to the end;
  - an all-excused session passing whatever its cuts.

### Findings, most severe first

**O1 (observation, outside this diff; for the lead and the cut rig, not for #229).** The rig's judge fails a stale multihost cut whose own copy was overwritten before its flush.

- **Where:** the cut rig at 6ce14af, ubuntu-24.04-arm, `multihost`.
  - `cut_55: FAIL: group 56 at record 1823: group: zdb -t 56 selects (56, 1796387334), not the cut's uberblock`
  - `cuts: FAIL: 83 of 84`
- **I read the job's artifact.** It was uploaded although the job was cancelled.
  - **Record 1790** is a multihost write of group 56: cut 53's state, with a newer timestamp (…335), into label 3's multihost slot.
  - **Record 1791** writes group 57 into the same slot.
  - **Record 1823** is the next flush.
- **What the reference does.** It counts cut 55 at 1823. Record 1791 repeats cut 54's state and marks nothing, so the mark from 1790 stays.
- **What is on disk at that instant.** The rings hold group 56 only in its older copies, with the same root and timestamps …333 and …334.
- **Why it fails.** The judge holds a stale cut to `zdb -t <group>` choosing the cut's own group, timestamp and root (`cut_check.py:741-744`). zdb picks an older copy of the same state, so the cut fails.
- **So the state the cut names is on disk; only its own copy is not.** This looks like a judge too strict for this race: it could compare group and root for a stale cut. It may also be a question for design §5.2: should a stale write that is overwritten before its flush be a cut at all?
- **The rest of `multihost`'s lines** are as expected, `sessions` and `sessions_excused` included.
- **Frequency.** One occurrence that I know of. `multihost` passed on the other images at this head and on all four at 158fadb.
- **Certainty.** High for the sequence of records. The remedy is a decision.

**S4 (suggestion, minor).** Make the daemon test of a short row tell its error from the next one.

- **The test:** `test_cut_daemon_main.py`, `test_a_committed_row_without_its_writes_is_the_rigs_error`.
- **What it checks:** exit 2 and no `sessions` line.
- **Why that is not enough.** A `main` that swallowed the read error would also pass it (plant D6). The empty kstats then end in "no committed group in its kstat", which is exit 2 as well, at both heads.
- **The fix.** Asserting that the rig's error names `txgs-1.txt: a committed group's row` pins the path. The exit code is right either way, so this is cheap insurance, not a defect.

**N3 (nit).** The comment above `EXPECTED_EXCUSED` says "Anywhere else the proxy does not explain it" (`cut_check.py:171-175`). More exactly: no other recording has a synchronous writer. A recording that adds one needs its own row, since its intent-log blocks go to the data device. That is worth one line for whoever adds a course.

**N4 (nit, be2a66d).** In the daemon check, `noflush_kstats` could empty a session's committed groups while `wrote` keeps them. The new message would then say the groups were "each excused" when they were no-flush groups. No recording can do that today: both of `takeover`'s sessions begin with a flushed create or import.

**N5 (nit, description).** It says `test_cut_daemon_main.py` drives an excused group "three ways", then lists four.

### What I could not verify

- **Two of the cut rig's jobs at 6ce14af** (ubuntu-24.04 and ubuntu-24.04-arm) were cancelled before their tenth recording, `full`.
- **No kernel run at be2a66d had ended** when I stopped.
- **I ran no kernel.** The ZFS reasoning is from the upstream `zfs-2.4.1` source, as in the first look.

### CI

Times are UTC on 2026-12-04. I read the tables, not the colour, between 12:28 and 13:01.

**At 6ce14af:**

- **Cut rig, [run 47333123765](https://github.com/skyzfs/skyzfs/actions/runs/47333123765):**
  - **ubuntu-26.04** (12:19-12:48): worst exit 0. 10 recordings, `sessions` PASS in 10, `sessions_excused` 0 in each (`slog` expected `any`, the others `none`). No DIFFERS, FAIL or ERROR. 30 PASS, 27 CAUGHT, 7 NOT_BUILT, 16 SAME.
  - **ubuntu-26.04-arm** (12:19-12:49): worst exit 0, the same. 30 PASS, 29 CAUGHT, 5 NOT_BUILT, 16 SAME.
  - **ubuntu-24.04:** cancelled at 12:52 by the newer push, after 9 recordings. No DIFFERS, FAIL or ERROR in them.
  - **ubuntu-24.04-arm:** cancelled at 12:52 after 9 recordings, with the FAIL of O1. Its other lines are as expected.
- **Cut rig on the daemon, [run 47333123798](https://github.com/skyzfs/skyzfs/actions/runs/47333123798): green.**
  - **ubuntu-26.04** (12:20-12:29): `life` to `failed`, 15 recordings.
  - **ubuntu-26.04-arm** (12:20-12:26): the same 15 recordings.
  - **ubuntu-26.04-upload** (12:20-12:28): `life` and the seven upload courses.
  - **In every recording:** `sessions` PASS, `sessions_excused` 0, every `ctl_*` line as expected, no DIFFERS, FAIL or ERROR, worst exit 0.
  - **`takeover`** leaves out its no-flush groups 284, 288 and 297, as part 1 says.
- **ci:** green. `lint` 12:33, `test` 12:31, `unit-arm64` 12:38, `shellcheck`, `s3-backends`, `chart-lint`.
- **coverage** (12:36) and **e2e** (12:23): green.
- **Cancelled by hand, as the description says:** the kernel jobs of the daemon, replay, publish, restore, node B, agent and cache rigs and the kernel probe. Their jobs without a kernel that ran passed. The push's copies of the cut rig and the cut rig on the daemon were cancelled too.

**At be2a66d, at 13:01:**

- **Cut rig, run 47338244722:** four jobs running since 12:52.
- **Cut rig on the daemon, run 47338244341:**
  - **ubuntu-26.04-arm** (to 12:58), 15 recordings: green, `sessions` PASS and `sessions_excused` 0 in all, with the new words `(expected: …)` first.
  - **ubuntu-26.04-upload** (to 12:57), 8 recordings: green, the same.
  - **ubuntu-26.04:** running.
- **ci:** `lint` and `test` queued, `unit-arm64` running.
- **coverage, e2e and the cache rig:** running.

---
_Generated by [Claude Code](https://claude.ai/code)_
