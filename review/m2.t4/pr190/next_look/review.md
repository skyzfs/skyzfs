# Next look at PR #190 (M2.T4), head 0caa1ea

Previous look at 7046aa3 (`../review.md`, `../comment.md`; posted as issue
comment 7332428056; the author's answers are 7332877030). Delta read:
`git diff 7046aa3 0caa1ea`, tests/bench only (agent_noise.py,
test_agent_noise.py, test_embedded_python.py, test_agent_beside.sh,
topology-bench.sh). The comment to post is `comment.md` beside this file.

## Method

- Detached worktree at 0caa1ea.
- `python3 -I tests/bench/test_agent_noise.py` (45 OK), `python3 -I
  tests/bench/test_embedded_python.py` (9 OK), `bash
  tests/bench/test_agent_beside.sh` (all passed).
- shellcheck 0.9.0 locally: only SC1091 (includes) and the same SC2015 as
  at 7046aa3 (now line 1166); nothing new. CI's shellcheck step is clean.
- 37 textual plants, one at a time, each restored (script in the
  reviewer's scratch space); the worktree was clean afterwards.
- Probes of the judge (below), and a probe of `skz_agent_stop` under
  `set -e` with an agent that had already ended.
- The check run 46787354557's artifact (`topology-bench-sequence`) read in
  an empty directory with `python3 -I`, and judged by the head's judge.
- CI check runs at 0caa1ea; the lint job's log.

## Plants (at 0caa1ea)

    caught   (e) upload check dropped (noise)
    caught   (e) not_uploading ignored (noise)
    caught   (e) clients not compared (noise)
    caught   (e) measured seconds not compared (noise)
    caught   (e) TB_MEM_LIMIT not compared (noise)
    caught   (e) build not compared (noise)
    caught   (e) serve args not compared (noise)
    caught   (e) the row's displayed serve_args compared (noise)
    caught   (e) one odd value allowed (len(seen) > 2) (noise)
    caught   (e) slowed_by ignored (noise)
    caught   (e) earlier_failed ignored (noise)
    caught   (e) premise reasons only for N rows (noise)
    caught   (e) premise reasons only for A rows (noise)
    caught   B2 job names no machine (noise)
    caught   B2 duplicate not detected (noise)
    caught   B2 count jobs, not machines (noise)
    caught   B2 duplicate FAILS dropped (noise)
    caught   B2 duplicate keeps its verdict (noise)
    caught   B2 no machine counted as one (noise)
    caught   B2 title not set in main (noise)
    caught   B2 one machine enough (noise)
    caught   G2 tick not checked (noise)
    caught   G2 floor from the row tick (noise)
    caught   G2 EVERY_S 120 (noise)
    caught   G2 --every-s dropped (beside)
    caught   G2 --every-s 120 (beside)
    caught   G2 skzinfo says every_s 120 (beside)
    caught   G2 row says every_s 120 (embedded)
    caught   N1 NaN allowed (noise)
    caught   N1 bool allowed (noise)
    caught   G3 window start exclusive (embedded)
    caught   G3 window end exclusive (embedded)
    caught   G3 agent block only with a window (embedded)
    caught   G3 old `wait; rc=$?` under set -e (beside)
    SURVIVED N2 no bounded loop after SIGKILL
    SURVIVED N2 unbounded wait kept (the "not ended" branch never taken)
    SURVIVED N2 loop 3 s
    34 of 37 caught; worktree clean

The N2 survivors need an agent that outlives SIGTERM by 120 s; like the
150 s bound on round 1, not testable cheaply. Accepted.

## Probes of the judge

Rows from `test_agent_noise.row()`/`job()` (as a TB_SKZ_UPLOAD=1 row has
them), order N A A N N A A N.

    B1 base (expect FAILS): FAILS noise 2.00 delta 11.25
    B1 fourth N row 62, daemon pid changed: NO VERDICT noise 12.00 delta 11.00
        - (e) row 8 (zfs-skyzfsd [N8]) was not a window of one daemon that uploads: its daemon was not shown to be the same at the window's two ends (pid 4242 and 9999)
    B1 fourth N row 62, no upload, 2 clients: NO VERDICT
        - (e) row 8 (zfs-skyzfsd [N8]) does not upload (TB_SKZ_UPLOAD)
        - (e) the rows differ in their clients: 8 (rows 1, 2, 3, 4, 5, 6, 7); 2 (rows 8)
    B1 fourth N row 62, nothing else wrong: HOLDS noise 12.00 delta 11.00 (the rule itself)
    clients absent on every row: HOLDS (not compared: rows from before the key)
    clients None on one row: NO VERDICT (differ)
    info absent on one row: NO VERDICT (serve arguments differ: '' and None)
    info absent on every row: HOLDS
    build 'not said' on every row: HOLDS
    build 'not said' everywhere, one binary hash differs: NO VERDICT (build differs)
    clients True on one row, 1 on others (hand-made): HOLDS (True == 1 as a dict key)
    duration_s NaN on an A row (hand-made): CRASH ValueError in floor_published
    duration_s '600' (str) on an A row: NO VERDICT (differ)
    slowed_by [] / earlier_failed [] (never written so): HOLDS
    upload {} on an N row: NO VERDICT (does not upload)
    skyzfsd None on an N row: NO VERDICT (does not upload; build and serve args differ)
    eight N rows, no A / eight A rows, no N: NO VERDICT (the count)

Outside (e)'s list (G4): N 11, 11.5, 12, 11.2 and A 13.5, 13.5, 14, 14
FAILS (noise 1.00, delta 2.40). Row 8 (N) at 13.8 with one of these:

    snap.mode 'zfs' (TB_SNAP_MODES on the entry): HOLDS noise 2.80 delta 2.00, no reason
    seed in its window (TB_SKZ_UPLOAD_FROM_LOAD=window, lease none at start): HOLDS, no reason
    skyzfsd.info.mem_max 256M (TB_SKYZFSD_MEM): HOLDS, no reason
    three A rows with keep 60 at 11.5 (A 11.5, 11.5, 11.5, 14): HOLDS noise 1.00 delta 0.15

B2 (judge_jobs on verdict dicts):

    H m1, H m2: SHOWN
    H m1, H m1: NO VERDICT (one runner counted twice)
    H m1, H m1, H m2: NO VERDICT
    H m1, F m1, H m2: FAILS
    F m1, F m1: FAILS
    NV m1, H m1, H m2: NO VERDICT
    H m1, H m2, H (no machine): SHOWN  -- judge_job never gives HOLDS without a machine ((d)), so not reachable
    job without machine: NO VERDICT, no machine named

`skz_agent_stop` under `set -e`, agent already ended (the beside test's
"die" stand-in, in a copy of the test): the subshell ends with 1 at
`kill -TERM "$SKZ_AGENT_PID"` (line 2038, traced with `set -x`); no
`agent_exit` line is written. The one caller, `teardown_topology`, runs
`set +e` first (line 1493), so safe today.

## Real rows (run 46787354557, 869153a)

Both rows: clients 8, duration 120, mem_limit 1G, one machine; build
`869153a4741a... (status read by skyzfsd sha256:5ebf0f2f7cd3)` on both;
`info.serve_args` '' on both; the row's `serve_args` names its own volume;
pid_same True, lease held epoch 1 at both ends, uploads committed in each
window; A1's agent: every_s 60, 2 rounds ok, 2 publishes. The head's judge
on the artifact: NO VERDICT for the count only (1 and 1), machine named;
given twice: "one runner counted twice". No (e) reason fires on real rows.

## CI at 0caa1ea (when read)

- Green, every job: lint (shellcheck clean; test_agent_beside.sh all
  passed, test_agent_noise.py 45 OK, test_embedded_python.py 9 OK), test,
  unit-arm64, coverage, e2e-tier-a, s3-backends, chart-lint, gate, changes
  (test and coverage were still running at the first read, green at the
  last).
- The round, runs 46790038133 and 46790041811 (dispatched at 7046aa3): in
  progress, not waited for. The row code is unchanged in the delta, so the
  head's judge applies to their rows.
- Codex: no review and no review comment on the pull request.

## Findings (as in the comment)

- No blocking finding. B1, B2, G2, G3, N1 to N5 fixed.
- G4 (gap, lead's decision): settings outside (e)'s list: an N row's
  snapshots (snap.mode), seed rows (and the docstring's gloss of
  not_uploading), the daemon's mem_max/create_args/upload_from_load, A rows'
  keep.
- N6: "Safe under set -e" holds for a live agent only (kill -TERM).
- N7: the row's every_s is a constant; the floor is what catches a slower tick.
