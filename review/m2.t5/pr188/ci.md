# CI at the head 67a8ce0

I read this at 01:22 UTC on 2026-12-02. 69 check runs:

- 63 success;
- 5 cancelled: the push runs of 00:16, replaced when the pull request opened at 00:34 (publish 26.04, unit-arm64, test, agent k, agent rt);
- 1 skipped (Publish badges).

None is still running. There are no reviews and no comments on the pull request yet,
Codex's included.

## Pull request runs (event pull_request, created 00:34:09)

| Workflow | Run | Conclusion |
|---|---|---|
| ci | 46779993556 | success (lint: shellcheck, fmt, clippy plain and with each feature, `test_agent_record.sh`; test; unit-arm64) |
| coverage | 46779993410 | success |
| e2e | 46779993522 | success |
| skyzfs-kernel-probe | 46779993473 | success |
| skyzfs-nodeb-rig | 46779993552 | success |
| skyzfs-publish-rig | 46779993679 | success |
| skyzfs-cut-daemon | 46779993508 | success |
| skyzfs-agent-rig | 46779993745 | success |
| skyzfs-daemon-rig | 46779993555 | success |
| skyzfs-replay-rig | 46779993486 | success |

## The kernel jobs, read from their logs

### Agent rig

| Part | Result lines | Worst exit |
|---|---|---|
| rt | ok=131, FAILED=0, ERROR=0, CAUGHT=3, INFO=3 | 0 |
| k | ok=1082, FAILED=0, ERROR=0, CAUGHT 3 (CAUGHT, CAUGHT_AT_FILES, CAUGHT_AT_SNAPSHOT), INFO=114 | 0 |
| a1, a2, d, f, fz, r | job green | not read line by line; they do not run case O and this pull request does not change their checks |

runs.md has rt in full.

### Daemon rig (a pull request that touches `tests/kernel/` runs the daemon and the stand-in)

| Job | PASS | NA | WAITING | FAIL |
|---|---|---|---|---|
| ubuntu-24.04, daemon | 53 | 1 | 1 | 0 |
| ubuntu-26.04, daemon | 53 | 1 | 1 | 0 |
| ubuntu-26.04-arm, daemon | 53 | 1 | 1 | 0 |
| ubuntu-24.04, stand-in | 30 | — | 25 | 0 |
| ubuntu-26.04, stand-in | 30 | — | 25 | 0 |

- On the daemon jobs, the WAITING line is `pin_failed_volume_while_a_request_is_held`, the
  known one.
- The stand-in's WAITING lines are the lines that it does not serve, for example "the
  stand-in has no write unit".

### Replay rig

| Layout | Flush boundaries checked | Deep check | Scrubs failed | fsync marks |
|---|---|---|---|---|
| product (local log device) | 110 of 110 | at 110 | 0 | — |
| whole pool (no log device) | 487 of 487 | at 487 | 0 | 381 of 381 |

The rest are green: publish, nodeb, cut daemon, record through skyzfsd (26.04, 26.04-arm,
26.04-upload), write into a hole, and the no-kernel logic jobs.
