## Seventh look at #226 at 3fca6a908595a4799b1297dd4516c2021ec7f595

This look covers two commits:

- **5b1341d,** which fixes D10 and N9. This is the look I was asked for.
- **3fca6a9,** pushed at 12:52 while I was at it. It adds one check, for Codex's [r4799924158](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4799924158) on 5b1341d.

That push cancelled the pull request's cut rig at 5b1341d, so CI below is read at 3fca6a9.

**Verdict: D10 is fixed as proposed, and N9 is done. 3fca6a9's check is right where it applies, but it was not applied to `busy_failed`. That is D11, which is low and does not block the merge on my account. D6 to D9 still hold. Both of Codex's threads on this work are answered and resolved.** **CI is not finished at this head.** I read it at 13:09 UTC. Everything that had ended was green. ci's lint and unit-arm64, coverage, and the cut rig's four kernel jobs were still running.

The `busy` dispatches at both heads are green on ubuntu-24.04 and ubuntu-26.04: [47335790992](https://github.com/skyzfs/skyzfs/actions/runs/47335790992) at 5b1341d and [47338234136](https://github.com/skyzfs/skyzfs/actions/runs/47338234136) at 3fca6a9. In all four records:

- the three refusals were begun and refused inside the hold;
- the successful try began 2.0 to 2.1 s after the clear returned.

**It can merge once:**

1. **The author has answered D11,** with a fix or a reason. If a fix lands, CI must be green again at that head. No `busy` dispatch is needed for it.
2. **CI is green at the final head,** and the cut rig's tables have been read, not only its colour. At 13:09 UTC its four kernel jobs were still running.

- **D10 is fixed** (5b1341d).
  - `rec_busy` writes the successful try's start and return as `export_pool` sampled them around the try (`cut-record.sh:2377`). No clock is read after the try.
  - `busy_after_release` judges the result in three steps:
    - PASS only when the try began at or after `busy-released`;
    - otherwise ERROR "before" when it returned before `busy-releasing`;
    - otherwise ERROR "between".
  - The case Codex's one-line fix left open (the clear inside the successful try, after its export) now gives ERROR end to end through the head's `rec_busy`. The same fixture gives PASS at f5a21bc.
- **Bad times give "no time", ERROR:** a `busy-exported` in the old one-time form, or one with a field that is not a number, three fields or two lines.
- **A try that never returns** ends at `export_pool`'s limit as a rig error, exit 2, with no verdict. No `busy-exported` is written and `busy_check` does not run.
- **N9 is done.** The plant that makes `busy_failed` read the return is now caught by D6's own test.
- **3fca6a9: times that run backwards are no evidence.**
  - A refusal counts only if it began no later than it returned.
  - A successful try that returned before it began is ERROR.
  - This is the one row shape I said counted at f5a21bc ("only a clock stepped backwards writes it"). I would not have asked for the check, but it is on the safe side and costs nothing.
- **D11: `busy_failed` still takes a try whose times run backwards as evidence.** Its verdict against the retry (exit 1) needs only that the last try began after `busy-released`. With the clear at 106.3, a last try begun at 107.0 that "returned" at 106.5 still gives 1. By 3fca6a9's own rule, that pair shows nothing about whether the try began after the clear. The fix is one more comparison.
- **Apart from D11, the rules agree:**
  - every "after the clear" compares a try's start with `busy-released` (`busy_failed`, and `busy_after_release`'s PASS);
  - every "with the handler in place" compares a return with `busy-releasing` (`busy_refused`, and `busy_after_release`'s "before").
- **Plants:** 27, each alone, at 3fca6a9. 19 were caught. The 8 that survive cannot make a false PASS or a false verdict: they change an ERROR's words, or give ERROR where PASS was due.
- **Two optional nits,** N10 and N11, below.

---

### D11 (defect, low; does not block on my account). `busy_failed` still gives a verdict on a try whose times run backwards

- **Where:** `busy_failed`, `cut-record.sh:2388-2399` at 3fca6a9.
  - Its verdict (exit 1, `busy_exported`: the retry failed after the clear) needs only that `busy-released` is a number and is before `EXPORT_TRY_AT`.
  - It does not read `EXPORT_RETURNED_AT`.
  - 3fca6a9 made a try that returned before it began no evidence in `busy_refused` and in `busy_after_release`. `busy_failed` is the one judgment that still uses such a try, and its result is a verdict, not a rig error.
- **Failing scenario.**
  1. Five tries are refused. The last begins at 107.0.
  2. The clock steps back during it, and the clear returns at what now reads 106.3.
  3. The try is refused and returns at 106.5.

  By the readings the clear came first (106.3 < 107.0), and `busy_failed` gives exit 1 with `busy_exported`. In fact the try began before the clear returned, so its refusal may be the handler's. That is D6's case, which should give 2. The try's own pair, returned 106.5 before begun 107.0, is the shape 3fca6a9 calls no evidence.
- **Shown.** I ran the head's `busy_failed` on the still-busy message with the clear at 106.3:

  | the last try | exit | should be |
  |---|---|---|
  | begun 107.0, returned 107.1 | 1, `busy_exported` | 1 |
  | begun 107.0, returned 106.5 | 1, `busy_exported` | **2** |
  | begun 106.0, returned 106.5 | 2 | 2 |

- **Fix.** In `busy_failed`'s awk, also require a numeric `EXPORT_RETURNED_AT` no earlier than `EXPORT_TRY_AT`, as the window now does with `$7 <= $8`. A `busy_hook` case with the return before the start would hold it. No `busy` dispatch is needed for it, since `busy_failed` runs only when every try was refused.
- **How likely.** It needs a backward step inside the last try, which takes about 0.1 s, and every try refused. That is very unlikely. I raise it only because 3fca6a9 sets the rule, and this is the one place the rule is missing.
- **Certainty:** certain of the code path; very unlikely on a runner.

### The questions you asked me to judge

#### D10's fix (`cut-record.sh:2372-2377`, `:2420-2479` at 3fca6a9)

I ran each head's `busy_check` with one refusal inside the hold and a crafted `busy-exported`. The marks were at today's epoch: `busy-releasing` …541.075298471 and `busy-released` …541.2.

| `busy-exported` (start, return) | `busy_after_release` |
|---|---|
| start exactly at `busy-released` | PASS |
| start 1 µs before `busy-released`, return after `busy-releasing` | ERROR, between |
| start 1 ns before `busy-released` | PASS: doubles at today's epoch cannot tell them apart. Harmless (below) |
| start before `busy-released`, return after it (the test's 105.8 and 104.0 cases) | ERROR, between |
| return exactly at `busy-releasing` | ERROR, between |
| return 1 µs before `busy-releasing` | ERROR, before |
| start equal to return, after `busy-released` | PASS |
| start after `busy-released`, return before the start (Codex's case: begun 107, returned 104) | PASS at 5b1341d; **ERROR at 3fca6a9**, "returned before it began" |
| return 1 µs before the start | ERROR at 3fca6a9 |
| one time, the form before 5b1341d | ERROR, no time |
| three fields, two lines, a CR at the end, `-`, empty, a leading space, `1e10` | ERROR, no time |
| good times with no final newline | read; PASS |

- **Why the 1 ns case is harmless.** `busy-released` is written by a `date` that runs after `zinject -c` has returned, so it is later than the clear by at least a fork and an exec. A try begun within a fraction of a µs of that time began after the clear returned.
- **End to end.** I ran the head's `rec_busy`, `export_pool`, `export_held`, `busy_failed` and `busy_check` together. A stand-in holder wrote the marks, with a stand-in `lim` and the real `date`. Try 1 was refused inside the hold.

  | what happens around the successful try | at 5b1341d and 3fca6a9 | at f5a21bc |
  |---|---|---|
  | the clear comes in the wait before it, as on a kernel | PASS, exit 0 | PASS, exit 0 |
  | the clear comes inside it, after its export (the case Codex's fix left open) | ERROR (between), exit 2 | PASS, exit 0 |
  | it begins between the clear's two marks | ERROR (between), exit 2 | PASS, exit 0 |
  | it exports at once, and the clear comes later | ERROR (before), exit 2 | ERROR (before), exit 2 |
  | it reaches its limit (status 124) | rig error, exit 2, no verdict, no `busy-exported` | the same |

- **Old records.** Only `busy_check` reads `busy-exported`. `cut_summary.py` does not, so the new form changes nothing in the summary. A record made before 5b1341d has one time there, and `busy_check` would read it as "no time", the safe side.
- **The tests** match the fix:
  - cases q to t (`test_cut_record.sh:1045-1056`);
  - the step test that `rec_busy` writes the two times right after `export_pool` (`:1162`);
  - N9's return in `busy_hook` (`:1114`).

#### 3fca6a9: times that run backwards (`cut-record.sh:2434`, `:2437`, `:2455`)

- **The successful try.**
  - `backward` is set when the return is before the start, and only when `busy-exported` parsed.
  - Its ERROR comes right after "no time" and before the NA, PASS and ERROR steps, so no later step can pass such a try.
  - Equal times are not backward.
- **The refusal rows.** The window now also needs `$7 <= $8`. I ran crafted rows through each head:

  | the refused try | 5b1341d | 3fca6a9 |
  |---|---|---|
  | begun and refused inside the hold | PASS, counted | PASS, counted |
  | start equal to return | counted | counted |
  | returned 0.1 s before it began | counted | not counted; ERROR |
  | began inside, "returned" before `busy-held` | counted | not counted; ERROR |
  | returned 1 µs before it began | counted | not counted; ERROR |
  | one backwards, one good | PASS, 2 of 2 | PASS, 1 of 2 |

- **What it cannot see** is unchanged. A clock step that does not fall inside a single try leaves every pair in order, for example one between the clear's first mark and a refusal's return. No check of these times can find such a step, and I would not try.
- **Its tests** (`test_cut_record.sh:1094-1102`) are Codex's two cases and a record whose only refusal runs backwards.

#### Do `busy_failed` and `busy_after_release` still agree with D6 to D9?

| judgment | the try's time | against |
|---|---|---|
| `busy_refused` counts a refusal (D7, D9, 3fca6a9) | start ≤ return, start ≥, and return < | `busy-held`, `busy-releasing` |
| `busy_failed`'s verdict on the retry (D6) | start >, with no check of start ≤ return (D11) | `busy-released` |
| `busy_after_release` PASS (D10, 3fca6a9) | start ≤ return, and start ≥ | `busy-released` |
| `busy_after_release` "before the clear" (D10) | return < | `busy-releasing` |

- **They agree, apart from D11.** A try is "after the clear" only by its start, and "with the handler in place" only by its return. Only `busy_failed` does not also ask that the try's times run forwards.
- **The one difference is at equality.** `busy_failed`'s bound is strict and `busy_after_release`'s is not. A try begun at the very nanosecond of `busy-released` would be a rig error in one and a PASS in the other. Both are on the safe side for the reason above, so I would not change either.
- **`busy_failed` is unchanged.** The two D6 plants are caught.
- **The other bounds are unchanged:** D7's lower bound, D8's last-refusal row and D9's upper bound. Their plants are caught too.

### Plants

Each was made alone in 3fca6a9's `cut-record.sh`, run against `test_cut_record.sh`, and restored with `git checkout`.

| plant | result |
|---|---|
| D10: PASS judged by the return again | caught, 1 FAIL |
| D10: a start at `busy-released` not PASS (`>`) | caught, 1 FAIL |
| D10: PASS from `busy-releasing` | caught, 2 FAIL |
| D10: "before" judged by the start | **survives**: it only swaps one ERROR's words for the other's (N11) |
| D10: a return at `busy-releasing` read as "before" (`>`) | **survives**: the same, at one instant |
| D10: `rec_busy` reads the clock again | caught, 1 FAIL |
| D10: `rec_busy` writes the two times swapped | caught, 1 FAIL |
| D10: the parser takes any number of fields | **survives**, harmless: the writer writes two, and a third field is ignored |
| D10: the parser takes several lines | caught, 1 FAIL |
| D10: no number check on the start | **survives** at 3fca6a9 (caught at 5b1341d), harmless. A start such as `x` now trips the backwards check, so it gives ERROR with the wrong words. `-` and an empty start give an ERROR too |
| D10: no number check on the return | **survives**, harmless: PASS rests on the start, and the return only chooses between the two ERRORs |
| D10: `busy-exported` taken as it is, without the parse | caught, 1 FAIL |
| D10: "no time" does not look at `busy-exported` | caught, 2 FAIL |
| D6: `busy_failed` compares the clear with the return (N9) | caught, 1 FAIL, by D6's own test now |
| D6: a clear at the try's start counted (`<=`) | caught, 1 FAIL |
| D9: the return's bound dropped | caught, 7 FAIL |
| D9: a return at `busy-releasing` counted (`<=`) | caught, 1 FAIL |
| D9: the bound on the start (`$7 < r`) | caught, 3 FAIL |
| D9: no return time taken | caught, 2 FAIL |
| D7: the start's bound dropped | caught, 1 FAIL |
| D8: no row for the last refusal | caught, 1 FAIL |
| N8: tabs kept in the processes' field | caught, 1 FAIL |
| 3fca6a9: the order check on refusal rows dropped | caught, 2 FAIL |
| 3fca6a9: a refusal row with equal times not counted (`<`) | **survives**, the safe side: at worst ERROR |
| 3fca6a9: the successful try's order check dropped | caught, 1 FAIL |
| 3fca6a9: a successful try with equal times read as backwards (`<=`) | **survives**, the safe side: at worst ERROR |
| 3fca6a9: the order check without its "no time" guard | **survives**, harmless: `none` against `none` is never backwards |

**N10 (nit).** `busy_after_release`'s PASS rests on `busy-released` alone, and `busy_check` does not check that it is a number. An empty `busy-released` with good times reads PASS, "begun 1796378542.0 s after the holder let go".
- The course cannot write such a file. `rec_busy` waits for the holder, whose last step writes the mark with `date`, and a failed write fails the holder and so the recording.
- `busy_failed` checks the same mark (`:2393`). The same check here would make the line stand on its own.

**N11 (nit).** Case q's second run (begun 104.0, returned 109.0) checks only the verdict words. Checking its line would hold "between" against "before", which the two surviving message plants swap.

### Run locally

- **Shell tests at 3fca6a9:**
  - `test_cut_record.sh`: 217 ok (214 at 5b1341d, 209 at f5a21bc);
  - `test_clone_record.sh`: 45;
  - `test_cache_record.sh`: 42;
  - `test_bound_record.sh`: 35;
  - `test_restore_record.sh`: 18;
  - `test_agent_record.sh`: 289.
- **`test_zfs_cli_record.sh`** passed at 5b1341d, 732 ok. It does not read the changed script.
- **Python tests** at 5b1341d, with `python3 -B -I`, all OK. No Python file changed in 3fca6a9.
  - `test_cut_summary`: 11;
  - `test_agent_retain_check`: 223;
  - `test_cache_check`: 70;
  - `test_cut_check`: 42;
  - `test_clone_check`: 57;
  - `test_agent_check`: 118.
- **shellcheck 0.9.0:** no new note against f5a21bc on the two changed files, at either head.

### The `busy` dispatches

I read the artifacts of both runs and ran the head's `cut_summary.py` on them.

| run, image | refused tries begun, into the hold | each refused in | last refusal before the clear began | clear took | successful try began, returned, after the release | result |
|---|---|---|---|---|---|---|
| 5b1341d, ubuntu-26.04 | 0.38, 1.66, 3.94 s | 0.13 s | 1.93 s | 0.131 s | 2.09 s, 2.22 s | `busy_refused` PASS 3 of 3, `busy_after_release` PASS, exit 0 |
| 5b1341d, ubuntu-24.04 | 0.39, 1.63, 3.86 s | 0.11 s | 2.03 s | 0.111 s | 1.98 s, 2.09 s | the same |
| 3fca6a9, ubuntu-26.04 | 0.38, 1.66, 3.93 s | 0.13 s | 1.95 s | 0.127 s | 2.07 s, 2.20 s | the same |
| 3fca6a9, ubuntu-24.04 | 0.39, 1.64, 3.89 s | 0.12 s | 2.00 s | 0.116 s | 2.02 s, 2.13 s | the same |

- **`busy_after_release` reads,** for example, "exported by a try begun 2.1 s after the holder let go, which returned 2.2 s after it".
- **The rows** have eight fields each, every start is before its return, and every hold is 6.00 to 6.01 s.
- **The summary** reads "Busy exports: 3 refused tries in busy (3), each exported when tried again" on all four.
- **These are the first kernel runs that record when the successful try began.** It begins where the design says: about 2 s after the clear returned, the same margin the last refusal has before the clear began.

### The cut rig's tables

Not read. At 13:09 UTC run [47338243775](https://github.com/skyzfs/skyzfs/actions/runs/47338243775) had its reference job green (12:53), and its four kernel jobs were still running. So I cannot say whether `slog`'s `sessions` line passed this time. At f5a21bc it passed on all four images, and the group-40 shape did not occur.

### CI at 3fca6a9

Read at 13:09 UTC. Every run is at 3fca6a9. The times are when each job ended.

| run | result |
|---|---|
| ci [47338243784](https://github.com/skyzfs/skyzfs/actions/runs/47338243784) | **still running:** lint and unit-arm64. Green: shellcheck 12:53, chart-lint 13:02, s3-backends 13:04, test 13:05 |
| coverage [47338243838](https://github.com/skyzfs/skyzfs/actions/runs/47338243838) | **still running** |
| e2e [47338244114](https://github.com/skyzfs/skyzfs/actions/runs/47338244114) | green: e2e-tier-a 12:57 |
| cut rig [47338243775](https://github.com/skyzfs/skyzfs/actions/runs/47338243775) | **still running:** record and check on all four images. Green: the reference 12:53 |
| cut rig, `busy` dispatch [47338234136](https://github.com/skyzfs/skyzfs/actions/runs/47338234136) | green: the reference 12:52, ubuntu-24.04 12:52, ubuntu-26.04 12:53 |
| cache rig [47338244016](https://github.com/skyzfs/skyzfs/actions/runs/47338244016) | green: the logic 12:53; cache volume on ubuntu-26.04 12:59, ubuntu-26.04-arm 13:09 |
| skyzfs-ci on the push [47338231035](https://github.com/skyzfs/skyzfs/actions/runs/47338231035) | the gate only; its jobs skip a branch with an open pull request |

**At 5b1341d,** ci, coverage, e2e and the cache rig were green. The cut rig there was cancelled at 12:52 by the push of 3fca6a9, before its kernel jobs ended.

**Cancelled by the author,** as before: the kernel probe and the cut-daemon, node B, publish, replay, daemon, restore and agent rigs on the pull request, with the push's duplicates.

### What I could not verify

- **The pauses D10 is about, on a kernel.** They cannot be made to happen on demand. I showed them only with stand-ins for the holder and `lim`.
- **Clock steps on the runners.** 3fca6a9 catches a step inside one try. A step anywhere else in a course would still go unseen.
- **`busy` on arm64.** Both dispatches ran the two amd64 images only.
- **gawk.** I did not run it. The expressions are plain POSIX awk.
- **The tests I did not run:** the other `tests/kernel/test_*.sh` files. This pull request does not touch them.

---
_Generated by [Claude Code](https://claude.ai/code)_
