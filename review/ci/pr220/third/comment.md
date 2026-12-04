## Third look at #220: 9651043560307881a9ec6d8e907b267c40e1c3b6

**Verdict: one defect blocks the merge (D1). The fix for the P2 turns three kinds of wrong row from FAILED into ERROR, with a reason that blames node B. A reorder of two checks and one test fix it. The rest of the P2's fix is right. ERROR rather than FAILED at `nodesc_row_v3` is the right call as the course reads that row. CI is green on this head, and nothing is still running. The cache rig shows the kill, end and nodesc lines ok on ubuntu-26.04 and ubuntu-26.04-arm at this head. It can merge once D1 is fixed and CI is green on the new head.**

- **What changed since 8264dc2.** One commit, 9651043: `cache_check.py` (+38 −9) and `test_cache_check.py` (+26 −2). I read `git diff 8264dc2 9651043` before the [answer on the P2 thread](https://github.com/skyzfs/skyzfs/pull/220#discussion_r4795845848).
- **The P2 is fixed** for what it named:
  - a row read with `head none` is now FAILED, where it read ok;
  - a `row_commit` other than head is now FAILED at the kill and at the end, and ERROR at nodesc.
- **D1 (defect, blocks).** A row with `row_commit none`, which is a row of version 1, `row none` or an unreadable row, now reads ERROR: "a node B from before row version 2?". At 8264dc2 it read FAILED. This contradicts the docstring's own "FAILED for `row_token none`".
- **The author's question: is ERROR right at nodesc?** Yes. Node B reads head and the row in two requests, and C still serves. A commit that lands between the two reads gives a row of another commit with a correct daemon. The guarded act then keeps that read. Details below.
- **Two suggestions and three nits.** None blocks.

---

### D1 (defect, blocks the merge). A row that is not of version 2 or 3 is the rig's error again

- **Where:** `judge_row_v3`, `cache_check.py:645-646`, with `read_row_commit` (`:659-665`).
- **Why.**
  - Node B prints `row_commit none` for a row of version 1, for `row none` and for an unreadable row (`bins/skyzfs-nodeb/src/main.rs:489-508`). Each of these also has `row_token none`.
  - `read_row_commit` keeps only 64 hex digits, so `none` comes back as `'missing'`.
  - `judge_row_v3` now checks `commit == 'missing'` before the token. So these rows stop at ERROR, with a reason that points at node B's version.
- **Shown.** I called `judge_row_v3` of each commit on the rows node B prints, at a head that is not the seed's:

| row (kill row, head not the seed's) | 8264dc2 | 9651043 |
|---|---|---|
| version 1: `row S N G`, `row_commit none`, `row_token none` | FAILED, "names no token: not of version 3" | **ERROR**, "has no row_commit line of 64 hex digits: a node B from before row version 2?" |
| `row none` | FAILED | **ERROR**, the same |
| `row unreadable HEX` | FAILED | **ERROR**, the same |
| version 2 at head | FAILED | FAILED |
| version 3 at head | ok | ok |
| no `row_commit` line at all (an old node B) | ok | ERROR (right) |

- **Scenario.** Suppose a change to the uploader makes a cache volume's head swap write a row of version 1, or no row.
  - At 8264dc2, `kill_row_v3` and `end_row_v3` said FAILED: exit 1, a verdict against the daemon.
  - At this head, they say ERROR: exit 2, which the check's own docstring calls "a line ERROR (the rig's own)" (`cache_check.py:135`). The reason then sends the reader to node B's version.
  - The same goes for `nodesc_row_v3`. These three lines are the ones that pin the row's version, and the defect would read as the rig's error.
- **The docstring** at `cache_check.py:95-97` still says "As nodesc_row_v3: FAILED for `row_token none`". The code no longer does that for these three rows.
- **Fix:** check the token for `none` (FAILED) before the commit, or have `read_row_commit` return `'none'` for `row_commit none` and treat that as FAILED. Leave ERROR for a missing line only.
  - I tried the first: the same FAILED, moved up to just after the `head is None` check. All 67 tests pass with it, and the three rows read FAILED again.
  - A test of a row of version 1 and of `row none`, at the kill, the end and nodesc, expecting FAILED, would hold it.
- **Certainty:** certain of the mechanism. It changes no result on the kernel at this head: every row there is of version 3 and names head (below).

### The author's question: ERROR or FAILED at nodesc?

**ERROR is right as the course reads that row.** A mismatch there can be the rig's own race with a correct daemon, and one read cannot tell which.

- **Node B reads head and the row in two requests.**
  - `row()` at `bins/skyzfs-nodeb/src/main.rs:759-774` reads `refs.get(vol, "head")` and then `refs.meta_get(vol, ROW_KEY)`. Its doc (`:46-47`) says so: "Head and the row are read one after the other, not together".
  - The uploader swaps head and the row in one transaction (`crates/skyzfs-upload/src/lib.rs:26`). So a correct daemon never leaves them apart. A single read differs only across a commit, or when the row is wrong.
- **C can commit at that point.**
  - The row is read while C still serves, with the pool imported (`cache-record.sh:295-296`).
  - `drain nodesc-before.txt idle 1` (`:290`) only says that nothing was pending or held when it looked. Nothing in the course stops C from cutting and committing after that.
  - The course expects it might: the loop at `:292-301` takes the act again when "a cut of C's committed between the read and the act".
  - `end_row`'s comment (`cut-record.sh:1189-1196`) records a read across a commit on a runner (run 45690023761, in the cut rig's uv1 course).
- **A torn read is the read the course keeps.**
  - Say C's commit H′ lands between node B's head read (H) and its row read (H′'s row).
  - The guarded `move-head --expect-row` then finds the row it read, so it succeeds onto H′. `nodesc-row.txt` keeps head H with `row_commit` H′, and the daemon did nothing wrong. FAILED there would be a false verdict.
- **On the kernel, C is at rest at that read.** I read three runs: 8264dc2's ubuntu-26.04 attempt 2, and this head's ubuntu-26.04 and ubuntu-26.04-arm.
  - In each, `nodesc-before.txt` has `upload_state idle`, `cuts_held 0`, and a status about 1 s old (`age_ms` 1030, 970 and 1010).
  - In each, the row read has `row_commit` equal to its head. The parent of node B's commit in `log-after.txt` is that same head, so nothing committed between node B's read and its act.
  
  So I do not expect an ERROR there in practice.
- **Little is lost by ERROR there.** A head swap that writes the wrong commit into the row is the same code at the kill. There, `put:1` and `pending:1` read serve 1's last row with nothing serving, and say FAILED.
- **The kill and end rows: FAILED is right there too.**
  - At the kill, serve 2 has ended (`serve_end`, `cache-record.sh:235`) before `nbrow` (`:237`).
  - At the end, serve 3 still serves: it stops at `:256`. But the pool is exported and the uploader drained, and `end_row` reads until two reads in a row agree (`cut-record.sh:1197-1210`). A read across a commit cannot be one of two equal reads.

### Suggestions

#### S1 (suggestion). If you want FAILED at nodesc as well, the files already tell the two cases apart

- In the read the course keeps, the row did not move between node B's row read and its act: the guard would have refused it. Every commit of C's moves the row.
- **So, from `log-after.txt`'s first line** (node B's commit and its parent):
  - **The parent is the head node B read.** Nothing committed during the read. A row that names another commit is then wrong: FAILED.
  - **The parent is the row's commit.** The read crossed a commit: ERROR, as now.
- **Or have the course read the row until two reads agree before the act,** as `end_row` does.
- Not needed for this merge.

#### S2 (suggestion). Two plants pass every test

Each was made alone in `cache_check.py`, then restored, with bytecode caches cleared:

| plant | `test_cache_check.py` |
|---|---|
| `head none` read as ok | caught, 2 FAIL |
| the `head is None` check removed | caught, 1 FAIL |
| a mismatch passes | caught, 2 FAIL |
| at_rest's two verdicts swapped | caught, 2 FAIL |
| a mismatch FAILED everywhere | caught (`test_c_row_must_be_heads`) |
| a mismatch ERROR everywhere | caught (`test_the_row_must_be_heads`) |
| a missing `row_commit` read as ok | caught, 3 FAIL |
| kill and end: commit taken from the head line | caught |
| kill and end: no commit passed (the default) | caught, 8 FAIL |
| nodesc: `at_rest` left at its default | caught |
| nodesc: commit taken from `c_row_head` | caught |
| `nodesc_facts`: `c_row_commit=read_row_commit(seed_row)` | caught, 3 FAIL |
| **`nodesc_facts`: `c_row_commit` read from the head line** | **passes** |
| **`read_row_commit` takes any text, not only 64 hex digits** | **passes** |

- **The first** passes because every `nodesc-row.txt` fixture has `row_commit` equal to its head. The new nodesc test sets the fact and never reads a file. A file fixture whose `row_commit` differs from its head, expecting ERROR, would cover the wiring.
- **The second** passes because no test reads a row of C's with `row_commit none`. That gap is where D1 sits, and D1's test closes it, whichever fix is chosen.

### Nits

- **N1.** "since both rows are read with no serve running" (`cache_check.py:101-103`), and "Both rows are read with no serve running" (`test_cache_check.py:431-433`), are not true of the end row: serve 3 serves while `end_row` reads. The reason that holds is the export, the drain and two equal reads (above). The answer on the thread says "serve 3 at rest", which is right.
- **N2.** `cache_check.py:781` is now 138 characters. Every other line in the file is 120 or fewer.
- **N3.** The description still gives the commit range as `22fe7f6..8264dc2 (two commits)`. 9651043 and its rules belong in it.

### Tests, run locally at 9651043

With bytecode caches cleared before and after:

- `test_cache_check`: 67 OK;
- `test_clone_check`: 57 OK.

### CI at 9651043

**The cache rig has run at this head:** [run 47274817400](https://github.com/skyzfs/skyzfs/actions/runs/47274817400), attempt 1. It is not 8264dc2's rerun.

- **Both jobs are green.** ubuntu-26.04 and ubuntu-26.04-arm both have worst exit 0, and every course was checked with exit 0. No export was refused as busy.
- **The verdicts are the same on both images, and the same as at 8264dc2:**
  - cput, cpend, cswap and cadv: 18 ok, 1 INFO, 1 CAUGHT each;
  - ckill: 17 ok, 2 INFO, 1 CAUGHT;
  - cnodesc: 6 ok, 1 INFO, 1 CAUGHT;
  - clplain: 11 ok, 1 INFO, 2 CAUGHT;
  - clkill: 55 ok, 1 INFO;
  - clrefuse: 9 ok, 1 INFO.
- **The lines this commit changed read ok on both images.** Each `kill_row_v3` and `end_row_v3`, five courses on each image, reads "is of version 3, token …, and names head …". So does `nodesc_row_v3`. `ctl_row_v2` reads CAUGHT.
- **In the files,** all 22 rows (11 per image: five at the kill, five at the end, one at nodesc) have `row_commit` equal to their head.

**The other runs at 9651043:**

| run | state |
|---|---|
| node B's rig [47274817425](https://github.com/skyzfs/skyzfs/actions/runs/47274817425) | green on both images |
| `ci` [47274817342](https://github.com/skyzfs/skyzfs/actions/runs/47274817342) | green: `shellcheck`, `lint`, `test`, `unit-arm64`, `s3-backends` and `chart-lint` |
| `coverage` [47274817387](https://github.com/skyzfs/skyzfs/actions/runs/47274817387) | green (`Publish badges` skipped, as on any pull request) |
| `e2e` [47274817383](https://github.com/skyzfs/skyzfs/actions/runs/47274817383) | green |

- **The cancellations hold.** The cancelled runs are the agent, publish, daemon, replay, restore and cut-daemon rigs, the kernel probe's image jobs, the cache rig's push run and the `skyzfs-ci` push run. The pull request's own `ci` run covers what the last one runs. This commit changes only `cache_check.py` and its test, which only the cache rig and the unit jobs run.
- **Other reviews.** Another reviewer's [look at this head](https://github.com/skyzfs/skyzfs/pull/220#issuecomment-7402815919) found no new issue. It tried a missing head and a row naming another commit, not a row with `row_commit none` (D1).

---
_Generated by [Claude Code](https://claude.ai/code)_
