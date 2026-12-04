## Fifth look at #228 at eb8da869b13373183b1beb427c3259ca19199cc6

**Verdict: one small finding blocks the merge.** It is the automated reviewer's new P2 at [`reguid_check.py:486`](https://github.com/skyzfs/skyzfs/pull/228#discussion_r4799968511), posted on this head at 12:45 UTC. I had found the same fault in this look, and I agree with it.
- **The fault.** A capture that ended 0 but whose last line has no newline now reads ok. 62bd16b gave ERROR there.
- **The fix.** One line in `not_whole` (finding 1). With it all 109 tests pass, and every case below reads as it should.
- **The PR can merge** once that line and a test for it are in.

Everything else at eb8da86 is right:
- the :543 fix belongs in `events()`;
- the two new assertions for the fourth look's finding 1 fail when their properties are broken;
- the 14 real artifacts give the same output as at 62bd16b, byte for byte.

Nothing needs a decision from anyone. CI is green at eb8da86. The last job, coverage, ended at 13:02 UTC, and nothing was still running when I wrote this (13:03 UTC). The kernel probe, the replay rig and the daemon rig were cancelled by hand at 12:41, as at every head of this PR. None of them reads the reguid judge.

### The :543 fix belongs in `events()`

**`events()` is the only parser of a `zpool events` capture.** Every reader goes through it:
- `window()`, for both of its captures;
- `not_whole()`;
- `Judge.events`, for the earlier capture, the eids of every capture before it (`known`), and the later capture.

`dropped()` also reads the raw text, but only to look for the "dropped N events" notice. Nothing but the judge's tests imports the module.

**`Judge.capture` would be the wrong place.** There the rule would reach `Judge.events` only. `window()` and `not_whole()`, given raw text as the tests give it, would still read a cut `eid = 0x121` as 0x12. The placement is right. What it lost on the way is finding 1.

**A finished capture whose last line has no newline cannot get a false verdict.** On real data nothing changes:
- All 42 captures in the 14 artifacts (three each) ended 0 and end in a blank line.
- `zpool events -v` ends every record with a blank line, and `head -n` cuts at the end of a line.

If such a capture did end without its newline, the line lost is the last record's eid line. In every record of the real captures the eid line is the last one:
- **Where the anchor is present**, the record is still new by its place in the queue, so a FAILED stays FAILED (rows 5 and 7 below).
- **Where the anchor is missing**, the record is not new. `not_whole` then names "a record without an eid", and the line is ERROR.

So at worst a run that should read ok reads ERROR, exit 2. It never reads a false ok or a false FAILED.

**An unfinished last line is seen as a capture fault only through its status.** A capture that ended 124 or 141 carries its cut reason and cannot read ok. A capture that ended 0 can, and that is finding 1.

### Finding 1 (blocks; one line): an unfinished last line reads ok when the capture ended 0

**The fault.** In 62bd16b, a record whose header line was cut short had no eid, and `not_whole` named it. At eb8da86, `events()` does not read the unfinished line, so the record is gone without a trace. Nothing then tells `not_whole` that the capture stopped short of its end.

**The cases.** Each ran through the full judge, on the import line.
- events-0 and events-1 are `[1, 2]`.
- events-2 is `[1, 2, 3I]` (`I` is the clone's `pool_import`) followed by what the row says.
- The last column is eb8da86 with the line below added.

| events-2 after `[1, 2, 3I]`; its status | 62bd16b | eb8da86 | with the line |
|---|---|---|---|
| 1. nothing more (control); 0 | ok, exit 0 | ok, exit 0 | ok, exit 0 |
| 2. nothing more, ending in one newline instead of a blank line; 0 | ok, exit 0 | ok, exit 0 | ok, exit 0 |
| 3. the first line of an io event, unfinished (the automated reviewer's case); 0 | ERROR, exit 2 | **ok, exit 0** | ERROR, exit 2 |
| 4. the same for a `config_sync` event; 0 | ERROR, exit 2 | **ok, exit 0** | ERROR, exit 2 |
| 5. a header line cut short; 0 | ERROR, exit 2 | **ok, exit 0** | ERROR, exit 2 |
| 6. a header line cut short; 124 | ERROR, exit 2 | ERROR, exit 2 | ERROR, exit 2 |
| 7. a new io 4 of the original, its eid line unfinished; 0 | FAILED, exit 1 | FAILED, exit 1 | FAILED, exit 1 |
| 8. a new io 4, cut inside its `pool_guid`; 0 | ERROR, exit 2 | ERROR, exit 2 | ERROR, exit 2 |
| 9. a new io 4, whole but for the newline after its eid; 0 | FAILED, exit 1 | FAILED, exit 1 | FAILED, exit 1 |
| 10. the :543 case, on other captures: events-0 and events-1 `[0x121O, 0x122]`, events-2 that io alone with its eid cut to `0x12` (no anchor); 124 | **FAILED, exit 1** | ERROR, exit 2 | ERROR, exit 2 |

At eb8da86, row 3 reads "none (1 new events, eids 0x1 to 0x3)", although the capture's last record cannot be identified.

**Can the rig produce it as run?** Not as far as I can see. `zev` writes `zpool events -v | head -n 200000`, with stderr, into the file, and a capture that ended 0 ends with a newline. But a capture short of its end is no evidence of absence, which is what the judge is there to refuse, and 62bd16b refused it. This is a false ok, brought in by this head.

**The fix.** In `not_whole`, after `why = dropped(text)[:1]` (line 586):

```python
    if text and not text.endswith('\n'):
        why.append('an unfinished last line')
```

Keep `events()` as it is. Then:
- a whole new io of the original beside the unfinished line is still FAILED (D8, rows 7 and 9);
- a capture with an unfinished last line can no longer read ok, whatever its status.

With the line, all 109 tests pass and the rows read as in the last column. A capture that ended 124 then gives both reasons, which is harmless.

**The test** can be the automated reviewer's case: a whole events-2 with the clone's import, then the first line of one more event with no newline, status 0. That should be ERROR, exit 2, with the unfinished line named.

### Finding 2 (minor, not blocking): the whole-capture assertion would pass if `events()` always dropped the last line

**The gap.** The assertion "A whole capture is read to its end" (`test_reguid_check.py:1161`) uses `event(1, cs) + event(0x121, io)`. That ends in a blank line, so a rule that drops the last line always drops only an empty string. Two plants survive the tests:
- `if text: lines = lines[:-1]`;
- `if text and not text.endswith('\n\n'): lines = lines[:-1]`.

**The fix.** A fixture whose last line is the eid line, with one newline, catches both:

```python
rc.events(event(1, cs) + event(0x121, io).rstrip('\n') + '\n')
```

This gives `[1, 0x121]` at eb8da86, and `[1, None]` under either plant. On real captures, which end in a blank line, both plants read the same as the head, so this concerns the test, not the judge.

### The fourth look's finding 1: done

`test_the_anchored_window_keeps_its_new_records` has the two assertions:
- `window([2, 3], [2, 3, 1, 4], known={1, 2})` gives new `[4]`, with "again: 0x1";
- an io 3 cut before its eid, after the anchor, is new.

The two plants that survived at 62bd16b now fail:
- a return after the anchor that hides the new records fails the new test;
- the fallback's eid rule copied into the anchored branch fails it and one other test.

### What I checked

**The judge's tests.** All 109 pass at eb8da86. Lint's step `python3 tests/kernel/test_reguid_check.py` passed in CI at 12:50:33.

**Plants.** I planted 40 faults one at a time and restored the file after each, in a fresh interpreter with no bytecode. The worktree was clean afterwards. 37 failed a test.
- **On the new rule in `events()`:**
  - the old rule, dropping two lines, and dropping the first line are caught;
  - dropping the last line always, and dropping it unless the capture ends in a blank line, survive (finding 2).
- **The third survivor** reads `back` only after the anchor. It changes the wording of an ERROR, not the verdict, as at the fourth look.
- **Every plant from the earlier looks** (:530, :535, :537, :540, the gaps below the window, D8, N1) is caught.

**Scenarios.** I ran 29 window scenarios through the full judge: the :530, :535 (512), :537 and gap cases and the earlier fixtures. Their lines are the same at 62bd16b and eb8da86, word for word.

**The real artifacts.** All 14 give exit 0 with this head's judge, and the output is byte for byte the same as with 62bd16b's. They are:
- #224's four images;
- the 6bf500c push;
- bd8ae2c's four images;
- the 6539825, be20df6, 4bdcf24 and 62bd16b pushes;
- this head's push, [run 47336431177](https://github.com/skyzfs/skyzfs/actions/runs/47336431177).

In each, the tool line is "none", 0 new; the import line is "none", 9 new; and `premise_strace_follows` has 227 threads spawned, none without a file of its own.

**The :543 case in a real run is theoretical.** In captures of this size the eids run from 0x1 to 0x3e. A cut eid's prefix (0x1 to 0x3) is held by the earlier capture, so a wrong FAILED would need eids of 0x100 and up and a trimmed earlier capture. The fix is still right.

**The author's note on stderr after an unfinished line.** I agree with it.
- `zev` captures with `2>&1` (`reguid-rig.sh:110`), and `lim` prints the child's stdout and then its stderr (`lim.sh:53-54`). After a capture cut at 124, the unfinished stdout line runs into the first stderr line, which ends with a newline, so `events()` reads the joined line.
- `int(v, 0)` refuses it unless the message begins with hex digits. The record then has no eid, and its status 124 makes the line ERROR anyway.
- The open question in the description is the right place for it.

### CI at eb8da86

All times are UTC.

| Workflow (run) | Job | Result | Ran |
|---|---|---|---|
| reguid rig, push ([47336431177](https://github.com/skyzfs/skyzfs/actions/runs/47336431177)) | reguid, ubuntu-26.04 | success | 12:41:16 to 12:44:02 |
| | the check (no kernel) | success | 12:42:25 to 12:42:39 |
| ci ([47336444178](https://github.com/skyzfs/skyzfs/actions/runs/47336444178)) | shellcheck | success | 12:40:46 to 12:41:29 |
| | changes | success | 12:41:38 to 12:41:43 |
| | chart-lint | success | 12:42:40 to 12:42:51 |
| | s3-backends | success | 12:43:19 to 12:47:59 |
| | unit-arm64 | success | 12:41:57 to 12:53:42 |
| | lint (with `test_reguid_check.py`, passed at 12:50:33) | success | 12:42:54 to 12:54:20 |
| | test | success | 12:42:41 to 13:02:06 |
| coverage ([47336443593](https://github.com/skyzfs/skyzfs/actions/runs/47336443593)) | changes | success | 12:42:13 to 12:42:23 |
| | coverage | success | 12:44:04 to 13:02:07 |
| e2e ([47336443274](https://github.com/skyzfs/skyzfs/actions/runs/47336443274)) | changes | success | 12:42:35 to 12:42:39 |
| | e2e-tier-a | success | 12:47:29 to 12:51:44 |
| skyzfs-ci, push ([47336430497](https://github.com/skyzfs/skyzfs/actions/runs/47336430497)) | gate | success | 12:41:31 to 12:41:36 |
| | lint, test, unit-arm64 | skipped (the pull request's ci runs them) | |
| kernel probe ([47336443148](https://github.com/skyzfs/skyzfs/actions/runs/47336443148)) | kernel against flag | success | 12:41:45 to 12:41:53 |
| | ubuntu-24.04, ubuntu-26.04 | cancelled by hand | 12:40:37 to 12:41:24 |
| daemon rig ([47336443200](https://github.com/skyzfs/skyzfs/actions/runs/47336443200)) | every job | cancelled by hand | to 12:41:24 |
| replay rig ([47336443375](https://github.com/skyzfs/skyzfs/actions/runs/47336443375)) | every job | cancelled by hand | to 12:41:24 |

Each of the three cancelled runs is annotated as cancelled by a person, not by a failure.

---
_Generated by [Claude Code](https://claude.ai/code)_
