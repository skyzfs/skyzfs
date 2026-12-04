## Fourth look at #228 at 62bd16bf39c426567124d1bde2f47b1b59bf7a2f

**Verdict: nothing blocks.** It can merge once the author has answered the automated reviewer's new P2 at [`reguid_check.py:543`](https://github.com/skyzfs/skyzfs/pull/228#discussion_r4799553005), which it posted on this head at 12:05 UTC. I reproduced it and agree with it. It is the :540 fault one step further on, a capture cut inside the eid line itself, and its fix is a few lines in `events()`. I would make that fix in this PR. None of it needs a decision from anyone. CI is green at 62bd16b, and nothing was still running when I wrote this (12:20 UTC).

- **The head moved during this look.** It was 4bdcf24 when I began and has been 62bd16b since 11:54 UTC. This look covers both commits on be20df6, and both change only `tests/kernel/reguid_check.py` and its tests.
  - 4bdcf24 answers the automated reviewer's P2 at [`:537`](https://github.com/skyzfs/skyzfs/pull/228#discussion_r4798952525).
  - 62bd16b answers its P2 at [`:540`](https://github.com/skyzfs/skyzfs/pull/228#discussion_r4799306105), posted on 4bdcf24.
- **The :537 fix: I agree with it.** A record whose eid an earlier capture held, and that the earlier capture of the window no longer holds, is named in why and is never new, in both branches of `window()`.
  - The reviewer's two cases and the fallback branch are each ERROR, exit 2.
  - A really new io of the original beside such a record is still FAILED.
- **The :540 fix: I agree with it.** It is the condition I tried before it landed, in the fallback branch only. There, a record cut before its eid line is no longer new. The capture's own faults make the line ERROR, and a whole new io beside it is still FAILED.
- **The automated reviewer's new P2 at `:543`.** A capture cut inside the eid line, such as `eid = 0x12` for 0x121, reads a wrong eid. In the fallback branch that is a wrong FAILED. In the branch with an anchor, it is a lost verdict when the wrong eid is one the earlier capture holds (below).
- **One minor finding, not blocking** (finding 1): two D8 properties of the branch with an anchor have no test. Each needs one assertion. The author may add them here or later.
- **CI.** Every job that ran at 62bd16b has passed, and the last one, coverage, ended at 12:19 UTC. The push's reguid rig on 26.04 passed.
  - The kernel probe, the replay rig and the daemon rig were cancelled by hand at about 11:56, as at every head of this PR. None of them reads the reguid judge.
  - At 4bdcf24, too, every job that ran had passed, the last at 11:53 UTC.

**What I checked.**
- **The judge.** 107 tests pass. I planted 35 faults one at a time and restored after each. 32 failed a test.
  - Two of the survivors are finding 1.
  - The third changes only the wording of an ERROR, not the verdict.
- **The shell script.** It is unchanged since be20df6, and shellcheck is clean.
- **The real artifacts.** All thirteen give exit 0 with this head's judge. The output is byte for byte the same as with the judges of 4bdcf24 and be20df6. They are:
  - #224's four images;
  - the 6bf500c push;
  - bd8ae2c's four images;
  - the 6539825, be20df6 and 4bdcf24 pushes;
  - this head's push.
- **Plants in a real capture.** Three of four give ERROR where be20df6 gave a wrong ok or a wrong FAILED. The fourth, with a really new io, stays FAILED, as it should (below).

### 4bdcf24: a record that left the queue and is back (:537)

**Against my scratch fix.**
- **The same records are new.** My fix took as old the eids of the earlier capture and of `known`. This one excludes the earlier capture's eids and `left`, the eids that `known` held and the earlier capture no longer does. That is the same set.
- **Two differences, both for the better.**
  - The return is named on a line of its own. My fix folded it into "records of the earlier capture after its last", which would have said the wrong thing.
  - `back` is read over the whole later capture, so a return before the anchor, or in the fallback branch, is named too. Before the anchor it was already ERROR, by the prefix check.
- **The tests.**
  - The second case of `test_a_capture_read_before_a_lower_eid_was_queued` now has events-0 `[2]`, as proposed.
  - A new test covers the reviewer's two cases, the fallback branch, and an earlier eid that the earlier capture still holds, which is not a return.

**The three cases are ERROR.** I ran these through the full judge. A capture is written as its eids in queue order. `O` marks an io ereport of the original, and `I` the clone's `pool_import`.

| events-0 | events-1 | events-2 | be20df6 | 4bdcf24 and 62bd16b |
|---|---|---|---|---|
| `[1I,2]` | `[2,3]` | `[2,3,1I]` | ok, exit 0 | ERROR, exit 2 |
| `[1O,2]` | `[2,3]` | `[2,3,1O,4I]` | FAILED, exit 1 | ERROR, exit 2 |
| `[1O,2]` | `[2,3]` | `[1O,4,5I]` (no anchor) | FAILED, exit 1 | ERROR, exit 2 |
| `[1O,2]` | `[2,3]` | `[2,3,1O,5I]` (4 missing) | FAILED, exit 1 | ERROR, exit 2 |
| `[1I,2]` | `[2,3]` | `[2,3,1I,4I]` | ok, exit 0 | ERROR, exit 2 |
| `[1O,2]` | `[2,3]` | `[1O,2,3,4I]` (inside the prefix) | ERROR, exit 2 | ERROR, exit 2 |

**A really new io of the original is still FAILED**, in both branches.
- `[1O,2]`, `[2,3]`, `[2,3,1O,4I,5O]` gives FAILED, "1 new of the original's", exit 1.
- `[1O,2]`, `[2,3]`, `[1O,4,5I,6O]` (no anchor) gives FAILED, "1 new", exit 1.
- At be20df6 both said "2 new", counting the returned record.

**The 512 case, the :530 case and the earlier fixtures are unchanged.**
- I ran 21 scenarios without a return through the judges of be20df6 and 4bdcf24. Their lines are the same, word for word. They are:
  - the six :530 cases;
  - the 512 case over three captures, with 512 in no capture, with 512 as the original's late io, and with capture 2 trimmed further;
  - three cases of known eids;
  - two gaps below the window;
  - six fixtures of the earlier looks.
- Only the eight :537 rows changed. Each gained a reason in why, and five changed their verdict, as in the table.
- All 29 rows are the same again at 62bd16b, since every record in them has an eid.

**The new reason reads sensibly, though it is long.** It appears as:

> events-2.txt records that a capture before the earlier one held, and the earlier one no longer did, again: 0x1

- It names the capture, the fault and the eid, and it sits beside the other reasons as they do.
- A shorter wording would read more easily, for example "records that had left the queue before the earlier capture, again: 0x1". That is optional.

**Nothing else in the diff changed.** It is the docstring, `left` and `back` with the reason, the two `new` lines, the one test's capture 0, and the new test.

### 62bd16b: a record cut before its eid, where the anchor is missing (:540)

**The change** adds `e.get('eid') is not None` to the fallback branch's `new`, with a docstring line and a test. The test is `test_a_record_cut_before_its_eid_is_not_new`, on the tool line:
- the cut record alone is ERROR;
- beside a whole new io it is FAILED, "1 new";
- a `window()` case gives no new records and a reason.

**Through the full judge.** In each case the later capture ends 124 (cut by `lim`) unless the row says otherwise.

| events-1 | events-2 | 4bdcf24 | 62bd16b |
|---|---|---|---|
| `[1O,2]` | record 1 cut before its eid line (no anchor) | FAILED, "1 new", exit 1 | ERROR, exit 2 |
| `[1O,2]` | the same, with the eid line kept | ERROR, exit 2 | ERROR, exit 2 |
| `[1O,2]` | a whole new io 5, then io 6 cut before its eid (no anchor) | FAILED, "2 new", exit 1 | FAILED, "1 new", exit 1 |
| `[1O,2]` | record 1 without its eid line, ended 0 (no anchor) | FAILED, exit 1 | ERROR, exit 2 |
| `[1,2]` | `[5]`, then a new io 6 cut before its eid (no anchor) | FAILED, exit 1 | ERROR, exit 2 |
| `[1,2]` | `[1,2]`, then a new io 3 cut before its eid (anchor) | FAILED, "1 new", exit 1 | FAILED, "1 new", exit 1 |
| `[1,2]` | `[1,2]`, then the clone's import 3 cut before its eid (anchor) | ERROR, exit 2 | ERROR, exit 2 |
| `[1,2]` | `[1,2,3I]`, whole, ended 0 | ok, exit 0 | ok, exit 0 |

**The queue's order.**
- `zpool events` reads from the oldest record, so a cut comes at the newest end, and the cut record is the last one read.
- **Where the anchor is missing**, there are two cases:
  - the cut came before the anchor, so the cut record is old (the reviewer's case);
  - the queue moved past the anchor, so it is new.

  Without its eid, the record cannot say which. Not counting it, and saying ERROR, is right.
- **Where the anchor is present**, the cut record comes after it, so it is new by its place, eid or not. Leaving that branch as it was is right, as D8 wants.

**`Judge.capture`, and why no false ok can appear.**
- **A cut capture can never read ok.** `capture` returns a capture that ended 124 or 141, or that reached the rig's line bound, with a reason, and `events()` puts that reason in why.
- **Neither can a record without an eid.** `not_whole` names it even in a capture that ended 0 (the fourth row).
- **The fix only takes records out of `new`.** It does so only in the branch where why always holds "lacks the earlier capture's last eid". So that branch could not read ok before, and it cannot now.
- **The import proof cannot pass on a cut import.** It reads the same new records, so a cut import there no longer counts, and the line stays ERROR.

**Can a real fault now hide as ERROR?** Yes, in one case, and it is the right trade.
- The case: the queue moved past the anchor, and its newest record, a new vdev event of the original, was cut before its eid (the fifth row). That is now ERROR, exit 2, where 4bdcf24 gave FAILED.
- This loses a verdict but gives no false pass. Exit 2 is the rig's error, and the run is not green.
- Any whole new record of the original beside the cut one is still FAILED (the third row).
- The case cannot be told apart from the reviewer's.
- A second way to lose a verdict, a cut inside the eid line, is the :543 P2, below.

### The automated reviewer's new P2 at :543

**I reproduced it.** In each case the later capture ended 124, and its text stops in the middle of a line, as `lim` leaves it. `lim` passes on what had been written by then, and `zpool events` writes into its pipe in blocks, not lines. events-0 is the same as events-1.

| events-1 | events-2 | 62bd16b | with an unfinished last line dropped |
|---|---|---|---|
| `[0x121O,0x122]` | record 0x121 cut to `eid = 0x12` (no anchor) | FAILED, exit 1 | ERROR, exit 2 |
| `[0x121O,0x122]` | record 0x121 cut to `eid = 0x` (no anchor) | ERROR, exit 2 | ERROR, exit 2 |
| `[0x121O,0x122]` | a whole new io 5, then 0x121 cut to `eid = 0x12` (no anchor) | FAILED, "2 new", exit 1 | FAILED, "1 new", exit 1 |
| `[0x11,0x12]` | `[0x11,0x12]`, then a new io 0x123 cut to `eid = 0x12` (anchor) | ERROR, exit 2 | FAILED, exit 1 |
| `[0x121,0x122]` | `[0x121,0x122]`, then a new io 0x133 cut to `eid = 0x13` (anchor) | FAILED, exit 1 | FAILED, exit 1 |
| `[1,2]` | `[1,2]`, then a new io 3 cut inside `pool_guid` (anchor) | ERROR, exit 2 | ERROR, exit 2 |
| `[1,2]` | `[1,2,3I]`, whole, ended 0 | ok, exit 0 | ok, exit 0 |

**The cause.** `events()` takes `eid = 0x12` as eid 0x12. A cut mid-value is valid hex, so the record is not "without an eid", and 62bd16b's rule does not see it.
- **In the fallback branch, the old io reads as new.** That is the reviewer's case, a wrong FAILED.
- **In the branch with an anchor, the eid does not decide what is new,** but it can still do harm. When the wrong eid is one that the earlier capture holds, the record is named as a repeat and is not new. So a new io of the original after the anchor reads ERROR, not FAILED (the fourth row).

**Where it comes from.** It is not from this head: be20df6 gives the same FAILED in the reviewer's case. No real capture has been cut so far: all 39 ended 0.

**The fix I tried.** I dropped an unfinished last line in `events()` before parsing, that is, a last line with no newline after it. All 107 tests pass, and the table's last column is what I saw.
- The reviewer's case becomes a record without an eid, so it is ERROR.
- A whole new io beside it is still FAILED, now "1 new".
- A new io cut after the anchor is FAILED whatever its cut eid reads.

**Where it could go.** A whole `zpool events -v` ends with a newline, so it is safe in `events()` for any capture. It could also go in `Judge.capture`, for a cut capture alone.

**What it does not cover.** If `zpool events` wrote to stderr before it was abandoned, `lim` appends that after the partial line. The line then reads `eid = 0x12` followed by the message. `int(v, 0)` fails on that, so the eid is None, unless the message happened to be all hex.

### Finding 1 (minor): two D8 properties of the branch with an anchor have no test

Two plants in that branch pass every test:
- **`new = [] if back else [...]`.** A return would hide every new record of the original. My scenario above gives FAILED, but no test holds it.
  - The second case of the :537 test does not catch it: its import 4 is the only new record, and losing it still leaves the line ERROR.
  - The same plant in the fallback branch is caught, by the assertion `new == [5]`.
- **The :540 condition applied in the branch with an anchor as well.** A new io of the original cut before its eid would then be ERROR, not FAILED. The author's reply says that branch is left as it is by design, but nothing pins it.

The code is right in both. One assertion each would close them, for example:
- `window([2, 3], [2, 3, 1, 4], known={1, 2})` gives new `[4]`, and "again: 0x1" in why;
- `window([1, 2], [1, 2] + io 3 cut before its eid)` gives new as that one record.

### Plants in a real capture

All four are on a push artifact (26.04).
- In the first three, I removed eid 0x1, the original's `pool_create`, from events-1 and events-2, as if the queue had trimmed it. Then I put it back at the end of events-2.
- In the fourth, I made record 1 of events-1 an io of the original, and cut events-2 inside that record, before its eid line, with status 124.

| Variant | be20df6 | 4bdcf24 | 62bd16b |
|---|---|---|---|
| Record 1 back, as it was | ok, "10 new events", exit 0 | ERROR, exit 2 | ERROR, exit 2 |
| Record 1 back, as an io of the original | FAILED, "1 new", exit 1 | ERROR, exit 2 | ERROR, exit 2 |
| The same, and a really new io of the original | FAILED, "2 new", exit 1 | FAILED, "1 new", exit 1 | FAILED, "1 new", exit 1 |
| events-2 cut inside record 1, before its eid | FAILED, exit 1 | FAILED, exit 1 | ERROR, exit 2 |

The tool line stays ok throughout, and no other line is ERROR or FAILED.

### Plants

I planted 35 faults one at a time and restored after each. 32 failed at least one test.

**62bd16b (5).**
- The old rule.
- The fallback emptied when any record lacks an eid.
- `not_whole` silent on a record without an eid. This one fails 3 tests.
- The cut's reason dropped from why.
- **A survivor:** the :540 condition applied in the branch with an anchor too. This is finding 1.

**4bdcf24 (10).**
- The reason not reported.
- `left` counted as new: in the branch with an anchor, and in the fallback branch.
- `left` empty.
- `left` not minus the earlier capture. This one fails 15 tests.
- `left` taken against the later capture.
- `back` read from the earlier capture.
- **A survivor:** `back` read only after the anchor. It is equivalent in verdict: a return before the anchor is still ERROR, by the prefix check.
- A return hiding the new records:
  - in the fallback branch, caught;
  - **in the branch with an anchor, a survivor:** finding 1.

**From the earlier looks (20), all caught.**
- **:530.**
  - Repeats counted as new.
  - `again` read from the new records only.
  - `again` not reported.
- **:535.**
  - `known` ignored.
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
| [47325830945](https://github.com/skyzfs/skyzfs/actions/runs/47325830945) (4bdcf24 push) | 26.04 | none, 0 new | none, 9 new | 0 |
| [47329435981](https://github.com/skyzfs/skyzfs/actions/runs/47329435981) (this head's push) | 26.04 | none, 0 new | none, 9 new | 0 |

- **The eids.** They run 0x1 to 0x35, then 0x1 to 0x3e, on 26.04, and 0x1 to 0x2d, then 0x1 to 0x36, on 24.04.
- **The 39 captures.** All of them ended 0 and are whole. None of the thirteen events-1 holds an ereport.
- **`premise_strace_follows`** reads 227 tids spawned, 0 with no file of their own, in all thirteen.

### CI at 62bd16b

| Workflow | Job | Result | Ran (UTC) | Time |
|---|---|---|---|---|
| ci | changes | success | 11:55:22 to 11:55:25 | 3 s |
| ci | shellcheck | success | 11:56:04 to 11:56:45 | 41 s |
| ci | chart-lint | success | 11:56:19 to 11:56:29 | 10 s |
| ci | lint (runs `test_reguid_check.py`, passed at 12:03:21) | success | 11:56:13 to 12:04:25 | 8 m 12 s |
| ci | s3-backends | success | 11:56:39 to 12:00:53 | 4 m 14 s |
| ci | test | success | 11:56:20 to 12:10:01 | 13 m 41 s |
| ci | unit-arm64 | success | 11:55:38 to 12:07:15 | 11 m 37 s |
| coverage | changes | success | 11:54:58 to 11:55:03 | 5 s |
| coverage | coverage | success | 11:56:23 to 12:19:34 | 23 m 11 s |
| coverage | Publish badges | skipped, as on every pull request | | |
| e2e | changes | success | 11:56:03 to 11:56:11 | 8 s |
| e2e | e2e-tier-a | success | 11:56:42 to 12:00:42 | 4 m 0 s |
| skyzfs-reguid-rig (push) | [reguid, ubuntu-26.04](https://github.com/skyzfs/skyzfs/actions/runs/47329435981) | success | 11:54:53 to 11:57:51 | 2 m 58 s |
| skyzfs-reguid-rig (push) | the check (no kernel) | success | 11:54:53 to 11:54:59 | 6 s |
| skyzfs-ci (push) | gate | success | 11:54:53 to 11:54:56 | 3 s |
| skyzfs-ci (push) | lint, test, unit-arm64 | skipped (the branch has a pull request open) | | |
| skyzfs-kernel-probe | two images | cancelled by hand; "kernel against flag" passed | to 11:56:02 | |
| skyzfs-replay-rig | every job | cancelled by hand | to 11:55:45 | |
| skyzfs-daemon-rig | every job | cancelled by hand; "which server" passed | to 11:55:46 | |

At 4bdcf24 (runs 47325842425, 47325842224, 47325842394 and 47325830945), ci, coverage, e2e and the push's reguid rig passed every job, the last at 11:53:13. Its push's skyzfs-ci run and the three rigs were cancelled by hand at 11:31.

---
_Generated by [Claude Code](https://claude.ai/code)_
