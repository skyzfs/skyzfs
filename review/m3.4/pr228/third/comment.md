## Third look at #228 at be20df63d4e77cdf4aecdce3ef9cd84f171e19ad

**Verdict: nothing blocks.** It can merge once the author has answered the automated reviewer's new P2 at `reguid_check.py:537`. I would fix it in this PR, and that needs no decision from anyone. CI is green at be20df6, and nothing was still running when I wrote this (11:28 UTC).

- **The head is be20df6**, one commit on 6539825. It changes only `tests/kernel/reguid_check.py` and its tests.
- **CI.** Every job that ran has passed, and the last one, coverage, ended at 11:28 UTC. The push's reguid rig on 26.04 passed. The kernel probe, the replay rig and the daemon rig were cancelled by hand at about 11:02, as at 6539825. The path `tests/kernel/` starts them, but none of them reads the reguid judge.
- **The automated reviewer's two P2s at 6539825 are settled.** Each has a fix and a test, and I agree with both fixes.
  - [`:530`](https://github.com/skyzfs/skyzfs/pull/228#discussion_r4798530442): a record of the earlier capture after its last is named in why, so the line is ERROR, and it is not counted as new.
  - [`:535`](https://github.com/skyzfs/skyzfs/pull/228#discussion_r4798530124): the import window takes capture 0's eids as known.
- **The automated reviewer's new P2 has no reply yet.** It is at [`reguid_check.py:537`](https://github.com/skyzfs/skyzfs/pull/228#discussion_r4798952525). I reproduced it and agree with it.
  - It is a judge error on input the rig has never produced, not a hole that lets a harmed original pass.
  - One of its outcomes is a wrong ok of the import proof, though. The fix is four lines and one test's capture 0. I would make it in this PR (below).

**What I checked.**
- **The judge.** 105 tests pass. I planted 20 faults one at a time and restored after each. Every one failed a test, including the survivor from the last look.
- **The shell script.** It is unchanged since 6539825, and shellcheck is clean.
- **The real artifacts.** This head's judge gives exit 0 on all eleven:
  - #224's four images;
  - the 6bf500c push;
  - bd8ae2c's four images;
  - the 6539825 push;
  - this head's push.

### 1. Is ERROR right for a record of the earlier capture that comes again after the anchor?

**Yes.**
- The queue gains records only at its head. A record that the earlier capture held is older than the anchor, so it cannot come after it.
- A capture that shows one there is not the queue as the model reads it, so "none" cannot rest on it.
- FAILED would be a verdict against the original from a record that was there before the window began. That is the wrong FAILED that the P2 was about.
- ok would accept a capture that contradicts the model.
- Such a repeat is now named twice, by the check for an eid read twice and by the new `again`. That is harmless.

### 2. Does the rule open a wrong ok?

**No.** I ran these fixtures through the full judge. A capture is written as its eids in queue order. `O` marks an io ereport of the original, and `I` the clone's `pool_import`.

| events-0 | events-1 | events-2 | import line | exit |
|---|---|---|---|---|
| `[1,2]` | `[1O,2]` | `[1O,2,1O,3I]` | ERROR | 2 |
| `[1,2]` | `[1O,2]` | `[1O,2,1O,3I,4O]` | FAILED | 1 |
| `[1,2]` | `[1,2,3]` | `[1,2,3,1,5I]` (4 missing) | ERROR | 2 |
| `[1,2]` | `[1,2,3]` | `[1,2,3,4I,1]` | ERROR | 2 |
| `[1,2]` | `[1,2]` | `[2,1,2,3I]` (anchor read twice) | ERROR | 2 |

- **A repeat cannot hide a new record of the original.** The records after the anchor that the earlier capture lacks are still new. So a new io is still FAILED, as D8 wants.
- **A repeat cannot stand in for a missing eid.** The missing eid is a gap, and the repeat is named, so the line is ERROR. At the top of the queue the repeat alone is ERROR.
- **A repeat in the tool window** (`[1,2O]` then `[1,2O,2O,3]`) makes the tool line ERROR, exit 2.

### 3. Is it right to take capture 0's eids as known?

**Yes, for gaps.** It does not yet cover what is new; that is the :537 P2, below.

**Why a known eid cannot hide a lost event.**
- Every eid in capture 0 belongs to an event that was queued before capture 0 was read.
- Eids are unique, so no event queued later can have one. That includes an event whose eid was taken before capture 1 was read but which was queued after it.
- A known eid is therefore never an event of window 1→2, and counting it as seen cannot hide one that was dropped.

**Fixtures.**
- **An event lost in window 1→2 is still a gap.** `[1,2,3]`, `[1,2,3,4]`, `[1,2,3,4,6I]` gives ERROR, "0x6 after 0x4".
- **A record of capture 0 that capture 1 lacks is the tool line's to judge, and it does.** `[1,2,3]`, `[1,3,4]`, `[1,3,4,5I]` gives a tool line of ERROR, exit 2.
- **A capture 0 holding an eid that capture 1 lacks.** With `[1,2,3,5]` and `[1,2,3,4]`, the import line reads ok, since 5 is known. But the tool line is ERROR, and the run exits 2.
- **The 512-record case over three captures** passes on both lines, exit 0.
  - With 512 in no capture, the line is ERROR: "eids not consecutive over both captures and the earlier ones: 0x201 after 0x1ff".
  - The same, with 512 the original's io queued late, is FAILED, exit 1.

### 4. Are gaps below the window's lowest eid ignored safely?

**Yes.**
- **A reported gap lies wholly within the window's range.** The window's lowest eid is itself in the list that the gaps are read from. So a gap whose upper end is above it lies wholly within the range, and any other gap lies wholly below it.
- **A gap below the window lies between eids that capture 0 holds, and the tool line judges it.** `[1,3,4]`, `[4,5]`, `[4,5,6I]` gives a tool line of ERROR, exit 2.
- **A low eid queued late is not lost by the rule.** `[2,3]`, `[2,3]`, `[2,3,4I,1O]` gives FAILED, exit 1.
- **What stays unjudged was unjudged at 6539825 too.** That is an eid below every capture that was taken and never queued. It would need an event to stay between taking its eid and being queued from before capture 0 until after capture 2.

### The new P2 at :537

**I reproduced it** with `[1,2]`, `[2,3]`, `[2,3,1]`:
- **1 as the clone's `pool_import` gives ok, exit 0.** This is a wrong ok: the import proof (N9) rests on a record that capture 0 already held.
- **1 as an io of the original, with a real import 4, gives FAILED, exit 1.** This is a wrong FAILED.
- **The fallback branch** (`[1,2]`, `[2,3]`, `[1O,4,5I]`) also gives FAILED, exit 1.

**Why it is theoretical.**
- It needs a record that left capture 1's tail to come back in capture 2, and the queue cannot do that.
- In the rig, capture 0 is read before the tool runs. So capture 0 cannot hold the clone's import under the GUID the tool gives it.
- In all eleven real artifacts, every eid of capture 0 is in capture 1. So no capture 2 holds a known eid that capture 1 lacks.

**The fix.** It is the :530 rule applied to the earlier captures as well, in both branches of `window()`:

```python
    old = set(b_eids) | {x for x in known if x is not None}
    ...
        new = [e for e in a if e.get('eid') not in old]            # :530
    ...
        new = [e for e in a[i + 1:] if e.get('eid') not in old]    # :537
        again = sorted({e.get('eid') for e in a[i + 1:] if e.get('eid') in old})
```

**What I saw when I tried it in a scratch copy.**
- **The three cases above each give ERROR, exit 2.** An old io beside a really new one is still FAILED.
- **Nothing else changes.** The 512 case and the :530 case give the same result as before, and so do the eleven artifacts.
- **One test has to change: its capture 0 needs setting.** The test is the second case of `test_a_capture_read_before_a_lower_eid_was_queued`, with events-1 `[2]` and events-2 `[2, 1 io, 3 import]`.
  - That case keeps the fixture's default events-0, which holds eid 1 as a `pool_create`. With the fix, eid 1 is known, so the case reads ERROR and not FAILED.
  - Its scenario says that eid 1 was queued late, so its capture 0 should not hold eid 1.
  - With events-0 set to `[2]`, all 105 tests pass, both at this head and with the fix.
- **The wording of why should change too.** When the repeated record is capture 0's, why should say "of an earlier capture".

### Plants

I planted 20 faults one at a time, restoring after each. Every one failed at least one test.

- **:530.**
  - Records after the anchor all counted as new.
  - `again` read from the new records only.
  - `again` not reported.
- **:535.**
  - `known` ignored.
  - capture 0 not passed at the call site.
  - events-1 passed in its place.
  - capture 0's eids not read.
- **Gaps below the lowest eid.**
  - No lower bound.
  - `>=` for `>`.
  - The bound taken from the known eids too.
  - The highest eid as the bound.
  - The bound taken from the later capture only.
- **The prefix compared as a sorted set.** This is the survivor from the last look; it is now caught.
- **The rest of `window()`.**
  - New records read by eid above the earlier capture's highest.
  - The gap check off.
  - The fallback with no new records.
  - The prefix check off.
- **Elsewhere.**
  - D8's gap case made ERROR.
  - No root strace file accepted.
  - The check for an eid read twice off.

### The real artifacts

This head's judge, run on the artifacts as the rig left them, gives the same lines as before. Every line is ok, and every run exits 0.

| Run | Images | Tool line | Import line |
|---|---|---|---|
| [47300718138](https://github.com/skyzfs/skyzfs/actions/runs/47300718138) (#224) | 24.04, 24.04-arm, 26.04, 26.04-arm | none, 0 new | none, 9 new |
| [47307752578](https://github.com/skyzfs/skyzfs/actions/runs/47307752578) (6bf500c push) | 26.04 | none, 0 new | none, 9 new |
| [47313351085](https://github.com/skyzfs/skyzfs/actions/runs/47313351085) (bd8ae2c dispatch) | 24.04, 24.04-arm, 26.04, 26.04-arm | none, 0 new | none, 9 new |
| [47315452512](https://github.com/skyzfs/skyzfs/actions/runs/47315452512) (6539825 push) | 26.04 | none, 0 new | none, 9 new |
| [47321247604](https://github.com/skyzfs/skyzfs/actions/runs/47321247604) (this head's push) | 26.04 | none, 0 new | none, 9 new |

- **The eids are those of before.** They run 0x1 to 0x35, then 0x1 to 0x3e, on 26.04, and 0x1 to 0x2d, then 0x1 to 0x36, on 24.04.
- **`premise_strace_follows`** reads 227 tids spawned, 0 with no file of their own.

### CI at be20df6

| Workflow | Job | Result | Ran (UTC) | Time |
|---|---|---|---|---|
| ci | changes | success | 11:01:00 to 11:01:04 | 4 s |
| ci | shellcheck | success | 11:00:57 to 11:01:51 | 54 s |
| ci | chart-lint | success | 11:01:22 to 11:01:32 | 10 s |
| ci | s3-backends | success | 11:02:21 to 11:06:06 | 3 m 45 s |
| ci | unit-arm64 | success | 11:02:22 to 11:10:35 | 8 m 13 s |
| ci | lint (runs `test_reguid_check.py`, passed at 11:09:55) | success | 11:02:23 to 11:11:20 | 8 m 57 s |
| ci | test | success | 11:02:21 to 11:15:37 | 13 m 16 s |
| coverage | changes | success | 11:00:57 to 11:01:00 | 3 s |
| coverage | coverage | success | 11:02:02 to 11:28:33 | 26 m 31 s |
| e2e | changes | success | 11:01:02 to 11:01:07 | 5 s |
| e2e | e2e-tier-a | success | 11:01:51 to 11:05:20 | 3 m 29 s |
| skyzfs-reguid-rig (push) | the check (no kernel) | success | 11:00:52 to 11:00:59 | 7 s |
| skyzfs-reguid-rig (push) | [reguid, ubuntu-26.04](https://github.com/skyzfs/skyzfs/actions/runs/47321247604) | success | 11:00:52 to 11:03:46 | 2 m 54 s |
| skyzfs-ci (push) | gate | success | 11:00:53 to 11:00:58 | 5 s |
| skyzfs-ci (push) | lint, test, unit-arm64 | skipped (the branch has a pull request open) | | |
| skyzfs-kernel-probe | two images | cancelled by hand; "kernel against flag" passed | to 11:02:22 | |
| skyzfs-replay-rig | kernel jobs | cancelled by hand; "which server" and "log reader and planning" passed | to 11:02:04 | |
| skyzfs-daemon-rig | kernel jobs and the judge's table | cancelled by hand; "which server" passed | to 11:02:20 | |

The coverage and test jobs took longer than at 6539825 (16 m 18 s and 10 m 40 s there). Both passed, and the times are those of the runners.

---
_Generated by [Claude Code](https://claude.ai/code)_
