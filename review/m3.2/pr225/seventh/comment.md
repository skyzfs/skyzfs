## Seventh look at #225 at 4ef6db6612762f867d5d682da3ec6013930044cb

**Verdict: one finding blocks (D1 below), and it is small.**

4ef6db6 fixes Astra's two P2s on cee245a, as asked:
- the false ok from two logs node B did not finish is gone;
- empty files and a missing status are not read;
- an `OSError` in `bucket_facts` is caught.

But it also treats node B's exit 4 as a read that failed, and exit 4 is not that. It is node B saying that a commit of the clone is not there, has the wrong hash or does not decode. So a refused clone that destroyed manback's head now reads as the rig's error (ERROR), where at cee245a it was FAILED.

**It cannot merge until D1 is fixed**, or the lead decides that ERROR is enough there. **Still running at 11:37 UTC:** ci's `lint`, `test` and `unit-arm64`, and coverage. Everything that had finished was green: the cache rig on both images, e2e, and the rest of ci. The rig cannot show D1: the daemon at the base refuses before it touches the store, so on the kernel both logs end 0.

The head is 4ef6db6, one commit on cee245a. It did not move during this look. The commit changes only `clone_check.py` and its tests; no script or workflow changed.

### D1 (blocks): exit 4 after a log that finished is a fault of the daemon, not a read that failed

- **What exit 4 means.** `log_on` in node B returns exit 4 only for a definite finding about the store (bins/skyzfs-nodeb/src/main.rs:1245-1301):
  - the commit is not there (`NotFound`);
  - it holds bytes of another hash;
  - it does not decode.

  Any other store error is `Err`, a status other than 0 or 4, and `clone_facts` stops the course on that (`rig_error`). So `log-*.rc` holds 0 or 4, and 4 is evidence about the bucket.
- **What 4ef6db6 does with it.** `bucket_facts` (:630) names any status but 0 as not read and leaves the log out.
- **What that costs.** My probe: the log before the run finished with manback's head, and the log after ended 4 and is empty, as node B leaves it when the head is not there.
  - At cee245a: `here_dremote` FAILED, "1 commits before; 0 commits after".
  - At 4ef6db6: ERROR, "not judged, the rig's evidence not read".

  This line exists to catch a refused clone that changes the bucket. Per this project's own rule, an ERROR is "an error of the rig and not a verdict on the server". That is the class of the third look's D1: a FAILED behind the rig's error.
- **Fix.**
  - Keep the rows node B printed, and whether it finished (status 0) or stopped (status 4).
  - Where the log before finished, compare it with the log after. A log after that stopped, or that has other rows, is FAILED.
  - Where the log before stopped, the case has no full baseline. Leave the log not read, which keeps Astra's case of two stopped logs at ERROR, or call it "the case shows nothing", as Y10 does for a missing head. Either is fine.
  - A missing status, an empty file and an `OSError` stay not read, as now.
  - The test case "the log after ended 4" then expects FAILED, because its log before finished.

### Checked against the code, case by case

My probes on the full `clrefuse` fixture at 4ef6db6 (the same at cee245a in brackets):

| Case | `here_dremote` | `ctl_dremote` |
|---|---|---|
| both logs end 4 with the same head row and an unreadable parent | ERROR, both logs named (was **ok**) | ok |
| the log before finished; the log after ends 4, empty (head gone) | **ERROR** (was FAILED): D1 | ok |
| as above, and a pin lost | FAILED, the pins and the unread log named | ok |
| the log after ends 4, a pin lost | FAILED, "and not read: ... ended 4" | ok |
| the log after ends 1, the read of the clone changed | FAILED from the read of the clone | ok |
| the pins after a zero-byte file | ERROR, "it is empty" (was a wrong FAILED, "pins [] after") | ok |
| the log after a zero-byte file with status 0 | ERROR (was a wrong FAILED, "0 commits after") | ok |
| the log after with no status file | ERROR, "left no status" (was ok) | ok |
| the log after a directory (`OSError`), a pin lost | FAILED, the directory named | ok |
| the log after a directory, nothing else wrong | ERROR | ok |
| the status file a directory | ERROR | ok |
| all read, nothing wrong | ok | ok |

- **Never ok with something unread:** in every case above.
- **FAILED is still decided from facts that were read**, wherever the fault is in a fact other than the stopped log.
- **`ctl_dremote`** is judged in every case and is unchanged (:995).
- **D1 and D2 of the third look** still hold: `other_name_reaches` turns only an ok into ERROR, a FAILED stands, and the baseline must show manback's volume id, superblock and clone base.
- **Y10 is closed** by `test_a_case_that_shows_nothing_is_failed_from_the_one_fact_read`, and the plant now fails it.

### Astra's P2 on 4ef6db6 (11:27 UTC): holds, and is wider than one file

- `OSError` is caught only in `bucket_facts`. `here_dremote` also reads these through `read_bytes` (:642), which does not catch it:
  - the copies of `remote` (:602);
  - the record copies (`records`, :658);
  - the baseline in `other_name_reaches` (:560).
- I made each of `remote-dremote.after`, `of-dremote-0.txt` and `record-dremote.txt` a directory in turn. Each time the exception left `judge_course` after `here_dnoplace`. In the rig, `main` turns that into `rig_error` ERROR (:1064). So nothing reads ok, but `here_dremote`, `ctl_dremote` and the lines after them are not reported.
- Not blocking: the rig writes these files itself, as root. One fix covers all of them: let `read_bytes` raise `RigError` for an `OSError`, and catch it in `other_name_reaches`. The copies and records then follow the rules they already have for a file that cannot be read, and `ctl_dremote` is still judged.

### Planted faults, one at a time, each restored

At 4ef6db6, with `test_clone_check.py` (79 tests), all 20 are caught:

| | Plant in clone_check.py | Result |
|---|---|---|
| Z1 | the log's status not read | caught |
| Z2 | a missing status passes | caught |
| Z3 | status 4 passes as complete | caught (by a test that D1's fix will change) |
| Z4 | an empty file passes | caught |
| Z5 | `OSError` not caught in `bucket_facts` | caught |
| Z6 | the status checked only after the run | caught |
| Z7 | an empty file checked only for the log | caught |
| Y1, Y2, Y4, Y5 | the per-fact plants of the sixth look | caught |
| Y10 | "shows nothing" only when both log and pins were read | caught (survived at cee245a) |
| X1, X3, X10, X12, X13, X15 | volume id, unread before faults, bucket compare, the turn of ok, FAILED to ERROR, `ctl_dremote` | caught |
| V4, V12 | shard; the other name's read against the read after the run | caught |

### Tests and shellcheck at 4ef6db6

- `test_clone_check.py`: 79 tests, OK.
- `test_cache_check.py`: 70 tests, OK.
- `test_clone_record.sh`: 85 ok, 0 not ok.
- `test_cut_record.sh`: 166 ok, 0 not ok.
- `test_cache_record.sh`: 40 ok, 0 not ok.
- shellcheck 0.11.0 (CI's version) over `git ls-files '*.sh'`: exit 0. With `-x` on clone-record.sh, test_clone_record.sh and cut-record.sh: exit 0.

### CI at 4ef6db6

Read at 11:37 UTC.

**skyzfs-cache-rig (run 47324707132): green.**

| Job | Result | Time (UTC) |
|---|---|---|
| which jobs | success | 11:29:42-11:29:45 |
| the course's and the check's logic (no kernel) | success | 11:29:47-11:30:09 |
| cache volume, ubuntu-26.04 | success | 11:29:48-11:34:17 |
| cache volume, ubuntu-26.04-arm | success | 11:31:34-11:36:43 |

In both logs, `clrefuse: here_dremote` and `ctl_dremote` are ok, so on the kernel the new status check found `log-dremote-0.rc` and `log-dremote.rc` at 0 and neither read empty. Each image has 173 lines ok, 8 CAUGHT, nothing FAILED, ERROR or WAITING, and "worst exit 0".

**ci (run 47324707094):**

| Job | Result | Time (UTC) |
|---|---|---|
| changes | success | 11:27:12-11:27:15 |
| shellcheck | success | 11:29:00-11:29:41 |
| chart-lint | success | 11:31:21-11:31:30 |
| s3-backends | success | 11:32:45-11:36:10 |
| lint | still running | started 11:31:19 |
| test | still running | started 11:32:09 |
| unit-arm64 | still running | started 11:30:12 |

**coverage (run 47324707074):**

| Job | Result | Time (UTC) |
|---|---|---|
| changes | success | 11:27:03-11:27:10 |
| coverage | still running | started 11:27:22 |

**e2e (run 47324707045): green.**

| Job | Result | Time (UTC) |
|---|---|---|
| changes | success | 11:27:17-11:27:21 |
| e2e-tier-a | success | 11:30:11-11:34:07 |

The other rigs' pull-request runs and the push runs ended cancelled, as at each head before. For the record, at cee245a ci ended success at 11:21:48, and coverage was cancelled at 11:24:52 by the push of this head.

---
_Generated by [Claude Code](https://claude.ai/code)_
