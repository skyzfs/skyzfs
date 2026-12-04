## Review of #229 at a600cc177fda8c532a864c4aea94b9b083593192

### Verdict

VERDICT

### 1. S5's rule in `session_verdicts`

- **What it does** (`cut_check.py:320-331`).
  - A session with a group that wrote but none counted as committed (`want` empty, `span` not) is now `(k, False, …)`, with or without a cut in the window: "session K: no group counted as committed (groups A..B wrote), and N cuts in their window; a create or import commits one".
  - The window is still the groups that wrote. A session where no group wrote at all is still the rig's error (`None`), as before.
- **It is a FAIL, not the rig's error.** Both `main`s raise `RigError` only on `None`. They put `False` into `bad`, write `sessions FAIL` and set exit 1 (`cut_check.py:882-893`, `cut_daemon_check.py:2316-2326`).
- **The daemon check did not change.** It shares `session_verdicts`, so it has the same rule.
- **What the rule adds.** It changes a verdict only where `want` is empty and `span` is not. At be2a66d such a session failed with a cut in its window and passed with none. Now it fails either way. Every other session gets exactly the verdict and words it had at be2a66d. That is the rule as the lead ruled it, and it closes S5.

### 2. Does it fail a legitimate session?

**Not on any recording I could find.** I judged the sessions of every recording I could download with `read_kstats`, `session_verdicts` and `outside_kstat`, once with a600cc1's code and once with be2a66d's. The daemon recordings also went through the daemon check's no-flush trimming, as in its `main`.

- **Cut rig: 105 recordings, 160 sessions**, from:
  - run 47311708750: its four images, plus the copy of ubuntu-24.04 that keeps the fixtures;
  - be2a66d's run 47338244722: four images;
  - 6ce14af's run 47333123765: the two ubuntu-26.04 images.
- **Cut rig on the daemon: 76 recordings, 110 sessions**, from be2a66d's 47338244341 and 6ce14af's 47333123798, three jobs each.
- **The result.**
  - Every session passes at both heads, with the same words.
  - `outside_kstat`'s order passes in every recording.
  - The two heads' outputs do not differ by a line.
  - No session has an empty committed list, so the new branch never runs on real data.
- **The one real excused group** (`slog` session 2 on ubuntu-24.04, group 40; committed 18, wrote 19) still passes, because the session has committed groups.
- **The shortest sessions.** `slog`'s create session runs a create, a ready mark and an export, with no writer.
  - It has 1 to 3 committed groups in its window. The fewest is one group, on ubuntu-26.04 in run 47311708750.
  - It has no synchronous writer and fails no writes. So no known cause can excuse its groups, and the rule cannot fail it.
- **Does a create or import really commit a group inside the window before it returns?** The comment and the message rest on this.
  - The create's first group is outside the kstat. So I counted, per session, the cuts inside the window whose flush came before the ready mark.
  - All 160 cut-rig sessions have them: creates 1 to 4, imports 2 each.
  - So on every real session, the claim holds of the window itself, not only of the first group.
- **The daemon's no-flush trimming** (N4) cannot empty a session today.
  - In `takeover`, the no-flush groups fall in session 1, after the writer's committed groups. Session 1 keeps 92 to 123 committed groups after the trimming.
  - Session 2 imports, loads and exports with flushes on, and keeps 6.

### 3. Does it interact with the excused-group and window rules?

- **The window is unchanged:** `span` is still `wrote`, and `outside_kstat` still bounds its windows with `wrote`.
- **`sessions_excused` is a separate line, unchanged.**
  - In `slog`, an all-excused session now gives `sessions FAIL` while `sessions_excused` reads "(expected: any)". `any` can no longer let such a session through, which was S5's point.
  - Elsewhere it gives `sessions FAIL` and `sessions_excused` DIFFERS, both exit 1.
- **The controls.** Their `session_verdicts` inherit the rule. In a recording with an all-excused session, every control would be CAUGHT because of that session. That recording's `sessions` already fails, so nothing is hidden. No control is expected to be missed.
- **No new route to the rig's error or to a PASS.** `if not span` still comes first. The new branch only turns into a FAIL what was a PASS (no cut) or already a FAIL (a cut).

### 4. S4, N3, N4, N5 and O1

- **S4, taken.** The daemon test of a short row now asserts that `rig_error` begins "txgs-1.txt: a committed group's row" (`test_cut_daemon_main.py:371`). Plant S4, where the daemon `main` swallows the read error, survived at be2a66d. It is now caught, and so is a variant that drops the file name.
- **N3, taken.** The comment above `EXPECTED_EXCUSED` says that no other recording has a synchronous writer, and that one which adds one needs its own entry.
- **N4.** The message no longer says "each excused". If the no-flush trimming ever emptied a session, the session would now fail rather than pass. Its words "no group counted as committed" would then be loose, since those groups were counted and then left out. It cannot happen in today's recordings (part 2), and it errs on the side of a FAIL, so I ask nothing.
- **N5, fixed** in the description ("four ways").
- **O1, recorded** in the description, under the runs at 6ce14af. It names the job's two FAIL lines and says the remedy goes to the next cut rig package.

### 5. Plants, one at a time, at a600cc1

**27 plants, each run alone against `test_cut_check`, `test_cut_daemon_check` and `test_cut_daemon_main`: all 27 caught.**

- **S5's rule**, ten plants. All are caught by `test_a_session_whose_every_group_was_excused_fails`:
  - be2a66d's rule back (fail only with a cut);
  - the rule removed (the session judged like any other, so no cut passes);
  - an all-excused session made the rig's error;
  - an all-excused session passing;
  - the rule only for a single group that wrote;
  - the rule only without a cut. A cut then goes to the comparison, which also fails, so only the words differ;
  - the rule also failing a session with one committed group;
  - the window of an all-excused session from the committed groups;
  - the empty check on the committed groups;
  - no empty check at all.
- **S4**, two plants. Both are caught by `test_a_committed_row_without_its_writes_is_the_rigs_error`:
  - the daemon `main` swallows the read error (it survived at be2a66d);
  - the daemon `main` drops the file name from the error.
- **The window and `wrote`**, nine plants, as in the second look:
  - the window from the committed groups only, or only its low end, or only its high end;
  - `outside_kstat` ignoring `wrote`;
  - `wrote` without the excused groups;
  - either `main` judging `sessions` without `wrote`;
  - the controls judged without `wrote`;
  - the daemon `main` setting `wrote` to the trimmed kstats.
- **`sessions_excused`**, six plants:
  - `ok` always true;
  - `ok` only under `any`;
  - `slog` given `none`;
  - `multihost` given `any`;
  - DIFFERS not failing either `main`.

**Tests at a600cc1:** `test_cut_check` (50), `test_cut_daemon_check` (105), `test_cut_daemon_main` (47), `test_publish_check` (48) and `test_cut_ref` (41): OK. No changed line is longer than 120 characters.

The merge of `zfs-topology` (dd58cd8) brings #228's reguid rig and does not touch the cut rig's files.

### Findings

**None that block, and none I ask to change.**

- S5 is taken as the lead ruled. The rule fails no legitimate session on the 270 real sessions I could judge. It is a FAIL with exit 1, the tests fail when it is removed or weakened, and it leaves the window and the excused-group rules as they were.
- S4, N3 and N5 are taken. N4's case cannot arise today (part 4). O1 is recorded and goes to the next cut rig package.

### What I could not verify

- I ran no kernel, so the rule has met no all-excused session in a real run. No kernel run has excused more than one group of a session.
- I re-judged only the sessions, not the whole check. The change touches nothing else.
- I did not re-judge the 6ce14af ubuntu-24.04 artifacts. Each is about 350 MiB, more than this machine's disk allows. The ubuntu-24.04 images are covered by runs 47311708750 and 47338244722.

### CI

CI

---
_Generated by [Claude Code](https://claude.ai/code)_
