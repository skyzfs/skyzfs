## Fifth look at #226 at 5ff5d749a76e2824bd51c001a82f34ba4ddb019b

**Verdict: D7 and D8 are fixed, D6, D5 and N7 stay closed, and no finding of mine blocks the merge. CI is green at this head.** I read it at 11:33 UTC, and nothing was still running.

The cut rig is green on all four images, and `slog`'s `sessions` line passes on each, ubuntu-24.04 included. So f4ed019's failure did not come back in one run per image. The check behind it is unchanged, so it is a flake that can come back (below).

**It can merge once two things are done:**

1. **Codex's open thread [r4798904664](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4798904664) has the author's answer.** It is right, and I confirmed it as D9: a try that began in the hold but was refused after the clear still counts. I would fix it here, since it is a few lines. If the answer is the timing argument instead, I would not hold the merge for it.
2. **`busy` is dispatched once at the final head,** as the lead asked at f4ed019. The window now decides `busy_refused`, and this head has no `busy` run. This is not a finding.

- **D7: the window holds where a refusal's start decides.**
  - `busy_check` counts a refused try only if it began at or after `busy-held` and before `busy-releasing`. With none, the result is ERROR (2).
  - A try that began exactly at `busy-held` counts. One at `busy-releasing` does not.
  - Same-second ties resolve on the fraction.
  - A start that is missing, `-`, empty or malformed is not counted, and neither is one before the hold or after the clear began.
  - Codex's own case (both tries after the clear) now ends 2.
  - **One case is left: a try begun inside the hold whose refusal came back after the clear.** That is Codex's new thread [r4798904664](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4798904664). I confirmed it as D9, below.
- **D8 is fixed, and as I suggested.** The still-busy branch calls `export_held "$((n + 1))" -` before `rig_error`. Five refusals now give five rows, the last with no wait, and the summary says "5 refused tries … still busy after every wait". A refusal followed by another failure still writes no row for that failure.
- **No real still-busy refusal can read 0, and no new false verdict or ERROR appears.**
  - `busy_check` never runs when the export fails.
  - `busy_failed` is unchanged. Writing the last row before the hook delays the hook, but the hook compares the clear with the try's start, so the delay cannot make a 1. I re-ran D6's fixture: a clear during the last try still gives 2, and a clear before it 1.
- **D6, D5 and N7 stay closed.** `busy_failed`, `cut_summary.py` and N7's message are unchanged, and their tests pass.
- **Plants:** 12, each alone. 10 were caught. The 2 that survive are harmless for every value the recorder can write (N8 is a nit about one of them).

---

### D9 (defect, low; does not block on my account). A try begun in the hold whose refusal came after the clear still counts (Codex's [r4798904664](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4798904664), confirmed)

- **Where:** `busy_check`, `cut-record.sh:2408-2411`, judges a row by its try's start alone. `EXPORT_TRY_AT` is taken before `lim` starts `zpool export` (`:334`, `:337`). The kernel's check comes later in the try, after the unmounts.
- **Failing scenario.**
  1. The only refused try begins inside the hold.
  2. While it runs, the holder writes `busy-releasing`, clears and writes `busy-released`.
  3. The try is then refused by something else.
  4. A later try exports.

  The result reads `busy_refused` PASS "1 of 1 refused try begun while the fault handler was in place", and exit 0. That is the claim D7 was about, because the refusal was not the handler's.
- **Shown.** I ran the head's `export_pool`, `export_held`, `busy_failed` and `busy_check` together, with a stand-in `lim` and the real `date`:
  - the try began 1.5 ms after `busy-held`;
  - both clear marks were written during the try, and then the try was refused;
  - the second try exported;
  - `busy_check` exited 0 with that line.
- **How likely.** Every refusal that began in the hold must straddle the clear, and something else must refuse the pool. By the waits, the first three tries begin about 0, 1 and 3 s into a 6 s hold. In the `busy` dispatch at f4ed019 all three were refused, although that run did not record their starts.
- **Fix, as Codex says.** Record when the refusal came back:
  - `date +%s.%N` right after `lim`, or in `export_held`, which runs right after the refusal;
  - count only rows with start ≥ `busy-held` and return < `busy-releasing`;
  - a row with either time unknown does not count.

  That is stricter than needed, since a refusal can come from the handler and still return after the clear began. With tries far shorter than the hold, it costs nothing.
- **Certainty:** certain of the code path; the ordering on a kernel is unlikely.

### The questions you asked me to judge

#### Is the window right? (`cut-record.sh:2401-2446`)

I ran the head's `busy_check` on crafted rows, with the marks taken from the `busy` dispatch at f4ed019 (ubuntu-26.04):

| the refused try began | result |
|---|---|
| exactly at `busy-held` | PASS, counted |
| exactly at `busy-releasing` | ERROR (2) |
| 1 µs before `busy-releasing` | PASS |
| 1 ns before `busy-releasing`, at today's epoch | ERROR (doubles cannot tell them apart; the safe side) |
| 0.4 µs before `busy-held`, or after `busy-releasing` | ERROR |
| at times like the kernel run's (0.03, 1.1 and 3.2 s into the hold) | PASS, 3 of 3 |
| `-`, an empty field, `x`, ` 1796378536.0`, `1e9`, `1796378536.0x` | not counted; ERROR |
| a row with a tab inside the processes' field | PASS: the start is `$NF`, so a tab in `ps` arguments does not move it |
| one before the hold, one inside, one after the clear | PASS, 1 of 3 |
| `busy-held` missing or `x` | ERROR |
| a row in the old six-field form | not counted; ERROR |

- **The lower bound is right, and safe.** `rec_busy` starts the export only once it has seen `busy-held`, so a try cannot begin before it, short of a clock step. Not counting one is the safe side: it gives ERROR, never a false PASS.
- **The upper bound is right for the start, but the start alone is not enough:** that is D9.
- **Stale `EXPORT_TRY_AT`.**
  - Only `export_pool` calls `export_held` (`:350`, `:361`), and each try sets the time first. So a row cannot carry an earlier try's time.
  - A row with no time gets `-` (`:415`), which is not counted.
  - The only readers of `export-busy.tsv` are `busy_check` and `cut_summary.py`. The summary counts lines, so the seventh field changes nothing there. `busy_record` now shows the time.

#### The last refusal's row (`cut-record.sh:346-358`)

- **The order is right.** In an end-to-end fixture of the head's `export_pool` and `export_held`, five refusals gave try 5, then its row and log line ("no try after it"), then `rig_error`.
- **The rows** are tries 1-4 with waits 1, 2, 4 and 8, and try 5 with `-`. Each carries its own start.
- **`cut_summary.py`** on that record with exit 2 says "Busy exports: 5 refused tries in busy (5); still busy after every wait in busy (the rig's error)". So my earlier "one refusal too few" is gone.
- **A refusal and then another failure** is unchanged: the else branch writes no row. A plant that adds one is caught (below).

#### D6, D5 and N7

- **D6.** The fixture again, end to end at the head:
  - a clear during the last try gives exit 2 with no verdict;
  - a clear during the fourth try gives exit 1 with `busy_exported`.

  Both have 5 rows.
- **D5.** `cut_summary.py` is unchanged since f4ed019, and its 11 tests pass.
- **N7** (`:2362`) is unchanged.

### Plants

Each was made alone in the head's `cut-record.sh`, run against `test_cut_record.sh`, and restored with `git checkout`.

| plant | result |
|---|---|
| D7: every row counts again | caught, 5 FAIL |
| D7: a try at `busy-held` not counted (`>`) | caught, 1 FAIL |
| D7: a try at `busy-releasing` counted (`<=`) | caught, 1 FAIL |
| D7: no number check on the marks | caught, 1 FAIL |
| D7: no ERROR when none is inside (no `rc=2`) | caught, 2 FAIL |
| D7: no number check on the row's start | **survives**, harmless: `-`, empty and `x` convert to 0 and fall before the hold. Only a value like `1796378536.0x`, which `date` cannot write, would count |
| D7: `$7` in place of `$NF` | **survives**: the two differ only on a row with a tab inside a field (N8) |
| D8: a row with no time | caught, 1 FAIL |
| D8: an unknown time written empty, not `-` | caught, 1 FAIL |
| D8: no row for the last refusal | caught, 1 FAIL |
| D8: the last row's wait empty, not `-` | caught, 1 FAIL |
| D8: a row for "another failure" too | caught, 7 FAIL |

**N8 (nit).** `export_held` squeezes tabs out of the fuser field but not out of the processes' field (`cut-record.sh:412`, `tr -s ' \n' ' '`). So a tab in a ZFS command's arguments adds a field to the row. `$NF` keeps the start right, but no test holds that, which is why the `$7` plant survives. The simplest fix is `tr -s ' \t\n' ' '` there too.

### Run locally at 5ff5d74

- **Shell tests:**
  - `test_cut_record.sh`: 203 ok;
  - `test_clone_record.sh`: 45;
  - `test_cache_record.sh`: 42;
  - `test_bound_record.sh`: 35;
  - `test_restore_record.sh`: 18;
  - `test_agent_record.sh`: 289;
  - `test_zfs_cli_record.sh`: 732.
- **Python tests,** with `python3 -B -I`, all OK:
  - `test_cut_summary`: 11;
  - `test_agent_retain_check`: 223;
  - `test_cache_check`: 70;
  - `test_cut_check`: 42;
  - `test_clone_check`: 57;
  - `test_agent_check`: 118.
- **shellcheck 0.9.0:** no new note against f4ed019 on the two changed shell files.

### The `slog` `sessions` failure

- **Gone at this head, and flaky, not fixed.** Run [47320198961](https://github.com/skyzfs/skyzfs/actions/runs/47320198961), read from the tables: on all four images every recording ended 0 and was checked, with no rig error and "Busy exports: none". `slog`'s `sessions` line reads PASS on each.
  - ubuntu-24.04: "2 sessions as committed: 19 of 25 cuts …";
  - ubuntu-26.04: 24 of 30;
  - both arm64 images: 19 of 25.
- **Why no group-40 case came back.** No committed group in the four `slog` records has nothing dirty and less than 64 KiB written, which is the shape group 40 had at f4ed019. So no run met the case, and the proxy in `cut_check.py`'s `committed_txgs` is unchanged.
- **The rerun at f4ed019 gives no answer.** It was started at 10:45 and cancelled at 10:54 when this head was pushed.
- **This matches testing's reading** ([comment](https://github.com/skyzfs/skyzfs/pull/226#issuecomment-7409146613)): the rig's reference is at fault, and a fix belongs to a later package on the lead's word. Until that lands, any cut rig run can show it again.

### CI at 5ff5d74

Read at 11:33 UTC. Every run is at 5ff5d74, and nothing was still running. The times are when each job ended.

| run | result |
|---|---|
| ci [47320199544](https://github.com/skyzfs/skyzfs/actions/runs/47320199544) | green: chart-lint 10:55, shellcheck 10:55, s3-backends 10:58, unit-arm64 11:03, lint 11:07 (it runs `test_cut_summary.py` and the recorders' shell tests), test 11:08 |
| coverage [47320199218](https://github.com/skyzfs/skyzfs/actions/runs/47320199218) | green 11:09 |
| e2e [47320198906](https://github.com/skyzfs/skyzfs/actions/runs/47320198906) | green: e2e-tier-a 10:58 |
| cut rig [47320198961](https://github.com/skyzfs/skyzfs/actions/runs/47320198961) | green: the reference 10:55; record and check on ubuntu-26.04 11:23, ubuntu-26.04-arm 11:26, ubuntu-24.04 11:29, ubuntu-24.04-arm 11:32 |
| cache rig [47320199167](https://github.com/skyzfs/skyzfs/actions/runs/47320199167) | green: the logic 10:54; cache volume on ubuntu-26.04 10:59, ubuntu-26.04-arm 11:04 |
| skyzfs-ci on the push [47320190197](https://github.com/skyzfs/skyzfs/actions/runs/47320190197) | the gate only; its jobs skip a branch with an open pull request |

**I read the cut rig's tables, not only its colour.** I ran the head's `cut_summary.py` on all four artifacts: 10 recordings each, all checked and `exit 0`, with no FAIL, FAILED, ERROR or NOT JUDGED line.

**Cancelled by the author,** as before: the kernel probe, and the cut rig on the daemon, node B, publish, replay, daemon, restore and agent rigs on the pull request, with the push's duplicates. None of them runs a line this commit changed that the cut rig does not run. There is no `busy` dispatch at this head.

### What I could not verify

- **D9, and the new window, on a kernel.** There is no `busy` dispatch at this head. The window changed which refusals count, so one dispatch at the final head would show that the kernel's refusals fall inside it. By the waits they should: the first three tries begin about 0, 1 and 3 s into a hold of 6.0 s.
- **Testing's byte count for group 40.** Testing's comment says group 41's 43 writes and 471,040 bytes match the data device's record between groups 39 and 41. I did not recount it, and the record itself is not in the artifact.
- **gawk.** I did not run it. The `busy_check` expression is plain POSIX awk.
- **The tests I did not run:** the other `tests/kernel/test_*.sh` files. This pull request does not touch them.

---
_Generated by [Claude Code](https://claude.ai/code)_
