## Eighth look at #226 at 249c9948cbebfa10689c7f9146967875782db383

This look covers 249c994, one commit on 3fca6a9, which answers [the seventh look](https://github.com/skyzfs/skyzfs/pull/226#issuecomment-7412485445).

**Verdict: D11, N10 and N11 are fixed as proposed, and their cases hold. Codex's thread [r4800137496](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4800137496) on 3fca6a9 is open and unanswered. It is right, and it reaches `busy_failed` too. I call it D12 below. Like D11 it is low and does not block on my account, but the author has to answer it. N12 is a test nit: since D11's fix, `busy_hook_x` no longer tests the check it is named for.**

**CI at this head ended red on one line, and not because of this commit.** I read it at 14:15 UTC, when nothing was running. ci, coverage, e2e and the cache rig are green. The cut rig is green on three images and red on ubuntu-26.04, on `slog`'s `sessions` line. That is the rig's own proxy failing as it did at f4ed019: a committed group whose one write went to the log device (below). It is the second time today.

**No `busy` dispatch is needed at this head.** I ran both heads' `busy_check` on the two kernel records of the 3fca6a9 dispatch [47338234136](https://github.com/skyzfs/skyzfs/actions/runs/47338234136). Each wrote a `results.tsv` byte-identical to the run's own, with exit 0. The same holds for D12's fix below.

**My seventh look had two errors:**
- **It missed Codex's third thread.** It said both of Codex's threads on this work were answered and resolved. r4800137496 had been posted at 13:01, eight minutes before that comment.
- **It said too much about clock steps.** It said no check of these times could find a clock step outside a single try. But the holder's two marks around the clear, `busy-releasing` and `busy-released`, are a pair just as a try's start and return are, and a step inside it can be found the same way. That is Codex's point.

**It can merge once:**

1. **The author has answered r4800137496 (D12)** on its thread, with a fix or a reason. If a fix lands, CI must be green again at that head. No `busy` dispatch is needed for it.
2. **CI is green at the final head,** and the cut rig's tables have been read, not only its colour. At 249c994 that needs the cut rig's ubuntu-26.04 job run again, as testing did at f4ed019. Merging with this flake red instead is the lead's call.

- **D11 is fixed** (`cut-record.sh:2391-2396`).
  - `busy_failed` gives its verdict only when the clear, the last try's start and its return are all decimal numbers, the clear came before the start, and the return is no earlier than the start.
  - `EXPORT_RETURNED_AT` is that try's own return: `export_pool` sets it right after each try (`:340`), before `rig_error` calls the hook (`:361`).
- **N10 is fixed** (`busy_mark`, `:2424-2428`, used at `:2433-2435`). A mark that is not a decimal number is `none`, so `busy_after_release` is ERROR "no time".
- **N11 is done** (`test_cut_record.sh:1048-1051`). It now catches the plant that judged "before" by the start, which survived at 3fca6a9.
- **Plants:** 27, each alone, at 249c994. 21 were caught. Of the 6 that survive, five cannot end a recording 0 or 1 where it should not, on what the course writes. The sixth is N12.

---

### D12 (Codex's r4800137496; defect, low; does not block on my account). The clear's two marks are not checked for order

- **Where:** `busy_check` (`cut-record.sh:2461-2485`) and `busy_failed` (`:2393-2396`) at 249c994.
  - The holder writes `busy-releasing`, runs `zinject -c`, and then writes `busy-released` (`:2354-2356`). Both are `date` readings around one action, as a try's start and return are around `zpool export`.
  - 3fca6a9's rule is that a pair whose second reading comes before its first shows no order. Neither judgment applies that rule to this pair.
- **Shown.** These are the head's functions on crafted marks. In the `busy_check` rows, one refusal is inside the hold.

  | the clear (`busy-releasing` → `busy-released`) | the try | at 249c994 | should be |
  |---|---|---|---|
  | 105.0 → 105.1 (in order) | successful, 106.0 → 106.2 | `busy_check` PASS, exit 0 | PASS |
  | 105.0 → 102.5 (Codex, 13:01) | successful, 103 → 104 | **PASS, exit 0** | ERROR, 2 |
  | 106.0 → 104.0 (Codex, 13:27) | successful, 105.0 → 105.5 | **PASS, exit 0** | ERROR, 2 |
  | 106.0 → 106.0 (equal) | successful, 106.0 → 106.2 | PASS, exit 0 | PASS |
  | 106.0 → 106.1 (in order) | last try refused, 107.0 → 107.1 | `busy_failed` 1, `busy_exported` | 1 |
  | 106.0 → 104.0 | last try refused, 105.0 → 105.25 | **1, `busy_exported`** | **2** |

  - In Codex's two rows, by the readings, the export returned before the clear began. That is the "before" case, ERROR.
  - In the last row, by the readings, the last try began and returned before the clear began, so its refusal may be the handler's. That is D6's case, which gives 2.
- **Fix, which I tried in a copy and did not push:**
  - In `busy_check`, add a step right after the "returned before it began" ERROR: ERROR when `busy-released` is before `busy-releasing`.
  - In `busy_failed`, also read `busy-releasing`, and require it to be a number no later than `busy-released`.
  - With that:
    - Codex's two cases and the `busy_failed` row give 2.
    - The controls give 0 and 1.
    - The two kernel records still give exit 0 with the same lines.
  - **The fixtures need one change.** `busy_hook` (`test_cut_record.sh:1118`) writes `busy-released` but not `busy-releasing`, which the course always writes first. With `echo 105.9 > "$d/busy-releasing"` beside it, all 220 cases pass. Without it, two `busy_failed` cases fail for the missing mark.
  - As test cases, Codex's two and the `busy_failed` row above would hold the fix.
- **`held ≤ releasing`,** which Codex also asks for, changes no exit. If `busy-held` is after `busy-releasing`, no refusal can count: one must begin at or after the first and return before the second. So `busy_refused` is ERROR and the exit is 2. Only the `busy_after_release` line still reads PASS then. Checking that order too would make the line agree. That is optional.
- **Codex's other remedy, a monotonic clock,** would also catch a step between pairs, which no order check can see. But it changes every time in `export-busy.tsv`, which `cut_summary.py` reads. The order check is the smaller change, and I would take it.
- **How likely.** It needs the clock to step backwards inside `zinject -c`, which took 0.11 to 0.13 s in the four `busy` runs. That is very unlikely, the same class as D11.
- **Certainty:** certain of the code path; very unlikely on a runner.

### N12 (nit, test only). `busy_hook_x` no longer tests the clear's number check

- **What changed.** `busy_hook_x` (`test_cut_record.sh:1147-1160`) sets `EXPORT_TRY_AT=107.0` but no `EXPORT_RETURNED_AT`. Since D11's fix, `busy_failed` gives 2 for the missing return, whatever `busy-released` holds. So the case passes for the wrong reason.
- **Shown with a plant** that drops `r ~ n` from `busy_failed`:
  - at 3fca6a9, the equivalent plant was caught (busy-released `x` gave 1, not 2);
  - at 249c994 it survives;
  - with `EXPORT_RETURNED_AT=108.0` in `busy_hook_x`, it is caught again, for `x` and for `1e2`.
- **Fix:** set the return there as `busy_hook` does. If D12's fix lands, `busy_hook_x` also needs a `busy-releasing`, or it passes for that reason instead.

### The questions you asked me to judge

#### D11: `busy_failed` and the try's return (`cut-record.sh:2391-2396`)

My seventh look's table, run again at the head with the clear at 106.3:

| the last try | at 3fca6a9 | at 249c994 |
|---|---|---|
| begun 107.0, returned 107.1 | 1, `busy_exported` | 1, `busy_exported` |
| begun 107.0, returned 106.5 | 1, `busy_exported` | **2** |
| begun 106.0, returned 106.5 | 2 | 2 |
| begun 107.0, returned 107.0 | 1 | 1: equal times are not backwards, as in `busy_check` |
| begun `107.0x`, returned 108.0 | 1 | 2: the start must now be a number too, which is the safe side |

- **The rules agree now.** Every judgment that uses a try's start or return also asks that the two run forwards. D12 is the same question for the holder's pair.
- **The case** (`test_cut_record.sh:1141-1145`) holds the order (106.5 gives 2), an unknown return (empty gives 2), and equality (107.0 gives 1). The plants that drop the order, make it strict, turn it round or read the start as the return are each caught.

#### N10: `busy_mark` (`:2424-2428`)

- **It takes only what `date +%s.%N` writes.** I ran it on these marks:
  - read: `106.0` with and without a final newline, and a real mark (`1796388767.610191512`);
  - `none`: empty, a leading space, a CR at the end, two lines, `1e2`, `-1.0`, `106.`, `.5`, and a missing file.
- **The case** (`test_cut_record.sh:1052-1056`) covers an empty mark and `1e2`. The plants that let anything through, accept `1e2`, drop either anchor, accept an empty mark, read `busy-released` raw, or read the wrong file are each caught.
- **Reading `busy-held` or `busy-releasing` raw again survives, harmlessly.** `busy_refused`'s window already asks that both be numbers, so such a mark counts no refusal, and the exit is 2.

#### N11: which error each line names (`test_cut_record.sh:1048-1051`)

- **q3 and q4** check the start of each line, "exported by a try begun 2.0 s before th" and "exported 0.9". That holds "between" against "before".
- **It catches** "before" judged by the start, which survived at 3fca6a9.
- **It does not catch** `>` in place of `>=` at `busy-releasing`. That only swaps one ERROR's words for the other's at a single instant, as before.

### Plants

Each was made alone in 249c994's `cut-record.sh`, run against `test_cut_record.sh`, and restored.

| plant | result |
|---|---|
| D11: the order check on the last try dropped | caught, 1 FAIL |
| D11: a return equal to the start not taken (`<`) | caught, 1 FAIL |
| D11: the order turned round (`e <= t`) | caught, 2 FAIL |
| D11: the return read from `EXPORT_TRY_AT` | caught, 1 FAIL |
| D11: no number check on the return | **survives**, harmless: `date` writes it, and a value with no leading digit is 0 to awk, which fails `t <= e` |
| D11: no number check on the start | **survives**, harmless: the same, failing `r < t` |
| `busy_failed`: no number check on the clear | **survives**: N12 |
| D6/N9: the clear compared with the return | caught, 1 FAIL |
| D6: a clear at the try's start counted (`<=`) | caught, 1 FAIL |
| N10: `busy_mark` takes anything | caught, 2 FAIL |
| N10: `busy_mark` takes `1e2` | caught, 1 FAIL |
| N10: no end anchor | caught, 1 FAIL |
| N10: no start anchor | caught, 1 FAIL |
| N10: an empty mark taken (`*`) | caught, 2 FAIL |
| N10: `busy-released` read raw | caught, 1 FAIL |
| N10: `busy-held` read raw | **survives**, harmless: the exit is 2 by `busy_refused` |
| N10: `busy-releasing` read raw | **survives**, harmless: the same |
| N10: `released` read from `busy-releasing` | caught, 6 FAIL |
| N11: "before" judged by the start | caught, 1 FAIL (survived at 3fca6a9) |
| N11: a return at `busy-releasing` read as "before" (`>`) | **survives**: one ERROR's words at one instant |
| N11: "between" measured from `busy-releasing` | caught, 2 FAIL |
| D10: PASS judged by the return | caught, 2 FAIL |
| 3fca6a9: the successful try's order check dropped | caught, 1 FAIL |
| 3fca6a9: the refusal rows' order check dropped | caught, 2 FAIL |
| D9: the return's bound dropped | caught, 7 FAIL |
| D7: the start's bound dropped | caught, 1 FAIL |
| "no time" does not look at `busy-released` | caught, 1 FAIL |

### Run locally

- **Shell tests at 249c994:**
  - `test_cut_record.sh`: 220 ok (217 at 3fca6a9);
  - `test_clone_record.sh`: 45;
  - `test_cache_record.sh`: 42;
  - `test_bound_record.sh`: 35;
  - `test_restore_record.sh`: 18;
  - `test_agent_record.sh`: 289.
- **Python tests:** not run again. No Python file changed since 5b1341d, where all passed.
- **shellcheck 0.9.0:** no new warning. Its five new notes are SC2317 ("unreachable") on `busy_mark`'s lines. That version already gives the same note on `busy_check`'s lines. CI's shellcheck job is green at 249c994.

### The cut rig's tables

This is the first pull-request run of the cut rig to end since f5a21bc. The ones at 5b1341d and 3fca6a9 were cancelled by the next push: 3fca6a9's at 13:21, after its kernel jobs had run 27 to 29 minutes. I read run [47342863518](https://github.com/skyzfs/skyzfs/actions/runs/47342863518) from its four artifacts, with the head's `cut_summary.py`:

| image | job ended | recordings | `slog`'s `sessions` | busy exports |
|---|---|---|---|---|
| ubuntu-26.04-arm | 13:52, green | 10, all checked, exit 0 | PASS, 25 of 31 cuts | none |
| ubuntu-26.04 | 13:54, **red** | 10, all checked; `slog` exit 1, the rest 0 | **FAIL** | none |
| ubuntu-24.04-arm | 13:59, green | 10, all checked, exit 0 | PASS, 23 of 29 | none |
| ubuntu-24.04 | 14:00, green | 10, all checked, exit 0 | PASS, 24 of 30 | none |

- **There is no other FAIL, ERROR, NOT JUDGED or NOT CHECKED line on any image.** On ubuntu-26.04, `slog`'s other lines pass, `cuts` with 30 of 30.
- **The failure is f4ed019's flake again, not this commit.**
  - **The line:** "session 2: the cuts give 21 groups, the kstat 22 committed; first difference at 9: cuts [30, 31, 33, 34, 35], committed [30, 31, 32, 33, 34]".
  - **Group 32** in that session's `txgs` kstat is committed, with `ndirty 0`, `nwritten 8192` and `writes 1`. That is the shape group 40 had at f4ed019, and it is the only such group in the four `slog` records.
  - **The data device's record** between group 31's cut (record 852) and group 33's (record 900) holds 46 writes and 446,464 bytes. That is group 33's kstat alone, and the same count for group 31 matches its kstat exactly. So group 32's one 8 KiB write never reached the data device, as testing [showed](https://github.com/skyzfs/skyzfs/pull/226#issuecomment-7409146613) for group 40. It is most likely a ZIL block on the log device, and `committed_txgs` in `cut_check.py` counts it as a commit.
  - **This pull request does not touch** `cut_check.py` or the `slog` course. 249c994 changes only the busy course's functions and their tests.
- **It is the second time today.** The cut rig's runs on this pull request that ended today had 28 kernel jobs. Two failed, both on this line: f4ed019 on ubuntu-24.04 ([47311708750](https://github.com/skyzfs/skyzfs/actions/runs/47311708750)), and this run on ubuntu-26.04. Testing put the first at one in about 30 green runs. The proxy's fix is to come in a package of its own, on the lead's word. Until then, any cut rig run can show this.

### CI at 249c994

Read at 14:15 UTC. Every run is at 249c994, and nothing was still running. The times are when each job ended.

| run | result |
|---|---|
| ci [47342863590](https://github.com/skyzfs/skyzfs/actions/runs/47342863590) | green: shellcheck 13:24, lint 13:40 (it runs `test_cut_record.sh` and `test_cut_summary.py`), s3-backends 13:57, chart-lint 14:00, unit-arm64 14:03, test 14:15 |
| coverage [47342863595](https://github.com/skyzfs/skyzfs/actions/runs/47342863595) | green 13:46 |
| e2e [47342863585](https://github.com/skyzfs/skyzfs/actions/runs/47342863585) | green: e2e-tier-a 13:28 |
| cut rig [47342863518](https://github.com/skyzfs/skyzfs/actions/runs/47342863518) | **red:** ubuntu-26.04 13:54, `slog`'s `sessions` (above). Green: the reference 13:31; ubuntu-26.04-arm 13:52, ubuntu-24.04-arm 13:59, ubuntu-24.04 14:00. No rerun started by 14:15 |
| cache rig [47342863554](https://github.com/skyzfs/skyzfs/actions/runs/47342863554) | green: the logic 13:31; cache volume on ubuntu-26.04 13:47, ubuntu-26.04-arm 13:49 |
| skyzfs-ci on the push [47342851379](https://github.com/skyzfs/skyzfs/actions/runs/47342851379) | green; the gate only, since its jobs skip a branch with an open pull request |

**At 3fca6a9,** ci, coverage, e2e and the cache rig ended green: ci at 13:14, coverage at 13:10. That was after my 13:09 reading, which listed them as running.

**Cancelled,** as at the earlier heads: the kernel probe and the cut-daemon, node B, publish, replay, daemon, restore and agent rigs on the pull request, with the push's duplicates.

### What I could not verify

- **Clock steps on the runners.** D11's fix and D12's proposed fix catch a step inside one pair. A step between pairs would still go unseen.
- **`busy` on arm64.** No dispatch has run it there.
- **gawk.** I did not run it. The expressions are plain POSIX awk.
- **The tests I did not run:** the other `tests/kernel/test_*.sh` files. This pull request does not touch them.

---
_Generated by [Claude Code](https://claude.ai/code)_
