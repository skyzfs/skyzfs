# CI at the head (341a702)

Every check run at 341a702 completed: 55 success, 1 skipped (coverage's
"Publish badges", which runs on main only). Read once all were done.

| Run | Workflow | Event | Jobs |
|---|---|---|---|
| 46747771562 | skyzfs-ci | push | gate, lint, test, unit-arm64: success |
| 46754256295 | ci | pull_request | changes, chart-lint, lint, s3-backends, test, unit-arm64: success |
| 46754256210 | coverage | pull_request | changes, coverage: success; Publish badges skipped |
| 46754256497 | e2e | pull_request | changes, e2e-tier-a: success |
| 46754256217 | skyzfs-kernel-probe | pull_request | ubuntu-24.04, ubuntu-26.04, kernel against flag: success |
| 46754256324 | skyzfs-publish-rig | pull_request | publish through skyzfsd and check (176 ok, 3 CAUGHT, 25 INFO, worst exit 0), the logic: success |
| 46754256463 | skyzfs-replay-rig | pull_request | both layouts (`zdb -bcc` exit 0), through skyzfsd on 24.04 and 26.04 (pull-request budget, 119 of 2035 and 120 of 2057 prefixes, `zdb` exit 0), write into a hole on both: success |
| 46754256545 | skyzfs-agent-rig | pull_request | the eight parts, each worst exit 0 (`runs.md`); the logic: success |
| 46747769906 | skyzfs-agent-rig | workflow_dispatch | the eight parts, each worst exit 0 (`runs.md`) |
| 46754256616 | skyzfs-daemon-rig | pull_request | daemon on 24.04, 26.04, 26.04-arm; stand-in on 24.04, 26.04; the table's judge: success |

## The daemon rig's tables (46754256616)

Rows of each job's table by result. Every FAIL is a negative control
(`ctl_*`), which the judge expects to fail; the judge exited 0 on each.

| Job | PASS | WEAKER | NOT_EXERCISED | WAITING | NA | FAIL (controls) |
|---|---|---|---|---|---|---|
| ubuntu-24.04, daemon | 54 | 13 | 12 | 1 | 2 | 5 |
| ubuntu-26.04, daemon | 54 | 13 | 12 | 1 | 2 | 5 |
| ubuntu-26.04-arm, daemon | 54 | 13 | 12 | 1 | 2 | 5 |
| ubuntu-24.04, stand-in | 31 | 15 | 10 | 26 | 0 | 5 |
| ubuntu-26.04, stand-in | 31 | 15 | 10 | 26 | 0 | 5 |

The daemon's one WAITING is `pin_failed_volume_while_a_request_is_held`
(not built), its two NA the log store's lines (the in-place store). The
daemon's controls that fail: torn overlapping writes, kill without
reissue, hold too short, volume that does not fail, g's old content
after a good sync; the stand-in's: the first four and delay before apply.

No product code changed in this pull request; the daemon and replay rigs
ran because it touches `tests/kernel/`.
