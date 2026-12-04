## Review of #228 at 6bf500c1863411b14ea95f7117a67e46ef67e03d

**Verdict: nothing blocks.** Each of D7, D8, N1 to N9, the D4 nit and S1 from #224's second look is settled. So are the automated reviewer's two P2s on #224 (a "dropped N events" notice, an eid gap).

- **Tests.** Each fix but one has a test that fails when the fix is reverted (about forty plants, one at a time; table below). The one without is the gap half of D8 as extended (finding 1).
- **On a real kernel.** The push's rig on ubuntu-26.04 is green and its table holds every line. I re-judged with this head's judge:
  - that artifact;
  - the four images' artifacts of #224's dispatch.

  All five end with exit 0.
- **What I would do before the merge.** None of these blocks:
  - answer the automated reviewer's new P2 on `reguid_check.py:504` ([thread](https://github.com/skyzfs/skyzfs/pull/228#discussion_r4798244622)). It is my finding 2, and I agree with it: a cheap fix of a wrong ERROR, not a wrong ok;
  - add the test of finding 1;
  - dispatch the four images, as the description says it will. The two shell changes have so far run only on ubuntu-26.04 amd64.
- **CI.** Green on every job that ran. The kernel probe, the replay rig and the daemon rig were cancelled within a minute of their start, as on #224. Details are in the CI section at the end.

The base is `zfs-topology` at 4079bb3; the merge base is ebd46bd. The head did not move while I reviewed.

### The three questions

**1. "Whole capture": is the rule right?** Yes, with one exception, finding 2, which can give a wrong ERROR. I found no case that gives a wrong ok.

- **A quiet pool reads ok, and should.**
  - The "before" capture is never empty on the rig: it holds pool_create, config_sync and the history events. An empty one is ERROR (`test_a_before_capture_with_no_event`).
  - The "after" capture shows that the queue it read went on from the one before. It holds the before's last eid, with consecutive eids after it. So every event posted since that eid would be in it.
  - That is exactly the tool line on every real run: events-1 equals events-0, "0 new events, eids 0x1 to 0x35".
- **A rolled-over queue is ERROR, as it should be.** The kernel keeps `zfs_zevent_len_max` events (512 by default) and drops the oldest.
  - A "before" capture of a rolled-over queue still has consecutive eids, so it is whole.
  - An "after" capture that rolled past the before's last eid lacks it. That is ERROR, or FAILED if it holds the original's vdev events.
  - The rig posts about 62 events in all, so it does not roll over.
- **The clone cannot reuse the original's eids.** The eid is one counter in the module, not one per pool.
  - The clone's events differ from the original's by `pool_guid`.
  - On the push's run, the clone's `sysevent.fs.zfs.pool_import` is eid 0x38 with pool_guid 0x317a95792e993a5. That is `new_guid` 222832900170159013 in ids.env, and 0x38 is newer than events-1's last, 0x35.
  - A `pool_import` of the original's GUID, or one already in events-1, does not count (`test_the_import_capture_holds_the_clones_import`).
- **A dropped notice and an eid gap are ERROR without the original's vdev events.** With them, they are FAILED. I checked this on the real artifact by data plants (see "On a real kernel").

**2. D8 as extended.** It is right. An "after" capture holds a new vdev event of the original when the event has an eid above the before's, the original's pool_guid, and a vdev class. Such a capture is FAILED:
- when it was cut (124, 141, the bound);
- when it has a dropped notice;
- when it has a gap;
- when it has a record without an eid.

With no such event, the same capture is ERROR. A cut or not-whole "before" capture is ERROR whatever "after" holds, since which events are new is then not known.

A fixture and the real artifact both give these results. The gap case alone has no test (finding 1).

**3. N7: are the capabilities read from the tool's own chain?** Yes.
- `reguid-rig.sh:274-276`: the shell that `setpriv` starts writes `/proc/$$/status` (its own) and then execs strace. strace's child execs chroot, and chroot execs the tool.
  - The bounding set cannot be raised.
  - Permitted and effective are worked out again at each exec, by the same rule, from the inheritable and bounding sets. Nothing in the chain changes either.
  - So the sets read are the tool's.
- **The quoting, checked locally.** I ran the rig's exact line through `setpriv` in a container, with the tool replaced by a reader of its own `/proc/self/status`.
  - The file holds the pid of the process that became strace.
  - Its CapPrm, CapEff and CapBnd equal the tool's own.
- **On the runner.** The push's `tool-caps.txt` has bits 21 and 27 clear in all three sets (`000001fff7dfffff`).
- **A missing or bad read is still ERROR.** Data plants on the real artifact:
  - no file: `no tool-caps.txt`;
  - an empty file: `no capability sets`;
  - CAP_MKNOD and CAP_SYS_ADMIN held: names the bits.
  - A grep that fails does not stop the exec (there is no `set -e` in the inner shell), so it shows as the empty-file ERROR. It does not leave the run untraced.
- **A forged file cannot be told apart.** No rig file can be. This is not a finding.

### Findings

None blocks. Most severe first.

1. **The gap half of D8 as extended has no test.**
   - **Where.** `reguid_check.py:942`; `test_reguid_check.py:872-888`. Certain.
   - **The planted fault.** `if new:` → `if new and 'consecutive' not in ' '.join(why):` turns "a gapped after capture with the original's io ereport" from FAILED into ERROR. All 93 tests pass.
   - **What is covered.**
     - `test_a_cut_capture_with_the_originals_events_is_a_verdict` covers 141, 124, the bound and a dropped notice.
     - The record-without-an-eid case is covered only because the bound case's filler lines have no eid.
   - **The code is right today.** Both a fixture and the real artifact with an io ereport two eids past the last give FAILED and exit 1.
   - **Why it matters.** The description says "every events check" was planted and caught. That is true of the checks, but not of D8's extension to gaps, which the description lists as done ("I went a little beyond D8").
   - **The fix.** Add a case to that test: the original's event after an eid gap (for example 0x6 after 0x3), and one with a record without an eid that is not filler.
2. **A whole capture with two eids out of order is ERROR (exit 2), a wrong ERROR.** Its code is certain; how often it happens is not known.
   - **Where.** `reguid_check.py:504`. The automated reviewer posted the same finding on this line after I wrote mine ([thread](https://github.com/skyzfs/skyzfs/pull/228#discussion_r4798244622)). It cites OpenZFS 2.4.1's `fm.c`; I could not open the source from this review.
   - **How it happens.** `zfs_zevent_post` takes the eid with an atomic increment before it takes `zevent_lock`.
     - So two threads that post at once can queue their events in the reverse order of their eids. `zpool events` prints them in queue order.
     - The rig's import window has events from more than one thread (the ioctl's `pool_import`, the sync thread's history events), so this can happen on a healthy run.
   - **The judge's answer.** A reversed pair reads "eids not consecutive: 0x3e after 0x3c, 0x3d after 0x3e", and the line is ERROR (data plant on the real artifact).
   - **The evidence so far.** None of the 15 real captures I read (five runs, three captures each) is out of order. It errs on the safe side: a red rig, never a wrong ok.
   - **The fix.** Check that the eids have no duplicate and that their sorted set covers the range from the smallest to the largest. Then take the "before" capture's `last` as its largest eid, not its last record's.
     - The last step matters. With "before" read as `[1, 3, 2]`, a `pool_import` at eid 3 would otherwise count as newer than `last` = 2.
     - A hole stays ERROR: an event dropped after its eid was taken cannot be told from a lost one.
     - Add a test with a reversed pair in each capture.
3. **`premise_strace_follows` passes when SPAWN reads nothing.** Low.
   - **Where.** `reguid_check.py:173`, `:338-348`, `:709-712`. Certain about the code; speculative about the trigger.
   - **The scenario.** strace's line for a clone changes (for example a decorated return value). The line then reads "0 tids spawned, 0 with no file of their own", which is ok.
   - **What covers it now.** The tests pin today's format (`test_a_passing_run` expects "1 tids spawned"). On the kernel, the line rests on the count being right.
   - **The suggestion.** Also check the other way: every file of the run's strace, but the one of the tid that made the exec, is a tid that a spawn returned. On the push's run that is 228 files against 227 spawned plus one.
4. **Two tests are missing from before this PR (both from #224).** Low.
   - **A failed `zpool events` that printed its header.** `capture()`'s check of the status (`reguid_check.py:904`) is not pinned when the text has its header.
     - The planted fault: `rc not in (0, 124, 141)` → `rc not in (0, 1, 124, 141)` passes every test.
     - Why: `test_a_capture_that_failed_is_no_evidence` writes no header, so the header check catches it first, and its "ended 1" text matches either way.
   - **`new_vdev_events`' eid filter.** Dropping `e.get('eid', -1) > last` passes every test. No fixture's "before" capture holds a vdev event of the original, and no real one does either.

### Each item against the code

Every plant below was applied alone, the tests run, and the file restored. "Caught" names a test that failed.

| Item | Change | Planted fault | Result |
|---|---|---|---|
| P2, dropped notice | `DROPPED`, `events()`, `not_whole()` | notice read as a record; not in `not_whole`; regex for "event" only | caught (3 tests) |
| P2, eid gap | `not_whole()` | gap not checked; a record without an eid accepted | caught |
| N9, before capture | `events()` | not whole accepted; empty accepted | caught |
| N9, after capture | `events()` | not whole accepted; before's last eid not needed; `None` after accepted | caught |
| N9, import | `events(..., import_guid)` | pool_import not needed; any GUID; an old eid; the GUID not passed | caught (each) |
| D8 | `capture()`, `events()` | events in a cut capture ERROR; cut before accepted; 124, 141 or the bound read as whole; no header accepted | caught (each); the gap half is not (finding 1) |
| N8 | `ostatus`, `healthy()` | 124 as ERROR; 124 ignored | caught |
| N1 | `SPAWN`, `unfollowed()` | missing ignored; `clone3` not read; untraced as ok | caught |
| N2 | `after_exec()` | first of two execs taken | caught |
| N3 | `exec_failed()` | errno not read | caught |
| N4 | `MAKES` | `io_uring_setup` out of MAKES | caught |
| N5 | docstring | a sentence | read: present |
| N6 | `tool_opens()` | `= ?` counted as wrong | caught |
| N7 | `isolation()`, rig | missing file accepted; partial sets accepted | caught; the rig's line checked as above |
| D4 nit | `control()` | no export.rc gives the old words | caught |
| S1 | `tool_resolver` | a refused path that is not the original's ignored | caught |
| D7 | words | rig, workflow, judge docstring | read: they say a chroot, not the pivot; the M3 notes' N4 still says pivot, which the description leaves to the lead |
| Exit codes | `exit_code()` | FAILED as 2; ERROR as 0 | caught (34+ tests each) |

`python3 tests/kernel/test_reguid_check.py`: 93 tests, OK.

shellcheck 0.9.0 on `reguid-rig.sh` with `tests/lib/lim.sh` and `tests/kernel/blktrace.sh` as inputs, and with `-x`: clean. CI's shellcheck job is green on the whole tree.

### On a real kernel

**The push's rig, [47307752578](https://github.com/skyzfs/skyzfs/actions/runs/47307752578).**
- **The run.** ubuntu-26.04, zfs 2.4.1, kernel 7.0.0-1020-azure. The job ran 09:40:02 to 09:42:44 and ended success.
- **The judge.** Its summary and this head's judge, run locally, give the same table: exit 0.
  - `premise_strace_follows` ok: "227 tids spawned, 0 with no file of their own".
  - `premise_isolation` ok.
  - `orig_vdev_events_tool` ok: "none (0 new events, eids 0x1 to 0x35)".
  - `orig_vdev_events_import` ok: "none (9 new events, eids 0x1 to 0x3e)".
  - `tool_resolver` ok: "3 refused, 3 of them the original's".
  - `status-orig-1.txt.rc` and `status-orig-2.txt.rc` are 0. Every events capture ended 0, with no dropped notice.
  - ctl_strace and ctl_probe CAUGHT.
- **What it shows of the new rule.** Its passing side on a real kernel:
  - whole captures with consecutive eids;
  - the before's last eid held;
  - the clone's `pool_import` found by its new GUID;
  - the status files and `tool-caps.txt` written by the new shell lines.
- **What it does not show.** The ERROR and FAILED sides, since nothing was dropped, cut or out of order.
- **Data plants on a copy of the artifact, one at a time.** These show the FAILED and ERROR sides on real captures:

  | Plant | Line | Exit |
  |---|---|---|
  | a dropped notice in events-2 | import ERROR | 2 |
  | a dropped notice in events-1 | both lines ERROR | 2 |
  | the original's io ereport in events-2, next eid | FAILED | 1 |
  | the same after a gap | FAILED, "read from a capture that ... is not whole" | 1 |
  | events-2's last two records swapped | ERROR | 2 |
  | events-2 at 124 | ERROR | 2 |
  | events-0 at 141 | ERROR | 2 |
  | status-orig-1 or status-orig-2 at 124 | FAILED, "a suspended original" | 1 |
  | tool-caps.txt missing, empty, or with the bits | ERROR | 2 |
  | export.rc missing | both controls ERROR, "the control did not run" | 2 |

**#224's four-image dispatch at d2b5778, [47300718138](https://github.com/skyzfs/skyzfs/actions/runs/47300718138).** I re-judged all four artifacts with this head's judge: ubuntu-24.04, 24.04-arm, 26.04 and 26.04-arm.
- Each is exit 0, with the same events lines (eids 0x1 to 0x2d and 0x36 on 24.04).
- So the new rule gives no wrong ERROR on any image's real captures.
- Those artifacts have no status `.rc` files. As the description says, they are read as before.

### What I could not verify

- **OpenZFS's own code for the eid order** (finding 2). I could not open it from this review. The automated reviewer's thread cites the lines.
- **Whether finding 2 has happened on a runner.** It has not in the 15 captures I read. How often it would happen is not known.
- **The two shell changes on ubuntu-24.04 and on arm64.** They have run only on ubuntu-26.04 amd64. I checked the single `setpriv` line locally, in a container that is not a runner. Its parts were already used on all four images in #224 (`setpriv --bounding-set`, dash).
- **A drop, a gap or a cut on a kernel.** None happened, so the judge's FAILED and ERROR sides rest on the tests and on the data plants above.

### CI at 6bf500c

I read it at 10:03 UTC, when every job had ended. Times are UTC, start to end.

| Workflow (run) | Job | Result | Time |
|---|---|---|---|
| skyzfs-ci, push ([47307752601](https://github.com/skyzfs/skyzfs/actions/runs/47307752601)) | gate | success | 09:34:32 to 09:34:35 |
| | lint | success | 09:36:12 to 09:49:50 |
| | unit-arm64 | success | 09:40:20 to 09:52:28 |
| | test | success | 09:42:43 to 09:58:44 |
| ci ([47307823722](https://github.com/skyzfs/skyzfs/actions/runs/47307823722)) | changes | success | 09:42:56 to 09:43:01 |
| | shellcheck | success | 09:43:02 to 09:43:54 |
| | chart-lint | success | 09:44:41 to 09:44:49 |
| | s3-backends | success | 09:45:01 to 09:49:11 |
| | lint | success | 09:45:06 to 09:55:08 |
| | test | success | 09:44:56 to 10:00:04 |
| | unit-arm64 | success | 09:44:38 to 10:01:35 |
| coverage ([47307823797](https://github.com/skyzfs/skyzfs/actions/runs/47307823797)) | changes | success | 09:40:01 to 09:40:05 |
| | coverage | success | 09:44:55 to 10:02:57 |
| | Publish badges | skipped | |
| e2e ([47307823949](https://github.com/skyzfs/skyzfs/actions/runs/47307823949)) | changes | success | 09:40:07 to 09:40:17 |
| | e2e-tier-a | success | 09:44:43 to 09:49:24 |
| skyzfs-reguid-rig, push ([47307752578](https://github.com/skyzfs/skyzfs/actions/runs/47307752578)) | the check (no kernel) | success | 09:41:23 to 09:41:29 |
| | reguid, ubuntu-26.04 | success | 09:40:02 to 09:42:44 |
| skyzfs-kernel-probe ([47307823763](https://github.com/skyzfs/skyzfs/actions/runs/47307823763)) | ubuntu-24.04, ubuntu-26.04 | cancelled | at 09:35:13 |
| | kernel against flag | success | 09:44:34 to 09:44:41 |
| skyzfs-replay-rig ([47307823813](https://github.com/skyzfs/skyzfs/actions/runs/47307823813)) | every job | cancelled | at 09:35:14 |
| skyzfs-daemon-rig ([47307823958](https://github.com/skyzfs/skyzfs/actions/runs/47307823958)) | every job | cancelled | at 09:35:12 |

**The three cancelled workflows.** They start because the pull request touches `tests/kernel/`. None of them runs or sources a file this pull request changes (the reguid rig, its judge and tests, its workflow). Their cancellation hides no verdict on this change. Whether "cancelled" is acceptable at the merge is the lead's call, as on #224.

**The automated reviewer.** One P2 at 6bf500c (finding 2), unanswered when I read it at 10:03.

---
_Generated by [Claude Code](https://claude.ai/code)_
