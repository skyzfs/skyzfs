## Next look at #198 (M3.1a: the present map of a `cache` volume) at 3ec215c

The first review was at a88d0b6 (comment 7362405969). The author's answer is comment 7367635155. I read the diff `a88d0b6..3ec215c`. The package's own change is the commit 3ec215c, on top of a merge of `zfs-topology` (7287d59). I formed my answers to the four questions below from the code and the design before reading the answer's account of them.

**Verdict: can merge. Nothing blocks.**

- F1, F2 and F3 are fixed. Each fix holds against every way I could cut a start short on the simulated disk: a kill, a halt at each write and sync, a power cut, and a failed sync (a fourth way, which the pull request's tests do not use).
- F4, F5, F7, nits 1 to 6 and #195's N12 are done as the answer says. F6 is answered by the new family of start tests.
- I recommend two small changes in this pull request; the lead may let them follow instead:
  - **A.** `write_present` records the header as synced before it is written (Gemini's point; I confirmed it). It has no effect today, but the fix is one line.
  - **B.** The start tests never fail a sync. Two of the fix's syncs can be removed and every test still passes, plants R1 and R6 below. My probe catches both.
- **Vet finding 4 is still open in the code.** The lead has ruled on it since (149fdbe). Per the brief, it does not block here (see the section on it below).
- The failed-fetch rule for the channel's read is not settled. My view is in answer (4). It is not reachable before M3.1b, so it does not block either.

The probes and plants below were made in a scratch worktree, one at a time, and reverted. Nothing from them is pushed.

### The four questions

**(1) The acknowledging open's distrust is durable before the marker and the note go, at every point.**

The order in `open_unlocked`:

1. `read_present` syncs the map's file and reads it (`start.rs:521`).
2. `map.distrust()` and `write_distrust` write the header with no boot named, then sync it (`start.rs:484`, called at `:706`). A failed write or sync refuses the open, and the marker stays.
3. The start token is written.
4. The marker is removed, and the directory is synced (`start.rs:726`).
5. The open returns. The lifecycle then removes its failure note (`lifecycle.rs:736`, after the open loop at `:695`).

What each crash point leaves:

- **Before the distrust's sync returns** (a kill, a halt, a power cut, or a torn copy of the header): the marker and the note are both still there, so the next start acknowledges again. A torn copy leaves the previous header copy whole.
- **After the distrust's sync returns:** the distrust is durable before anything that records the acknowledgement is removed.
- **Note without a marker.** The open distrusts on the option, not on the marker it finds. That is right for the lifecycle's case of a note without a marker: it opens with `acknowledging.is_some()`, and that failure was just as real.
- **Plants:**
  - The start test catches M1 (the author's `CACHE_ACKNOWLEDGED_TRUSTED`) and R2 (the distrust moved after the marker's removal).
  - **R1 (the distrust written but not synced) passes every test** (finding B). It is unsafe when a later sync of the map fails in the same start and drops the distrust's unsynced page. The marker is already gone by then, so the next plain start in that boot trusts the marks. My probe shows this: block 3 reads zeros.
  - **R3 (distrust only when a marker is found) passes every test, my probe included** (finding C): no test acknowledges a volume that carries no marker.

**(2) The two-step write in `write_present` is right.** It writes the slot pages and syncs them, then writes the header that names the boot and syncs it. I checked it against each way a start can end early:

- **A kill or a halt between writes.** Order is what matters here. A start that stops after the slot pages and before the header still finds the old boot named, and drops the marks again. Reversing the order is caught by the start test: R7 (header first, each step synced) and M3 (`PRESENT_HEADER_WITH_SLOTS`).
- **A power cut, or writes reordered within a step.** Neither the order nor the middle sync matters: the boot changes, so the next start drops the tentative marks whatever the pages say. Within a step, each page keeps its synced copy whole, and the reader takes the newest whole copy.
- **A failed sync in the same boot.** This is where the sync between the two steps matters. With one sync after both steps (R6), a failed sync can drop slot sectors and keep the header. The start is refused, and the next start in the same boot then reads the new boot with the old slots and trusts the dropped marks.
  - My probe found 24 such runs under R6. Every one ended with a kill and a next start in the same boot, and none with a power cut. In each, block 3 read zeros (the take-up had deallocated it).
  - **R6 passes every test in the pull request** (finding B).
- **What this means for the design discussion.** The vet's "no sync is needed between the two, because a power cut in between changes the boot again" holds for a power cut and fails for a failed sync. The amendment on `zfs-topology` ("after the slot pages and after a sync") gives the right rule. The operative reason for the sync is a failed sync, not a power cut.
- **The header's own sync (R8)** is not needed for what is promised. If it is lost, the header names the old boot, and the next start drops tentative marks that no flush covered. Keeping it avoids that needless drop. R8 passed everything, as expected.
- **The bookkeeping is wrong for a moment** (finding A).

**(3) What the start test reaches.** `a_start_cut_short_at_any_step_leaves_what_was_promised` halts each of the three kinds of start (same boot, other boot, acknowledging) at every write and sync, both with block 5 flushed and without. It then ends each case with a kill (next start in the same boot or in a third), or with 24 seeded power cuts.

- **What it catches:** the four mutants it names (M1 to M4), R2 and R7.
- **Under a kill or a halt, the order is pinned.** The test catches a skipped distrust, a skipped sync before the read, firming before the start's sync, a distrust moved after the marker's removal, and a header written before the slot pages.
- **What it misses: a failed sync.** A halt keeps what was written. A failed sync can drop it while the process carries on, and two of the fix's three new syncs exist for exactly that case: the distrust's (R1) and the slot pages' (R6). Both pass all 371 library tests.
- My probe has the start test's shape, with `disk.fail_sync(after, false)` in place of `halt_after(k)`, the same three endings, and the same checks.
  - On the clean code: 2880 runs, 0 bad.
  - It catches R1 (6 bad runs), R6 (24), M1 (1318), M2 (22), M3 (24) and M4 (102).
  - It costs about the same time as the start test.

**(4) The failed-fetch rule for the channel's read.** My view: a failed fetch should answer only the channel reads that were waiting for its blocks when it ended, as `fail_reads` does for the kernel's reads. A read that comes later begins its own fetch.

- **Where that comes from.**
  - Design §4.1 holds a read that needs storage until the storage answers; it does not fail it after a time.
  - `fetch.rs`'s contract: a fetch ends in an error "only where trying again cannot help, and then the reads that wait for its blocks fail with that error". The channel's read waits: it is asked again until it is answered. So it is one of "the reads that wait", and nothing more is.
- **What the rule at 3ec215c does instead** (`cache.rs:703`). `Cache.failed` keeps every failed fetch, at most 64, until a new fetch covers it or a channel read meets it. That has three consequences:
  - A channel read that waited for nothing fails on a record left by a kernel read's fetch, however old, without trying a fetch.
  - Two identical channel reads get different answers: the first gets the error, and the second fetches.
  - Whether a waiting channel read gets its error depends on fewer than 64 other fetches failing meanwhile, and on no kernel read fetching the range again first. When either happens, the read waits for a new fetch, which is harmless.
- **What I would write.** Keep the absent ranges that the channel's reads are waiting for: add them when `volume_read_waits` answers "ask again", and drop them when such a read is answered. Record a failed fetch only where it meets one of those ranges.
  - This leaves the `read_volume` signature as it is. Gemini proposes the same.
  - With this rule, Gemini's `find`/`rfind` point no longer arises.
- **Why it does not block.** It cannot be reached before M3.1b: the daemon refuses a `cache` volume, and only the test harness calls `create_cache` (`inplace/harness.rs:371`).

### New findings, most severe first

None blocks the merge.

**A (low, latent; fix in this pull request). `write_present` records the header's new copy as synced before it writes it.** This is Gemini's point on `cache.rs:648`, and I confirmed it.

- **Where.** `let steps = [Some(slots), header_last.then(|| cache.map.write_begin())];` builds the whole array before the loop runs. The header's `write_begin` therefore adds page 0 to `unsynced` before step 1. Step 1's `sync_begin` and `synced(true)` then set `copies[0].synced` to a copy that step 2 has not yet written. This breaks `sync_begin`'s "covers every write issued so far, each of which the caller has seen end".
- **Probe.** On the map alone, with the same order of calls, page 0's synced copy went from `Some(0)` to `Some(1)` at step 1's sync. Copy 1 was the header's new copy, still unwritten.
- **Effect today: none.** A failure in step 2 returns `StartError::Present` (`inplace.rs:1319`), and the store and its map are dropped. On success, step 2 writes that copy and syncs it, so the record ends up true.
- **Why fix it anyway.** If later code went on after a failed step 2 (a retry, say), it would avoid the unwritten copy and could write over the one copy that is durable. That is F3 again.
- **Fix:** take the header's pages only after step 1's sync has returned.

**B (gap; recommended in this pull request). No test fails a sync during a start, so two of the fix's syncs are pinned by nothing.**

- R1 (the distrust not synced) and R6 (the slot pages and the header under one sync) pass all 371 library tests. They fail my probe.
- This matters for R6 in particular: the vet's text recommends removing exactly that sync. A later change that followed the vet would pass every test today.
- **Suggestion:** add the failed sync as a fourth way to cut the start short in `every_start_cut_short`: `fail_sync(k, false)` in place of `halt_after(k)`, then the same endings. Also add mutants for R1 and R6, so that `the_start_test_notices_each_defect_of_the_start` shows the family notices them.

**C (gap, low). An acknowledging open of a volume with no marker is not tested.** R3 makes the distrust depend on the marker found, not on the option. It passes every test and my probe. The code is right (answer (1)); a test that pins it:

1. open with `acknowledge_failure` a `cache` volume whose marker is absent (the lifecycle's "note without a marker");
2. cut the start short;
3. check that the next plain start drops the tentative marks.

**D (nit, for M3.1b). `take_fetches` trusts the fetch to report the span it was asked for.** This is Gemini's point on `cache.rs:311`.

- A fetch that answers a shorter `count` with a buffer of that length removes the whole requested span from `fetching` and fills only part of it. `run_reads` then fetches the rest, so this case recovers.
- A fetch that answers another `first` removes nothing. The requested span then stays "under way" for good, and its reads wait without limit.
- **Fix:** compare the answer with the entry in `fetching`, and fail the requested span with `InvalidData` when they differ. M3.1b's fetch will answer what it was asked, so this guards against a defect, not a known case.

**E (gap, low). Nothing checks the take-up's deallocation.** R10 (the take-up deallocates nothing) passes every test and the probe. The code's "only space is at stake" holds while no absent block is ever read from the image. That is not true of `read_cut_from` yet (vet finding 4, below). A check of the image's holes after an other-boot take-up would pin it.

### The first review's findings at 3ec215c

| Finding | State | What I checked |
|---|---|---|
| F1 | fixed, form (a) | Answer (1); M1 and R2 caught by the start test; R1 and R3 are findings B and C |
| F2 | fixed | Answer (2); finding A |
| F3 | fixed (`read_present` syncs before it reads) | M2 caught by the start test; my probe finds 22 bad runs with M2 |
| F4 | fixed (`slots.len().saturating_sub(by_chunk.len())`) | read; not re-measured (by the author or by me) |
| F5 | fixed: held cuts `[false, true]` × every harness × both I/O modes | read; the suite passes |
| F6 | the start test family | answer (3); finding B |
| F7 | fixed: the copies have their own mutant and test | M5 caught by `the_copies_refuse_an_absent_block`; but see vet finding 4 |
| Nit 1 | fixed (`begin_fetches`, shared) | read: `fetching` stays disjoint |
| Nit 2 | fixed (length check) | finding D goes one step further |
| Nit 3 | fixed (blocks being written are skipped) | read |
| Nit 4 | fixed (reserved bytes, slot flags, bytes after the last slot and a longer file are refused) | read |
| Nit 5 | fixed in the code (`direct_fits` on the map's file) | not testable on the simulated disk, as the answer says |
| Nit 6 | fixed | read |
| Nit 7 | left for M3.8 | — |
| #195's N12 | the doc comments of `refused_why` and `may_pend` are back over their functions | read |

The commit 3ec215c adds 15 `unwrap()` calls, all in test files (`present/tests.rs` and `tests/cache.rs`).

### Vet finding 4 (an absent block in a cut's map)

**Still open in the code at 3ec215c.** The lead has ruled since, in 149fdbe on `zfs-topology`, which this branch has not merged. The ruling withdraws "an absent block of a map is a defect; abandon the cut": an absent block means the base's content, and it is left out of the delta. Against that ruling, the code at 3ec215c:

- **`Copies` still refuses an absent block** (`inplace.rs:3125`), and the cut is abandoned. The new test `the_copies_refuse_an_absent_block` and the mutant `CACHE_COPIES_READ_ABSENT` pin the withdrawn rule.
- **`read_cut_from` still maps `Read::Image` to the image with no presence check** (`inplace.rs:3294`). An absent block in a held cut's map is therefore uploaded as whatever the image holds there: a hole's zeros after a take-up deallocated it, or stale bytes where the file system could not deallocate.
- **Reachable?** Not before M3.1b, as with answer (4).

Whichever package takes the ruling has to invert that test and its mutant, and leave absent blocks out of `read_cut_from`. When that happens is the lead's decision; per the brief, it does not block this pull request.

### Gates, on a clean worktree at 3ec215c

The toolchain is rustc 1.100.1, after `rustup update stable`.

- `cargo fmt --all -- --check`: clean.
- `cargo clippy --all-targets -- -D warnings`: clean for the workspace, `-p skyzfsd --features test-hooks`, `-p skyzfs-ublk-sys --features control-test-program` and `-p skyzfs-agent-cli --features test-hooks`.
- `RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps`: clean.
- Tests:

  | `cargo test` | Passed | Failed | Ignored |
  |---|---|---|---|
  | `-p skyzfs-local` | 382 | 0 | 1 |
  | `-p skyzfsd --features test-hooks` | 214 | 0 | 0 |
  | `-p skyzfs-ublk` | 164 | 0 | 0 |
  | `--workspace` | 2240 | 0 | 16 |

  The workspace figure is the answer's.
- `zfs-topology` has moved to 7479499 since the branch's merge. The pull request still merges with it without conflict, and the CI jobs below built that merge (the merge ref's parents are 7479499 and 3ec215c).

### Plants (one at a time, each reverted)

**How they ran.**

- Each plant ran `cargo test -p skyzfs-local --lib`, the reviewer's probes left out, then my failed-sync probe.
- M1 to M6 are the author's mutants, made unconditional. R1 to R10 are mine.
- Without a plant, the library tests gave 371 passed, 0 failed, 1 ignored, and the probe gave 0 bad runs of 2880.
- The probe's run count varies, because it stops raising the failing sync's index once no start is cut short any more.

**Short test names in the table.**

| In the table | Test |
|---|---|
| "start test" | `a_start_cut_short_at_any_step_leaves_what_was_promised` |
| "cache test" | `a_cache_volume_keeps_what_was_promised_after_a_death_or_a_power_cut` |
| "conformance" | `a_cache_volume_passes_the_conformance_suite` |
| "take-up test" | `the_start_takes_the_marks_up_by_the_boot` |

| Plant | Change | Library tests | Failed-sync probe (bad runs) |
|---|---|---|---|
| M1 | `CACHE_ACKNOWLEDGED_TRUSTED`: the open makes no distrust | caught: start test, cache test, conformance | 1318 of 3456 |
| M2 | `PRESENT_READ_UNSYNCED`: the open reads the map unsynced | caught: start test | 22 of 2448 |
| M3 | `PRESENT_HEADER_WITH_SLOTS`: header first, one sync | caught: start test | 24 of 2448 |
| M4 | `CACHE_FIRM_BEFORE_START_SYNC` (my E12) | caught: start test, cache test, take-up test, conformance | 102 of 2592 |
| M5 | `CACHE_COPIES_READ_ABSENT` | caught: `the_copies_refuse_an_absent_block` | 0 of 2880 (not what it tests) |
| M6 | `CACHE_CUT_READS_ABSENT` | caught: `a_cut_of_a_cache_volume_holds_no_absent_block`, `the_copies_refuse_an_absent_block` | 0 of 2880 (not what it tests) |
| R1 | the distrust is written and not synced | **not caught**: 371 passed | 6 of 2736: acknowledging, the fifth sync fails, a kill, then a start in the same boot; block 3 reads zeros |
| R2 | the distrust is written after the marker's removal | caught: start test (also `the_cache_test_notices_each_defect_of_the_order`, only because the plant moves M1's site) | 70 of 2880 |
| R3 | the distrust is written only where a marker is found | **not caught**: 371 passed | 0 of 2880 |
| R5 | the same boot's tentative marks are not made firm at the start | caught: cache test, take-up test, conformance | 0 of 2736 |
| R6 | slot pages then header, under one sync | **not caught**: 371 passed | 24 of 2448, every one a kill and then a start in the same boot; block 3 reads zeros |
| R7 | header first, then the slot pages, each synced | caught: start test | 96 of 2880 |
| R8 | the header is written and not synced | not caught: 371 passed; expected, see answer (2) | 0 of 2448 |
| R10 | the take-up deallocates nothing | not caught: 371 passed | 0 of 2880 |

**Which case of the start test catches each mutant first** (running `every_start_cut_short` with each):

| Mutant | First case caught |
|---|---|
| `CACHE_ACKNOWLEDGED_TRUSTED` | acknowledging, cut short at 0, a kill: block 3 reads zeros |
| `PRESENT_READ_UNSYNCED` | same boot, cut short at 4, power cut 1: the next start is refused, no copy of page 1 whole |
| `PRESENT_HEADER_WITH_SLOTS` | other boot, cut short at 7, a kill: block 3 reads zeros |
| `CACHE_FIRM_BEFORE_START_SYNC` | same boot, cut short at 5, power cut 2: block 3 reads zeros |
| `START_UNSYNCED` | same boot, cut short at 0, a kill: the next start is refused, with 2 pages of the image left in the kernel's cache |

### CI on 3ec215c, read from the job logs

**Overall.** 59 check runs: 55 succeeded and 4 were skipped. The skipped ones are `Publish badges`, and `skyzfs-ci`'s `lint`, `test` and `unit-arm64`, which skip while a pull request is open. As before, **no rig drives a `cache` volume**: the rigs show that the `complete` path did not regress, and F1 to F3 are shown on the simulated disk only.

**Daemon rig** ([run](https://github.com/skyzfs/skyzfs/actions/runs/47035177639)):

- **`skyzfsd` on 24.04, 26.04 and 26.04-arm:** each image read 53 PASS, 1 NA and 1 WAITING.
  - The NA is `pin_c_kill_with_applied_unacknowledged`; the WAITING is `pin_failed_volume_while_a_request_is_held`. Both are as before.
  - The controls: five FAIL and one NA, as before.
- **The stand-in on 24.04 and 26.04** read 30 PASS and 25 WAITING, with the controls five FAIL and one WAITING. Its judge passed.
  - It ran because the job `which server` found the pull request "changes the rig", although its files do not touch `tests/`. `BASE` is the event's `pull_request.base.sha`, 741c246, which is older than the base inside the merge ref, and `#200`'s changes to `tests/kernel/` are in that ref.
  - This is harmless, and it is the testing session's to look at.

**Replay rig** ([run](https://github.com/skyzfs/skyzfs/actions/runs/47035178217)):

- **The jobs through `skyzfsd`** (`--store in-place`, the pull-request budget) both exited 0:

  | Image | Prefixes checked | Flush boundaries | Fsync marks | Sync marks | Failed | `zdb -bcc` at the end | Controls |
  |---|---|---|---|---|---|---|---|
  | 24.04 | 121 of 2158 | 80 of 81 | 27 of 27 | 9 of 9 | 0 | 0 | `withheld` and `stuck` caught |
  | 26.04 | 121 of 2095 | 82 of 83 | 27 of 27 | 9 of 9 | 0 | 0 | the same |

  This budget does not check every record prefix, so the run does not show design §9's criterion.
- **The reference layouts:**
  - whole pool: 518 of 518 flush boundaries checked, 0 failed;
  - product layout: 132 of 132 checked, 0 failed;
  - `zdb -e -bcc` exited 0 on both.

**Write into a hole, through `skyzfsd`** (same run): six rows per image. Every row had 0 violations, the zero-fill rows had 0 block reads where 0 are required, and every row caught its control.

**Control rig** ([run](https://github.com/skyzfs/skyzfs/actions/runs/47035177584)): on 24.04, 26.04 and 26.04-arm, the binding's kernel tests ran 11 passed and 0 failed. Each image had 41 pins PASS, and the only FAIL lines were its 4 `ctl_` controls.

**ci.yml** ([run](https://github.com/skyzfs/skyzfs/actions/runs/47035178205)): `test` and `unit-arm64` gave the same counts.

| Command | Passed | Failed | Ignored |
|---|---|---|---|
| `--workspace` | 2240 | 0 | 16 |
| `skyzfs-ublk-sys --features control-test-program` | 37 | 0 | 11 |
| `skyzfsd --features test-hooks` | 214 | 0 | 0 |
| `skyzfs-agent-cli --features test-hooks` | 8 | 0 | 0 |

`lint`, `chart-lint` and `s3-backends` are green.

**Other workflows.**

- These ended with a worst exit of 0:
  - the cut-daemon rig ([run](https://github.com/skyzfs/skyzfs/actions/runs/47035177627)): 26.04, 26.04-arm and upload;
  - the publish rig ([run](https://github.com/skyzfs/skyzfs/actions/runs/47035177605));
  - the restore rig ([run](https://github.com/skyzfs/skyzfs/actions/runs/47035177577)): 26.04 and 26.04-arm;
  - the agent rig ([run](https://github.com/skyzfs/skyzfs/actions/runs/47035178236)): its eight courses.
- These are green: coverage ([run](https://github.com/skyzfs/skyzfs/actions/runs/47035178172)), e2e ([run](https://github.com/skyzfs/skyzfs/actions/runs/47035177687)) and k3s-smoke ([run](https://github.com/skyzfs/skyzfs/actions/runs/47035177626)).

**What I did not read.**

- The job summaries themselves: the REST API does not serve them. Every figure above comes from the job logs.
- The coverage figures.
- The other rigs' tables, past their final exit lines.

**Bots.** Codex had posted nothing on the pull request by the time I read it. Gemini reviewed 3ec215c with three points, and I checked each against the code: the first is finding A, the second is finding D, and the third is in answer (4).

---
_Generated by [Claude Code](https://claude.ai/code)_
