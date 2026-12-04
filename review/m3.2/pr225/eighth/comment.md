## Eighth look at #225 at 799357d8cde358d87dc841a5661895948abd54dc

**Verdict: nothing blocks. The seventh look's D1 is fixed.** I checked every case against the code. With something unread, no case gives ok. `ctl_dremote` and the other facts are still judged. The third look's D1 and D2 and Y10 still hold.

**It can merge** once two things are done:
- CI at this head is green;
- Astra's four findings on 799357d (12:36 UTC: two P2s, two P3s) are answered.

I checked all four against the code and each holds. None gives an ok. Each turns a FAILED, or the whole course, into the rig's error in a case that needs a broken baseline or a file the rig cannot open. None blocks in my view, and each fix is small.

**Still running at 12:39 UTC:** ci's `test`, and coverage. Everything that had finished was green.

The head is 799357d, one commit on 4ef6db6. It did not move during this look. The commit changes only `clone_check.py` and its tests; no script or workflow changed.

### D1 of the seventh look: fixed

- **How it works now.**
  - `bucket_facts` reads a log whose status is 0 or 4 (:663). For 4 it keeps the rows node B printed, perhaps none, and what node B said, as `log_stopped` (:667-668, :669).
  - `judge_remote` compares a whole log before the run with the log after. A log after that stopped is FAILED even with the same rows (:530).
  - A log before the run that stopped is named as not read, and the log is not compared (:480).
- **My probes on the full `clrefuse` fixture:**

| Case | `here_dremote` | `ctl_dremote` |
|---|---|---|
| before whole; after 4, empty (head gone) | FAILED, "1 commits before; 0 commits and then one node B could not read (exit 4 ...)" | ok |
| before whole; after 4, other rows | FAILED | ok |
| before whole; after 4, the same rows | FAILED | ok |
| before 4; after 0, whole | ERROR, the stopped log before named | ok |
| both 4, the same rows (Astra's case on cee245a) | ERROR | ok |
| both 4, different rows | ERROR (Astra's P2 below) | ok |
| before 4, empty; the pins before lack the pin | FAILED, "the case shows nothing" | ok |
| before 4; a pin lost after | FAILED, with the stopped log named | ok |
| after status 1, 2, `04` or an empty status file | ERROR, "not 0 or 4" | ok |
| after 4, a log line node B would not print | ERROR | ok |
| all read, nothing wrong | ok | ok |

### The `RigError` path (Astra on 4ef6db6): fixed for the files it named, and never ok

- `read_bytes` now raises `RigError` for a file that is there and cannot be read (:679-689). `judge_dremote` names it for the copies of `remote`. `other_name_reaches` returns it as what is wrong, so an ok of `here_dremote` turns into ERROR. `ctl_dremote` reports it as ERROR (:1037-1039).
- I put a directory in place of each of the dremote files in turn:
  - These give `here_dremote` ERROR, with `ctl_dremote` and `wunit_made_after` still judged ok: the copies of `remote` before and after, `of-dremote-0.txt`, `of-dremote.txt`, `log-dremote.txt`, `log-dremote.rc`, `pins-dremote-0.txt`, the record copies before and after, and `of-dremote-ep.txt`.
  - `man-dremotectl.out` gives `ctl_dremote` ERROR, with `here_dremote` ok, which does not use it.
  - `log-dremote.err` with status 0 gives ok, which is right, since that file is not needed then.
- Beside a lost pin, a directory in place of `of-dremote-ep.txt`, the record copy before, `man-dremotectl.out` or `log-dremote.err` leaves `here_dremote` FAILED.
- Four files still let an `OSError` escape `judge_course`. Each time `main` makes it `rig_error` ERROR (:1109), so nothing reads ok, but the lines from `here_dremote` on are not reported:
  - `man-dremote.out` and `of-dremote-ep.rc`, as Astra's first P2 below says;
  - the listing `clone-dremote.before`;
  - `dremote.skipped`.

### Astra's four findings on 799357d: each holds in the code

1. **P2, :570: `OSError` from `of-dremote-ep.rc` and `man-dremote.out`.**
   - Both are read with `cc.text` (:604, :645), which raises `OSError` rather than `RigError`. My probe shows both escaping, as above.
   - Fix: read both with `read_bytes`. A `man-dremote.out` that is there but cannot be read already shows the refused clone wrote something, so it can count as written.
2. **P2, :485: two stopped logs with different heads give ERROR.**
   - My probe, with two exit-4 logs that have different first commits and the same unreadable parent, gives ERROR.
   - The rows node B printed passed its hash check, so a printed row that differs shows a change. The fix is to compare the rows both logs printed, as far as the shorter one goes: a difference is FAILED, and only matching rows stay ERROR.
   - In the seventh look I said leaving a stopped baseline not read was fine. This is better.
3. **P3, :668: an unreadable `log-*.err` with status 4 loses the 4.**
   - The read of the diagnostic is inside the `try` of the log, so a `log-dremote.err` that cannot be opened makes the whole log not read.
   - My probe: before whole, after 4 and empty, its `.err` a directory, gives ERROR where FAILED is right.
   - Fix: set `log_stopped` from the status, and read the diagnostic on its own.
4. **P3, :1039: the control's result before its manifest.**
   - My probe: `dremotectl` ended 1. With `man-dremotectl.out` readable, `ctl_dremote` is FAILED. With it a directory, it is ERROR.
   - This is the same rule as for `here_dremote`: judge the run's exit and words first, and name the manifest as not read.

### Planted faults, one at a time, each restored

At 799357d, with `test_clone_check.py` (81 tests), 23 of 24 are caught:

| | Plant in clone_check.py | Result |
|---|---|---|
| Q1 | a log after that stopped is not a change | caught |
| Q2 | a stopped log before is still compared | caught |
| Q3 | a stopped log before is not named | caught |
| Q4 | status 4 not read, as at 4ef6db6 | caught |
| Q5 | an empty file passes | caught |
| Q6 | an empty log with status 4 is not read | caught |
| Q7 | `read_bytes` lets `OSError` through | caught |
| Q8 | `other_name_reaches` does not catch `RigError` | caught |
| Q9 | an unreadable copy of `remote` is not named | caught |
| Q10 | an unreadable control manifest gives ok | caught |
| Q11 | `log_stopped` not kept | caught |
| Q12 | `other_name_reaches` takes an unreadable file as reached | **survives** |
| Z1, Z2, Z5 | status not read; a missing status passes; `OSError` not caught in `bucket_facts` | caught |
| Y1, Y10 | all facts needed together; "shows nothing" only when both were read | caught |
| X3, X12, X13 | unread before faults; ok not turned; FAILED to ERROR | caught |
| V4, V12 | shard; the other name's read against the read after the run | caught |

Q12 is a gap in the tests, not in the code. The new test makes `of-dremote-0.txt` or `record-dremote.before` unreadable, but `bucket_facts` and `records()` already name those. No test makes `of-dremote-ep.txt` alone unreadable. My probe shows the code turns that case into ERROR, as it should.

### Tests and shellcheck at 799357d

- `test_clone_check.py`: 81 tests, OK.
- `test_cache_check.py`: 70 tests, OK.
- `test_clone_record.sh`: 85 ok, 0 not ok.
- `test_cut_record.sh`: 166 ok, 0 not ok.
- `test_cache_record.sh`: 40 ok, 0 not ok.
- shellcheck 0.11.0 (CI's version) over `git ls-files '*.sh'`: exit 0. With `-x` on clone-record.sh, test_clone_record.sh and cut-record.sh: exit 0.

### CI at 799357d

Read at 12:39 UTC.

**skyzfs-cache-rig (run 47334108907): green.**

| Job | Result | Time (UTC) |
|---|---|---|
| which jobs | success | 12:25:31-12:25:35 |
| the course's and the check's logic (no kernel) | success | 12:26:24-12:26:43 |
| cache volume, ubuntu-26.04-arm | success | 12:25:48-12:34:45 |
| cache volume, ubuntu-26.04 | success | 12:26:30-12:37:44 |

In both logs, `clrefuse: here_dremote` and `ctl_dremote` are ok, so on the kernel both logs had status 0 and nothing read empty. Each image has 173 lines ok, 8 CAUGHT, nothing FAILED, ERROR or WAITING, and "worst exit 0". Both jobs took longer than at earlier heads: 9 and 11 minutes against about 5.

**ci (run 47334109020):**

| Job | Result | Time (UTC) |
|---|---|---|
| changes | success | 12:25:30-12:25:34 |
| shellcheck | success | 12:26:13-12:26:55 |
| chart-lint | success | 12:26:25-12:26:40 |
| s3-backends | success | 12:26:25-12:31:09 |
| unit-arm64 | success | 12:25:54-12:37:44 |
| lint | success | 12:26:45-12:38:59 |
| test | still running | started 12:26:26 |

**coverage (run 47334108936):**

| Job | Result | Time (UTC) |
|---|---|---|
| changes | success | 12:25:31-12:25:36 |
| coverage | still running | started 12:26:57 |

**e2e (run 47334109023): green.**

| Job | Result | Time (UTC) |
|---|---|---|
| changes | success | 12:26:19-12:26:23 |
| e2e-tier-a | success | 12:26:42-12:31:13 |

The push run of skyzfs-ci ended success; the push run of the cache rig and the other rigs' pull-request runs ended cancelled, as at each head before.

---
_Generated by [Claude Code](https://claude.ai/code)_
