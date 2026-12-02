# Review notes: PR #190 (M2.T4, the agent beside a row and the judge of p99.9)

Asked at b8084b5; the head moved to 7046aa3 during the review (a run's own
summary leaves the judge to the job's; a sequence job may run 180 min).
`agent_noise.py` and the row's agent code are identical at both heads; the
tests, plants and probes below were run at both, with the same results.
The comment to post is `comment.md` beside this file.

## Method

- Detached worktrees at b8084b5 and 7046aa3, base `origin/zfs-topology` 011ef01.
- `python3 -I tests/bench/test_agent_noise.py` (29 OK), `python3 -I
  tests/bench/test_embedded_python.py` (9 OK), `bash
  tests/bench/test_agent_beside.sh` (all passed), at both heads.
- shellcheck 0.9.0 locally: one info, SC2015, on the agent check's
  `A && B || C` (line 1161 at 7046aa3); CI's shellcheck step is clean.
- The beside test also run under `set -euo pipefail` (as the script runs
  the functions): it ends at `skz_agent_stop`'s `wait ...; rc=$?` on a
  non-zero status; the real caller (`teardown_topology`) has `set +e`.
- Workflow YAML loads (python yaml).
- 67 textual plants, one at a time, restored after each (script in the
  reviewer's scratch space): judge, row code, shell functions and calls.
- Probes of the judge: runner identity, unlike rows, NaN, every_s.
- The 30-minute check run 46787354557 (at 869153a): artifacts and the
  sequence job's log read in an empty directory, Python with `-I`.
- CI check runs at b8084b5 and 7046aa3; the lint job's log at b8084b5.

## Findings (as in the comment)

- B1 (blocking): no check that the rows upload / are alike but for the
  agent; a broken N row turns FAILS into HOLDS (probe 2). Q1 for the lead
  on the extension beyond the docstring's own definition.
- B2 (blocking): SHOWN counts JOB_DIRs, not machines (probe 1).
- G1: the rule is only in the docstring; not yet in the notes.
- G2: `--every-s` not passed; `every_s 60` asserted; (b)'s floor from the
  row's field.
- G3: plant survivors (window edges, `asked` on no window, beside test
  without -e, 150 s bound).
- N1 NaN by position; N2 unbounded wait after SIGKILL; N3 comment on the
  first round; N4 30 vs 29 tests; N5 refs are labels an entry can set.

## Plants (at 7046aa3; b8084b5 gave the same)

    caught   agent_noise.py: one-sided (slower only)
    caught   agent_noise.py: one-sided (faster only)
    caught   agent_noise.py: strict bound
    caught   agent_noise.py: bound 1% loose
    caught   agent_noise.py: (a) inclusive
    caught   agent_noise.py: (a) 26%
    caught   agent_noise.py: (a) 24%
    caught   agent_noise.py: count 3
    caught   agent_noise.py: count of A not checked
    caught   agent_noise.py: count of N not checked
    caught   agent_noise.py: noise over all rows
    caught   agent_noise.py: mean of A
    caught   agent_noise.py: median_low of N
    caught   agent_noise.py: median_high of A
    caught   agent_noise.py: jobs: a failure ignored
    caught   agent_noise.py: jobs: one runner enough
    caught   agent_noise.py: jobs: any holds
    caught   agent_noise.py: (c) start only
    caught   agent_noise.py: (c) end only
    caught   agent_noise.py: (b) start only
    caught   agent_noise.py: (b) end only
    SURVIVED agent_noise.py: (b) agents missing passes
    caught   agent_noise.py: (b) floor one lower
    caught   agent_noise.py: (b) floor one higher
    caught   agent_noise.py: (b) one failed round allowed
    caught   agent_noise.py: (b) bound allowed
    caught   agent_noise.py: (d) None allowed
    caught   agent_noise.py: floor ticks less two
    caught   agent_noise.py: no p999 ignored
    caught   agent_noise.py: no window ignored
    caught   agent_noise.py: p999 missing read as 0
    caught   agent_noise.py: judged: every workload
    caught   agent_noise.py: is_a: block present
    SKIP (0 matches) main: no row exit 0
    SURVIVED topology-bench.sh: window start exclusive
    SURVIVED topology-bench.sh: window end exclusive
    caught   topology-bench.sh: no start
    caught   topology-bench.sh: no end
    caught   topology-bench.sh: round prefix
    caught   topology-bench.sh: snap anywhere
    caught   topology-bench.sh: retired prefix
    caught   topology-bench.sh: bound missing not counted
    caught   topology-bench.sh: failed only if said
    caught   topology-bench.sh: no window filter
    caught   topology-bench.sh: window parse lax
    SURVIVED topology-bench.sh: window needs end
    SURVIVED topology-bench.sh: agent block dropped without window
    SURVIVED topology-bench.sh: row agent not tied to daemon
    caught   topology-bench.sh: stop after postgres
    caught   topology-bench.sh: start dropped from run_workload
    SURVIVED topology-bench.sh: wait 1.5 s only
    caught   topology-bench.sh: ended agent waited for
    caught   topology-bench.sh: empty refs pass
    caught   topology-bench.sh: snap modes not checked
    caught   topology-bench.sh: start without daemon
    caught   topology-bench.sh: start twice
    caught   topology-bench.sh: kill instead of TERM
    caught   topology-bench.sh: exit status not read
    caught   topology-bench.sh: pid not cleared
    caught   topology-bench.sh: stdout not stamped
    caught   topology-bench.sh: no end mark
    caught   topology-bench.sh: window marks not removed
    caught   topology-bench.sh: IFS kept in stamp
    caught   topology-bench.sh: stamp in whole seconds
    caught   topology-bench.sh: no record
    caught   topology-bench.sh: check not called
    caught   topology-bench.sh: keep not passed
    59 of 67 caught

The SKIP is a plant whose pattern did not match (the exit 2 of `main` with
no row); `test_no_row` asserts rc 2, so it would be caught.

Survivors judged:
- `(b) agents missing passes`: the row code always writes `agents` with a
  window; equivalent in practice.
- window start/end exclusive: near-equivalent (float equality at an edge),
  but the inclusive edges are untested.
- `window needs end`: only a window file with a start and no end reaches
  it; the script exits before the row code if pgbench fails. Equivalent in
  practice.
- `agent block dropped without window`: the test does not assert `asked`;
  the judge still says NO VERDICT for the missing window.
- `row agent not tied to daemon`: the agent is refused on other topologies,
  so equivalent.
- `wait 1.5 s only`: the stand-in prints round 1 after 0.5 s; the 150 s
  bound is not testable cheaply.

## Probes of the judge

Probe 1 (runner identity, unlike rows, NaN, bool, every_s, two agents,
missing dirs, A row without its block) and probe 2 (a broken N row):

    same dir twice: 0 ['**Over 2 runners: SHOWN** (shown when it holds on every runner and on at least two; fails where it fails on any).']
    two dirs, one machine: 0 ['**Over 2 runners: SHOWN** (shown when it holds on every runner and on at least two; fails where it fails on any).']
    unlike rows: HOLDS []
    NaN in row 1 N FAILS nan nan
    NaN in row 2 A FAILS 2.5 nan
    NaN in row 3 A FAILS 2.5 nan
    NaN in row 4 N FAILS 2.5 nan
    NaN in row 5 N FAILS 2.5 nan
    NaN in row 6 A FAILS 2.5 nan
    NaN in row 7 A HOLDS 2.5 0.75
    NaN in row 8 N HOLDS 2.0 0.25
    bool p999: NO VERDICT
    every_s 120, 4 publishes: HOLDS []
    two agents beside an A row: HOLDS
    no dir: 64 missing dir: 2
    A row without agent block: NO VERDICT ['the plan needs at least 4 rows without the agent and 4 with it; the job has 5 and 3', "(c) row 2 (zfs-skyzfsd [A2]) had agents running at its window's two ends: 1, 1"]
    alike rows: FAILS
    one N row with its daemon restarted: HOLDS noise 12.0 delta 11.0 []
      bracket.not_uploading says of it: its daemon was not shown to be the same at the window's two ends (pid 7 and 8)
    one N row without uploads, 2 clients: HOLDS [] | bracket.unlike: ['clients 2 against 8']

## The 30-minute check, run 46787354557 (869153a, ubuntu-26.04, one machine)

Sequence `N1|TB_TOPOLOGIES=zfs-skyzfsd TB_SKZ_UPLOAD=1;A1|... TB_SKZ_AGENT=1`,
tpcb, 120 s windows, 30 s warm-up, 8 clients, scale 100, mem_limit 1G.

| row | kind | p99.9 | p99 | p50 | max | tps | slowest 1 s tps | agents at ends |
|---|---|---|---|---|---|---|---|---|
| N1 | N | 49.94 | 11.94 | 1.58 | 296 | 3743 | 1690 | 0, 0 |
| A1 | A | 66.61 | 14.06 | 1.58 | 268 | 3659 | 1509 | 1, 1 |

- Agent: round 1 ok in 705 ms, about 1 s after its start, before the
  warm-up; rounds 2 and 3 in the window, ok, bound 0, 4153 and 4430 ms; 2
  publishes in the window, 0 retired; `agent_exit 0`; stderr empty; record:
  3 published, members=3 each (the premise takes the pool with its log
  device).
- The judge in the combined summary: NO VERDICT for the count (1 and 1), as
  expected. The per-entry summary at 869153a judged one row alone ("0 and
  1"); 7046aa3 removes that.
- The pair differs by 16.7 ms (33% of N1's p99.9): if 600 s N rows spread
  like that, (a) gives NO VERDICT on that runner.

## CI

- b8084b5: ci (lint, test, unit-arm64, s3-backends, chart-lint), e2e,
  skyzfs-ci green; coverage cancelled by hand when 7046aa3 was pushed.
- 7046aa3: ci, e2e, skyzfs-ci green; coverage in progress when read.
- The round: runs 46790038133 and 46790041811 dispatched at 7046aa3, in
  progress when read (not waited for).
- Codex: nothing posted when read.
