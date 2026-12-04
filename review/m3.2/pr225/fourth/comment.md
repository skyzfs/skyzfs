## Fourth look at #225 at 8e5ddf73166054ed472477c047036d4f7dca557d

**Verdict: nothing blocks.** The third look's D1 and D2 are fixed (in 44aae9a), and so are Astra's two P2s on 44aae9a (in 8e5ddf7). I checked each against the code and planted faults one at a time; every plant on the new code is caught. It can merge once CI at this head is green. The author answered both Astra threads on 44aae9a at 10:32, and no bot had posted on 8e5ddf7 by 10:40. At 10:41 UTC CI was not finished at 8e5ddf7: coverage, and ci's `test`, `lint`, `unit-arm64` and `s3-backends`, were still running. Everything that had finished was green, the cache rig on both images among it.

**The head moved again.** At 10:40 the branch moved to 33e3879a2e4a8ff896d5c5c07fda8ad8d8214940. That commit adds only one test, which holds the other name's read against the read before the run and closes V12 below. At 33e3879, `test_clone_check.py` passes with 76 tests, and V12 planted again fails the new test. Its push will cancel what was still running at 8e5ddf7, so the merge waits for CI at 33e3879.

The head moved while I was looking. I started at 44aae9a, and at 10:31 UTC the branch moved to 8e5ddf7. That commit adds one change to the judge and its tests, and no script or workflow. This look covers both commits. The CI below is at 8e5ddf7, and 44aae9a's cache-rig run is given for the record.

### What I was asked to judge

- **D1 (a verdict stood behind the rig's error): fixed.** `judge_course` judges `here_dremote` first (clone_check.py:962-967).
  - `other_name_reaches` changes only an `ok`, into ERROR (:963).
  - A FAILED stays FAILED, with the reason added (:965).
  - `ctl_dremote` is judged by `judge_found` as before, whatever the other name does (:968).
  - Plants X12, X13 and X15 below fail tests.
- **D2 (two reads that find nothing matched): fixed.** The course's own read of manback before the run must show three things, or there is nothing to match:
  - the source's size and shard as the superblock;
  - the source's volume and commit as the clone base;
  - since 8e5ddf7, the volume id that manback's record names (:543-582).

  A read that finds nothing shows none of these. I fed the judge "the right daemon, both reads `none`" and got `here_dremote` ERROR.
- **Can a FAILED of `here_dremote` be hidden now?** No.
  - `judge_remote` returns FAILED on any fault it saw before it looks at what it could not read (:513, :516).
  - The other name's result changes only an `ok`.
  - Plants X3 and X13 fail tests.
- **Can a real failure of the daemon become ERROR?**
  - It can where the only evidence of the failure is in a file the rig could not read, and that ERROR is correct.
  - It can in one case that is very unlikely. Suppose the daemon removed clr-mb's superblock or clone base from the bucket between manback and dremote. Then the baseline is not manback's, `here_dremote`'s `ok` becomes ERROR, and no line says FAILED. The run still ends 2 and is not green. I am not asking for a change here.
  - The record that the new volume check reads is held elsewhere, so a daemon that changed it would show as FAILED:
    - `here_dother` runs in the same directory and holds manback's record unchanged across its run (`records`/`record_wrong` in `judge_here`, :938);
    - `ctl_manifest_back` holds the record's `volume-id` against node B's clone-of (:335).
- **Astra's P2 on the volume id: fixed.**
  - `other_name_reaches` reads the rig's copy of manback's record from before the run (`record-dremote.before`, :563). `read_record` returns None for anything that is not version 1 and never raises. The function compares the record's `volume-id` with the volume line of the baseline (:570).
  - In the rig, node B prints the volume line from the name it is asked (`volume\t{vol}`, bins/skyzfs-nodeb/src/main.rs:1419), and the shell tests pin that name to `clr-mb-$NAME`. A sibling's read could reach the judge only through a broken recording. The check is still the right guard.
  - Tests cover three cases: every read is the sibling's, the record is not version 1, and the record is not UTF-8.
  - Plants X1 and X2 fail tests.
- **Astra's P2 on the evidence the rig cannot read: fixed.**
  - `judge_dremote` gathers into `unread` what it could not read: a missing copy of `remote`, a `RigError` from `records()`, and node B's reads before and after (:594, :602, :609). It hands them to `judge_remote`, which judges everything that does not rest on them.
  - A fault seen elsewhere is FAILED with "; and not read: ..." added. With no fault seen, the line is ERROR "not judged".
  - My probe from the third look now gives FAILED for "wrote `--manifest-out`, baseline gone" and for "baseline malformed". At 44aae9a both gave ERROR.
  - Plants X3 to X8, X11 and X14 fail tests.
  - Still raised as the line's ERROR, as the docstring says: the run's own files and the directory listing `clone-dremote.before`. The rig writes that listing with `ls -A` just before the run, so this is not a gap in practice.

### Planted faults, one at a time, each restored

At 8e5ddf7, with `test_clone_check.py` (75 tests):

| | Plant in clone_check.py | Result |
|---|---|---|
| X1 | no volume-id check | caught |
| X2 | a missing record passes | caught |
| X3 | anything unread returns ERROR before the faults | caught |
| X4 | unread ignored (ok) | caught (3 tests) |
| X5 | a missing copy of `remote` not counted unread | caught |
| X6 | `records()` error swallowed | caught |
| X7 | node B's unreadable read swallowed | caught |
| X8 | an unreadable `remote` place swallowed | caught |
| X9 | refusal's place not compared | caught |
| X10 | bucket before and after not compared | caught |
| X11 | "and not read" dropped from a FAILED | caught |
| X12 | an ok not turned by the other name | caught (3 tests) |
| X13 | a FAILED turned into ERROR | caught |
| X14 | a missing baseline read taken as "shows nothing" (FAILED) | caught (errors) |
| X15 | `ctl_dremote` made ERROR when the other name fails | caught (5 tests) |
| X16 | baseline's superblock and clone base not checked | caught |
| X17 | other name's read not compared | caught |
| X18 | the record not compared | caught |
| V4 | shard not checked (survived at 44aae9a) | now fails a test, by an exception rather than a verdict |
| V12 | other name's read compared with the read after the run, not before | survives; caught at 33e3879 |

V12 is a gap in the tests and harmless in the rig: the two reads are of the same bucket, and a bucket that changed is `judge_remote`'s FAILED anyway. 33e3879 adds that test.

At 44aae9a, before the head moved, I also planted 13 faults in the judge, and 4 survived:

- V4 and V12, above;
- a missing baseline returning '', which could not change a verdict there;
- the reason not added to a FAILED, which changes only the wording.

I planted 2 faults in `clone-record.sh`, an alias read of `clr-a` and a baseline of `clr-a`. `test_clone_record.sh` caught both.

### Tests and shellcheck at 8e5ddf7

- `test_clone_check.py`: 75 tests, OK.
- `test_cache_check.py`: 70 tests, OK.
- `test_clone_record.sh`: 85 ok, 0 not ok.
- `test_cut_record.sh`: 166 ok, 0 not ok.
- `test_cache_record.sh`: 40 ok, 0 not ok.
- shellcheck 0.11.0 (CI's version) over `git ls-files '*.sh'`: exit 0. With `-x` on clone-record.sh, test_clone_record.sh and cut-record.sh, from the root: exit 0.
- No script or workflow changed since 70b16e4 except one comment in clone-record.sh.

### CI

At 8e5ddf7, read at 10:39 UTC, and the arm64 job at 10:41.

**skyzfs-cache-rig (run 47316764969):**

| Job | Result | Time (UTC) |
|---|---|---|
| no kernel | success | 10:32:58-10:33:21 |
| which jobs | success | 10:33:23-10:33:26 |
| cache volume, ubuntu-26.04 | success | 10:33:50-10:38:53 |
| cache volume, ubuntu-26.04-arm | success | 10:35:46-10:40:40 |

In the logs of both images, `clrefuse: here_dremote` is ok and `ctl_dremote` is ok, each with 173 lines ok, 8 CAUGHT, no FAILED, ERROR or WAITING, and "worst exit 0". On the kernel, the baseline matched everything the judge now asks of it: manback's superblock, clone base and the volume id in its record. The other name's read matched the baseline byte for byte.

**ci (run 47316765200):**

| Job | Result | Time (UTC) |
|---|---|---|
| shellcheck | success | 10:33:56-10:34:42 |
| changes | success | 10:35:51-10:35:55 |
| chart-lint | success | 10:36:02-10:36:11 |
| s3-backends | still running | |
| lint | still running | |
| unit-arm64 | still running | |
| test | still running | |

**coverage (run 47316764878):**

| Job | Result | Time (UTC) |
|---|---|---|
| changes | success | 10:31:56-10:32:00 |
| coverage | still running | started 10:34:43 |

**e2e (run 47316764951):**

| Job | Result | Time (UTC) |
|---|---|---|
| changes | success | 10:32:47-10:32:52 |
| e2e-tier-a | success | 10:33:27-10:38:57 |

The other rigs' pull-request runs ended cancelled, as they did at 44aae9a. I did not read why.

**At 44aae9a, for the record:** cache volume on ubuntu-26.04 succeeded (10:22:48-10:27:50). In that log `here_dremote` and `ctl_dremote` are ok, with 173 ok, 8 CAUGHT, none FAILED or ERROR, and worst exit 0. The arm64 job and the rest were cancelled at about 10:32 by the push of 8e5ddf7.

---
_Generated by [Claude Code](https://claude.ai/code)_
