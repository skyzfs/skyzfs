_Note: the head moved to f3228d4 while I wrote this. It is a merge of `zfs-topology` (#218 and the lead's notes) into the branch and adds no change of the PR's own; this review rests on 7492ec7. Say "ready to merge" only once coverage and the rigs are green on the new head._

## Second look at #219, at 7492ec7fafa9845f35b1f946570bc37c51dc78ec

**Verdict: B1 is closed, and nothing blocks the merge.** I found no defect in 7492ec7.

- **D1, D2, D4, S2, S4, S5 and S6 are done.** I planted each fix out again, and the tests catch every plant that a test is meant to catch.
- **D3 is corrected in the description,** and the lead's rule for N9 and the directory refusals is written there.
- **What is left is small:** six suggestions and two nits about the description. None of them blocks.

**It can merge once these hold:**
- coverage on 7492ec7 is green. It was still running when I wrote this; at 4187dc1 the same job took 39 minutes and passed;
- the lead has read the tables below;
- the lead accepts, as on 4187dc1, that every other rig was cancelled on this head.

**How I formed this view.**
- I read `git diff 4187dc1..7492ec7` (one commit, 7 files, no daemon code). Before reading the answers, I held `KILL_LEFT`, `reached()` and the new lines against my own table from the first look.
- I re-judged ten planted copies of the real clkill artifact from this head's cache rig run (47256743085, amd64) with the new `clone_check.py`.
- I made 33 Python plants and 11 shell plants, one at a time, restored after each, with the bytecode cleared.
- I trial-merged this head with `zfs-topology` (now f2de7c5, which has #217 in it) and with #218's head d8c0167, and ran the suites on the result.

---

### B1: closed

**`KILL_LEFT` (`tests/kernel/clone_check.py:108`) is my table, entry for entry:**
- the directory: absent through manifest, `clone` alone at record, the volume's files and no `remote` at volume;
- `--manifest-out`: written from manifest on;
- the bucket: pin, superblock, clone base, clone base again at commit (node B cannot see the orphan commit), then head;
- the re-run says "made" through commit and "found" from head on, with ", its volume on this node found as the same command left it" at volume only.

All eight `left_`, `said_` and both `kept_` lines are ok on 26.04, 26.04-arm and 24.04. The amd64 artifact shows the same states I wrote down at 4187dc1: at commit, node B finds a superblock and a clone base with `commit none` and five holders pinned; at record, `clone`; at volume, `clone home.img lock present.map volume`.

**`reached()` (`:327`) is right.**
- It reads four facts from node B: the clone's own holder among snap/ct's pins, the superblock, the clone base, and a non-empty log.
- It accepts only a prefix of those four.
- It treats node B's log exit 4 as a failure.
- From head on, `judge_left` (`:341`) also requires that the kill's one head is the re-run's head, so "found" did not commit again. This is a check that rests on node B, not on the daemon's word.

**The planted cases, re-judged with the head's check:**

| planted in the real artifact | exit | what fails |
|---|---|---|
| none | 0 | nothing |
| (a) at `volume`, the re-run throws away the kill's volume (new local id, no "its volume on this node found") | 1 | `said_volume`, `kept_volume` |
| (b) every hook fires before its step writes anything | 1 | all eight `left_`, `said_` from head on, both `kept_` |
| a stray holder that the kill leaves and the re-run keeps | 1 | `shape_` from that step on (exact pins) |
| a stray holder only in node B's facts after the kill (gone after the re-run) | 0 | nothing (S1 below) |
| `head`'s hook line, but `commit`'s state | 1 | `left_head` |
| `superblock`'s hook line, but `pin`'s state | 1 | `left_superblock` |
| `manifest`'s hook line, but `head`'s state (no `--manifest-out`) | 1 | `left_manifest` |
| `volume`'s hook line, but `record`'s state | 1 | `left_volume` |
| `commit`'s hook line, but `clone-base`'s state | 0 | nothing: the orphan object is the only difference, as `KILL_LEFT` says |

Both of my scenarios from the first look now fail. A kill that lands one step early fails at every step except commit, and that exception is the documented blind spot.

### The other answers

- **D1: closed.**
  - A clone that fails now writes `cache_verdict` before `rig_error` (`clone-record.sh:277`, `:354`, `:395`).
  - `rig_error` calls `cache_judged`, which returns 1 when `verdicts.tsv` is not empty, so the course ends 1. Exit 2 is left for the rig's own errors.
  - Deleting any one of the three `cache_verdict` lines is caught by `test_clone_record.sh:191`. The test reads the text, so turning the line into a no-op that keeps the words (`: cache_verdict ...`) passes. That is a nit: nobody is likely to make that change by accident.
- **D2: closed.**
  - The workflow passes `CUT_CLONE_MAY_WAIT="${DAEMON_REF:+1}"` (`skyzfs-cache-rig.yml:219`), and `clone_begin` writes `may-wait.txt` (`clone-record.sh:259`). `may_wait` (`clone_check.py:296`) is the check's only source of WAITING.
  - **A pull request, a push, or a dispatch without `daemon_ref`:** a help the rig cannot parse gives `clone_command` FAILED (exit 1), and a missing `--kill-at` gives `kills` FAILED. Both go red.
  - **A missing `may-wait.txt`:** reads as FAILED.
  - **A dispatch with `daemon_ref`:** this is the only WAITING path. It is right for a daemon from before clone, and the line says why.
  - **What is left:** with `daemon_ref`, a daemon that has `clone` but whose help the rig cannot parse also reads WAITING (S3).
  - **`kill_steps` (`:304`):** holds the help's list after `--kill-at` against the eight steps. On the real help it is ok. It cannot match `--kill-at-upload`.
- **D3: corrected.**
  - The description now gives the right reason for N8 (two processes held at one step).
  - It also gives the lead's rule: a clone refused for its write unit, or for its directory, leaves nothing (no pin, no clone in the bucket, no record).
  - The N9 course and the directory-refusal courses land with the coding session's fix (M3.2f), which checks before the pin. That settles D3 and the old S1.
- **D4: closed.**
  - #218 adds its own class `NoDescentMain`, so this PR's class is now `NoDescentMainOf211`, and its rows carry the files #218's check reads.
  - Both trial merges pass `test_cache_check.py` with 57 tests OK, as do `test_clone_check.py` (54 OK), `test_nodeb_check.py`, `test_clone_record.sh`, `test_cache_record.sh` and `test_cut_record.sh`. The two merges were 7492ec7 + f2de7c5 + d8c0167, and 7492ec7 + d8c0167 alone.
  - Both merges are textually clean. I did not build node B's merged `main.rs`.
- **S2:**
  - **Done for clplain and clkill.** The exact-set check (`:240`) and the holders that accumulate step by step (`:531`) are each caught when planted out. The real run's nine holders match.
  - **Not done for clrefuse.** It still checks membership; see S4 below.
  - **clplain:** making its set inexact again passes the tests (S2 below), though the rig would still see it.
- **S4: done.** The shard bytes are compared (`:230`), and planting that out is caught.
- **S5: done,** but the fixture is now built from `KILL_LEFT` itself (S2 below).
- **S6: done.** All five plants from the first look are caught now: `nodeb_head` always ok, the hand-over from `cache_check.main`, the rings line ignored, the hook's `grep` loosened, and the kill's directory removed before the re-run.
- **S7 (ubuntu-24.04), dispatch 47257013379 at 7492ec7:**
  - **Results:** clplain 11 ok and 2 CAUGHT, clkill 55 ok, clrefuse 9 ok, worst exit 0.
  - **What the image has:** a 7.0.0-1018-aws kernel with `zfs-kmod-2.4.1`, and userland `zfs-2.2.2`. The 26.04 jobs run 7.0.0-1020-azure with 2.4.1 for both.
  - **What it shows:** the courses work with 24.04's userland and its `zpool`/`zfs` 2.2.2 commands. It does not show them on an older kernel or an older ZFS module, because the hosted 24.04 image does not have one.
  - It ran the branch head without merging the base, which does not matter here: the base's new commits touch none of these files.

---

### Suggestions (none blocks)

- **S1. `left_` does not judge the exact set of pins at the kill.** Node B's pins after each kill should be exactly the holders made so far, the clone's own included, at every step. Today a stray holder that the re-run then drops passes. A stray holder that stays is caught by `shape_`. This would be a few lines in `judge_left`.
- **S2. Some table entries are not pinned by a unit test.**
  - **The cause:** `kill_left` (`test_clone_check.py:131`) and the expected `said` in `kill()` are built from `KILL_LEFT`, so changing the table changes the fixture with it.
  - **Plants that pass the suites:**
    - `KILL_LEFT['head']` with `--manifest-out` written;
    - `KILL_LEFT['pin']` saying "found";
    - `reached()` without its "not a prefix" test, for a pin that comes with a clone base and no superblock;
    - clplain's pins no longer exact.
  - **Why it is only a suggestion:** a real run would turn red on each of these, because every comparison in `judge_left` and `judge_said` is exact.
  - **The fix:** a literal copy of the table in a test (or the real artifact's values), one `reached()` case at `pin`, and one clplain case with an extra holder.
- **S3. With `daemon_ref`, a daemon whose help the rig cannot parse reads WAITING, the same as one that has no clone command.** One way to tell them apart: when the help names `skyzfsd clone` anywhere but `clone_usage` finds no block, report FAILED even with `daemon_ref`.
- **S4. clrefuse still judges snap/ct's pins by membership.** The real sets are `{clone:clr-a-clrefuse, clone:clr-mb-clrefuse}` on ct, none on ct2, and `{clone:clr-e-clrefuse}` on ct0. They could be judged exactly, like clplain's and clkill's.
- **S5. The node B rig and the other rigs were cancelled again.** This head changes node B only by moving a doc comment, and the record scripts only in `clone-record.sh`, so I agree the risk is small. The lead should know that the head's record is ci, coverage, e2e and the cache rig.
- **S6. The orphan commit object.** If a later node B command lists a volume's commit objects, `left_commit` could tell commit from clone-base. Not needed now.

**Nits (description):**
- It says the trial merge with #218 "passes all 107 tests of `test_cache_check.py`". It has 57, and all pass.
- It still quotes only 4187dc1's run (clkill 36 ok). 47256743085 (26.04 and 26.04-arm: clkill 55 ok, every new line ok) and 47257013379 (24.04) should replace or follow it.

---

### CI at 7492ec7

| run | job | result |
|---|---|---|
| skyzfs-cache-rig 47256743085 (merge 03f5621 with f2de7c5) | the course's and the check's logic | success |
| | cache volume, ubuntu-26.04 | success, worst exit 0. cput/cpend/cswap/cadv: 16 ok and 1 CAUGHT each; ckill: 15 ok and 1 CAUGHT; cnodesc: 5 ok; clplain: 11 ok and 2 CAUGHT; clkill: 55 ok; clrefuse: 9 ok |
| | cache volume, ubuntu-26.04-arm | success, the same counts per course, worst exit 0 |
| skyzfs-cache-rig 47257013379 (dispatch, ubuntu-24.04, clone courses only) | cache volume, ubuntu-24.04 | success, worst exit 0. clplain: 11 ok and 2 CAUGHT; clkill: 55 ok; clrefuse: 9 ok |
| ci 47256742985 | changes, shellcheck, s3-backends, chart-lint, test, unit-arm64 | success |
| | lint | success. `test_clone_record.sh` all passed, `test_clone_check.py` 54 OK, `test_cache_check.py` 48 OK |
| e2e 47256743217 | e2e-tier-a | success |
| coverage 47256743153 | coverage | still running when I wrote this (started 03:09Z) |
| skyzfs-ci 47256736377 (push) | gate | success; the rest skipped because a pull request is open |
| the other rigs, the kernel probe, the node B and cache push runs | | cancelled by the author |

clkill's 55 lines are:
- `again_first`, `again_found`, `shape_again` and `reads_again`;
- `kill_steps`;
- for each of the eight steps, `kill_`, `left_`, `rerun_`, `said_`, `shape_` and `reads_`;
- `kept_record` and `kept_volume`.

### What I ran

- **At 7492ec7:**
  - `test_clone_check.py`: 54 OK.
  - `test_cache_check.py`: 48 OK.
  - Shell tests, all passed: `test_clone_record.sh`, `test_cache_record.sh`, `test_cut_record.sh`, `test_agent_record.sh`, `test_restore_record.sh` and `test_bound_record.sh`.
  - shellcheck 0.11.0 over every tracked `*.sh`: clean.
- **Python plants:** 33 in `clone_check.py` and `cache_check.py`. All are caught except the four in S2 above.
- **Shell plants:** 11 in `clone-record.sh`. All are caught except the two textual D1 no-ops.
- **Artifacts re-judged:** ten planted copies of 47256743085's amd64 clkill artifact, with the table above.
- **Trial merges:** two, described under D4.

---
_Generated by [Claude Code](https://claude.ai/code)_
