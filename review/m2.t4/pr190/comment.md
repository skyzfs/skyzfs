## Review of M2.T4 (#190): the agent beside a row, and the judge of p99.9

I was asked to review b8084b5. The head moved to 7046aa3 while I worked, so I read that delta too: a run's own summary now leaves the judge to the job's summary, and a sequence job may run 180 minutes. The judge and the row code are the same at both heads, and every finding below holds at 7046aa3. Line numbers are at 7046aa3.

**Verdict: two blocking findings, B1 and B2, both in the judge (`tests/bench/agent_noise.py`).** I found nothing wrong in the harness: the agent beside the row, the window marks, the row's agent block and the workflow. Below them are gaps and nits. The round already running at 7046aa3 records its rows without depending on the judge, so both fixes can be applied to its rows afterwards. Part of B1 needs the lead's word (Q1). I would get that before anyone reads the round's figures.

### Blocking

**B1. The judge does not check that the rows are what its rule says they are, or that they differ only in the agent.** `agent_noise.py:124-168`.
- What the rule assumes: the docstring says both kinds of row upload their cuts (line 16). The project's standing rules compare daemon rows only when they share the machine, the clients, the measured seconds and TB_MEM_LIMIT, and were not traced or profiled (`bracket.unlike`, `slowed_by`). They judge an upload row only when the same daemon served both ends of its window and an upload committed in it (`bracket.not_uploading`).
- What `judge_job` checks: none of this. A row is judged as an N row even if its entry:
  - lacks `TB_SKZ_UPLOAD=1`;
  - names another `TB_SKYZFSD_REF`, `TB_DURATION` or `TB_CLIENTS`;
  - was traced;
  - or had its daemon restart inside its window.
- Why it matters: the wrong outcome is a false HOLDS, because such a row widens the noise. I ran this on the code, so it is certain.
  - Eight rows of the plan, N p99.9 50, 51, 52 and 51.5 ms and A 62, 62, 63 and 63 ms: FAILS (noise 2, delta 11.25).
  - The same rows, with the fourth N row at 62 ms from a window whose daemon's pid changed: **HOLDS**, with no reason given (noise 12, which is 23% of the median and so under (a)'s 25%; delta 11). `bracket.not_uploading` says of that row "its daemon was not shown to be the same at the window's two ends".
  - That row with no uploads and 2 clients: also HOLDS.
- What I'd want: NO VERDICT, naming the row and the reason, when any judged row:
  - does not upload (no `skyzfsd.upload`);
  - gets a reason from `bracket.not_uploading`;
  - differs from the others in `clients`, `duration_s`, `mem_limit`, `skyzfsd.build` or the daemon's own serve arguments (`skyzfsd.info.serve_args`; the displayed `serve_args` carries each row's volume name);
  - or carries `slowed_by`.
- What is fix and what is decision: the upload part is the docstring's own definition of the rows, so it is a fix. The rest adds a premise to the rule the lead fixed, so the lead rules on it (Q1). It does not depend on the outcome.

**B2. "SHOWN on at least two runners" counts directories, not runners.** `agent_noise.py:171-178`, with `main` at 219-234. `judge_jobs` sees only each job's verdict.
- `agent_noise.py D D`, with one runner's directory given twice, prints "Over 2 runners: SHOWN". So do two directories whose rows are of one machine (the same boot id and host). I ran both on the code.
- This is an easy slip: every sequence run's artifact has the same name, `topology-bench-sequence`, and the artifacts are downloaded by hand.
- What I'd want:
  - each job's verdict carries its machine (the one `machine` of its rows, which (d) already requires);
  - SHOWN only when the jobs that hold are of at least two distinct machines;
  - a job from a machine already counted gives NO VERDICT and says so;
  - a test that the same directory twice, and two directories of one machine, are not SHOWN.

### Gaps (not blocking)

**G1. The rule is written down only in this pull request's docstring.** M2.T4's row in the notes asks for the rule "written down before the round is run". The notes on `zfs-topology` do not hold it, and I found no wording of the lead's on GitHub to compare the docstring against. Copying it into the notes, with whatever B1 adds, is the lead's step. I judged the code against the docstring and against what I was told the rule is: two-sided |delta| <= noise, NO VERDICT on (a) to (d) and below 4 + 4 rows, SHOWN on at least two runners that each HOLD. The code matches all of it except B2.

**G2. The tick is assumed, not set.** `topology-bench.sh:2007-2009` and `:3123`.
- The agent runs at its default tick; `--every-s` is not passed.
- The skzinfo line and the row both write `every_s 60`, whatever the agent used.
- The judge takes (b)'s floor from the row's `every_s` (`agent_noise.py:97`). A row that said 120 would pass (b) with 4 publishes in 600 s (shown on the code).
- Suggested: pass `--every-s 60`, and take (b)'s floor from the criterion's minute rather than from the row's field. `EVERY_DEFAULT` is 60 today, so nothing is wrong yet.

**G3. Test gaps found by plants.** I planted 67 changes, one at a time, each restored; 59 were caught.
- **The window's edges are not pinned.** `t0 < t` or `t < t1` in place of `t0 <= t <= t1` (`topology-bench.sh:3117`) survives: no line in `test_a_row_with_the_agent_beside_it` is stamped exactly at an edge. The two are nearly equivalent (microsecond floats), but the docstring says the edges are inclusive.
- **"The agent asked, no window marks" does not check `asked`.** The case at `test_embedded_python.py:410-414` does not assert that `asked` stays True, so dropping the block survives. The judge would then count the row as N; its missing window still makes the job NO VERDICT.
- **`test_agent_beside.sh:12` runs without `-e`.** It sets `set -uo pipefail`, but the script runs these functions under `set -euo pipefail`. I ran the test under `-e`:
  - `skz_agent_start` and `skz_agent_check` are fine;
  - `skz_agent_stop` ends the shell at `wait ...; rc=$?` (line 2037) when the agent's status is not zero.
  
  Its one caller, `teardown_topology`, runs `set +e` first, so this is safe today. Say so at the function, or write `rc=0; wait "$SKZ_AGENT_PID" 2>/dev/null || rc=$?`.
- **The 150 s bound on the round-1 wait is not tested.** A 1.5 s wait survives. That cannot be tested cheaply, which I understand.

Every plant in these areas was caught: the rule's arithmetic, its bounds (both directions, at the bound and one off), (a) to (d), the count, the rule over runners, line kinds by whole first word, the order of the stop, the start's guard, the refusals and the stamp.

### Nits

- **N1. A NaN p99.9 gives FAILS or HOLDS depending on the row's place.** Python's json reads `NaN`. On the plan's eight rows, NaN gives HOLDS as the 7th or 8th row and FAILS elsewhere. The row code cannot write one (it computes from integer microseconds), so only a hand-made or damaged file meets it. `math.isfinite` (excluding `bool`) in `p999()` (`agent_noise.py:86-88`) would turn it into "has no p99.9".
- **N2. `skz_agent_stop` waits without a limit after SIGKILL** (line 2037). The agent runs `zfs` as child processes and talks to the daemon over a socket, so I found no way for it to sit in an unkillable wait itself. A bounded `kill -0` loop before the `wait` would keep to CLAUDE.md's "never wait for one without a limit".
- **N3. The comment at line 2012 does not match the check run.** It says the first round ends at the agent's second tick. On the check run, round 1 ended 705 ms after the start, because the first round runs at once. The wait itself is right.
- **N4. The test count in the description is off.** It says `test_agent_noise.py` has 30 tests; CI and I ran 29.
- **N5. The one-commit check compares labels.** It compares `TB_SKZ_AGENT_REF` with `TB_SKYZFSD_REF`, and a sequence entry can set either, since the workflow passes any `TB_*=` assignment through. An entry that sets both to the same other ref runs this commit's agent beside another daemon. Only a deliberate entry does that; a line in the header would cover it.

### Checked and sound

**The row's agent block:**
- Only lines stamped inside [start, end] of the window are kept.
- The window marks and the line stamps are both `$EPOCHREALTIME`, one clock. It is the wall clock, so a step inside a window would move only lines near its edges.
- Lines without a stamp and torn window files are dropped.
- Line kinds are matched by their whole first word: `round ` and `retired `. `snap/` is the only kind of the agent's with that prefix; its other kinds are `abandoned`, `stopped`, `forgotten`, `unsettled` and `lost`.
- A round line that does not say `ok` counts as failed, and one without `bound=0` as at its bound.
- The agent's stdout is Rust's line-buffered `Stdout`, so each stamp is the time the line was written.
- `test_embedded_python.py` runs the script's own here-document, not a copy of it.

**`skz_agent_start` and `skz_agent_stop`:**
- Every wait has a limit (150 s for round 1, 120 s after TERM, `lim 60` for the record), apart from N2.
- A start that failed is still stopped cleanly, and its exit status is read.
- The stop comes before `stop_pg` and before the pool's export.
- The agent is refused without uploads, with another snapshot mode, on another topology, with no program, and with a daemon of another commit.
- `test_agent_beside.sh` takes the four functions out of the script itself (awk from each definition to its closing brace) rather than testing copies.
- CI's shellcheck step is clean.

**Workflows:**
- The two new test steps are in the lint job of `ci.yml` and in the same job of `skyzfs-ci.yml`. There is no new job, so the apt-fallback rule does not apply.
- The agent is built only when an entry names `TB_SKZ_AGENT=1`, from the same HEAD as the daemon.
- 7046aa3's timeout expression gives a sequence job 180 minutes and a matrix job 120.
- The YAML loads.

### CI and the 30-minute check

**CI:**
- At b8084b5: ci (lint, test, unit-arm64, s3-backends, chart-lint), e2e and skyzfs-ci are green. Coverage was cancelled by hand when 7046aa3 was pushed.
- At 7046aa3: ci, e2e and skyzfs-ci are green; coverage was still running when I wrote this.
- The lint job ran `test_agent_beside.sh` (all passed), `test_agent_noise.py` (29, OK) and `test_embedded_python.py` (9, OK).
- No kernel rig is triggered by these paths.

**[Run 46787354557](https://github.com/skyzfs/skyzfs/actions/runs/46787354557)** ran at 869153a, which differs from b8084b5 only in the row test. It was one job on ubuntu-26.04, with both rows on one machine. From its artifact:
- N1: p99.9 49.94 ms, p99 11.94 ms, 3743 tps.
- A1: p99.9 66.61 ms, p99 14.06 ms, 3659 tps. Its window held rounds 2 and 3, both ok, neither at its bound, taking 4153 and 4430 ms. Two publishes landed and nothing was retired.
- Agents running at the window's ends: 0 and 0 for N1, 1 and 1 for A1.
- The agent's exit status was 0 and it wrote nothing on stderr.
- Its record holds 3 publishes of 3 members each, so the agent's premise accepts the pool with its log device.

The run supports what the description says of it (that the plumbing works) and says nothing about the criterion, as the description also says. Two figures for the lead:
- The one pair differs by 16.7 ms, a third of N1's p99.9. If four 600 s N rows spread like that, (a)'s 25% bound gives NO VERDICT on that runner.
- A round under load took 4.2 to 4.4 s, against 0.7 s at rest before the warm-up.

Codex had posted nothing when I last looked.

### Question for the lead

**Q1 (B1).** Should the rule take a premise (e)? It would require that:
- every judged row uploads and gets no reason from `bracket.not_uploading`;
- the rows share clients, measured seconds, TB_MEM_LIMIT, the daemon's build and its own serve arguments;
- no row carries `slowed_by`.

Should a row after a failed row (`earlier_failed`) also be left out? The upload part restates the docstring's definition of the rows; the rest is new, and it does not depend on the outcome.

---
_Generated by [Claude Code](https://claude.ai/code)_
