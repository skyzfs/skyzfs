## Review of #229 at 1a1934306fd34de8a07a63052f0d4bc7023161bd

### Verdict

VERDICT

### What this look covers

- **a600cc1.**
  - S5, as the lead ruled: a session with no group counted as committed fails, with a cut in its window or without.
  - S4, N3 and N4 in the code; N5 and O1 in the description.
- **1a19343.** The automated review's P2 on a600cc1. `session_verdicts` takes `counted=`, the groups ZFS counted before the daemon check's no-flush filter, for the "none counted" check. The cuts are still compared with the filtered list.

### 1. S5 at 1a19343: a session with nothing counted still fails

- **The rule** (`cut_check.py:323-341`).
  - `ours` is the counted groups: `counted` where given, else `kstats`.
  - `span` is still `wrote`, or `ours` without it.
  - Nothing that wrote at all is still the rig's error (`None`).
  - With nothing counted the session fails (`False`), with or without a cut in its window. Otherwise the cuts in the window must equal `want`, the filtered list.
- **It is a FAIL, not the rig's error.** Both `main`s raise `RigError` only on `None`. They put `False` into `bad`, write `sessions FAIL` and exit 1 (`cut_check.py:888-899`, `cut_daemon_check.py:2319-2329`).
- **The unit test** (`test_cut_check.py:282`) covers:
  - an all-excused session failing with a cut and without one;
  - the other session passing;
  - with `counted=`: a session whose committed groups were all left out passes with no cut, fails with a cut, and fails when `counted` itself is empty;
  - nothing that wrote is the rig's error.
- **Through the daemon `main`** (my own runs of `test_cut_daemon_main`'s recording helper):

  | Case | be2a66d | a600cc1 | 1a19343 |
  |---|---|---|---|
  | Session 1 all excused, `slog` | FAIL (a cut at an excused group); exit 1 | FAIL, "no group counted as committed … 4 cuts"; exit 1 | same as a600cc1 |
  | Session 1 all excused, `life` | FAIL; DIFFERS; exit 1 | FAIL; DIFFERS; exit 1 | FAIL; DIFFERS; exit 1 |
  | Its only group a no-flush group that was also excused, no cut | `sessions` PASS (only DIFFERS gave exit 1; on `slog` the whole check would pass) | FAIL, "no group counted as committed … 0 cuts" | FAIL, "no group counted as committed … 0 cuts" |

  So S5 holds on the daemon's path too, even where the no-flush filter and an excused group meet.

### 2. `counted=` against the filtered list, and the automated review's P2

**P2 is right, and 1a19343 fixes it.** I replayed its case: `test_a_group_synced_with_no_flush`, with the session's kstat cut down to the no-flush group 21.

| Head | Result |
|---|---|
| be2a66d | exit 0 |
| a600cc1 | exit 1: "no group counted as committed (groups 21..21 wrote), and 0 cuts" |
| 1a19343 | exit 0, `sessions` PASS |

- **I had flagged the same case** (N4) in my draft for a600cc1. I judged it harmless because it erred towards a FAIL. That was wrong. In the cut rig on the daemon, exit 1 reads as a verdict against the daemon. The groups were counted, so the rule's reason did not hold there.

**The wiring at 1a19343:**

- **The cut rig's `main`** passes no `counted`, so `ours` is `kstats`, as at a600cc1. It has no no-flush filter.
- **The daemon's `main`** sets `counted = kstats` from `read_kstats` before `noflush_kstats`, and passes `counted=counted` (`cut_daemon_check.py:2312-2319`).
  - A wiring test (`test_cut_daemon_check.py:2363`) pins the keyword, the assignment, and its place before `noflush_kstats`.

**Can a missed cut hide behind it? Not one that could not hide at be2a66d.**

- **The only verdict that changes from a600cc1:** a session whose every counted group was left out as no-flush, with no cut in its window. It now passes ("no cut, as none of its committed groups A..B is to be cut (each was left out)"). It did at be2a66d too, in other words.
- **The groups left out are exactly** the ones the reference cuts not (`cut_daemon_check.py:1346-1347`). So a cut the reference makes is never among them.
- **A cut in that window still fails:** `want` is empty, so `got` must be empty.
- **Only `takeover` records no-flush spans** (`cut-record.sh:1103-1186`). Its session 1 keeps 92 to 123 committed groups after the filter, and its session 2 runs with flushes on. So no real recording reaches the case either way.

### 3. Does the rule fail a legitimate session?

**No, on every recording I could download.** I judged each session with `read_kstats`, `session_verdicts` and `outside_kstat` at be2a66d, a600cc1 and 1a19343. The daemon recordings went through `noflush_kstats` and `counted=` as in its `main`.

- **Cut rig: 105 recordings, 160 sessions**, from:
  - run 47311708750: four images, plus the copy of ubuntu-24.04 that keeps the fixtures;
  - be2a66d's 47338244722: four images;
  - 6ce14af's 47333123765: the two ubuntu-26.04 images.
- **Cut rig on the daemon: 76 recordings, 110 sessions**, from be2a66d's 47338244341 and 6ce14af's 47333123798, three jobs each.
- **The result.**
  - Every session passes at all three heads, with the same words, and `outside_kstat`'s order passes everywhere.
  - The three heads' outputs are identical line for line.
  - No session has an empty committed list.
  - The one real excused group (`slog` session 2 on ubuntu-24.04, group 40: committed 18, wrote 19) passes.
- **The shortest sessions.** `slog`'s create session (create, ready mark, export, no writer) has 1 to 3 committed groups in its window. It has no synchronous writer and no failed write, so nothing known can excuse its groups.
- **The rule's reason holds inside the window, not only at the first group.** Per session, I counted the cuts inside the kstat's window whose flush came before the ready mark.
  - All 160 cut-rig sessions have them: creates 1 to 4, imports 2 each.
  - So on every real session, the create or import commits a group inside the window before it returns, as the message says.

### 4. The excused-group and window rules

- **The window is unchanged.** `span` is `wrote`, and `outside_kstat` still bounds its windows with `wrote`.
- **`sessions_excused` is a separate line, unchanged.**
  - In `slog`, an all-excused session fails `sessions` while `sessions_excused` reads "(expected: any)". `any` can no longer let such a session through, which was S5's point.
  - Elsewhere `sessions` fails and `sessions_excused` DIFFERS, both exit 1.
- **`counted=` cannot excuse a group.** It is the committed list before the no-flush filter. An excused group is in neither list, and `excused_line` reads `excused`, not `counted`.
- **The controls** inherit the rule. An all-excused session would make every control CAUGHT, but that recording's `sessions` already fails, and no control is expected to be missed.

### 5. S4, N3, N5 and O1

- **S4, taken.** The daemon test of a short row asserts that `rig_error` begins "txgs-1.txt: a committed group's row" (`test_cut_daemon_main.py:371`). The plant that swallows the read error, which survived at be2a66d, is now caught. So is one that drops the file name.
- **N3, taken.** The comment above `EXPECTED_EXCUSED` says that no other recording has a synchronous writer, and that one which adds one needs its own entry.
- **N5, fixed** in the description ("four ways").
- **O1, recorded** in the description, under the runs at 6ce14af, with the job's two FAIL lines. It goes to the next cut rig package.

### 6. Plants, one at a time

Each plant ran alone against `test_cut_check`, `test_cut_daemon_check` and `test_cut_daemon_main`.

PLANTS

**Tests at 1a19343:** `test_cut_check` (50), `test_cut_daemon_check` (106), `test_cut_daemon_main` (47), `test_publish_check` (48) and `test_cut_ref` (41): OK. The merge of `zfs-topology` (dd58cd8) brings #228's reguid rig and does not touch the cut rig's files.

### Findings

FINDINGS

### What I could not verify

- I ran no kernel. No kernel run has excused more than one group of a session, nor left out every committed group of one.
- I re-judged the sessions only, not whole checks. The two commits touch nothing else.
- I did not re-judge the 6ce14af ubuntu-24.04 artifacts, about 350 MiB each, for want of disk. The ubuntu-24.04 images are covered by runs 47311708750 and 47338244722.

### CI

CI

---
_Generated by [Claude Code](https://claude.ai/code)_
