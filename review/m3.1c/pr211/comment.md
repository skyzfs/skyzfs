## Review of #211 (M3.1c, the cache-volume rig) at 2cb1a36

Head `2cb1a36` on `skyzfs-testing`. Base: `zfs-topology` at `9a53614`, which is still its tip. The diff (`origin/zfs-topology...2cb1a36`) has 9 files, +1836 −4.

Before I read the description, I formed a view of the product from four sources:

- the M3.1c section of `docs/skyzfs-m3-notes.md`, including the review's vet of the rulings;
- the driver: `check()`, `commit()` and `uploaded()` in `crates/skyzfs-upload/src/driver.rs`, and `descent()` in `check.rs`;
- the store: `crates/skyzfs-local/src/inplace/cache.rs` (fills and read-ahead), `state.rs` (`present_only`, holes) and `inplace.rs`, where the cut state is begun and taken up;
- the daemon: the kill hooks (`bins/skyzfsd/src/kill.rs`) and the channel's `volume` answer (`serve.rs:1226-1236`).

I then read the rig, its tests and the artifacts of three CI jobs.

### Verdict

**One finding blocks the merge: B1.** The fix is a few lines in the check, and the data it needs is already recorded.

What holds:

- **The expected heads are right at all four points**, against the code's order: pending cut recorded and synced, swap, base advanced and synced, release. The table under question 2 has them.
- **Every course came out as expected on three jobs.** That is 15 kill courses and 3 `cnodesc` courses, on Ubuntu 26.04 twice and 26.04-arm once. Every line was `ok`, INFO only where the check says so, and the control `ctl_whole_base` was CAUGHT 15 of 15 times.
- **Local runs.** The new Python and shell tests pass. So do the existing suites, but for one that fails for a reason of this container (below).
- **Plants.** I planted one defect at a time. 33 of 37 plants in the check fail its tests, and 20 of 24 in the recorder do.
- **No existing test was weakened.** The only change to an existing file outside the new rig is in `cut-record.sh`: it adds the course names and sources the new file.

The other findings do not block:

- D1 to D3 are low defects. They are the check claiming more than it judges, one rare input that defeats it, and one exit code.
- S1 to S6 are suggestions.

### The three questions

#### 1. `delta_bound`

**What a whole cut is here.** It is the first cut of a cut state begun anew. On a `cache` volume, `present_only` (`state.rs:946-956`) makes it hold the blocks present when the whole was marked, plus the writes after the mark. It is uploaded as a delta onto the base. Fills go through neither the intent map nor the cut state (`cache.rs:20-28`), so a fill after the mark never enters a cut.

**Too strict? Not in practice.**

- `touched` is not an upper bound on present blocks:
  - A read that misses is widened to aligned read-ahead windows (64 blocks by default, `cache.rs:293-339`).
  - Every absent block in those windows is filled and marked present.
  - In the push run, serve 1 read about 3,410 blocks of the seed's files in 62 windows, so up to 3,968 blocks were filled.
  - So the docstring's "the most a cut of the present blocks can hold" (`cache_check.py:44-48`) is wrong in principle.
- It cannot turn red on legitimate data in this rig:
  - The whole term was never used. Serve 3 uploaded no whole cut in any of the 15 courses: each start took up the cut state, after the kill too.
  - Where it would be used, `written` alone (39k to 59k) is many times the present blocks at any mark (at most about 8,300 to 10,400 in the push run).

**Too loose? Yes, for anything but a gross leak.** The bound counts every instance's writes with repeats, but judges serve 3's uploads only. Across the 15 courses the slack is 4,086 to 11,184 blocks, 10% to 19% of the bound. The volume has 131,072 blocks.

- It catches a cut that counts every block, or every absent one.
- It cannot see a leak of a few thousand blocks.

The slack has two parts:

- **Serves 1 and 2's writes: 5,031 to 7,383 blocks in the push run.** Serve 1 uploaded and let go of its writes before its stop.
- **Repeats within a cut.**

**What it does not see at all** is D1 below:

- the zero-block path, by which an absent block would go up;
- the one whole cut the rig does produce, serve 1's, which is in every course and goes unjudged.

**After a mismatch it says INFO.** That is the case where M3.1c's "every present block, no absent one" rule is in play, and no course makes a mismatch (0 in all 15). That is in the description's "not done" in spirit, but the description names only the whole term.

#### 2. `head_at_kill`, and what the next start believes

| point | on the disk at the kill (base, pending) | head | serve 3's check (`driver.rs:653-670`) | the check expects | CI, 3 jobs: `bases_advanced − uploaded`, `found_committed` |
|---|---|---|---|---|---|
| `put:1` | B2, none | B2 | `Descent::Base`; the cut is uploaded again | head = B2: right | 0, 0 (3 of 3) |
| `pending:1` | B2, the cut | B2 | `Base`, since head = base; the cut is uploaded again | head = B2: right | 0, 0 (3 of 3) |
| `swap:1` | B2, the cut | H, parent B2 | `Pending(H)`: the check advances; the judge finds the cut committed | a child of B2: right | **1**, 1 (3 of 3) |
| `advance:1` | H, none | H | `Base`; the judge finds the cut committed | a child of B2: right | **0**, 1 (3 of 3) |

The expectations match the code. B2 is fixed at serve 2's start: the channel's `volume` answers the base the store opened with (`serve.rs:1230`), not the live base. So a late `cache_volume 2` cannot read a base that serve 2 has since advanced.

What the next start believes is recorded but not judged. That is B1.

#### 3. The handover

**The drain is bounded, but its bound is loose.** `drain` reads the status up to 300 times, each read with a 30 s limit plus 1 s of sleep (`cut-record.sh:586-595`). That is about 300 s when the status answers, but up to about 155 minutes in the worst case, past the job's 120-minute limit.

**Its result is not judged.** `kill-pre-drain.txt` is copied and never read, although the drain's own comment says "One that does not is the check's to judge" (`cut-record.sh:584-585`). In all 15 courses it came to rest in 0 or 1 s, idle with no cut held.

**If serve 1 is not at rest, the course mostly ends in a rig error, not a false verdict.** Serve 2 would take up serve 1's held cuts, and its hook could fire before `cache_volume 2` answers. The check then finds no base in `volume-2.txt` and the course is a rig error, exit 2 (D3).

**One narrow false pass is possible**, if serve 1 were stopped between its swap and its advance:

- `advance:N` also counts the advance a check makes (`kill.rs:26-29`).
- So serve 2's `advance:1` would fire at its own start, on serve 1's commit.
- `head_at_kill` would still pass, because head's parent is the base serve 2 opened with.
- So `cadv` would pass while it shows the check's advance, not the one after a commit.

I did not establish that a SIGTERM can stop the uploader in that window. The drain makes it unlikely, and S2 would close it.

### Findings, most severe first

#### B1 (blocks the merge). `cadv` is judged exactly as `cswap`: it cannot fail on the point it is named for

**What happens.** Both courses get the same lines with the same expectations:

- `head_at_kill`: a child of B2;
- `lineage`, `cut_not_uploaded_twice`, `base_is_head`;
- `bases_advanced ≥ 1`, `delta_*`, `at_rest`, `nodeb_head`.

The only outcome that tells them apart is what serve 3 believed at its start, and the check does not read it:

- At `swap:1`, serve 3 recovers through the pending record: `bases_advanced = uploaded + 1` and `found_committed = 1`.
- At `advance:1`, it opens on the advanced base: `bases_advanced = uploaded` and `found_committed = 1`.

All 15 courses show exactly this split (table above). The check reads `bases_advanced ≥ 1` only (`cache_check.py:284-287`), and never reads `upload_found_committed`.

**A scenario that passes.** Take a daemon that answers the advance after commit H without writing it, which is the "base advances in memory only" behaviour that the vet's blocking finding 2 removed.

1. The `advance:1` hook fires on the answer.
2. Serve 3 opens on B2 with the pending cut still recorded.
3. `descent()` returns `Pending(H)`, the check advances, and the judge finds the cut committed.
4. Every line of `cadv` passes. Only `bases_advanced − uploaded` reads 1 instead of 0.

Certainty: high. I traced it through `check.rs:173-195` and `driver.rs:653-670` and `driver.rs:722-730`.

**Two claims are stronger than any course here can show.** A kill -9 keeps the page cache, so no kill course can show a sync. Serve 4 follows a SIGTERM stop. Yet:

- `base_is_head` says "the base advanced with the last commit and was synced" (`cache_check.py:33-35`);
- the workflow's header says "serve 4 reads the durable base" (`skyzfs-cache-rig.yml:14-15`).

The sync is shown by the power-cut tests that #207 added (`a_power_cut_after_the_advance_…` and the desk tests), not by this rig.

**The fix.**

- **Pin each point from `end-status.txt`:**

  | point | `upload_bases_advanced` | `upload_found_committed` |
  |---|---|---|
  | `put:1`, `pending:1` | `uploaded` | 0 |
  | `swap:1` | `uploaded` + 1 | 1 |
  | `advance:1` | `uploaded` | 1 |
  | `ckill` | INFO | INFO |

  Add a unit test for each pin.
- **Reword the two claims** to "written", and say that the sync is not shown here.

#### D1 (low). `delta_bound` does not check what its docstring says, and skips the whole cut the rig makes

1. **It ignores the zero-block path.**
   - The driver counts blocks of a hole of the image as `zero_blocks`, not in `blocks` (`driver.rs:303-310`, `driver.rs:948`). The status shows it as `upload_zero_blocks`.
   - A cache volume's absent blocks are holes of its sparse image.
   - A whole cut that counted every block, that is with `present_only` off as in the store's mutants, would read absent blocks in hole chunks as `Read::Zero` (`state.rs:135-150`). Those zeros would go up over the base's content, and `upload_blocks` would not move.
   - Certainty: medium. I followed the code; I did not run a daemon so built.
   - `nodeb_head` would likely catch the content where `cend`'s pool uses those blocks. The line meant to say "no absent block uploaded" would not.
   - `upload_zero_blocks` is 0 in all 30 statuses (serve 1 at rest and serve 3 at the end, 15 courses). A pin costs nothing.
2. **It judges serve 3 only.**
   - Serve 1 uploads one whole cut in every course: `uploaded_whole 1` in `kill-pre-drain.txt`, 15 of 15.
   - Its present blocks at the mark are none, since the volume was just created with every block absent.
   - So serve 1's `upload_blocks` must be at most serve 1's own writes, from the pid of `instances.tsv` line 1. It is, in all 15:

     | job | serve 1's `upload_blocks` | serve 1's writes |
     |---|---|---|
     | push | 3,383 to 3,698 | 3,772 to 4,129 |
     | the pull request's 26.04 job | 2,771 to 3,763 | 3,118 to 4,162 |
     | the pull request's arm64 job | 622 to 2,753 | 727 to 3,103 |

   - So the description's "the whole-cut bound is not exercised in the kernel" holds only for serve 3. The rig exercises a whole cut every time and does not judge it.

**Suggested.** Add two lines:

- `delta_bound_serve1`: serve 1's blocks at most its own writes, with `uploaded_whole ≥ 1`;
- `upload_zero_blocks == 0` for serves 1 and 3.

Correct the docstring on `touched`: it leaves out the read-ahead.

#### D2 (low). One torn request-log line defeats `delta_bound` and can exhaust the check's memory

`_committed` (`cache_check.py:197-213`) takes any line with `commit` in its third column. The rig knows that a kill -9 can cut a request-log line at a page boundary: the next instance's start line is then appended to it (`cut_daemon_check.py`'s `torn_line`).

Here is a cut commit line followed by serve 3's start line:

```
553839323300\t15645\tcommit\t7\twrite\t0\t553861056026\t15894\tstart\t0\t-\t-\t-\t64
```

It parses as a write of 553,861,056,026 sectors:

- `applied_write_blocks` returns 69,232,632,004, so `delta_bound` can no longer fail;
- `touched_blocks` builds a set of 6.9×10¹⁰ integers. In my container it was killed for lack of memory.

Certainty: high for the parse, which I ran. Low likelihood: it takes the kill to stop the write of a short commit line at a page boundary.

**Suggested.** Use the `DEV_BYTES` argument that `main` already receives but ignores. Refuse any request whose range leaves the volume as the rig's error, or reuse `cut_daemon_check`'s parser.

#### D3 (low). Exit codes in two rare paths

- **`cnodesc` with no head in `moved.txt`** reads `nodesc_moved` ERROR and `nodesc_no_commit` FAILED, so exit 1 (`cache_check.py:379-394`). That is a verdict against the daemon for node B's own failure, and the unit test pins this pair (`test_cache_check.py:257-258`). `nodesc_no_commit` should be ERROR when there is no head.
- **A failed `cache_volume 2 soft`** raises `RigError` in `main` (`cache_check.py:460`). The whole course becomes one `rig_error`, which loses every other line, `nodeb_head` included. The recorder's comment (`cache-record.sh:103-108`) says the check "reads no base there and says so". Better: `head_at_kill` ERROR, and the rest judged.
- **Nit.** The recorder's header lists `kill-status.txt` (`cache-record.sh:48`), which nothing writes.

#### S1. Pin the hook's own line

`killed_at_point` trusts `kill.tsv`'s `hook`, which the recorder writes for any end of serve 2 at a hook point (`cache-record.sh:216`). `serve-2.log` names the point it reached:

| point | the line in `serve-2.log` |
|---|---|
| `put:1` | "after segment PUT 1" |
| `pending:1` | "after pending record 1" |
| `swap:1` | "after the swap of commit 1" |
| `advance:1` | "after base advance 1 (to H)" |

At `advance:1`, H equals the head at the kill in all three jobs.

Matching the line per point, and H against the head, would catch:

- a hook that fires at the wrong point;
- a SIGKILL from elsewhere (an OOM kill, say);
- the narrow handover case under question 3.

#### S2. Judge the drain before serve 1's stop

`kill-pre-drain.txt` should be `upload_state idle` and `cuts_held 0`, with `seconds` under the bound. Otherwise report the rig's ERROR "handover not at rest". The courses' premises rest on it (question 3), and the drain's comment says the check judges it.

#### S3. `cnodesc` does not tell exact descent from the withdrawn walk

Node B's `move-head` commits a `Flush` onto C's head, and the row stays on C's commit (`cache-record.sh:290`). So head is not the row's commit, and the withdrawn rule refuses it as well: "head is the row's commit … and walking the parents reaches the base". The course passes either way.

The vet's blocking finding 1 is the case where the row does name head. To make the course tell the rules apart:

1. After the `move-head`, run `set-row STATE:NUMBER:GROUP` with a cut identity that is not C's. That form names the commit head holds when node B reads it.
2. Do this while C is at rest and its writer is stopped, as now.

The walk would then descend, and exact descent would stop.

#### S4. Path filters and the cancelled rigs

`cut-record.sh` now sources `cache-record.sh` for every course of every rig that runs it. That top level is more than "two settings": it also holds the course check that can `exit 64`.

**The cache rig's filter misses four files it depends on:**

- `agent-record.sh`, `restore-record.sh` and `bound-record.sh`, which `cut-record.sh` sources;
- `cut_ref.py` and `replay_check.py`, which `nodeb_check.py` imports.

Its filter does cover every workspace crate the two binaries build from. I checked it against `cargo tree -e normal` for `skyzfsd` (with `test-hooks`) and `skyzfs-nodeb`: `skyzfs-upload`, `skyzfs-local`, `skyzfs-fetch`, `skyzfsd` and the rest are all there.

**The other rigs miss the new file.** The cut rig, cut-daemon and node B rigs filter on `tests/kernel/cut*`, and the agent, restore and publish rigs list their files. None names `cache-record.sh`, so a later change to it alone starts none of them. The same gap already exists for `bound-record.sh`. Either add the file to their filters, or source it only when a cache course is named.

**Most rigs did not run on this head.** On this pull request the author cancelled the cut rig, cut-daemon, agent, publish, restore, replay, daemon rig and kernel-probe runs. What ran on the shared paths:

- the node B rig (`cut-record.sh` without uploads, 2 images);
- the cache rig (with uploads);
- the 18 shell record tests, locally.

That makes a break unlikely. The description's "I cancel those it cannot affect" should say "judged unlikely to affect", since all of them source the changed file.

#### S5. Gaps in the unit tests (from the plants)

- **`main()` has no test.** A course verdict made INFO, a rig error made INFO, and `nodeb_head` always `ok` all pass the tests. `test_publish_check_main.py` is a model: run `main` on a directory of files with node B stubbed.
- **`compare_sums` ignoring extra files** passes.
- **In the recorder:**
  - The fake `cache_volume` drops its argument, so `cache_volume 2 soft` made hard passes.
  - `cache_log` has no test.
  - `cnodesc`'s early break at `no_descent` has no test.
  - `kill.tsv`'s status column written as a constant 137 passes, because no fake serve 2 ends otherwise.

#### S6 (optional). A tighter count

Count only serve 2's and serve 3's writes, by pid from `instances.tsv`; that removes 5k to 7k of the slack. Count distinct blocks per interval between flushes; that removes most of the rest.

The exact form needs per-cut block lists: every block of a delta cut was written on C, and every block of a whole or mismatch cut was written or lies in a read's read-ahead window. That needs the watcher on C, or a node B command that lists a commit's blocks.

### How I checked

#### Locally

- `python3 tests/kernel/test_cache_check.py`: 26 tests OK.
- `bash tests/kernel/test_cache_record.sh`: 32 OK, "all passed".
- **Every `tests/kernel/test_*.py` and `tests/bench/test_*.py`: 34 suites, 33 OK.**
  - `test_restore_check.py` fails one test, because of a pool mount left over in this shared container from earlier in the day.
  - It passes with an empty `/alt` (`unshare -m` with a tmpfs), so the cause is the container, not this pull request.
- **Every `tests/kernel/test_*.sh`: 18 of 18 "all passed"**, including `test_cut_record.sh`, `test_agent_record.sh`, `test_bound_record.sh` and `test_restore_record.sh`.
- **`shellcheck` 0.11.0 on `git ls-files '*.sh'`: clean.** The container's own 0.9.0 is too old to judge by.
- **`py_compile` of both new Python files: clean.**
- **`cargo test -p skyzfs-nodeb`: not run here.** The `test` and `unit-arm64` jobs of `skyzfs-ci` run 47171680504 on this head passed.

#### Plants: one at a time, with `tests/kernel/__pycache__` removed after each write and each restore

`cache_check.py`, 37 plants: 33 caught.

| plant | caught by |
|---|---|
| `delta_bound`: the whole term dropped, always ok, always INFO, `touched` once and not per whole cut | the course tests |
| `head_at_kill` before a commit: always ok | `test_head_at_kill_before_a_commit_is_the_base` |
| `head_at_kill` after a commit: the parent not checked, or head = base accepted | `…_after_a_commit_is_one_onto_the_base` |
| `ckill` judged as an after-commit point | `test_each_point_as_it_should_go_passes` |
| `killed_at_point`: how, or the status, not checked | `test_killed_at_point` |
| `lineage`: the kill's head, or the log's exit status, not checked | `test_lineage` |
| `cut_not_uploaded_twice`: the after-commit check gone, falling groups allowed, equal groups after the kill allowed | `test_cut_not_uploaded_twice` |
| `base_is_head` always ok; `bases_advanced` 0 passes; `delta_only` rule not checked or `None` whole accepted; each of the four `at_rest` conditions dropped | `test_base_is_head`, `test_status_lines` |
| the `nodesc_state` eviction check gone; `nodesc_no_commit` head not compared; `nodesc_moved` with no head made ok | `test_failures` |
| the control: CAUGHT at the snapshot whatever the import and copies did, or a pass made CAUGHT | `test_caught_only_at_the_snapshot…` |
| the exit: ERROR made 1 or 0 | `test_exit` |
| `create_base` without rig-base | `test_create_base` |
| `written` counting reads; `touched` counting writes only; `recv` lines counted | the reader tests |
| **missed:** a course verdict made INFO in `main`, a rig error made INFO in `main`, `nodeb_head` always ok, extra files ignored by `compare_sums` | (S5) |

`cache-record.sh`, 24 plants: 20 caught.

| plant | caught by |
|---|---|
| no drain; the writer not ended before the drain; the drain without "no cut held" | the kill-step tests (the order of the steps) |
| the hook's end recorded as `rig`; no verdict when the hook never fires; the 300 s wait loop gone | the kill-step tests |
| `cache_judged` always 1; a stop failure made the rig's error | `cache_judged`, `cache_stop` |
| serve 4 started before serve 3's stop; `end-status.txt` not taken from the drain | the end's tests |
| `cnodesc` unguarded; `cnodesc`'s 20 s cut to 1 | the `cnodesc` tests |
| the seed's request log not moved apart | the seed's test |
| the writer started before serve 2's base is read; the kill's row taken after serve 3's start; serve 3 started with the hook | the kill-step tests |
| `ckill` not waiting for serve 2's upload | the `ckill` tests |
| the points of `cswap` and `cadv` swapped; a failure of `cache_volume` hidden; a cache course allowed without the uploads | the points, `cache_volume`, 64 |
| **missed:** serve 2's base read made hard; `cache_log` taking any exit status; `cnodesc`'s break at `no_descent` gone; `kill.tsv`'s status a constant 137 | (S5) |

#### CI on 2cb1a36

I read the tables, not the colour. The pull request has no review comments yet, from Codex or anyone.

| run | jobs | result |
|---|---|---|
| 47171680492 (push) | the unit job; cache volume, 26.04 | success. 6 of 6 courses exit 0; `ctl_whole_base` CAUGHT 5 of 5 |
| 47176418547 (pull request) | the unit job; cache volume, 26.04; cache volume, 26.04-arm | success. 6 of 6 courses exit 0 on each image; CAUGHT 5 of 5 on each |
| 47176418522 (node B rig) | the unit job; 26.04; 26.04-arm | success. `life` and `slog` exit 0 on both |
| 47171680504 (`skyzfs-ci`, push) | gate, lint, test, unit-arm64 | success |
| 47176418397 (`ci`) | shellcheck, lint, chart-lint, s3-backends, unit-arm64, test | success |
| 47176418394 (`e2e`), 47176418646 (`coverage`) | `e2e-tier-a`; `coverage` | `e2e-tier-a` success; `coverage` was still running when I wrote this |
| cut rig, cut-daemon, agent, publish, restore, replay, daemon rig, kernel probe | all | cancelled by the author within a minute of the start (S4) |

Serve 3's figures in the 15 kill courses (`uploaded`, whole, blocks against the bound):

| job | cput | cpend | cswap | cadv | ckill |
|---|---|---|---|---|---|
| push 26.04 | 62, 0, 47313 ≤ 55584 | 65, 0, 47273 ≤ 55841 | 64, 0, 48080 ≤ 57086 | 63, 0, 48314 ≤ 57527 | 62, 0, 47718 ≤ 58902 |
| pull request 26.04 | 61, 0, 43269 ≤ 50832 | 66, 0, 42290 ≤ 49817 | 65, 0, 43410 ≤ 51720 | 62, 0, 44043 ≤ 52668 | 67, 0, 41452 ≤ 50398 |
| pull request 26.04-arm | 41, 0, 34658 ≤ 38831 | 40, 0, 35518 ≤ 39604 | 41, 0, 32735 ≤ 36929 | 40, 0, 36716 ≤ 43661 | 41, 0, 33380 ≤ 38840 |

More figures from the same 15 courses:

- **Mismatches:** 0 in all.
- **`upload_zero_blocks`:** 0 in all 30 statuses.
- **The drain before serve 1's stop:** 0 or 1 s, idle, no cut held.
- **Serve 2's log:** the hook's line at the course's point, in all 12 hook courses.
- **`cnodesc`:** `no_descent`, eviction stopped, and head on node B's commit 20 s later, on all three jobs.

**For the lead.** `CLAUDE.md`'s "Easy to miss" has no entry for this rig yet. That file is yours.

---
_Generated by [Claude Code](https://claude.ai/code)_
