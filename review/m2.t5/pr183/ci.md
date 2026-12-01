# CI at the head 95f1b01 (#183)

Read from `commits/95f1b01/check-runs` and the runs' artifacts. The first
set of runs (pushed earlier on the same head) was cancelled by concurrency;
the runs below are the second set.

## Green

lint, test, unit-arm64, coverage, s3-backends, chart-lint, e2e-tier-a;
replay rig (product layout, whole-pool layout, through skyzfsd 24.04 and
26.04, write into a hole 24.04 and 26.04, log reader); cut rig (run
46726410016: kernel against flag, ubuntu-24.04, ubuntu-26.04); the daemon
rig's table and judge; the agent rig's and the publish rig's no-kernel
jobs.

## Tables read (not the colour)

Agent rig, run 46726409850, ubuntu-26.04:

- rt (aretain/results.tsv): 103 ok, 2 CAUGHT (ctl_K_keep_3, ctl_K_left),
  2 INFO, exit 0.
  - premise_S_held ok: held after round 1, let go after round 4; the two
    names due while held were due by round 4. t1 stuck (members=5), t2
    retired in round 4 while t1 was stuck, t1 retired in round 5. The
    wait for `retired` returned at once (t2 retired before the dump).
  - A-members: given up why=person left=members:5; young ran two rounds
    with the default keep and left all 5 snapshots @t, t still given up
    (pin_A-members_kept_young ok); the run retired it in round 1; the trace
    has look-given-up after before the first destroy-member
    (pin_A-members_looked_first ok).
- r (arun/results.tsv): 99 ok, CAUGHT 1, CAUGHT_AT_FILES 1,
  CAUGHT_AT_SNAPSHOT 1, 10 INFO, exit 0. pin_R-rewind_first_ask_accepted
  ok: cut 81, mark 65 (newest cut before it of group 95), answered
  accepted, 0 asks refused rewound.
- a1, a2, d, f, fz: success.
- k (arare/results.tsv): 1067 ok, CAUGHT 1, CAUGHT_AT_FILES 1,
  CAUGHT_AT_SNAPSHOT 1, 113 INFO, no FAILED or ERROR; job success. (k is
  not touched by this pull request beyond the shared recorder.)

Publish rig, run 46726409903, ubuntu-26.04: 176 ok, 2 CAUGHT,
1 CAUGHT_AT_FILES, 25 INFO, exit 0. pin_retire_lines ok in pretire
(`e1 refused other`, `e1 retired`, `e1 gone`, `e9 gone`,
`e3 refused asked`) and pkillret (`k1 gone`); each line names the commit
asked, and the refusal `other` the commit snap/T named.

## Daemon rig

DAEMON_PLACEHOLDER
