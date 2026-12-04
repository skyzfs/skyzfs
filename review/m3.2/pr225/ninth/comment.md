## Ninth look at #225 at 3604d7e8b0c06a8416ae4b9fce6d035cbbf6e77c

**Verdict: nothing blocks.**
- Nothing reads ok with something unread.
- The fixes for Astra's four findings on 799357d work as the replies say.
- The rule for a log before the run that node B stopped is what the code does, and it never gives ok. It has two edges, N1 and N2 below. Neither blocks.

**It can merge** once two things are done:
- CI at this head is green;
- Astra's finding on 3604d7e is answered (13:01 UTC, P2 at clone_check.py:540). My N1 is the same case.

**Still running at 13:12 UTC:**
- ci's `lint`, `unit-arm64` and `test`;
- coverage;
- e2e's `e2e-tier-a`.

Everything that had finished was green, the cache rig on both images included.

The head is 3604d7e, one commit on 799357d. It did not move during this look.

### The rule for a stopped log before the run

**What the code does.**
- A log before the run that ended 4 is named as not read, and it is not compared as a whole. The rows node B printed are kept as `printed0` (:482-491).
- The log after is then compared with them (:538-542):
  - where the two differ in the rows both have, the line is FAILED;
  - where the log after is whole (status 0) and has fewer rows, the line is FAILED;
  - otherwise the stopped log stays unread, and the line is ERROR unless something else is wrong.
- The code matches the rule as stated.

**How to read the table.**
- `A>B` is a row: commit A, whose parent is B.
- "stopped" is status 4 after the rows shown.
- `ctl_dremote` is ok in every row.

**My probes, on the full `clrefuse` fixture:**

| Before the run | After the run | `here_dremote` | Right? |
|---|---|---|---|
| A>B, stopped | A>B, stopped | ERROR | yes |
| A>B, stopped | X (another head), whole | FAILED | yes |
| A>B, stopped | X>B, stopped | FAILED | yes |
| A>B, stopped | `commit none`, whole (head gone) | FAILED | yes |
| nothing, stopped | A, whole | ERROR | yes |
| A>B, stopped | A>B, stopped; a pin lost | FAILED | yes |
| A>B, stopped | A>B and B, whole (B now readable) | ERROR | defensible (N1) |
| A>B and B>C, stopped | A>B, stopped (B no longer readable) | ERROR | no: N1 |
| A>B, stopped | nothing, stopped (A no longer readable) | ERROR | no: N1 |
| A>B and B>C, stopped | A>B, status 0 | FAILED | no: N2, a cut file |
| A, whole | A>B, status 0 | FAILED | no: N2, at earlier heads too |

**Can a comparison of rows turn a fault of the rig into a false FAILED?** Yes, in one shape: a status-0 log that node B cannot print (N2). Its risk is low.

**Can anything read ok with something unread?** No. The sweep below shows this.

#### N1 (not blocking; Astra's P2 at 13:01): a stopping point that moved up is ERROR, but the bucket changed

- **What exit 4 can mean.** Node B prints a row only after the commit's bytes matched their hash and decoded (bins/skyzfs-nodeb/src/main.rs:1261-1296). Exit 4 has three causes, and only these: the commit is not there, it holds bytes of another hash, or it does not decode. Any other error of the store is an error of the command, and the recorder makes it `rig_error` (clone-record.sh:211).
- **Why that settles it.** With the same head, the rows are fixed by content: each row is the decoded commit named by the row above it. If node B read a commit before the run and cannot read it after, the commit was removed or overwritten in the bucket. The only exception is a store that can answer "not there" for an object it holds.
- **The two cases.** The case where B is no longer readable, and the case where A is no longer readable, both give ERROR. The test pins the first as ERROR ("both stopped, the same head, the one after shorter", test_clone_check.py:1193).
- **Fix.**
  - At :540, drop `'log_stopped' not in g and`, so that a log after with fewer rows than were printed before is FAILED.
  - Change that test case's expected verdict.
- **I planted that fix.** It fails only that case, the last of its test's five, and the other 82 tests pass.
- **The other direction is defensible.** A commit that could not be read before the run and is there after (my row marked "defensible") stays ERROR. Something wrote that commit, but the bucket was already missing it before the run, so the course's premise did not hold. Astra's finding covers both directions. Either answer to this one is defensible.

#### N2 (not blocking; hardening): a status-0 log that node B cannot print is judged as node B's

- **What a status-0 log looks like.** Node B follows parents until it reaches a commit with no parent. So a log with status 0 is either `commit none` or ends in a row whose parent is none.
- **Why the clause fires on a rig fault.** With the same head, a whole log after can have fewer rows than a stopped log printed before only when it is `commit none`. That case is right: the head is gone, and the line is FAILED. Any other whole log with fewer rows is a file that was cut or changed after node B wrote it, which is a fault of the rig. The line still says FAILED.
- **The test pins that shape.** The case "stopped before with two rows, whole after with fewer" (test_clone_check.py:1187) gives the log after as one row with a parent, under status 0, and expects FAILED.
- **Not new.** Two whole logs had the same edge at earlier heads (the table's last row).
- **The risk is low.** The recorder writes node B's output straight to the file and keeps its status.
- **Hardening.**
  - In `bucket_facts`, take a status-0 log as read only when it is `commit none` or its last row has no parent. Otherwise, name it as not read.
  - Give the test case at :1187 a log after that node B can print.

### The four fixes

| Case | Line | Result |
|---|---|---|
| `of-dremote-ep.rc` a directory | `here_dremote` | ERROR, the file named |
| the same, with a pin lost | `here_dremote` | FAILED, the file named |
| `man-dremote.out` a directory | `here_dremote` | FAILED, "wrote --manifest-out (a file the rig cannot read)" |
| before whole; after status 4, empty; `log-dremote.err` a directory | `here_dremote` | FAILED, the `.err` named |
| before status 4, its `.err` a directory; after the same | `here_dremote` | ERROR |
| control ended 1; `man-dremotectl.out` a directory | `ctl_dremote` | FAILED, "ended 1, not 0" |
| control ended 0; `man-dremotectl.out` a directory | `ctl_dremote` | ERROR, the file named |
| control ended 0; its manifest read | `ctl_dremote` | ok |
| everything read, nothing wrong | both | ok |

**Two files were not moved to `read_bytes`.**
- I was told all four reads had moved. Two did not: `clone-dremote.before` (:639) and `dremote.skipped` (:1041) are still read with `cc.text`.
- The author's reply says so (comment 4800124075). These are the run's own files. Each one, made a directory, escapes `judge_course` as `IsADirectoryError`, and `main` makes it `rig_error` (:1134-1137).
- The course's later lines are then not reported, but the course's exit is 2 and nothing reads ok.
- I agree with the reply. This is not a finding.

### The sweep: nothing reads ok with something unread

**What I did.** I took each of the fixture's 26 files whose name has `dremote`. One at a time, I made it a directory, removed it, or emptied it: 78 cases in all.

**What it showed.**
- **Missing or a directory.** No case gives `here_dremote` ok with one of its own files missing or a directory. None gives `ctl_dremote` ok with one of the control's files missing or a directory.
- **Escapes.** Some of the run's own files, made a directory, escape as above: the `clone-dremote.*` files and the `clone-dremotectl.*` files. So does an empty `.args`. Each becomes `rig_error` in the rig.
- **Empty files.** Three empty files give ok:
  - the refused run's stdout (`clone-dremote.out`), which a refused run leaves empty;
  - the control's stderr (`clone-dremotectl.err`);
  - the control's listing of its directory (`clone-dremotectl.dir`), which `ctl_dremote` does not judge.

  Each of these files is read; none is unread.

### Earlier findings

- **Earlier findings still hold.** The third look's D1 and D2, the seventh look's D1, and Y10 still hold. Their plants are caught (below).
- **Q12 is now caught.** In the eighth look, Q12 was the one plant that survived: `other_name_reaches` taking an unreadable file as reached. `test_a_copy_the_rig_cannot_read_leaves_the_lines_judged` now catches it, because the test makes `of-dremote-ep.rc` unreadable on its own.

### Planted faults, one at a time, each restored

At 3604d7e, with `test_clone_check.py` (83 tests), all 23 are caught:

| | Plant in clone_check.py | Result |
|---|---|---|
| R1 | the printed rows not compared | caught |
| R2 | "a whole log after with fewer" dropped | caught |
| R3 | the printed rows compared as a whole log | caught |
| R4 | an unreadable `man-dremote.out` taken as not written | caught |
| R5 | the control's manifest judged before its run | caught |
| R6 | an unreadable control manifest gives ok | caught |
| R7 | the `.err` read back under the log's `try` | caught |
| R8 | `of-dremote-ep.rc` read with `cc.text` again | caught |
| R9 | `man-dremote.out` read with `cc.text` again | caught |
| Q1, Q2, Q4, Q6, Q11 | a log after that stopped is not a change; a stopped log before is compared; status 4 not read; an empty status-4 log not read; `log_stopped` not kept | caught |
| Q12 | `other_name_reaches` takes an unreadable file as reached | caught (survived at 799357d) |
| X3, X10, X12, X13, X16 | unread hides a fault; the bucket not compared; ok not turned; FAILED made ERROR; the baseline not checked | caught |
| V4, V12 | shard not checked; the other name's read held against the read after the run | caught |
| Y10 | "shows nothing" only when both facts were read | caught |

### Tests and shellcheck at 3604d7e

- `test_clone_check.py`: 83 tests, OK.
- `test_cache_check.py`: 70 tests, OK.
- `test_clone_record.sh`: 85 ok, 0 not ok.
- `test_cut_record.sh`: 166 ok, 0 not ok.
- `test_cache_record.sh`: 40 ok, 0 not ok.
- shellcheck 0.11.0 (CI's version):
  - over `git ls-files '*.sh'`: exit 0;
  - with `-x` on clone-record.sh, test_clone_record.sh and cut-record.sh: exit 0.

### CI at 3604d7e

Read at 13:12 UTC.

**skyzfs-cache-rig (run 47339371108): green.**

| Job | Result | Time (UTC) |
|---|---|---|
| the course's and the check's logic (no kernel) | success | 13:02:38-13:02:58 |
| which jobs | success | 13:04:17-13:04:20 |
| cache volume, ubuntu-26.04-arm | success | 13:04:49-13:11:58 |
| cache volume, ubuntu-26.04 | success | 13:05:44-13:10:50 |

- **The `clrefuse` lines.** On both images, `clrefuse: here_dremote` and `ctl_dremote` are ok. So on the kernel, node B's logs had status 0.
- **The counts.** Each image has 179 lines ok and 8 CAUGHT. Nothing is FAILED, ERROR or WAITING, and the job ends "worst exit 0".
- **A correction.** The eighth look said 173 ok. Counted the same way, the amd64 job at 799357d also has 179, with the same lines per course. I miscounted then.

**ci (run 47339370963):**

| Job | Result | Time (UTC) |
|---|---|---|
| changes | success | 13:00:33-13:00:38 |
| shellcheck | success | 13:03:07-13:04:04 |
| s3-backends | success | 13:04:22-13:08:34 |
| chart-lint | success | 13:10:09-13:10:19 |
| unit-arm64 | still running | started 13:03:02 |
| lint | still running | started 13:05:56 |
| test | still running | started 13:10:26 |

**coverage (run 47339371086):**

| Job | Result | Time (UTC) |
|---|---|---|
| changes | success | 13:10:11-13:10:15 |
| coverage | still running | started 13:10:39 |

**e2e (run 47339371201):**

| Job | Result | Time (UTC) |
|---|---|---|
| changes | success | 13:04:51-13:04:54 |
| e2e-tier-a | still running | started 13:11:59 |

**Other runs, as at each head before.**
- The push run of skyzfs-ci ended success. Its gate ran, and the rest was skipped because a pull request is open.
- The push run of the cache rig ended cancelled.
- The other rigs' pull-request runs ended cancelled within a minute of the push.

---
_Generated by [Claude Code](https://claude.ai/code)_
