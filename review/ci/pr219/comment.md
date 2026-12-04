## Review of #219 at 4187dc1bd4ed54d07e08abe6e0692a072caa8514

**Verdict: one finding blocks the merge (B1).** clkill kills a clone at each of eight steps, but nothing it judges differs from one step to the next. A daemon whose eight kills all land before anything is written still gets 36 ok. So does a daemon that throws away the volume a kill left behind and makes a new one. The fix uses data the course already records, plus one line in the recorder.

There are four defects that do not block on their own:
- **D1.** A clone that fails is reported as the rig's own error (exit 2), not as a verdict.
- **D2.** If the rig cannot parse `skyzfsd help`, a pull request goes green with WAITING lines and no clone run.
- **D3.** The description's reason for not having a course for N9 is wrong, and N8/N9 have no owner.
- **D4.** #218 merges with no textual conflict, but the merge breaks `test_cache_check.py`. The fix is one line.

**The answers to #211's review (N1–N7, the cheap part of S6) are all settled.** I planted every answer, and the tests catch each plant (table below).

**This head's own cache rig run (47249607424) is green on both images, and the job logs say the same.** Every course gives exit 0. clplain: 11 ok and 2 CAUGHT. clkill: 36 ok and 9 INFO. clrefuse: 9 ok. The six cache courses: no FAILED or ERROR.

**How I formed this view.**
- The base is `zfs-topology` at 691761a, which is #210's merge 05ea91a plus one commit that changes only the docs. The diff `05ea91a...4187dc1` touches 12 files: `tests/kernel/`, two workflow lines in `ci.yml`/`skyzfs-ci.yml`, the cache rig workflow, and node B's `main.rs`. It changes no daemon code.
- Before I read the description, I read #210's `clone_with`, `left_here` and `make_clone` (`bins/skyzfsd/src/commands.rs`) and the kill hooks (`bins/skyzfsd/src/clone/kill.rs`), and wrote down what each `--kill-at` step must leave behind (table under B1). I then checked that table against the artifacts of dispatch 47243415436 (amd64) and this head's job logs. They agree on every step.
- I ran every suite locally, ran shellcheck 0.11.0, made 56 Python plants and 9 shell plants (one at a time, restored after each, bytecode cleared), and re-judged two planted copies of a real clkill artifact with this head's `clone_check.py`.

---

### Findings

#### B1 (blocking). clkill cannot fail on what its eight steps are named for

- **Where:** `tests/kernel/clone_check.py:388-403`. `said_STEP` is INFO at `:396-400`. In `tests/kernel/clone-record.sh:326-331`, node B's facts are taken only after the re-run. The kill's own directory listing and record are copied (`clone-STEP-kill.dir`, `record-STEP-kill.txt`), but the check never reads them.
- **What each kill leaves, and what the re-run must say.** I derived this from #210's code. The DIR column matches the amd64 artifact of 47243415436, and the last column matches that artifact and both job logs of this head. The bucket column rests on the code alone, because the course does not record the bucket after a kill (item 4 of the fix):

  | step | bucket after the kill | DIR after the kill | the re-run says |
  |---|---|---|---|
  | pin | the pin `clone:V` only | absent | made |
  | superblock | pin, superblock | absent | made |
  | clone-base | pin, superblock, clone base | absent | made |
  | commit | as clone-base, plus a commit object that no head names (left as an orphan; the re-run commits anew) | absent | made |
  | head | all, the head with one commit | absent | found as a clone left it |
  | manifest | all | absent (`--manifest-out` written) | found |
  | record | all | `clone` only | found |
  | volume | all | `clone home.img lock present.map volume`, no `remote` | found, ", its volume on this node found as the same command left it" |

- **What is judged per step today:**
  - `kill_` checks exit 137 and the daemon's own hook line.
  - `rerun_` checks exit 0.
  - `shape_` checks that the result looks like a clean clone.
  - `reads_` checks ct's files.

  All four expect the same thing at every step. The only lines that tell the steps apart are `said_`, and those are INFO. Where the kill landed rests only on the daemon's own line. No independent reading shows it.
- **Failing scenarios.** I took the real artifacts of 47243415436 and planted two cases in them, then re-judged each with this head's `clone_check.py`. Both end with exit 0, every line ok:
  - **(a) The take-back is lost.** At `volume`, the re-run throws away the volume the kill left and makes a new one. That means a new local id in `record-volume.txt` and in the clone's line, and no "its volume on this node found". This is exactly the take-back #210 added, and nothing pins it.
  - **(b) Every kill lands too early.** Every hook fires before its step writes anything: DIR is absent after every kill, and every re-run says "made". The course is then eight runs of "killed before anything" and still gets 36 ok.

  A shell plant that removes the kill's directory before the re-run (so the take-back is never tried) also passes `test_clone_record.sh`.
- **Answers to the questions put for this review:**
  - **Is "the re-run ends 0" right at each step?** Yes, at all eight. None should refuse. #210's help says a clone cut off in object storage, or in DIR, "is made by the same command again".
  - **Is "the same shape" right?** Yes, but not enough. Shape covers:
    - the superblock's size;
    - the clone base;
    - one commit with no parent;
    - the holder being among the pins;
    - the 11-line record (the one after the re-run), held against node B and against the clone's line;
    - `--manifest-out`.

    It does not cover:
    - the state the kill left;
    - the take-back;
    - the superblock's shard bytes;
    - the exact set of pins.
  - **Does the course read the 11-line record?** Yes, after the re-run. It never reads the record the kill left behind.
  - **Is the course independent of the daemon's own output?** Only `shape_` (through node B) is, and its `local-volume` check is not (see S3).
- **Fix.** Items 1–3 need no change to the recorder. Items 4 and 5 are one line each.
  1. Judge `said_STEP` against the table: "made" at pin, superblock, clone-base and commit; "found" at head, manifest and record; at volume, "found" with "its volume on this node found as the same command left it" (and that phrase at no other step).
  2. Judge `clone-STEP-kill.dir` against the table. This rests on the file system, not on what the daemon prints.
  3. At `volume`, require that `record-volume.txt` equals `record-volume-kill.txt`, `local-volume` included. This is the take-back, checked without the clone's line. At `record`, require that the two are equal except for `local-volume`: the same `base` shows that the head was found and not committed again. 47243415436's artifact has exactly this shape.
  4. Call `clone_facts "$s-kill" "$v"` after each kill. `clone_facts` already handles `superblock none`, `clone_base none` and node B's log exit 4. Judge the bucket per step:
     - pin: the holder is pinned, with no superblock and no head;
     - superblock: no clone base;
     - clone-base and commit: no head;
     - head, manifest, record and volume: the kill's head is the re-run's head ("found" must not commit again).

     That makes where the kill landed visible without the hook's word, except between clone-base and commit, which only the orphan object tells apart.
  5. Give the kill run its own `--manifest-out` path. Today both runs write `man-STEP.out`, so the manifest step's write is overwritten by the re-run before anything reads it.
- **How sure:** high. I read the code and re-judged the plants on real artifacts.
- **Why it blocks:** clkill is M3.2's evidence that a clone cut off at any step is finished by the same command. Today it shows only that eight killed runs, each followed by a re-run, end with a good clone.

#### D1. A clone that fails is the rig's error (exit 2), not a verdict

- **Where:** `tests/kernel/clone-record.sh:269` (clplain), `:342` (clkill without the hook) and `:380` (clrefuse's control).
- **The failing scenario.** A daemon whose `clone` refuses a good snapshot makes clplain end 2, which the workflow header (`skyzfs-cache-rig.yml:37`) calls "the rig's own error". The check does not run, so no FAILED line names the refusal. This is the same reasoning as #211's N1, which this PR answers in `cache_check.py`.
- **Fix:** call `cache_verdict clone_made "..."` before the `rig_error`. `cache_judged` then ends the course 1.
- **How sure:** high. **Blocks:** no, but it is cheap and belongs here.

#### D2. WAITING turns a pull request green when the rig cannot parse the help

- **Where:**
  - `tests/kernel/clone_check.py:476-477`: `clone_command` is WAITING when `clone-cmd.txt` is not `yes`.
  - `tests/kernel/clone_check.py:385-387`: `kills` is WAITING without the hook.
  - Both rest on `clone_usage`, an `awk` over `skyzfsd help` (`clone-record.sh:102-104`), and a `grep` for `--kill-at` (`:323`).
- **The failing scenario.** The help's indentation changes, or `skyzfsd help` times out. `clone-usage.txt` is then empty, all three clone courses print one WAITING line, and the run exits 0 with no clone made. If only the hook's help line is reworded, clkill is green with no kill. Since #210 merged, a run without `daemon_ref` always builds a daemon that has `clone` and its hooks (the job builds with `--features test-hooks`). So on a pull request, WAITING can only mean that the rig went wrong.
- **Fix:**
  - Allow WAITING only when the job built `daemon_ref`, and tell the course so, for example in a file. Otherwise report FAILED (or ERROR).
  - Also read the list after `--kill-at` in the help and compare it with `STEPS`. Today the list is `pin|superblock|clone-base|commit|head|manifest|record|volume`, the same as `STEPS`, but a step the daemon adds later would be skipped without a word.
- **How sure:** high about the consequence. The change that would trigger it is hypothetical. **Blocks:** no.

#### D3. The reason given for N9 is wrong, and N8/N9 have no owner

- **What the description says:** "a runner has no file system with blocks over 64 KiB".
- **Why that is wrong:** OpenZFS on Linux reports the dataset's recordsize as `f_bsize` (`zfs_statvfs` sets `f_bsize = f_frsize = z_max_blksz`). A directory on any ZFS dataset with the default `recordsize=128K` therefore gives 131072, and `write_unit_for` refuses anything over 64 KiB. The cache rig's runners have ZFS.
- **What happens in that directory today:** the daemon writes the record in `clone_with` (`bins/skyzfsd/src/commands.rs:626`) and checks the write unit only in `make_clone` (`:923`). A clone into such a directory therefore leaves the pin, the clone in the bucket and the `clone` record behind, and then refuses.
- **A course for N9.** It fits as a clrefuse variant:
  - make a file-backed pool, or a dataset of the rig's own pool, and clone into a directory there;
  - judge that the clone ends 1 and DIR holds nothing;
  - judge that the same command into a good DIR then finishes the clone.

  What such a refusal may leave in the bucket follows #210's rule for a clone refused after its pin, and the lead should state that rule for this case.

  This course would read FAILED until the daemon checks the write unit first. Whether it lands red now or together with that fix is for the lead to decide.
- **How sure:** I am sure of the OpenZFS source. I have not run this here (there is no ZFS in this container).
- **N8:** I agree that a course cannot produce the race on demand. But the reason is that it needs two processes held at the same step, not that it goes "through the kernel".
- **Who writes the unit tests:** they belong to `bins/skyzfsd`, which is the coding session's, not this branch's. The description should say who writes them, or the lead should assign them. Otherwise N8 and N9 fall between the two pull requests.
- **Blocks:** no, but the description should be corrected before the merge.

#### D4. #218 merges with no textual conflict, but the merge breaks `test_cache_check.py`

- **What I tried:** `git merge-tree` of 4187dc1 and #218's 1744562 merges with no conflict. In that merge, `NoDescentMain` (added here, `tests/kernel/test_cache_check.py:565`) writes no `c/nodesc-row.txt`, and #218's `nodesc_facts` reads that file with `must=True`.
- **What fails:**
  - `test_as_it_should_go`: exit 2 instead of 0, because of `rig_error`;
  - `test_a_row_on_another_commit_than_node_bs`: `KeyError: 'nodesc_moved'`.
- **Fix:** one line in `NoDescentMain.setUp`'s files: `'c/nodesc-row.txt': 'row_token\t' + '0a' * 16 + '\n',`. With it, the trial merge passes 49 tests. `test_clone_check.py`, `test_clone_record.sh` and `test_cache_record.sh` pass there too. Node B's hunks in `main.rs` do not touch each other; I did not build the merged `main.rs`.
- **Who fixes it:** whichever pull request merges second carries the line. ci's `test` job would catch the break, so it would not pass silently.
- **The description:** it should say this, not only "needs a merge of the other".
- **Blocks:** neither pull request.

---

### Suggestions (none blocks)

- **S1. clrefuse could cover the directory refusals the help promises.** The help says: "another clone's record, a volume with no record, or anything else is refused". Each of these is deterministic:
  - a DIR holding a finished clone of another name;
  - a DIR made by `skyzfsd create`;
  - a DIR with a stray file.

  For each, judge: exit 1, the listing unchanged, and no pin by the holder. This is the sequential half of N8, and a course can produce it.
- **S2. Judge the exact set of pins, not membership** (`clone_check.py:206`). clkill's pins of ct should be exactly the nine holders it made (`pins-volume.txt` in 47243415436 holds nine). clplain's should be `{clone:clone-clplain}`. Today a re-run that also pinned under another holder would pass.
- **S3. `local-volume` is checked against the clone's own line** (`clone_check.py:338`, `:212`). Both come from the daemon. Read the id from DIR some other way (for example `skyzfsd status --dir`), or at least do B1's item 3.
- **S4. The superblock's shard bytes are not checked.** Node B prints them; `judge_shape` reads only the size (`:198`).
- **S5. The test fixture does not match the real runs.** `test_clone_check.py:134` sets `placed='made' if k < 2`, but real runs say "made" at the first four steps. Every kill listing in the fixture is `[]`, but the real ones are absent, `clone`, or the volume's files. This is harmless today, because the check reads neither, but it will be wrong once B1 is fixed.
- **S6. Plants that the unit tests miss (the rig would catch the second):**
  - `nodeb_head` always ok in `node_b_lines` (`clone_check.py:446`; nothing tests `node_b_lines`);
  - `cache_check.main` not handing the clone courses over;
  - `clone_start_down` ignoring the rings line (`clone-record.sh:165`, `:170`);
  - the hook's `grep` accepting `--kill-at-upload`;
  - removing the kill's directory before the re-run (this one is tied to B1).
- **S7. Never run on ubuntu-24.04.** A pull request runs 26.04 and 26.04-arm, and both dispatches named those two. One dispatch with `images` that include `ubuntu-24.04` would show the courses on the older kernel and ZFS.
- **S8. Rigs cancelled on this head.** Every rig but the cache rig was cancelled to save runner minutes, so the head's record is ci, coverage, e2e and the cache rig. The cut, agent, cut-daemon, node B, publish and restore rigs source `cut-record.sh`, which now sources `clone-record.sh` at top level (`cut-record.sh:235-236`). I checked:
  - its top level only sets variables and loops over the clone courses;
  - no function name collides with another record script's;
  - `test_cut_record.sh`, `test_agent_record.sh`, `test_restore_record.sh` and `test_bound_record.sh` pass.

  So I agree the risk is small. Node B's only commit here (783a307) had a green node B rig on its push, before the later merges of `zfs-topology`.
- **Nits:**
  - **Description, node B commands:** it names node B's `log` and `copy-ref`. Those are on the base already; this PR adds `pins`, `clone-of` and `put-manifest`.
  - **Description, `put-manifest`:** the cancellation note calls node B's change "reading commands", but `put-manifest` writes a manifest object into the bucket (test use only).
  - **Code:** `bins/skyzfs-nodeb/src/main.rs:2968` is `put_small`'s doc comment, but it now sits on `pins_lists_the_holders_of_a_ref`. The new tests went in between the comment and `put_small` (`:3110`).
  - **Code:** trailing whitespace at `tests/kernel/test_cache_check.py:361`.

---

### #211's review: the answers

Each fix was planted back out, one at a time. The suites catch every plant except N4b, and N4b is equivalent code: `_committed` refuses the same range first, as the new comment says.

| finding | what this PR does | plants | caught |
|---|---|---|---|
| N1 | `handover` FAILED, not ERROR; the five lines that rest on it become INFO when it fails (ERROR kept) | `handover` ERROR again; `start_found` not in `RESTS_ON_HANDOVER`; ERROR made INFO too; `rest_on_handover` not applied | all |
| N2 | `handover` judged on state and `cuts_held` only | the seconds bound put back | yes |
| N3 | `main()` tested with two pids, and on a cnodesc directory | `written_1` over every instance; `rowset.txt` not read | both (the second is new, through `NoDescentMain`) |
| N4 | range guard | none in `_committed`; none in `touched_blocks` | first yes, now without running out of memory; second equivalent |
| N5 | the workflow's paths for a pull request add `clone*`, `test_clone*`, `publish_agent.py`, `logwrites.py` | read | — |
| N6 | `START_FOUND['kill']`; `delta_bound_serve1` always judged | ckill accepts (1, 0); any pair accepted; serve 1 INFO without a whole cut | all |
| N7 | `nodesc_state` INFO when no head moved | judged anyway | yes |
| S6 (cheap part) | the bound is written − written_1 + whole × touched | serve 1's writes not subtracted; the whole term dropped | both |

---

### CI at 4187dc1

| run | job | result |
|---|---|---|
| skyzfs-cache-rig 47249607424 | the course's and the check's logic | success |
| | cache volume, ubuntu-26.04 | success. The daemon was built from the merge 6c220c2 with `--features test-hooks`; worst exit 0. Per course: cput/cpend/cswap/cadv 16 ok and 1 CAUGHT each; ckill 15 ok and 1 CAUGHT; cnodesc 5 ok; clplain 11 ok and 2 CAUGHT; clkill 36 ok and 9 INFO; clrefuse 9 ok |
| | cache volume, ubuntu-26.04-arm | success, with the same counts per course; worst exit 0 |
| ci 47249607277 | changes, shellcheck, s3-backends, chart-lint | success |
| | lint | success. It runs `test_clone_record.sh` (all passed), `test_clone_check.py` (42 OK), `test_cache_check.py` and `test_restore_check.py` (58 OK) |
| | test | success |
| | unit-arm64 | success |
| coverage 47249607509 | coverage | still running when I wrote this (started 02:22Z) |
| e2e 47249607308 | e2e-tier-a | success |
| every other rig, the kernel probe, the five push runs | | cancelled by the author (S8) |

clkill's `said_` lines are the same on both images and in 47243415436: made, made, made, made, found, found, found, then "found, the volume on this node found". This matches B1's table.

### What I ran

- **Python suites:** all of `tests/kernel/test_*.py` and `tests/bench/test_*.py` at the head pass, with one exception. `test_restore_check.py`'s `test_restore_brings_back_t` fails because of a leftover `/alt/skzcut` on the machine I used. This PR does not touch that test, and it passes in ci's `lint` job.
- **Shell tests:** the `tests/kernel/test_*.sh` that touch the record scripts pass: agent, blktrace, bound, c_evidence, cache, clone, control_fetch, control_refused, cut, daemon_fetch, restore, looks, klog, devnode.
- **shellcheck:** 0.11.0 over every tracked `*.sh`, clean.
- **Python plants:** 56 in `clone_check.py` and `cache_check.py`, one at a time. All are caught except two in S6 (`nodeb_head` always ok, and the hand-over) and N4b.
- **Shell plants:** 9 in `clone-record.sh`. Six are caught; three pass (S6).
- **Re-judged artifacts:** two planted copies of 47243415436's amd64 clkill artifact (B1).

---
_Generated by [Claude Code](https://claude.ai/code)_
