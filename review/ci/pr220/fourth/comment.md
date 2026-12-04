## Fourth look at #220: bc024c0b65e525008761bce3edd430556b132225

**Verdict: D1 is fixed, and nothing blocks the merge. CI is green on bc024c0: every run that was kept had ended green by 07:13 UTC, and nothing is still running. It can merge once the author has answered the open findings: the automatic review's two P2 threads, and D2 and D3 below. None of them blocks, and a line each is enough.**

- **What changed since 9651043.** Three commits:
  - **778fb7c:** `cache_check.py` (+15 −6) and `test_cache_check.py` (+34 −2), answering the third look.
  - **54d853f:** merges `zfs-topology` at 1715548, which has #222. It adds nothing beyond #222's own diff.
  - **bc024c0:** #222's last commit, first pushed as 10affa8 after #222 had merged. `cut-record.sh` and `test_cut_record.sh` are byte for byte 10affa8's.

  I read `git diff 9651043 bc024c0` before the [answers](https://github.com/skyzfs/skyzfs/pull/220#issuecomment-7403382746).
- **D1 is fixed in the check, in all nine places:** version 1, `row none` and an unreadable row, each at the kill, the end and nodesc. Each now reads FAILED. Both new tests fail when the fix is reverted. Both plants that S2 named are now caught.
- **N1, N2 and N3 are fixed.** Two small corrections to the description are under Nits.
- **The automatic review's two new P2s are both right on the code. Neither blocks, in my view.**
  - [cnodesc](https://github.com/skyzfs/skyzfs/pull/220#discussion_r4796287700): at nodesc, `row none` and an unreadable row never reach the check, because the course ends first. That is older than this pull request (D2 below).
  - [`[ -e ]`](https://github.com/skyzfs/skyzfs/pull/220#discussion_r4796356097): see bc024c0 below.
- **bc024c0, #222's follow-up, is judged here too, since it merges with this pull request.** It does what its answers say. It has one new defect, low and not blocking: under the real `lim`, the record of `fuser` loses every PID (D3). The details are in a separate note on #222.
- **S1: the author's reason for not taking it is sound,** with one correction (below).

- **CI at bc024c0** (read at 07:14 UTC, every run ended):
  - The cache rig is green on ubuntu-26.04 and ubuntu-26.04-arm. Every row line reads ok, and every row names its head.
  - The cut rig is green on four images.
  - Node B's rig, `ci`, `coverage` and `e2e` are green.
  - The author's cancellations are fair (below).

---

### D1 (fixed): a row that is not of version 3 is FAILED again

- **The fix.** `judge_row_v3` checks `tok == 'none'` (`cache_check.py:650-655`) after the two head checks and before the commit. The docstring (`:96-109`, `:124`) says so.
- **I called `judge_row_v3` on each row node B prints,** with a head that is not the seed's and no `uploads` verdict:

| row | 9651043, kill and end | 9651043, nodesc | bc024c0, kill and end | bc024c0, nodesc |
|---|---|---|---|---|
| version 1 (`row_commit none`, `row_token none`) | ERROR | ERROR | **FAILED** | **FAILED** |
| `row none` | ERROR | ERROR | **FAILED** | **FAILED** |
| `row unreadable HEX` | ERROR | ERROR | **FAILED** | **FAILED** |
| version 2 at head | FAILED | FAILED | FAILED | FAILED |
| version 2, another commit | FAILED | ERROR | FAILED | **FAILED** |
| version 3 at head | ok | ok | ok | ok |
| version 3, another commit | FAILED | ERROR | FAILED | ERROR |
| version 3, no `row_commit` line | ERROR | ERROR | ERROR | ERROR |
| `head none` | FAILED | FAILED | FAILED | FAILED |

- **Only one other verdict moved:** version 2 of another commit at nodesc, from ERROR to FAILED. That is right.
  - Node B reads head first and the row second, so a torn read gives a row newer than head.
  - With head not the seed's, every newer row is one of C's head swaps, and those are of version 3.
  - So a row of version 2 there is wrong, whatever its commit.
- **At the kill and the end, a real run reaches these verdicts.**
  - `nbrow` fails only when `skyzfs-nodeb row` does, and `row` ends 0 on `row none` and on an unreadable row (`bins/skyzfs-nodeb/src/main.rs:759-784`).
  - `end_row` asks only for two equal reads.

### D2 (defect, low; does not block, older than this pull request). At nodesc, `row none` and an unreadable row are the rig's error before the check sees them

The automatic review's [P2](https://github.com/skyzfs/skyzfs/pull/220#discussion_r4796287700) is right.

- **Where:** `cache-record.sh:296-298`.
  - The course reads the row, takes its cut with `rowcut` and calls `rig_error` when the row names none. That is before it moves `nodesc-row.txt` into `c/` (`:310`).
  - `cache_judged` (`:98-101`) makes that exit 2, unless the course already holds a verdict.
- **Version 1 does reach the check,** and reads FAILED. Its row has a cut, and node B's `--expect-row STATE:NUMBER:GROUP` holds against a row of any version with that cut (`main.rs:519-521`).
- **So:**
  - the D1 fix holds at nodesc for version 1 alone;
  - `test_a_row_of_version_1_or_none` (`test_cache_check.py:792`) writes a `row none` file that a real run cannot hand the check;
  - the docstring's "FAILED for `row_token none`" at nodesc holds only where the course gets that far.
  - My third look asked for that nodesc case, and that part of the request was wrong.
- **Why it does not block.**
  - The `rig_error` came with M3.1c (78e8851), not with this pull request.
  - The run is red either way, and the error's text carries the row.
- **Fix,** here if it is cheap, or in the next cache package (the lead's call):
  - before the `rig_error`, move the row into `c/` and record a verdict (`cache_verdict`), so that `cache_judged` gives 1;
  - test it through `test_cache_record.sh`.
- **Certainty:** certain from the code. The automatic review also ran it with stand-ins and saw exit 2.

### D3 (defect, low; does not block). bc024c0: the record of `fuser` has no PIDs under the real `lim`

- **Where:** `cut-record.sh:367`.
- **Why.**
  - `fuser -v` writes only the PIDs to stdout, with no newline, and the rest to stderr.
  - `lim` passes stdout on first (`tests/lib/lim.sh:13-15`). So the PIDs land on the header line.
  - `tail -n +2` then drops that line.
- **Shown** with psmisc 23.7 and the real `lim.sh`: a `sleep`, PID 20857, held a file on `/dev/shm`.
  - The record read `/dev/shm: /dev/shm: root mount /dev/shm root f.... sleep ;`, with no PID.
  - In one stream, `lim 30 bash -c 'exec fuser -vm "$1" 2>&1' _ "$m"` keeps `20857`.
- **The tests cannot see it.** The new test stands in for `lim` with a pass-through.
- **Why it does not block.** Nothing reads `export-busy.tsv` yet (#222's S3, deferred), and a ZFS command's PID is in the `ps` field.
- It came in with 28ab67c, which is already on `zfs-topology`.

### bc024c0: #222's follow-up

- **Fixed:**
  - S2: `ps` runs under `lim 30`;
  - S4: two tests;
  - N1: "after one busy refusal" or "after N busy refusals";
  - N2: `env LC_ALL=C` on the export;
  - N4: the comment on fuser's status;
  - N5: `gone`.
- **Plants.** Each of the author's five plants fails one test. So do my own, made one at a time:
  - `LC_ALL` dropped: 8 FAIL;
  - `gone` never written: 1 FAIL;
  - `gone` for every path: 2 FAIL;
  - `fuser` without `lim`: 1 FAIL;
  - the match widened to `busy`: 2 FAIL.
- **`LC_ALL=C` keeps the exact match.** In C, gettext returns libzfs's message ids as they are. The line stays `cannot export 'skzcut': pool is busy`, as the cache rig logged it in [run 47268916516](https://github.com/skyzfs/skyzfs/actions/runs/47268916516). Only the export's own process gets the locale, and nothing parses `export.err` or the rig error's wording.
- **The P2 on `[ -e "$m" ]` (`:366`) is right.** That stat runs with no limit in the recorder's shell, where before it ran inside `lim`'s `fuser`.
  - It is low: `export_held` runs only after "pool is busy", which zpool prints after it has unmounted the pool's datasets, so a mount is rarely listed then.
  - `[ -e ]` also says whether the path is there, not whether it is still a mount. On a directory that stays after its unmount, `fuser -vm` lists every process on the filesystem below it.
  - `lim 30 mountpoint -q "$m"` would answer both points (details in the note on #222).

### S1: the author's reason

- **Sound.**
  - ERROR at nodesc is still exit 2: a red run that someone reads, not a pass.
  - No run has shown the race. In all three runs I read, C was idle at that read.
  - And S1 was a suggestion.
- **One correction.** Telling the two cases apart from `log-after.txt` changes no course. The course already saves that file (`cache-record.sh:323`), so only `nodesc_facts` and its fixtures would change. Reading the row twice would change the course.

### Plants, at 778fb7c's `cache_check.py` (the same file at bc024c0)

Each was made alone and restored, with bytecode caches cleared.

| plant | `test_cache_check.py` |
|---|---|
| D1 reverted exactly: the token check back after the commit checks, as in 9651043 | caught, 2 FAIL (the two new D1 tests) |
| the commit checks moved above the token check | caught, 2 FAIL (the same) |
| the token check only where `at_rest` | caught, 3 FAIL (nodesc) |
| the token check removed | caught, 6 FAIL |
| `row_token none` read as ERROR | caught, 6 FAIL |
| `nodesc_facts`: `c_row_commit` from the head line (S2) | caught, 1 FAIL (`test_the_rows_commit_is_read_from_its_own_line`) |
| `read_row_commit` takes any text (S2) | caught, 1 FAIL |
| `read_row_commit` takes `none` | caught, 1 FAIL |

- **Against 9651043's own `cache_check.py`,** the new test file fails the two D1 tests and passes the S2 test. That is as it should be: 9651043 already read the commit from its own line.

### Nits

- **N1 and N2 of the third look are fixed.**
  - The docstrings (`cache_check.py:104-108`, `test_cache_check.py:445-448`) now give the reason that holds at the end.
  - No line in either file is over 120 characters.
- **N3: the description now gives the range 22fe7f6..bc024c0** and names 54d853f and bc024c0. Two lines in it are off:
  - The plant row "D1 reverted (the commit checked before the token) | 6", and the answer's "Taking the fix out fails 6 tests". Reverted, the fix fails 2 tests. Removing the token check, or making it ERROR, fails 6.
  - "On the kernel (first runs): … Links will follow in a comment when they end" is from the first push. Those runs have long ended, and the runs listed under CI below replace them.

### Run locally at bc024c0

With bytecode caches cleared before and after:

- `test_cache_check`: 70 OK;
- `test_clone_check`: 57 OK;
- `test_cut_check` 42, `test_cut_plan` 12, `test_cut_daemon_main` 44, `test_publish_agent` 44: OK;
- `test_cut_record.sh` and the other five recorder shell tests: all passed;
- shellcheck 0.9.0 `-S warning` on `cut-record.sh` and `test_cut_record.sh`: clean.

### CI at bc024c0

Read at 07:14 UTC. Every run had ended; nothing is still running.

| run | state |
|---|---|
| cache rig [47282117215](https://github.com/skyzfs/skyzfs/actions/runs/47282117215) | green: ubuntu-26.04-arm ended at 06:55, ubuntu-26.04 at 07:00. All nine courses were checked with exit 0 on each image |
| cut rig [47282117348](https://github.com/skyzfs/skyzfs/actions/runs/47282117348) | green on ubuntu-24.04, ubuntu-24.04-arm, ubuntu-26.04 and ubuntu-26.04-arm. Each image's ten recordings were checked with exit 0 |
| node B's rig [47282117293](https://github.com/skyzfs/skyzfs/actions/runs/47282117293) | green on ubuntu-26.04 and ubuntu-26.04-arm. It records `life` and `slog` through `cut-record.sh` |
| `ci` [47282117379](https://github.com/skyzfs/skyzfs/actions/runs/47282117379) | green: `shellcheck`, `lint` (which runs `test_cut_record.sh`), `test`, `unit-arm64`, `s3-backends` and `chart-lint` |
| `coverage` [47282117377](https://github.com/skyzfs/skyzfs/actions/runs/47282117377) | green (`Publish badges` skipped, as on any pull request) |
| `e2e` [47282117337](https://github.com/skyzfs/skyzfs/actions/runs/47282117337) | green |
| `skyzfs-ci`, push [47282111615](https://github.com/skyzfs/skyzfs/actions/runs/47282111615) | `gate` green. `lint`, `test` and `unit-arm64` were skipped, since a pull request is open |

**What the cache rig shows, from both artifacts:**

- **The verdicts are the same on both images, and the same as at 9651043:**
  - cput, cpend, cswap and cadv: 18 ok, 1 INFO, 1 CAUGHT each;
  - ckill: 17 ok, 2 INFO, 1 CAUGHT;
  - cnodesc: 6 ok, 1 INFO, 1 CAUGHT;
  - clplain: 11 ok, 1 INFO, 2 CAUGHT;
  - clkill: 55 ok, 1 INFO;
  - clrefuse: 9 ok, 1 INFO.
- **The row lines:** each `kill_row_v3` and `end_row_v3` (five courses on each image) and `nodesc_row_v3` reads ok, and `ctl_row_v2` reads CAUGHT.
- **The rows:** all 22 (11 per image) have `row_commit` equal to their head.
- **Exports:** no export was refused as busy. Neither the cache rig's nor the cut rig's artifacts have an `export-busy.tsv`.

**At 778fb7c the cache rig never ended.** The push of bc024c0 cancelled it at 06:33. The run above is the one that shows the D1 fix on the kernel.

**The cancellations are fair.**

- **What was cancelled:**
  - the agent, cut-daemon, publish, restore, daemon and replay rigs;
  - the kernel probe's image jobs (its `kernel against flag` ended green);
  - the push runs of the cut rig, node B's rig and the cut-daemon rig, which the pull request's own runs cover.
- **Why that is fair:**
  - The change to `cache_check.py` runs only in the cache rig and the unit jobs.
  - bc024c0 changes the command of every export, success included, in every recorder rig. That same line ran in 40 recordings of the cut rig, with zpool 2.2.2 (24.04) and 2.4.1 (26.04), both over the 2.4.1 module, on both architectures, and in the cache rig and node B's rig. Every export there succeeded.
  - The agent, publish, restore and cut-daemon rigs call the same function.
  - The daemon rig, the replay rig and the kernel probe do not use the recorder.
- **Still untried on a runner:** the retry and `export_held` have not run there yet, since no run at this head had a busy export.

**Other reviews.** The automatic review's look at [778fb7c](https://github.com/skyzfs/skyzfs/pull/220#issuecomment-7403512546) and at [bc024c0](https://github.com/skyzfs/skyzfs/pull/220#issuecomment-7403632049) gave the two P2s above. Neither thread has a reply yet.

---
_Generated by [Claude Code](https://claude.ai/code)_
