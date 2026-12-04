## Fourth look at #226 at f4ed019f30c962f827e0283a1783770a3cda36e3

**Verdict: D6, D5 and N7 are fixed, and no finding of mine blocks the merge. It cannot merge yet, because CI is not green at this head.**

1. **The cut rig failed on one job.** Its job "record and check, ubuntu-24.04" ended with `slog | sessions | FAIL`. I believe that is the check's own gap and not this pull request's doing (below). Still, the merge rule wants green, so the lead has to rule on it, or the job has to be rerun green.
2. **Codex's two new threads at this head** (D7 and D8 below) each need the author's answer.

Everything else at this head is green, read at 10:41 UTC: ci, coverage, e2e, the cache rig, the cut rig's other three record jobs, and the `busy` dispatch on both images. Nothing was still running.

- **D6 is closed.** `busy_failed` now gives exit 1 only when the clear's mark is older than the last try's start (`EXPORT_TRY_AT`). I re-ran my fixture, and D6's window now ends 2. A clear that returned before the last try began still ends 1, even within the same second. I found no way to a false 1 through the code, and I tried unset, empty, stale, malformed and equal times. A real still-busy refusal can read 2 in three rare orderings, but never 0 (below).
- **D5 is fixed.** The busy line says "a verdict on the retry" only beside `busy_exported`. **N7 is fixed.** N6 is corrected in f4ed019's message, and S7 goes to the next package by the lead's ruling.
- **Every fix is pinned by tests.** I planted 13 changes that undo a fix, each alone, and the tests caught all 13.
- **`busy` at this head (dispatch [47311717406](https://github.com/skyzfs/skyzfs/actions/runs/47311717406)) is green on ubuntu-26.04 and ubuntu-24.04.**
  - On each image, 3 tries were refused while the handler was in place, and the export came about 2 s after the clear.
  - The holder cleared its own id ("removed handler 1").
  - The new compare did not run on the kernel. It runs only when the last try is still refused, and the export succeeded. Only the tests and the fixtures show it.
- **Codex reviewed this head and opened two threads.** I checked both against the code, and both are right:
  - [r4798387931](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4798387931) (D7 below): a refusal is called the handler's whatever its time;
  - [r4798388290](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4798388290) (D8 below): the busy line counts one refusal too few.

  Both are low, and neither blocks on my account. Under the project's rules each needs the author's answer, a fix or a reason, before the merge.

---

### The cut rig's failure on ubuntu-24.04 (run [47311708750](https://github.com/skyzfs/skyzfs/actions/runs/47311708750)): the check's gap, I believe, not this pull request

- **What failed.** The recording `slog` ended 1 and the job failed (10:31 UTC) on this line:

  > session 2: the cuts give 18 groups, the kstat 19 committed; first difference at 13: cuts [38, 39, 41, 42, 43], committed [38, 39, 40, 41, 42]

  The other nine recordings ended 0, with no rig error and no busy export. The other three images are green.
- **What group 40 was.** The artifact's `slog/txgs-2.txt` row for 40 reads: state C, ndirty 0, nwritten 8192, writes 1.
  - The record has no uberblock write for it. Its 108 uberblock writes are four labels for each of its 27 cuts.
  - `committed_txgs` (`cut_check.py:162-172`) counts every committed group with nwritten above 0. Its docstring rests that on one run (43631961753).
  - ZFS writes an uberblock only when the group changed the root block pointer, or the configuration is dirty, or multihost is on (`vdev_config_sync`). A group with nothing dirty that still counts one 8 KiB write breaks the rule.
- **Why that write, I think.** The kstat's I/O figures are the pool's I/O during the sync. In `slog`, the intent log's device is part of the pool but is not recorded. So a log write from a concurrent fsync would look like this. That is my reading, not something I verified.
- **Why it is not this pull request.**
  - It changes neither `cut_check.py` nor the recording's writes.
  - Group 40 lies in the middle of session 2.
  - The kstat is read in `session_end` before the export's first try, and so before the new `EXPORT_TRY_AT`.
  - No line this pull request changed runs between session 2's start and that read.
- **What it needs.**
  - A rerun of the job, or the lead's ruling, for this merge.
  - Its own finding against the `sessions` pin, in its own package. "ndirty above 0" is not the fix: the import's groups 21 and 23 on the other images have ndirty 0 and write about 1.2 MB.
  - In the last 100 runs of the cut rig, the only other failure was the zvol dispatch at 389e83b.
- **Certainty:**
  - certain that group 40 is the mismatch and that the check counts it;
  - fairly sure that this pull request did not cause it;
  - the intent-log write is a hypothesis.

### D7 (defect, low; does not block). `busy_refused` says "while the fault handler was in place" with nothing that shows it (Codex's [r4798387931](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4798387931), confirmed)

- **Where:**
  - `busy_check`, `cut-record.sh:2395-2404`, counts the rows of `export-busy.tsv` and calls each one a refusal "while the fault handler was in place";
  - `export_held` (`:409-410`) writes no time in a row.
- **Failing scenario.**
  1. The first try is refused only after `busy-released`, by something other than the handler.
  2. A later try exports.

  The result reads `busy_refused` PASS "1 refused try while the fault handler was in place" and `busy_after_release` PASS, with exit 0. The course's premise, that the handler held the pool, was never shown. S1 makes exactly that premise ERROR (2) when there is no refusal.
- **Shown:**
  - the head's `busy_check` on a refusal row with the marks at 100, 106 and 106.1 and the export at 109 gives exit 0 and those words;
  - the row has no time, so the result would be the same with the refusal at 108.
- **How likely:**
  - the first try begins within 0.5 s of `busy-held`;
  - `session_end` only reads a kstat;
  - on the kernel, three refusals came in the 6 s hold on both images.

  So this needs a first try that stalls for 6 s and an unrelated EBUSY.
- **What is wrong, and what is not:** the retry itself was still exercised, and the export still came after the clear. Only the claim about the handler is unfounded.
- **Fix:** `EXPORT_TRY_AT` now exists, so `export_held` can write it into each row. `busy_check` would then count only refusals whose try began before `busy-releasing`, and with none it gives ERROR (2), as with no refusal. That changes the row's columns, which `busy_record` and the summary read. A cheaper fix is to drop the words "while the fault handler was in place", but that keeps the premise unshown.
- **Certainty:** certain of the code path; the ordering on a kernel is unlikely.

### D8 (defect, low; does not block). The busy line counts one refusal too few where an export stayed busy (Codex's [r4798388290](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4798388290), confirmed)

- **Where:**
  - `export_pool`, `cut-record.sh:327-361`, calls `export_held` only before another wait. The last try's refusal goes to `rig_error` without a row.
  - `busy_exports`, `cut_summary.py:60-88`, counts rows.
- **Shown:** in my D5 fixture, each recording had 4 rows and the message "still busy after 5 refusals". The line reads "16 refused tries in cput (4), busy (4), …" beside "still busy after every wait".
- **What is more worth fixing is older:** what held the pool at the refusal that ended the recording is never recorded, although the comment above `export_pool` says "What held the pool at each refusal is kept". That has been so since #222.
- **Fix:** call `export_held` for the final refusal too (wait `-`), before `rig_error`. That records the refusal that matters most, and the count is then right with no change to the summary. Counting it in the summary alone, as Codex suggests, fixes only the number.
- **Certainty:** certain.

### The question you asked me to judge: does `EXPORT_TRY_AT` close D6's window?

**What changed.**

- `export_pool` sets `EXPORT_TRY_AT=$(date +%s.%N)` just before each `zpool export` (`cut-record.sh:334`).
- `busy_failed` (`:2372-2383`) returns 1 only when all of these hold:
  - the message says "still busy";
  - `busy-released` matches `^[0-9]+(\.[0-9]+)?$`;
  - its time is strictly less than `EXPORT_TRY_AT`.
- Anything else returns 2.

**The fixture again,** with the head's `export_pool` and `busy_failed` and the real `date`. A stand-in `lim` refuses every try, and the clear's mark is written as below:

| when the clear returns | exit | verdict |
|---|---|---|
| during the last try, after it began (D6's window) | 2 | none |
| during the fourth try, 3 ms before the last began, in the same second | 1 | `busy_exported` |
| never | 2 | none |
| during the last try, with `EXPORT_TRY_AT` set in the future beforehand | 2 | none; each try sets it again |

**`busy_failed` alone,** with the clear's time against the try's start:

| clear | try began | exit |
|---|---|---|
| .900 | .950, same second | 1 |
| .950 | .900 | 2 |
| equal | equal | 2 |
| 1 µs before | | 1 |
| 1 ns before, at today's epoch | | 2 (doubles cannot tell them apart) |
| 106.0 | unset, empty or `x` | 2 |
| missing, empty, `x`, ` 106.0`, two lines, or `1.06e2` | 107.0 | 2 |

**Can a false 1 still happen?** Not through the code. The message "still busy after N refusals" comes only from the last try, in the same iteration that has just set `EXPORT_TRY_AT`. So the try's time is never unset or stale when the hook matches. Only the clear's time is checked for form, and the try's time comes from `date` three lines up.

- A stale value could be left only if `date` failed with errexit off. It would then be older, so the error would be in the safe direction.
- Both times are wall-clock times. A backward step of the clock, landing between the try's start and the clear's mark, could still give 1. That needs D6's own late clear as well.

I would not act on either.

**Can a real still-busy refusal be hidden?** It can read 2 instead of 1 in three cases:

- the holder's `date` ran after the last try began, although the clear returned before it;
- the mark was not yet written when the hook read it;
- the clock stepped backward.

With the hold at 6 s and the last try at least 15 s in, there is about 9 s to spare. It can never read 0. The last try's failure always goes to `rig_error`, so the recording ends 1 or 2.

**awk.** I ran it with mawk 1.3.4, Ubuntu's default `awk`. The expression is plain POSIX awk: a regular expression match and a numeric `<`.

### D5, N7, N6 and S7

- **D5** (`cut_summary.py:52-75`). The same fixture as in my third look, through the head and through f0915e3:
  - a recording that ended 1 for a course's verdict now reads "the rig's error; the recording ended 1 for another verdict" (before: "a verdict on the retry");
  - `busy` with `busy_exported` reads "a verdict on the retry";
  - an exit of 2 reads "the rig's error";
  - with no `exit` row, it reads "the recording's end is not recorded".

  `retry_verdict` reads `NAME/verdicts.tsv`, which is where `busy_failed` writes (`RDIR=$OUT/$NAME`, `cut-record.sh:773`).
- **N7** (`cut-record.sh:2357`): the message now names both causes.
- **N6:** f4ed019's message corrects e06d6f5's. Leaving the history alone under review is right.
- **S7:** the lead has ruled it into the next package.

### `busy` on the kernel at f4ed019

From the dispatch's artifacts, through the head's `cut_summary.py`:

| line | ubuntu-26.04 (ZFS 2.4.1) | ubuntu-24.04 (2.2.2 userland, 2.4.1 module) |
|---|---|---|
| `busy_refused` | PASS, 3 refused tries | PASS, 3 |
| `busy_after_release` | PASS, 2.2 s after the clear | PASS, 2.1 s |
| marks after `busy-held`: releasing, released, exported | 6.006 s, 6.134 s, 8.325 s | 6.003 s, 6.115 s, 8.205 s |
| `busy-inject.txt` | "Added handler 1", then "removed handler 1" | the same |
| exit, summary line | 0; "3 refused tries in busy (3), each exported when tried again" | the same |

That is one run per image, on two runner VMs, so I do not compare the times between them. The arm64 images were not in the dispatch.

### Plants

Each was made alone in the head's file, run against the test named, and restored with `git checkout`. For the Python test, each plant failed one test.

| plant | file | result |
|---|---|---|
| D6: the clear's presence alone, as before | `cut-record.sh` | caught, 2 FAIL |
| D6: `<` made `<=` | `cut-record.sh` | caught, 1 FAIL |
| D6: no number check on the clear's time | `cut-record.sh` | caught, 1 FAIL |
| D6: the comparison reversed | `cut-record.sh` | caught, 2 FAIL |
| D6: an unknown start read as late (`${EXPORT_TRY_AT:-9999999999}`) | `cut-record.sh` | caught, 1 FAIL |
| D6: no `EXPORT_TRY_AT` | `cut-record.sh` | caught, 1 FAIL |
| D6: `EXPORT_TRY_AT` set after the try | `cut-record.sh` | caught, 1 FAIL |
| D6: `date +%s`, whole seconds | `cut-record.sh` | caught, 1 FAIL |
| D5: a verdict on the retry wherever it ended 1 | `cut_summary.py` | caught |
| D5: never a verdict on the retry | `cut_summary.py` | caught |
| D5: any verdict counts as `busy_exported` | `cut_summary.py` | caught |
| D5: the old words "the rig's error" | `cut_summary.py` | caught |
| N7: the old message | `cut-record.sh` | caught, 1 FAIL |

### Run locally at f4ed019

- **Shell tests:**
  - `test_cut_record.sh`: 199 ok;
  - `test_clone_record.sh`: 45;
  - `test_cache_record.sh`: 42;
  - `test_bound_record.sh`: 35;
  - `test_restore_record.sh`: 18;
  - `test_agent_record.sh`: 289;
  - `test_zfs_cli_record.sh`: 732.
- **Python tests,** with `python3 -B -I`, all OK:
  - `test_cut_summary`: 11;
  - `test_agent_retain_check`: 223;
  - `test_cache_check`: 70;
  - `test_cut_check`: 42;
  - `test_clone_check`: 57;
  - `test_agent_check`: 118.
- **shellcheck 0.9.0:** no new note against f0915e3 on the two changed shell files. CI's newer shellcheck is green (below).

### CI at f4ed019

Read at 10:41 UTC. Every run is at f4ed019, and nothing was still running. The times are when each job ended.

| run | result |
|---|---|
| ci [47311708480](https://github.com/skyzfs/skyzfs/actions/runs/47311708480) | green: shellcheck 10:02, chart-lint 10:02, s3-backends 10:06, lint 10:14 (it runs `test_cut_summary.py` and the recorders' shell tests), unit-arm64 10:19, test 10:19 |
| coverage [47311708656](https://github.com/skyzfs/skyzfs/actions/runs/47311708656) | green 10:19 |
| e2e [47311708575](https://github.com/skyzfs/skyzfs/actions/runs/47311708575) | green: e2e-tier-a 10:06 |
| cut rig [47311708750](https://github.com/skyzfs/skyzfs/actions/runs/47311708750) | **failed:** the reference 10:01 green; record and check on ubuntu-24.04 **failed** 10:31 (`slog`'s `sessions`, above), on ubuntu-26.04 10:31 green, on ubuntu-26.04-arm 10:32 green, on ubuntu-24.04-arm 10:38 green |
| cache rig [47311708907](https://github.com/skyzfs/skyzfs/actions/runs/47311708907) | green: the logic 10:01; cache volume on ubuntu-26.04-arm 10:11, ubuntu-26.04 10:16 |
| `busy` dispatch [47311717406](https://github.com/skyzfs/skyzfs/actions/runs/47311717406) | green: ubuntu-26.04 10:02, ubuntu-24.04 10:02 |

**The cut rig's tables, not only its colour.** I ran the head's `cut_summary.py` on all four record jobs' artifacts:

- the three green ones have ten recordings each, all `exit 0`, with no FAILED, ERROR or NOT JUDGED line;
- ubuntu-24.04 has nine `exit 0` and `slog` `exit 1`, and its only FAIL line is the one above;
- all four say "Busy exports: none".

**Cancelled by the author** on the pull request and on the push: the kernel probe, and the cut rig on the daemon, node B, publish, replay, daemon, restore and agent rigs, with the push's duplicates and `skyzfs-ci`.

### What I could not verify

- **`busy_failed`'s compare on a kernel.** It needs an export still refused after the clear, which a sound kernel does not give, or a clear about 9 s late. The fixtures show the code path only.
- **D7 and D8 on a kernel.** Both were shown with fixtures.
- **What group 40's write was.** The kstat does not say which device took it. Whether a rerun of the failed job passes is still open.
- **`busy` on arm64.** The dispatch ran the two amd64 images. The pull request's cut rig runs arm64 but not `busy`.
- **gawk.** I did not run it. The expression uses nothing in which gawk differs from mawk.
- **The tests I did not run:** the other `tests/kernel/test_*.sh` files. This pull request does not touch them.

---
_Generated by [Claude Code](https://claude.ai/code)_
