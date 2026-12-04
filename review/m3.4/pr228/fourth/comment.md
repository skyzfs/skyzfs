## Fourth look at #228 at 4bdcf246c894d3fcc27398fa877fa806d2eb41fd

**Verdict: nothing blocks.** It can merge once the author has answered the automated reviewer's new P2 at [`reguid_check.py:540`](https://github.com/skyzfs/skyzfs/pull/228#discussion_r4799306105), which it posted on this head at 11:40 UTC. I reproduced it and agree with it. It is a one-condition fix, and I would make it in this PR, with finding 1 below. That needs no decision from anyone. CI is green at 4bdcf24, and nothing was still running when I wrote this (11:53 UTC).

- **The head is 4bdcf24**, one commit on be20df6. It changes only `tests/kernel/reguid_check.py` and its tests.
- **The automated reviewer's P2 at [`:537`](https://github.com/skyzfs/skyzfs/pull/228#discussion_r4798952525) is fixed**, with a test, and answered on its thread. I agree with the fix.
  - A record whose eid an earlier capture held, and that the earlier capture of the window no longer holds, is named in why and is never new. That holds in both branches of `window()`.
  - The reviewer's two cases, and the fallback branch, are each ERROR, exit 2. A really new io of the original beside such a record is still FAILED.
- **The automated reviewer's new P2 at `:540`** is older than this head. A record cut before its eid line counts as new in the fallback branch, and that gives a wrong FAILED (below).
- **One minor finding of mine, not blocking:** a test is missing for that last property in the branch with an anchor (finding 1). It needs one assertion.
- **CI.** Every job that ran has passed, and the last one, unit-arm64, ended at 11:53 UTC. The push's reguid rig on 26.04 passed. The kernel probe, the replay rig and the daemon rig were cancelled by hand at 11:31, as at the last two heads; none of them reads the reguid judge. This time the push's skyzfs-ci run was cancelled by hand too. At be20df6 its gate passed and its jobs were skipped, since the branch has a pull request open, so nothing that would have run was lost.

**What I checked.**
- **The judge.** 106 tests pass. I planted 30 faults one at a time and restored after each. 28 failed a test.
  - One survivor is finding 1.
  - The other changes only the wording of an ERROR, not the verdict.
- **The shell script.** It is unchanged since be20df6, and shellcheck is clean.
- **The real artifacts.** This head's judge gives exit 0 on all twelve, and its output is byte for byte the same as be20df6's:
  - #224's four images;
  - the 6bf500c push;
  - bd8ae2c's four images;
  - the 6539825 and be20df6 pushes;
  - this head's push.
- **A plant in a real capture** gives ERROR where be20df6 gave a wrong ok or a wrong FAILED (below).

### Against my scratch fix

**The same records are new.**
- My fix took as old the eids of the earlier capture and of `known`.
- This one excludes the earlier capture's eids and `left`, the eids that `known` held and the earlier capture no longer does. That is the same set.

**Two differences, both for the better.**
- **The return is named on a line of its own.** My fix folded it into "records of the earlier capture after its last", which would have said the wrong thing.
- **`back` is read over the whole later capture.** So a return before the anchor, or in the fallback branch, is named too. Before the anchor it was already ERROR, by the prefix check.

**The tests.**
- The second case of `test_a_capture_read_before_a_lower_eid_was_queued` now has events-0 `[2]`, as proposed.
- A new test covers the reviewer's two cases, the fallback branch, and an earlier eid that the earlier capture still holds, which is not a return.

### Your questions

**1. Are the three cases ERROR?** Yes, through the full judge. A capture is written as its eids in queue order. `O` marks an io ereport of the original, and `I` the clone's `pool_import`.

| events-0 | events-1 | events-2 | be20df6 | 4bdcf24 |
|---|---|---|---|---|
| `[1I,2]` | `[2,3]` | `[2,3,1I]` | ok, exit 0 | ERROR, exit 2 |
| `[1O,2]` | `[2,3]` | `[2,3,1O,4I]` | FAILED, exit 1 | ERROR, exit 2 |
| `[1O,2]` | `[2,3]` | `[1O,4,5I]` (no anchor) | FAILED, exit 1 | ERROR, exit 2 |
| `[1O,2]` | `[2,3]` | `[2,3,1O,5I]` (4 missing) | FAILED, exit 1 | ERROR, exit 2 |
| `[1I,2]` | `[2,3]` | `[2,3,1I,4I]` | ok, exit 0 | ERROR, exit 2 |
| `[1O,2]` | `[2,3]` | `[1O,2,3,4I]` (inside the prefix) | ERROR, exit 2 | ERROR, exit 2 |

**2. Is a really new io of the original still FAILED?** Yes, in both branches.
- `[1O,2]`, `[2,3]`, `[2,3,1O,4I,5O]` gives FAILED, "1 new of the original's", exit 1.
- `[1O,2]`, `[2,3]`, `[1O,4,5I,6O]` (no anchor) gives FAILED, "1 new", exit 1.
- At be20df6 both said "2 new", counting the returned record.

**3. Are the 512 case, the :530 case and the earlier fixtures unchanged?** Yes.
- I ran 21 scenarios without a return through both heads' judges. The judge's lines are the same, word for word. They are:
  - the six :530 cases;
  - the 512 case over three captures, with 512 in no capture, with 512 as the original's late io, and with capture 2 trimmed further;
  - the three cases of known eids;
  - the two gaps below the window;
  - the six fixtures of the earlier looks (reversed pairs, late lower eids, a hole filled, a lower eid never queued, a plain run).
- Only the eight :537 rows changed, and in every one of them the change is a new reason in why. Five of them changed their verdict, as in the table.

**4. Does the new reason read sensibly?** Yes, though it is long. It appears as:

> events-2.txt records that a capture before the earlier one held, and the earlier one no longer did, again: 0x1

- It names the capture, the fault and the eid, and it sits beside the other reasons as they do.
- A shorter wording would read more easily, for example "records that had left the queue before the earlier capture, again: 0x1". That is optional.

**5. Did anything else in the diff change?** No. The diff is:
- the docstring;
- `left` and `back`, and the reason;
- the two `new` lines;
- the one test's capture 0;
- the new test.

### The automated reviewer's new P2 at :540

**I reproduced it.** The later capture was cut by `lim` (124) inside a record, after `pool_guid` and before `eid`. In the first three rows the earlier capture is `[1O,2]`; in the last it is `[1,2]`.

| events-2 | 4bdcf24 | with the fix |
|---|---|---|
| record 1 cut before its eid line (no anchor) | FAILED, "1 new", exit 1 | ERROR, exit 2 |
| the same, with the eid line kept | ERROR, exit 2 | ERROR, exit 2 |
| a whole new io 5, then io 6 cut before its eid (no anchor) | FAILED, "2 new", exit 1 | FAILED, "1 new", exit 1 |
| anchor present, then a new io cut before its eid | FAILED, "1 new", exit 1 | FAILED, "1 new", exit 1 |

**Why it is wrong.**
- In the fallback branch, a record is new only because the earlier capture lacks its eid. A record without an eid cannot be shown new.
- The likeliest reason for a missing anchor in a cut capture is that the cut came before the anchor. Then the records read are old ones, as in the reviewer's case.

**Where it comes from.** It is not from this head. The fallback has counted every record that the earlier capture lacks since 6539825, and be20df6 gives the same FAILED.

**When it happens.** It needs two things:
- an io ereport of the original in events-1, which no real run has had;
- a capture cut inside that record, which happens when `lim` stops `zpool events` on a pool that posts without end.

It is a wrong FAILED, a false verdict against the product, so I would fix it.

**The fix** is the reviewer's, in the fallback branch only:

```python
        new = [e for e in a if e.get('eid') is not None
               and e.get('eid') not in b_eids and e.get('eid') not in left]
```

- With it, all 106 tests pass, and the table's last column is what I saw. `not_whole` already names "a record without an eid", so the line is ERROR.
- A whole new io beside the cut record is still FAILED.
- In the branch with an anchor, a record after the anchor is new by its place in the queue, eid or not. So FAILED for a cut new io of the original there is right, as D8 wants, and that branch should stay as it is.

### Finding 1 (minor): a return that hides a new record of the original in the branch with an anchor is not tested

- I planted `new = [] if back else [...]` in the branch with an anchor, and every test passed.
- The code is right: my scenario above gives FAILED. But no test holds D8 here, that a new vdev event of the original is FAILED even beside a fault of the capture.
- The new test's second case does not catch the plant. Its import 4 is the only new record, and losing it still leaves the line ERROR.
- The same plant in the fallback branch is caught, by the assertion `new == [5]`.
- One assertion would close it, for example `window([2, 3], [2, 3, 1, 4], known={1, 2})` giving new `[4]` and "again: 0x1" in why. A case through the full judge with a really new io, FAILED, exit 1, would do too.

### A plant in a real capture

I took this head's push artifact (26.04) and removed eid 0x1, the original's `pool_create`, from events-1 and events-2, as if the queue had trimmed it. Then I put it back at the end of events-2.

| Variant | be20df6 | 4bdcf24 |
|---|---|---|
| The record as it was | ok, "10 new events", exit 0 | ERROR, exit 2 |
| The record as an io of the original | FAILED, "1 new", exit 1 | ERROR, exit 2 |
| The same, and a really new io of the original | FAILED, "2 new", exit 1 | FAILED, "1 new", exit 1 |

The tool line stays ok in all three, and no other line is ERROR or FAILED.

### Plants

I planted 30 faults one at a time and restored after each. 28 failed at least one test.

**New code (10).**
- The reason not reported.
- `left` counted as new: in the branch with an anchor, and in the fallback branch.
- `left` empty.
- `left` not minus the earlier capture: this one fails 15 tests.
- `left` taken against the later capture.
- `back` read from the earlier capture.
- **Survivor:** `back` read only after the anchor. It is equivalent in verdict: a return before the anchor is still ERROR, by the prefix check, and only the reason's wording changes.
- A return hiding the new records:
  - in the fallback branch, caught;
  - **in the branch with an anchor, a survivor:** finding 1.

**From the third look (20), rewritten for the new lines; all caught.**
- **:530.**
  - Repeats counted as new.
  - `again` read from the new records only.
  - `again` not reported.
- **:535.**
  - `known` ignored for gaps.
  - capture 0 not passed at the call site.
  - events-1 passed in its place.
  - capture 0's eids not read.
- **The lower bound of the gaps.** Five plants.
- **The prefix compared as a sorted set.**
- **The rest of `window()`.**
  - New records read by eid above the highest.
  - The gap check off.
  - The fallback with no new records.
  - The prefix check off.
- **Elsewhere.**
  - D8's gap case made ERROR.
  - No root strace file accepted.
  - The check for an eid read twice off.

### The real artifacts

| Run | Images | Tool line | Import line | Exit |
|---|---|---|---|---|
| [47300718138](https://github.com/skyzfs/skyzfs/actions/runs/47300718138) (#224) | 24.04, 24.04-arm, 26.04, 26.04-arm | none, 0 new | none, 9 new | 0 |
| [47307752578](https://github.com/skyzfs/skyzfs/actions/runs/47307752578) (6bf500c push) | 26.04 | none, 0 new | none, 9 new | 0 |
| [47313351085](https://github.com/skyzfs/skyzfs/actions/runs/47313351085) (bd8ae2c dispatch) | 24.04, 24.04-arm, 26.04, 26.04-arm | none, 0 new | none, 9 new | 0 |
| [47315452512](https://github.com/skyzfs/skyzfs/actions/runs/47315452512) (6539825 push) | 26.04 | none, 0 new | none, 9 new | 0 |
| [47321247604](https://github.com/skyzfs/skyzfs/actions/runs/47321247604) (be20df6 push) | 26.04 | none, 0 new | none, 9 new | 0 |
| [47325830945](https://github.com/skyzfs/skyzfs/actions/runs/47325830945) (this head's push) | 26.04 | none, 0 new | none, 9 new | 0 |

- **The eids.** They run 0x1 to 0x35, then 0x1 to 0x3e, on 26.04, and 0x1 to 0x2d, then 0x1 to 0x36, on 24.04.
- **`premise_strace_follows`** reads 227 tids spawned, 0 with no file of their own, in all twelve.

### CI at 4bdcf24

| Workflow | Job | Result | Ran (UTC) | Time |
|---|---|---|---|---|
| ci | changes | success | 11:34:26 to 11:34:34 | 8 s |
| ci | shellcheck | success | 11:34:19 to 11:35:02 | 43 s |
| ci | chart-lint | success | 11:35:04 to 11:35:10 | 6 s |
| ci | lint (runs `test_reguid_check.py`, passed at 11:42:37) | success | 11:35:12 to 11:44:04 | 8 m 52 s |
| ci | s3-backends | success | 11:36:12 to 11:42:18 | 6 m 6 s |
| ci | test | success | 11:34:52 to 11:47:33 | 12 m 41 s |
| ci | unit-arm64 | success | 11:36:48 to 11:53:13 | 16 m 25 s |
| coverage | changes | success | 11:32:40 to 11:32:44 | 4 s |
| coverage | coverage | success | 11:34:09 to 11:50:50 | 16 m 41 s |
| coverage | Publish badges | skipped, as on every pull request | | |
| e2e | changes | success | 11:34:35 to 11:34:42 | 7 s |
| e2e | e2e-tier-a | success | 11:37:03 to 11:40:48 | 3 m 45 s |
| skyzfs-reguid-rig (push) | [reguid, ubuntu-26.04](https://github.com/skyzfs/skyzfs/actions/runs/47325830945) | success | 11:31:32 to 11:34:10 | 2 m 38 s |
| skyzfs-reguid-rig (push) | the check (no kernel) | success | 11:34:12 to 11:34:24 | 12 s |
| skyzfs-ci (push) | gate, lint, test, unit-arm64 | cancelled by hand | to 11:31:11 | |
| skyzfs-kernel-probe | two images | cancelled by hand; "kernel against flag" passed | to 11:31:08 | |
| skyzfs-replay-rig | every job | cancelled by hand | to 11:31:09 | |
| skyzfs-daemon-rig | every job | cancelled by hand | to 11:31:10 | |

The unit-arm64 job took twice as long as at be20df6 (8 m 13 s there). It passed, and the times are those of the runners.

---
_Generated by [Claude Code](https://claude.ai/code)_
