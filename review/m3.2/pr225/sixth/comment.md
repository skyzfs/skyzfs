## Sixth look at #225 at cee245afa69a5c1123fa2f09ef521545f991ed3a

**Verdict: nothing blocks.** cee245a answers Astra's P2 on 8e5ddf7. I checked the answer against the code, the probes and the plants:
- A fault in one fact no longer hides behind evidence the rig could not read for another.
- A fact the rig could not read no longer counts against the daemon. One older exception remains: an empty file, below.
- `ctl_dremote` is unchanged.
- Every earlier plant is still caught, V4 and V12 among them.

**It can merge** once two things are done:
- CI at this head is green;
- Astra's two new P2s on cee245a (11:11 UTC) are answered. Both hold in the code. Neither blocks in my view, but the first gives a false ok and costs a few lines, so I recommend fixing it here.

**Still running at 11:16 UTC:** ci's `lint`, `test` and `unit-arm64`, and coverage. Everything that had finished was green, the cache rig on both images among it.

The head is cee245a, one commit on 33e3879. It did not move during this look; gh api gave the same head at the end. The commit changes only `clone_check.py` and its tests. No script or workflow has changed since 70b16e4 except one comment in `clone-record.sh`.

### Astra's P2 on 8e5ddf7 (clone_check.py:610), checked against the code

The finding:
- A post-run log that could not be read discarded the whole of node B's post-run read, so a lost pin read as ERROR.
- A missing `remote-dremote.after` hid a mismatch between the refusal's words and the copy of `remote` from before the run.

**Both are fixed.**
- `bucket_facts` (:618-628) reads `of`, `log` and `pins` one at a time. A file that is missing or does not parse is left out and named in `unread`.
- `judge_remote` compares a fact only when both of its reads are there (:516).
- The refusal's words are checked against the copy from before the run whenever that copy was read (:493).
- The two copies are compared only when both were read. A copy after that could not be read is the sentinel `NOT_READ`, not "gone" (:511, :604).
- The four cases in the reply are tests, and each is FAILED. My own probes agree:
  - a pin lost after the run, with both logs cut short: FAILED, with "and not read: ..." naming the two logs;
  - a pin lost after the run, with the pins before missing: ERROR. Without the read before, nothing shows the loss, so this is right.

### What I was asked to judge

- **Can a fault in one fact hide behind unreadable evidence of another?** No.
  - Each comparison stands on its own inputs.
  - `judge_remote` returns FAILED on any fault before it looks at `unread` (:522, :525).
  - Plants Y1 (all three facts needed together again), Y4 (a missing copy after hides the place check), X3 and X13 below each fail tests.
- **Can a real failure of the daemon turn into ok?** No.
  - Every check that is skipped has its reason in `unread`: a fact left out by `bucket_facts`, a copy of `remote` missing, `records()` failing, or the place in `remote` unreadable.
  - So a skip without an entry in `unread` cannot happen, and a line with an entry is never ok.
  - Plants Y2, X4, X5, X6 and X8 fail tests.
- **Can a fact the rig did not read give a wrong FAILED?** No.
  - A fact left out is not compared, and the copy after that could not be read is `NOT_READ`, not gone.
  - Plants Y3 (a fact not read taken as empty), Y5 (a missing copy after taken as gone) and Y6 (compared with a missing copy before) fail tests.
  - Probes with nothing wrong in what was read give ERROR in each of these cases: the read of the clone before the run missing, a copy of `remote` before missing, a log after cut short.
- **Is "ERROR only when nothing is FAILED" consistent with D1 and D2?** Yes.
  - `judge_course` is unchanged (:977-984). `other_name_reaches` still turns only an ok into ERROR, a FAILED stands with the reason added, and the baseline must show manback's volume id, superblock and clone base.
  - `judge_remote`'s own ERROR, "not judged", follows the same rule: a fault seen anywhere is FAILED.
- **Is `ctl_dremote` unchanged?** Yes. It is still `judge_found` on the `dremotectl` run with the published manifest (:983), and nothing the other name does reaches it (plant X15).

### Astra's two new P2s on cee245a (11:11 UTC): both hold in the code

1. **`log-*.rc` is not read (clone_check.py:624).**
   - The recorder accepts exit 4 from node B's `log` and saves it in `log-<label>.rc` (`clone_facts`). Exit 4 means node B printed the commits it could read and stopped at one it could not.
   - `bucket_facts` never reads that file, so an unfinished log is taken as complete. I fed the judge the same head row with an unreadable parent in both logs, with exit 4 saved for both: `here_dremote` is **ok**, "the bucket as it was".
   - That is an ok resting on a fact node B said it did not finish reading, against the rule this commit adopts.
   - I would not hold the merge on it. A log before the run that ends 4 needs an earlier step to have broken manback's chain already: `ctl_manifest_back` showed a single head with no parent. Still, the fix is a few lines: read `log-<facts>.rc` and treat 4 as `log` not read on that side. I recommend making it in this pull request rather than answering it away.
   - The same goes for a zero-byte file. Node B never prints nothing with exit 0: it prints `commit\tnone` and `pin\tnone` (bins/skyzfs-nodeb/src/main.rs:1307-1309 and :1402). So an empty `log-` or `pins-` file is the rig's fault.
   - The judge reads such a file as "no commits" or "no pins", and that is a FAILED the rig caused. My probe gives "pins [] after" as FAILED from a zero-byte `pins-dremote.txt`. This is older than cee245a (`clone_of` did the same), but it is the same fix: an empty file is not read.
2. **`OSError` escapes `bucket_facts` (:625).**
   - `cc.text` opens the file, and a file that is there but cannot be opened raises `PermissionError`, which `bucket_facts` does not catch. `main` turns it into `rig_error` ERROR for the course (:1052), so nothing passes.
   - But the lines after it are not reported, `ctl_dremote` among them, and neither is a pin loss the other reads show.
   - The rest of the judge reads files the same way, and the rig runs as root (as did my probe, so I could not reproduce it). Low. Catching `OSError` with `RigError` there is one word.

### Two small things of mine, neither blocking

1. **A test gap.** The early FAILED "had no head or no pin in the bucket before: the case shows nothing" (:480-482) now looks at each of `log` and `pins` that was read. A plant that asks for both before it judges (Y10) survives: no test has one of the two unreadable while the other shows the case empty. The code is right. My probe gives FAILED for "pins before without the pin, log before cut short" and for "log before empty, pins before missing".
2. **Wording.** That early FAILED returns before `unread` is added, so it does not say which of the two reads was missing, as the other FAILEDs now do.

### Planted faults, one at a time, each restored

| | Plant in clone_check.py | Result |
|---|---|---|
| Y1 | all three facts needed before any is compared | caught |
| Y2 | a fact not read, not named | caught |
| Y3 | a fact not read, taken as empty | caught |
| Y4 | a missing copy after skips the place check | caught |
| Y5 | a missing copy after taken as gone | caught |
| Y6 | compared although the copy before is missing | caught |
| Y7 | only `of` compared | caught |
| Y8 | `pins` not compared | caught |
| Y9 | `log` not compared | caught |
| Y10 | the early "shows nothing" only when both log and pins were read | **survives** (gap 1 above) |
| X1, X2 | volume id not checked; a missing record passes | caught |
| X3, X4 | unread returns ERROR before the faults; unread ignored | caught |
| X5, X6, X8 | copy, record or place errors not counted | caught |
| X9, X10, X18 | place, bucket or record not compared | caught |
| X11 | "and not read" dropped | caught |
| X12, X13, X15 | ok not turned; FAILED turned to ERROR; `ctl_dremote` made ERROR | caught |
| X16, X17 | baseline not checked; the other name's read not compared | caught |
| V4 | shard not checked | caught (by an exception) |
| V12 | the other name's read compared with the read after the run | caught |

### Tests and shellcheck at cee245a

- `test_clone_check.py`: 77 tests, OK.
- `test_cache_check.py`: 70 tests, OK.
- `test_clone_record.sh`: 85 ok, 0 not ok.
- `test_cut_record.sh`: 166 ok, 0 not ok.
- `test_cache_record.sh`: 40 ok, 0 not ok.
- shellcheck 0.11.0 (CI's version) over `git ls-files '*.sh'`: exit 0. With `-x` on clone-record.sh, test_clone_record.sh and cut-record.sh: exit 0.

### CI at cee245a

Read at 11:16 UTC.

**skyzfs-cache-rig (run 47322078706): green.**

| Job | Result | Time (UTC) |
|---|---|---|
| which jobs | success | 11:07:09-11:07:13 |
| the course's and the check's logic (no kernel) | success | 11:07:15-11:07:37 |
| cache volume, ubuntu-26.04-arm | success | 11:07:49-11:12:26 |
| cache volume, ubuntu-26.04 | success | 11:08:11-11:13:36 |

In both logs, `clrefuse: here_dremote` and `ctl_dremote` are ok. Each image has 173 lines ok, 8 CAUGHT, nothing FAILED, ERROR or WAITING, and "worst exit 0".

**ci (run 47322078865):**

| Job | Result | Time (UTC) |
|---|---|---|
| changes | success | 11:07:04-11:07:08 |
| shellcheck | success | 11:07:19-11:08:01 |
| s3-backends | success | 11:07:45-11:12:08 |
| chart-lint | success | 11:10:07-11:10:17 |
| lint | still running | started 11:07:52 |
| test | still running | started 11:09:05 |
| unit-arm64 | still running | started 11:10:10 |

**coverage (run 47322078878):**

| Job | Result | Time (UTC) |
|---|---|---|
| changes | success | 11:07:37-11:07:46 |
| coverage | still running | started 11:10:19 |

**e2e (run 47322078858): green.**

| Job | Result | Time (UTC) |
|---|---|---|
| changes | success | 11:07:39-11:07:43 |
| e2e-tier-a | success | 11:08:47-11:12:48 |

The push run of skyzfs-ci ended success, with only its gate run (11:06:59-11:07:02). The other rigs' pull-request runs ended cancelled, as at each head before; I did not read why.

---
_Generated by [Claude Code](https://claude.ai/code)_
