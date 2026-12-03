## Next look at #211 (M3.1c, the cache-volume rig) at 25c2c4b

Head `25c2c4b` on `skyzfs-testing`, base `zfs-topology` at `9a53614`. The base's tip has moved to `5308098` (#212), which adds two lines to `docs/skyzfs-m3-notes.md` and nothing else, so the merge is the same code. I read the delta from `2cb1a36` before the answer, then the answer.

**Verdict: nothing in the code blocks.** One CI job is red for a reason outside this pull request: the agent rig's part bd ended with the rig's own error (a premise of the bound course not met). It needs a rerun before this can be called ready to merge. B1 is fixed: `start_found` tells `cadv` from `cswap`, and a daemon that answers the advance without writing it now fails `cadv`. I planted that on the unit facts and on this run's own recorded files. The two claims now say "written". `cnodesc` now separates the withdrawn walk from exact descent. D1 to D3 and S1 to S5 are fixed. I accept the decline of S6's exact form. Below are seven non-blocking points, most severe first. Three of them are test gaps that plants found.

### Findings (none blocks)

**N1. A FAILED line still outranks `handover`'s ERROR, though the check says the kill's expectations rest on the handover.**
- Where: `cache_check.py:438-444` (`judge_handover`), `:137-138` (`Report.rc`, FAILED before ERROR) and `:630`.
- Scenario. Serve 1 does not come to rest within the drain. Serve 2 then starts with serve 1's cuts still to upload. If serve 1's SIGTERM fell between a swap and its advance, serve 2's own start makes the advance, and the hook counts it as `advance:1` (`bins/skyzfsd/src/kill.rs:26-29`: every advance counts, the start's too). So the kill does not land where the course believes.
- In the cases I traced, the lines that rest on the handover come out ERROR (`head_at_kill`, through the soft base) or still hold, so I could not build a false FAILED. Certainty that one exists is low.
- But the rule as written does let one through. A course with `handover` ERROR and `start_found` FAILED exits 1. I made that happen by stacking two plants on this run's `cswap` files.
- A question to settle in the code or the description:
  - Should a serve 1 that does not come to rest in about 300 s with no writer be the rig's error at all? Uploads go to a local MinIO, and the drain took 0 s in all ten courses, so the daemon is the likelier cause.
  - If it stays the rig's, the course should exit 2, or the lines that rest on it should read INFO.

**N2. `handover`'s `secs < 300` is not the drain's bound.**
- Where: `cache_check.py:441`, against `drain` in `cut-record.sh:586-594`.
- The drain allows 300 iterations, and each takes at least 1 s of sleep plus a status call of up to 30 s.
- So a serve 1 that comes to rest at iteration 280 after 305 s reads as "not at rest": a false rig error. The opposite error cannot happen.
- Judging on `upload_state idle` and `cuts_held 0` alone would match what the drain waited for. The docstring's "within the drain's 300 s" would then go. This is a nit; it cannot turn into a verdict.

**N3. Two readers are not pinned by any test (plants survive).**
- **Plant D1e, `kill_facts` (`cache_check.py:596`).** Computing `written_1` over every instance, not `first_instance`'s pid, passes all 44 tests. The reason: `Main`'s request log has one pid (9), so `written_1 == written` there.
  - A second pid's writes in `Main.setUp`'s `requests.tsv` would pin the wiring. So would an assertion on `delta_bound_serve1`.
  - The reader `applied_write_blocks(pid=...)` is pinned (`test_writes_of_one_instance`); this wiring is what is not.
- **Plant S3b, `nodesc_facts` (`:601-614`).** Making it set `row_commit = moved` instead of reading `rowset.txt` also passes. `NoDescent` calls `judge_nodesc` on facts, and no test runs `main()` on a `cnodesc` directory.
  - The CI files show the reader is right today: `rowset.txt` names the moved head on both images.
  - S3's guard on the check side rests on this one reader.

**N4. The D2 regression is caught only by the OOM killer.**
- Plant D2a removes the range check in `_committed` (`:243`). Plant D2b checks only `lo`.
- Under either one, `test_cache_check.py` is killed for memory (exit -9) in `test_a_torn_line_past_the_volume_is_the_rigs` / `Main.test_a_torn_request_log_is_the_rigs`. `touched_blocks` makes a set of 69 billion blocks.
- Here the kernel killed the test for memory. On a runner the same regression would show as a killed job, not as a failed test.
- A cheap guard: call `_committed` alone in those tests before anything counts blocks, or have `touched_blocks` refuse a range past `dev_bytes` before it builds its set. The fix itself is correct.

**N5. The cache rig's path filter misses `tests/kernel/logwrites.py`.**
- The import chain: `cut_check.py:82` imports `logwrites` at module level, `nodeb_check.py` imports `cut_check`, and the check imports `nodeb_check` for node B (`:633`).
- A change to `logwrites.py` alone can break the cache rig's node B step without the rig running.
- This is what remains of S4. The rest of S4 is right: every file `cut-record.sh` sources, and every module `nodeb_check.py` imports, is now listed.

**N6. Two lines are judged less than they could be.**
- **`delta_bound_serve1` reads INFO when serve 1 made no whole cut (`:430`).** The bound (serve 1's uploads are at most its own writes) holds for delta cuts as well, since fills enter no cut (`docs/skyzfs-m3-notes.md:494`, "Fills do not go through `write()`"). The line could always be judged. Serve 1 made one whole cut in all 10 courses here, as in the 15 before.
- **`start_found` is INFO in `ckill` (`:400`).** A correct daemon should only show one of (0,0), (1,1) or (0,1) there, by the same derivation as below; (1,0), a found of 2 or a negative difference should not happen. Accepting that set would judge `ckill` too. On this run arm `ckill` showed (0,1), the rig's kill between an advance and its release, and amd showed (0,0).

**N7. Wording (nits).**
- **The description.**
  - It says "`handover`: the seed's hand-over at rest". It is serve 1 of the cache volume, not the seed.
  - It says "serve 1's delta held to the blocks it was written". Serve 1's first cut is whole, and the bound is on its uploads.
- **`delta_bound`'s first sentence** in the docstring (`:68`) and the description still says "no absent block was uploaded". The text then says, rightly, that the line catches only a gross leak, so the first sentence should say the same.
- **`judge_nodesc` still judges `nodesc_state` when there is no moved head (`:502-532`).** It would read FAILED next to two ERRORs. This is practically unreachable, since the guarded `move-head` exits 0 only after printing its head.

### S6: accept the decline

The exact bound needs to know which blocks each cut held, and the request log does not say where one cut ends. That is the watcher or a node B command, larger than this pull request.

The cheap part is now possible, because the pid machinery exists. Serve 1 is at rest before its stop, so serve 3 never uploads serve 1's writes again. They can therefore come out of serve 3's bound: `written - written_1`, plus the whole-cut term. On this run that takes the slack:

| course | amd: slack now | amd: without serve 1 | arm: slack now | arm: without serve 1 |
|---|---|---|---|---|
| cput | 4,978 (9.9%) | 4,245 (8.6%) | 3,960 (10.4%) | 3,236 (8.7%) |
| cpend | 8,130 (15.8%) | 3,968 (8.4%) | 6,069 (14.7%) | 3,305 (8.6%) |
| cswap | 9,591 (16.2%) | 5,183 (9.5%) | 4,275 (11.1%) | 3,551 (9.4%) |
| cadv | 9,894 (17.2%) | 5,015 (9.5%) | 6,342 (15.6%) | 3,572 (9.4%) |
| ckill | 11,031 (18.4%) | 6,926 (12.4%) | 5,667 (14.4%) | 4,934 (12.8%) |

That is optional. What is left after it is repeats within one cut's interval, which only per-cut lists remove. The description's "not done" already says the bound is loose.

### What I checked

**B1, `start_found`.**
- I derived the table myself from `check.rs:173-195` (`descent`) and from `driver.rs`:
  - `:653-670`: the start's descent; `Pending` advances and counts `bases_advanced` at `:662`.
  - `:693` and `:724-728`: `found_committed` counts that alone, with neither `uploaded` nor `bases_advanced`.
  - `:903`, `:912`, `:946-957`: the pending record, then the swap, then `uploaded` and `bases_advanced` together on each upload whose commit descends.

| point | serve 3's start | advanced less uploaded | found |
|---|---|---|---|
| put:1 | head is the base (no pending record); the cut goes up again | 0 | 0 |
| pending:1 | head is the base (`head == base` comes before the pending record); goes up again | 0 | 0 |
| swap:1 | `Pending(head)`: the start's own advance, then the row names the cut | 1 | 1 |
| advance:1 | the base on disk is head; the row names the cut | 0 | 1 |

- It equals `START_FOUND` (`cache_check.py:393`).
- **The advance a check makes at the start** is counted by the hook as well (`advance:N`). With serve 1 at rest, serve 2's start finds head equal to its base and makes none, so `advance:1` is serve 2's own first commit. On both images `cadv` pins that twice: `head_at_kill` (a commit whose parent is serve 2's base) and the hook's line naming that same head.
- **CI at 25c2c4b:**
  - every pair as in the table: amd 0/0, 0/0, 1/1, 0/1; arm 0/0, 0/0, 1/1, 0/1;
  - `ckill` INFO: amd (0,0), arm (0,1).
  - All 15 courses at 2cb1a36 fit the same table.
- **Planted on this run's recorded files**, with the check from the head and node B stubbed:
  - `cadv` with `upload_bases_advanced` one higher (the daemon that answers the advance without writing it): `start_found` FAILED, "the advance was not written: the start recovered through the pending record", exit 1, on both images;
  - `cswap` with one lower: FAILED, exit 1.
- Unit plants: B1a to B1e below.

**The claims.** `base_is_head`, the docstring, the recorder's step 5, the workflow's header and the description now say "written", and leave the sync to #207's power-cut tests. Where "synced" remains, it is the hook's own log text (`HOOK_LINES`) or a description of the hook's point (the daemon syncs, then the hook fires), and both are right. I found no other claim of a sync or of durability.

**`cnodesc` separates the withdrawn walk from exact descent.**
- On both images, `rowset.txt` and `row-after.txt` show the row as `5a5a…5a:1:<g+1000>`. Its commit is node B's commit, which is head. In `log-after.txt`, that commit's parent is C's last commit, which was C's base (C was idle with nothing held before node B acted).
- Node B's commit is `CommitKind::Flush` on the same volume id (`bins/skyzfs-nodeb/src/main.rs:875-883`), at epoch 0.
- **What the withdrawn walk would do.** Every premise of the walk holds: head is the row's commit, and its parents reach the base through `Flush` commits of this volume's id; the epoch is not used. So the walk would descend. `judge` would then find a row of another cut (`NotTheBase`, `check.rs:132`), abandon the cuts, and commit a whole cut onto node B's head. That fails both `nodesc_state` and `nodesc_no_commit`.
- **What exact descent does.** It finds head not the base and no pending cut named, so `None`. CI shows exactly that on both images: `no_descent`, eviction stopped, head 20 s on node B's commit.
- **No build with the walk exists to dispatch as a negative control.** `descent` has been exact since it was first written (8c14c16). So this rests on the artifacts meeting the walk's premises, which they do.
- Plants:
  - recorder R1 to R5, R13 to R16, and check S3a are caught;
  - S3b survives (N3);
  - planted on this run's files, a `rowset.txt` that names C's own commit makes `nodesc_moved` ERROR, exit 2, on both images.

**The handover's bound.**
- **Normal case.** The drain makes 300 status calls with a 1 s sleep between them, about 300 to 330 s when status answers.
- **Worst case.** A status that hangs to its 30 s timeout every time makes about 9,300 s. That is past the job's `timeout-minutes: 120`, so the job is cancelled with no table: a rig's failure, never a verdict.
- **What the drain had to do.** It waits for serve 1's held cuts to go up to a local MinIO after the writer stops. It took 0 s in all 10 courses here, both images, arm included; at 2cb1a36 it took 0 to 1 s in 15. So 300 s is ample.
- **When it does not come to rest:** `handover` is ERROR and the rest is still judged. That gives exit 2 unless another line FAILs (N1).

**D1 to D3, S1 to S5.** All fixed as the answer says.
- Planted on this run's files:
  - serve 1's `upload_zero_blocks` set to 131,072: `zero_blocks` FAILED;
  - serve 1's `upload_blocks` set to 131,072: `delta_bound_serve1` FAILED, against 4,162 and 2,764 applied writes;
  - the answer's torn line appended to `ckill`'s request log: `rig_error` ERROR "a write commit of 283576860685312 bytes at 0, past the volume's 536870912", exit 2, at once and without the memory blow-up;
  - `volume-2.txt` removed from `cadv`: only `head_at_kill` ERROR, exit 2, with `nodeb_head` and the rest judged;
  - `cuts_held 1` in `cswap`'s `kill-pre-drain.txt`: `handover` ERROR, exit 2.
- The six recorder plants the description names correspond to R3, R4, R6, R7, R8 and R9 below, and are caught.

### Plants

One plant at a time on a copy of the five files, with the bytecode cache removed before and after each.

| plant | where | result |
|---|---|---|
| B1a `START_FOUND['advance:1'] = (1, 1)` | check | caught (`test_start_found_tells_each_point`, `test_each_point_as_it_should_go_passes`) |
| B1b `start_found` always ok | check | caught |
| B1c a missing figure INFO | check | caught |
| B1d `found` ignored | check | caught |
| B1e advanced-less-uploaded ignored | check | caught |
| D1a `zero_blocks` never FAILED | check | caught |
| D1b `zero_blocks` serve 3 only | check | caught |
| D1c serve 1's bound always ok | check | caught |
| D1d serve 1's bound on every instance's writes | check | caught |
| D1e `written_1` computed over every instance | check | **survives** (N3) |
| D1f `first_instance` takes the last line | check | caught (`Main`) |
| D1g `applied_write_blocks` ignores the pid | check | caught |
| D1h serve 1 with no whole cut judged | check | caught (the INFO is pinned) |
| D2a no range check in `_committed` | check | caught by the OOM killer only (N4) |
| D2b range check on `lo` only | check | caught by the OOM killer only (N4) |
| D2c `DEV_BYTES` not validated | check | survives, equivalent: `int()` raises and the same `rig_error` is written |
| D3a `nodesc_no_commit` FAILED with no head | check | caught |
| D3b `vol2_said` ignored | check | caught |
| D3c no base from serve 2 FAILED | check | caught |
| D3d `soft_volume` lets the error through | check | caught |
| S1a hook's line not required | check | caught |
| S1b advance's commit not compared | check | caught |
| S1c `pending:1`'s pattern loosened to `after ` | check | caught |
| S2a `handover` always ok | check | caught |
| S2b `cuts_held` ignored | check | caught |
| S2c seconds ignored | check | caught |
| S2d `handover` not put | check | caught |
| S3a `nodesc_moved` without the row's commit | check | caught |
| S3b `rowset.txt` not read (`row_commit = moved`) | check | **survives** (N3) |
| M1 a course verdict INFO | check | caught |
| M2 a rig error INFO | check | caught |
| M3 `nodeb_head` always ok | check | caught |
| M4 ERROR outranks FAILED in the exit | check | caught |
| M5 `compare_sums` ignores extra files | check | caught |
| M6 no course-name check | check | survives, equivalent: `COURSES[name]` raises and the same `rig_error` is written |
| M7 control CAUGHT at any failure | check | caught |
| R1 the `set-row` step removed | recorder | caught |
| R2 `set-row` with C's own state | recorder | caught |
| R3 `set-row` unguarded | recorder | caught |
| R4 a moved row ignored | recorder | caught |
| R5 `set-row` with the row's old group | recorder | caught |
| R6 serve 2's base read not soft | recorder | caught |
| R7 `cache_log` takes any exit | recorder | caught |
| R8 no break at `no_descent` | recorder | caught |
| R9 `kill.tsv`'s status a constant 137 | recorder | caught |
| R10 the drain without `cuts_held 0` | recorder | caught |
| R11 `kill-pre-drain.txt` not kept in `c/` | recorder | survives; loud in the rig (`text(..., must=True)`: a rig error in every kill course) |
| R12 `serve-2.log` not kept in `c/` | recorder | survives; loud in the rig, as R11 |
| R13 `rowset.txt` not kept | recorder | caught |
| R14 `move-head` unguarded | recorder | caught |
| R15 five moves not an error | recorder | caught |
| R16 the foreign state made `aaaa` | recorder | caught |

Totals: check 36 plants, 32 caught (2 of them only by the OOM killer), 2 survivors that are gaps and 2 that are equivalent. Recorder 16 plants, 14 caught, and 2 survivors that the rig would make loud.

### Local runs at 25c2c4b

- **Python.** All 34 suites under `tests/kernel` and `tests/bench` pass, and `test_cache_check.py` runs 44 tests. `test_restore_check.py` needs a tmpfs on `/alt` in this container, because an earlier run left mounts there. That is the container, not this change.
- **Shell.** All 18 `tests/kernel/test_*.sh` scripts pass. `test_cache_record.sh` passes in 7 s.
- **Lint.** ShellCheck 0.11.0 on every tracked `*.sh` is clean, and `py_compile` of the check and its tests passes.
- **Re-judge.** I re-ran the check from the head on this run's artifacts with node B stubbed. All 12 courses give exit 0, the same as CI apart from node B's lines.

### CI at 25c2c4b (tables, not colour)

| run | jobs | state at the time of writing | what the table says |
|---|---|---|---|
| cache rig 47184130795 | 26.04, 26.04-arm, logic | done, success | 6 courses each, all checked with exit 0, worst exit 0; details below |
| cut-daemon 47184130702 | 26.04, 26.04-arm, 26.04-upload, logic | done, success | 15, 15 and 8 courses recorded; worst exit 0 in each |
| node B rig 47184130264 | 26.04, 26.04-arm, logic | done, success | life and slog, every control CAUGHT at its stage; worst exit 0 in each |
| restore rig 47184130521 | 26.04, 26.04-arm, logic | done, success | worst exit 0 in each |
| publish rig 47184130324 | 26.04, logic | done, success | 11 courses; worst exit 0 |
| ci 47184130837 | lint, test, unit-arm64, shellcheck, s3-backends, chart-lint | done, success | |
| coverage 47184130413, e2e 47184130274 | | done, success | |
| cut rig 47184130680 | 26.04, 26.04-arm, 24.04, 24.04-arm, reference | done, success | 10 courses on each image; worst exit 0 on each |
| agent rig 47184130842 | ten parts on 26.04 | done, **failure** | nine parts with worst exit 0; part bd (`aboundd`) worst exit 2, the rig's own error (below) |
| kernel probe 47184130727, replay 47184130899, daemon rig 47184130211 | | cancelled by the author | see below |


The cache rig's two jobs ran six courses each. Every course was recorded in 2 sessions and checked with exit 0, and the worst exit was 0. In the five kill courses on each image, every judged line reads ok:
- `handover` was 0 s with 0 held;
- `killed_at_point` read the hook's own line;
- `start_found` gave the pairs above;
- `zero_blocks` was 0 for serve 1 and serve 3;
- `delta_bound_serve1` gave 622 to 4,343 blocks uploaded against 724 to 4,879 applied writes;
- `delta_bound` gave 33,678 to 49,458 blocks uploaded against bounds of 37,979 to 60,069;
- the control was CAUGHT in all 10.

**The agent rig's part bd is red, and it is the rig's error, not a verdict on this pull request.**
- What the table says. `aboundd` reads `premise_one_group` ERROR ("cut 18 names 10830 blocks, fewer than A's 106496: A went in more than one group") and `premise_abandoned` ERROR (no cut abandoned before the thaw). The worst exit is 2.
- `pin_first_after` reads FAILED, but it rests on those two premises, and the course's exit says the rig.
- In the last three green runs of the same part (47174679144, 47159904814, 47131845177), the cut after the freeze was cut 19, with 107,670 to 107,674 blocks against A's 106,496. Here a cut was taken inside A's write.
- Why this pull request did not cause it:
  - its only change to `cut-record.sh` is `CACHE_NAMED` and sourcing `cache-record.sh`;
  - `cache-record.sh` defines no function or variable that `cut-record.sh`, `bound-record.sh`, `agent-record.sh` or `restore-record.sh` defines;
  - its top-level code acts only on the cache courses;
  - the daemon the rig built is the base's.
- It needs a rerun of part bd before "ready to merge": CI is not green on the head until then.

The cancelled rigs are rightly cancelled. The kernel probe, the replay rig and the daemon rig start on `tests/kernel/**`. But none of their workflows or the scripts they run sources `cut-record.sh` or `cache-record.sh`, imports `cache_check.py`, or builds or calls `skyzfs-nodeb`. I read the three workflows' steps and every script they name, and grepped them.

---
_Generated by [Claude Code](https://claude.ai/code)_
