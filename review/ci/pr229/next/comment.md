## Review of #229 at be2a66d60960a5bbe9c28e3e2d5a842a5c0a65bd

### Verdict

- **Nothing blocks, and it can merge as far as the code goes.** CI at be2a66d is complete and green; I read it at 13:29 UTC. That covers the cut rig on its four images and the cut rig on the daemon on its three jobs, by their tables, and `ci`, `coverage`, `e2e` and the cache rig. The automated review found nothing more at be2a66d.
- **What is settled.** The two commits since my first look (6ce14af and be2a66d) settle D1, D2, D3, S1, S2, S3 (by the lead's ruling) and N1, and the automated review's four findings. I checked each against the code, with planted faults, and D1 and be2a66d's change also on real recordings.
- **One suggestion on be2a66d (S5), not blocking.** In `slog`, a session whose every group was excused, with no cut in its window, now passes `sessions`. At 6ce14af it was the rig's error. It can hide a missed cut only if ZFS under-counts every group of a session.
- **For the lead:**
  - S5: how far `any` in `slog` should reach.
  - O1: a FAIL in `multihost`, outside this diff. The cut rig at 6ce14af wrote it on ubuntu-24.04-arm before the push of be2a66d cancelled that job.

### 1. The two changes in be2a66d

**(a) A session whose every group was excused.**

- **How it is judged.**
  - `want` is the committed groups, possibly none. The window is `wrote` (`cut_check.py:316-326`).
  - Only a session where no group wrote at all is still the rig's error.
  - With no committed group, any cut in the window fails, and no cut passes with the words "no cut, and no group committed (groups A..B wrote, each excused)".
- **At 6ce14af such a session was the rig's error (exit 2)** before any comparison. I reproduced that, so it never passed. be2a66d gives the automated review's case, a cut at an all-excused group, a FAIL and exit 1. That is right.
- **On real recordings.** I set every committed group of a session to 1 write, in the 15 sessions of run 47311708750's ten recordings on ubuntu-24.04.
  - **With the cuts kept,** `sessions` fails in 15 of 15.
  - **With the window's cuts removed,** `sessions` passes in 15 of 15.
  - **Then `import_syncs_before_return`** still passes in 11 of them: every create session, and `rewindf`'s import, whose cut before the ready mark is the group before the kstat's window. It fails in the other 4 import sessions.
- **Can a real `sessions` failure hide?**
  - **Outside `slog`, no.** Every excused group makes `sessions_excused` DIFFER, and the check exit 1.
  - **In `slog`, only if ZFS under-counts every group of a session while every cut of the session is missed.** Under-counting means failed writes, and `slog` fails none. Then `sessions` passes and so does `import_syncs_before_return` (a create session). Only the count on `sessions_excused` shows it, as expected. That is S5.

**(b) `sessions_excused`: the expectation first, both directions, `slog` only.**

- **The words now begin with the expectation** (`cut_check.py:262`). I checked all four cases:
  - `none`, nothing excused: `(expected: none) none: …`, as expected;
  - `none` with a group excused: `(expected: none; DIFFERS) 1 committed group …`, and the check exits 1;
  - `any` with a group excused: `(expected: any) 1 committed group …`;
  - `any` with nothing excused: `(expected: any) none: …`.
- **`DIFFERS` stays visible in the summary now.** `cut_summary.py` shows 400 characters, and `DIFFERS` now falls within the first 26. I had found the same truncation at 6ce14af: seven excused groups of the usual size pushed it out.
- **The rest of the list.** The summary still cuts a long list short, but `results.tsv` in the artifact keeps every group.
- **The table is unchanged.** It is `none` everywhere but `slog`, and `none` for the daemon's courses outside the cut rig's `RECS` (`takeover`, the upload courses), through `.get(name, 'none')`.
- **One-sided, as `EXPECTED_STALE` is, and that is right.** Group 40 came once. It did not come in the 40 recordings at 158fadb, nor in any recording since. Requiring it in `slog` would fail most runs.
- **The tests pin each case:** the order, `DIFFERS` with eight groups inside 400 characters, every name but `slog` plus `takeover` differing, and both `main`s' exit codes.

### 2. The window (D1) and the daemon check's no-flush groups

- **The window is every group that wrote** (`read_kstats`' `wrote`), in both checks and in the cut rig's controls.
- **On real recordings, at be2a66d as at 6ce14af.** I made the first, the middle and the last committed group of each session excused (run 47311708750, ubuntu-24.04).
  - **With the cut kept,** `sessions` fails in 45 of 45. At 158fadb the first and the last passed.
  - **With the cut removed,** it passes in 45 of 45, as designed.
- **The no-flush groups.** In `cut_daemon_check.main`, `noflush_kstats` trims `kstats` only, so the no-flush groups still bound the window (`cut_daemon_check.py:2307-2320`).
- **That cannot add a cut that a correct reference would place.**
  - The groups left out are exactly the ones no reference cut has (`cut_daemon_check.py:1346-1347`).
  - The wider window takes in only three kinds of groups:
    - left-out ones;
    - excused ones, where a cut must fail;
    - ones that wrote nothing.
- **On `takeover` from the cut rig on the daemon at 6ce14af:**
  - The window is 5..284 with the no-flush groups and 5..281 without them; 282 and 283 wrote nothing.
  - The cuts compared are the same, and 103 cuts are covered either way.
  - The other 14 recordings have no no-flush group, and their windows are the same either way.
- **No test pins it** (plant D4 survives). No verdict depends on it.

### 3. Can `takeover` and the upload courses excuse a group?

ZFS counts a committed group's successful leaf writes. A group is excused only if it shows 1 to 3 of them. There are two known ways.

**(a) A synchronous writer's intent-log blocks** land alone in an otherwise empty group's sync. That was `slog`'s group 40. With no log device, these blocks go to the data device.

- **Only `slog` has such a writer** (`cut-record.sh:917`).
- **The writers of `bound`, `edges`, `takeover`** (`cut-record.sh:1023-1180`) **and the upload courses** are `dd` without a sync flag, plus `zpool sync`.
- **`stray`'s `fsync`** is on the raw device, and **`ufailed`'s `dd`** writes the device directly. ZFS counts neither.

**(b) Failed writes**, which ZFS does not count.

- **A kill or a take-over fails nothing.** skyzfsd asks for `UBLK_F_USER_RECOVERY_REISSUE` (`crates/skyzfs-ublk-sys/src/lib.rs:110`), so requests in flight are requeued.
- **`failed`** fails the volume after the export.

**So a DIFFERS there would not be false.** It would mean the proxy met a case that nothing known explains.

**Evidence.** In the cut rig on the daemon, `sessions_excused` is 0 in all 38 recordings at 6ce14af and in all 38 at be2a66d.

**For the lead, no change asked.** In that rig, exit 1 reads as "a verdict against the daemon". For this line that is exact only in case (b).

### 4. S1: a malformed row is the rig's error

- **The rule.** `kstat_groups` raises `RigError` on a row in state C with fewer than 8 fields, or with an `nwritten` or `writes` that is not a number.
- **`read_kstats`** names the file.
- **Both `main`s call it inside their `try`.** Its `except RigError` writes the error line and exits 2 (`cut_check.py:973-975`, `cut_daemon_check.py:2361-2363`).
- **No false error on real kstats.** Every kstat in the artifacts I read parses: rows on ZFS 2.2 to 2.4 have 12 fields.
- **The daemon test of a short row** cannot tell its error from the next one (S4).

### 5. Plants, one at a time, at be2a66d

**41 plants at be2a66d: 38 caught and 3 survived.**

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
- **`excused_line` and the table**, eight plants:
  - `ok` always true;
  - `ok` only with no excused group;
  - `ok` only under `any`;
  - an unknown name given `any`;
  - `slog` given `none`;
  - `multihost` given `any`;
  - `DIFFERS` left out;
  - the expectation moved back after the list.
- **be2a66d's change**, five plants:
  - the empty check put back on the committed groups;
  - no empty check at all;
  - an all-excused session passing whatever its cuts;
  - the window from the committed groups whenever there are any;
  - an all-excused session made the rig's error again.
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
- **D4: the no-flush groups trimmed from `wrote` too.** It is harmless (part 2).
- **D6: the daemon `main` swallows the read error.** See S4.

**The same set at 6ce14af:** 35 plants, the same three survived.

**How they were run.** Each plant ran alone against the three suites. I ran a few batches side by side in two checkouts on one machine. Some suites then failed in tests unrelated to the plant, so I ran again, alone, every plant whose result could have come from that.

**Tests at be2a66d:** `test_cut_check` (50), `test_cut_daemon_check` (105), `test_cut_daemon_main` (47), `test_publish_check` (48) and `test_cut_ref` (41): OK.

- At 6ce14af I also ran the tests of the agent, agent bound, agent retain and node B checks: OK. Those checks import `RigError` and `POOL` from `cut_check`, nothing that changed.
- `flake8` finds no new problem in the changed lines.

### Findings, most severe first

**S5 (suggestion; a decision for the lead, whose ruling `any` is). In `slog`, a session whose every group was excused and whose window has no cut passes.**

- **Where:** `cut_check.py:316-326` (be2a66d).
- **Scenario.**
  - In `slog`, ZFS shows fewer than 4 writes for every committed group of a session, and the reference or the daemon misses every cut of that session.
  - `sessions` passes ("no cut, and no group committed").
  - `import_syncs_before_return` passes in a create session, through the create's first group, which is outside the window.
  - `sessions_excused` is as expected under `any`.
  - So the check exits 0.
- **Before be2a66d** this was exit 2.
- **What it takes.** ZFS's count can fall under 4 for a group that wrote its uberblock only through failed writes, here for every group of a session. So this is an extreme, not a likely case.
- **The fix.** It costs one line: keep be2a66d's comparison, so a cut at an all-excused group still fails, and make "no committed group" with no cut a FAIL or the rig's error instead of a PASS.
  - Every session's create or import syncs a group with its uberblock before it returns (design §5.2). So a session with no committed group contradicts ZFS rather than describing it.
  - The other way is to bound `any`, for example to a few groups a session.
- **Certainty:** high that it passes; low that it will ever happen.

**O1 (observation, outside this diff; for the lead and the cut rig). The judge fails a stale multihost cut whose own copy was overwritten before its flush.**

- **Where:** the cut rig at 6ce14af, ubuntu-24.04-arm, `multihost`.
  - `cut_55: FAIL: group 56 at record 1823: group: zdb -t 56 selects (56, 1796387334), not the cut's uberblock`
  - `cuts: FAIL: 83 of 84`
- **The job was cancelled** by the push of be2a66d before its last recording. Had it ended, it would have exited 1.
- **From its artifact:**
  - **Record 1790** writes group 56 into label 3's multihost slot: cut 53's state, with a newer timestamp (…335).
  - **Record 1791** writes group 57 into the same slot.
  - **Record 1823** is the next flush.
- **What the reference does.** It counts cut 55 at 1823. Record 1791 repeats cut 54's state and marks nothing.
- **What is on disk at that instant.** The rings hold group 56 only in its older copies, with the same root and timestamps …333 and …334.
- **Why it fails.** The judge holds a stale cut to `zdb -t <group>` choosing the cut's own group, timestamp and root (`cut_check.py:749-751`). zdb picks an older copy of the same state, so the cut fails.
- **So the state is on disk; its copy is not.** The judge could compare group and root for a stale cut. It may also be a question for design §5.2: should a stale write overwritten before its flush be a cut at all?
- **Frequency.** One occurrence that I know of. `multihost` passed on the other images at 6ce14af, on all four at 158fadb, and on all four at be2a66d, ubuntu-24.04-arm included. A stale cut on ubuntu-26.04 at be2a66d (cut 34) passed `cuts`, so stale cuts are judged as before; only one whose own copy was overwritten before its flush fails.
- **The description does not mention it.** It says the cut rig at 6ce14af was cancelled before it ended. A line saying that one job had written this FAIL first would keep the record straight.
- **Certainty.** High for the records. The remedy is a decision.

**S4 (suggestion, minor). Make the daemon test of a short row tell its error from the next one.**

- **The test:** `test_cut_daemon_main.py`, `test_a_committed_row_without_its_writes_is_the_rigs_error`.
- **What it checks:** exit 2 and no `sessions` line.
- **Why that is not enough.** A `main` that swallowed the read error passes it too (plant D6). The empty kstats then end in "no committed group in its kstat", which is also exit 2.
- **The fix.** Assert that the error names `txgs-1.txt: a committed group's row`.

**N3 (nit).** The comment above `EXPECTED_EXCUSED` says "Anywhere else the proxy does not explain it" (`cut_check.py:171-175`). More exactly: no other recording has a synchronous writer. A recording that adds one needs its own row, since its intent-log blocks go to the data device.

**N4 (nit).** In the daemon check, if `noflush_kstats` emptied a session's committed groups, the new message would say "each excused" of no-flush groups. No recording does that today: both of `takeover`'s sessions begin with a flushed create or import.

**N5 (nit, description).** It says `test_cut_daemon_main.py` drives an excused group "three ways", then lists four.

### What I could not verify

- I ran no kernel. The ZFS reasoning is from the upstream `zfs-2.4.1` source, as in the first look.
- At 6ce14af, the cut rig's two ubuntu-24.04 jobs were cancelled before their tenth recording.
- What O1 would do on a rerun: it is a race between two multihost writes, and I have one occurrence.

### CI

Times are UTC on 2026-12-04. I read the tables, not the colour.

**At be2a66d** (read 13:00-13:29; nothing was running at 13:29):

- **Cut rig, [47338244722](https://github.com/skyzfs/skyzfs/actions/runs/47338244722): green on all four images.**
  - **The jobs:** ubuntu-26.04 12:53-13:22, ubuntu-26.04-arm 12:53-13:25, ubuntu-24.04 12:53-13:25, ubuntu-24.04-arm 12:53-13:28.
  - **In each job:** 10 recordings, `sessions` PASS in all, and `sessions_excused` 0 in all with the new words: `(expected: any) none: …` in `slog` and `(expected: none) none: …` elsewhere.
  - **No DIFFERS, FAIL or ERROR line.** Worst exit 0.
  - **The other verdicts per image:** 30 PASS and 16 SAME on every image, with these controls:

    | Image | CAUGHT | NOT_BUILT |
    |---|---|---|
    | ubuntu-26.04 | 28 | 6 |
    | ubuntu-26.04-arm | 27 | 7 |
    | ubuntu-24.04 | 27 | 7 |
    | ubuntu-24.04-arm | 29 | 5 |

  - **`multihost`'s `cuts`** is PASS on all four, ubuntu-24.04-arm included (83 of 83).
- **Cut rig on the daemon, [47338244341](https://github.com/skyzfs/skyzfs/actions/runs/47338244341): green.**
  - **The jobs:** ubuntu-26.04 to 13:02 (15 recordings), ubuntu-26.04-arm to 12:58 (15), ubuntu-26.04-upload to 12:57 (`life` and the seven upload courses).
  - **In every recording:** `sessions` PASS, `sessions_excused` 0 with the new words, every `ctl_*` as expected, no DIFFERS, FAIL or ERROR, worst exit 0.
  - **`takeover`** leaves out its no-flush groups 362, 366 and 375.
- **Green also:** `ci` (`lint` 13:14, `test` 13:12, `unit-arm64` 13:02, `shellcheck`, `s3-backends`, `chart-lint`), `coverage` 13:10, `e2e` 13:04, and the cache rig on both images.
- **Cancelled:** the push's copy of the cut rig.

**At 6ce14af** (read 12:28-12:56):

- **Cut rig, [47333123765](https://github.com/skyzfs/skyzfs/actions/runs/47333123765):**
  - **ubuntu-26.04 and ubuntu-26.04-arm:** worst exit 0. 10 recordings each, `sessions` PASS in all, `sessions_excused` 0 in all, no DIFFERS, FAIL or ERROR.
  - **ubuntu-24.04 and ubuntu-24.04-arm:** cancelled at 12:52 by the push, after 9 recordings. They have no DIFFERS, and the only FAIL lines are O1's.
- **Cut rig on the daemon, [47333123798](https://github.com/skyzfs/skyzfs/actions/runs/47333123798): green.** 15, 15 and 8 recordings. In every one: `sessions` PASS, `sessions_excused` 0, every `ctl_*` as expected, worst exit 0.
- **ci, coverage and e2e:** green.

**Cancelled by hand at both heads, as the description says:** the kernel jobs of the daemon, replay, publish, restore, node B and agent rigs and the kernel probe. Their jobs without a kernel that ran passed.

---
_Generated by [Claude Code](https://claude.ai/code)_
