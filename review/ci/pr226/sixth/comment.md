## Sixth look at #226 at f5a21bcc8d2469d21a984efe950f254977097785

**Verdict: D9 and N8 are fixed, and D6, D7 and D8 still hold. Codex's new thread [r4799375127](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4799375127) is right, and I confirmed it as D10. It is low and does not block the merge on my account. CI is green at this head.** I read it at 12:25 UTC, and nothing was still running.

The `busy` dispatch at this head ([47328018708](https://github.com/skyzfs/skyzfs/actions/runs/47328018708)) is green on ubuntu-24.04 and ubuntu-26.04. Its tables show each kernel refusal begun and returned well inside the hold: 3 of 3 on each image. On each, the last refusal came back about 2 s before the clear began.

**It can merge once Codex's thread [r4799375127](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4799375127) has the author's answer,** a fix or a reason. I would fix it here, since it is a few lines (D10 below says how). If a commit lands, CI must be green again at that head. `busy` should also be dispatched there, since the fix changes what `busy_after_release` reads; the run takes about a minute.

- **D9 is fixed.** `busy_check` counts a refused try only when it began at or after `busy-held` and its refusal came back before `busy-releasing`.
  - A return exactly at `busy-releasing` is not counted. One 1 µs before it is.
  - Same-second ties resolve on the fraction.
  - A row with the return missing, `-`, empty or malformed is not counted, and neither is a row in the old seven-field form.
  - Codex's fixture (begun 105.0, clear from 105.5 to 106.0, refused at 107.0) now gives ERROR, exit 2.
  - My end-to-end fixture of the D9 case gives exit 2 at this head and exit 0 at 5ff5d74.
- **N8 is fixed, with a test.** The processes' field squeezes tabs as the fuser field does, and the new test fails when the old `tr` is put back.
- **D10 (Codex's r4799375127): `busy-exported` is read after the export has returned.** A pause there can turn an export made with the handler in place into a PASS. Codex's one-line fix closes the case it names. The same pause one step earlier, inside the successful try, still reads PASS with that fix. Judging the successful try by its start closes both.
- **D6, D7 and D8 still hold,** shown by fixtures and by plants.
- **Plants:** 17, each alone. 15 were caught. The 2 that survive cannot make a false PASS.

---

### D10 (defect, low; does not block on my account). `busy-exported` is read after the export returned, so a pause can turn an export with the handler in place into a PASS (Codex's [r4799375127](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4799375127), confirmed)

- **Where:** `rec_busy`, `cut-record.sh:2372`.
  - It writes `busy-exported` with a fresh `date` after `export_pool` has returned. On success, `export_pool` first copies the try's stderr (`:341`) and then returns.
  - `busy_after_release` (`:2441-2448`) reads PASS when that time is at or after `busy-released`.
  - Every other time in the course is taken on the safe side of what it stands for:
    - `busy-held` is written after the handler is added;
    - `busy-releasing` is written before the clear starts;
    - a refusal's return is taken after the refusal.
  - This one is not. A late time leans toward PASS.
- **Failing scenario.**
  1. One try is refused inside the hold.
  2. The next try exports before the clear begins. The premise fails: ZFS exported with the handler in place.
  3. A pause comes between `export_pool`'s return and the `date`, and the holder writes both clear marks during it.

  The result is `busy_after_release` PASS "exported 0.0 s after the holder let go", exit 0. It should be ERROR "exported … before the handler was cleared".
- **Shown.** I ran the head's `export_pool`, `export_held` and `busy_check` with a stand-in `lim` and the real `date`, writing the clear's marks in that pause:

  | where the pause falls | `busy-exported` as at this head | `EXPORT_RETURNED_AT` (Codex's fix) | the successful try's `EXPORT_TRY_AT` |
  |---|---|---|---|
  | after `export_pool` returned (Codex's case) | PASS, exit 0 | ERROR, exit 2 | ERROR, exit 2 |
  | inside the successful try, after its export and before `lim` returned | PASS, exit 0 | **PASS, exit 0** | ERROR, exit 2 |

- **Fix.** Codex's fix is better than the head, but it leaves the second row. The rule that closes both mirrors D9 and D6:
  - PASS only when the successful try began (`EXPORT_TRY_AT`) at or after `busy-released`;
  - "before the clear" only when it returned (`EXPORT_RETURNED_AT`) before `busy-releasing`;
  - anything else ERROR, as a try that spans the clear.

  `busy_failed` already judges by the try's start, for the same reason (D6). So `busy-exported` would carry both times, or there would be two marks. If the answer is Codex's one line, I would not hold the merge for the second row.
- **How likely.** It needs ZFS to export with the handler in place and a pause of about 2 s at the wrong moment.
  - In the `busy` run at this head, the third refusal came back about 2 s before the clear began.
  - By that return and the 4 s wait, the fourth try began about 1.9 s after the clear had returned. The run does not record a successful try's start.

  On a kernel that refuses as it should, neither row can happen.
- **Certainty:** certain of the code path; unlikely on a kernel.

### The questions you asked me to judge

#### D9's fix: the window by start and return (`cut-record.sh:2410-2427`, `:334-340`)

I ran the head's `busy_check` on crafted eight-field rows, with marks at today's epoch (held …535.069182376, releasing …541.075298471):

| the refused try | result |
|---|---|
| begun and refused inside the hold, at times like the kernel run's | PASS, 3 of 3 |
| begun exactly at `busy-held` | PASS, counted |
| returned exactly at `busy-releasing` | ERROR (2) |
| returned 1 µs before `busy-releasing` | PASS |
| returned 1 ns before `busy-releasing` | ERROR: doubles at today's epoch are about 0.24 µs apart, the safe side |
| begun inside the hold, returned after the clear began (Codex's case) | ERROR |
| begun before `busy-held`, or after `busy-releasing` | ERROR |
| return `-`, empty, `x`, `1796378536.5x` or `1e9` | not counted; ERROR |
| start `-` | not counted; ERROR |
| a row in the old seven-field form | not counted; ERROR |
| a tab inside an earlier field, which moves the times | not counted; ERROR |
| a ninth field after the return | counted, PASS. The recorder writes eight |
| begun inside, "returned" before `busy-held` or before its own start | counted, PASS. Only a clock stepped backwards writes such a row (below) |
| one before the hold, one inside, one after the clear began | PASS, 1 of 3 |
| `busy-held` missing | ERROR |

- **Both bounds are on the safe side.**
  - **Lower bound:** `rec_busy` starts the export only once it has seen `busy-held`.
  - **Upper bound:** the return is taken on the line right after `lim` (`:340`), so it comes after the refusal, and a test holds that nothing is put between them. `busy-releasing` is written before `zinject -c` starts.
  - So a counted refusal happened with the handler in place, short of a clock step.
- **No check that the return comes after the start.** A row that breaks this still counts, but only a clock stepped backwards can write one, so I would not add a check. A backward step between the clear's first mark and a refusal's return would fool any check of these times. I did not look for steps on the runners.
- **Codex's fixture is ERROR now** (the test "a refusal that returned after the clear began is not counted", `test_cut_record.sh:1056`).
  - In my end-to-end fixture, a single try began 7 ms after `busy-held`, both clear marks were written during it, and then it was refused. The fixture used the head's `export_pool`, `export_held`, `busy_failed` and `busy_check`, a stand-in `lim` and the real `date`.
  - At this head that gives ERROR, exit 2. The same fixture on 5ff5d74 gives PASS "1 of 1", exit 0.
- **Old rows.** A seven-field row has no return and is not counted (`:1062`). The summary counts lines, so it still reads an old record's refusals. Only `busy_check` judges the times.
- **The new tests** (`:1056-1069`, `:1109-1114`) match the cases above, and each of the D9 plants below fails one of them.

#### N8's fix (`cut-record.sh:418`)

- The processes' field is now squeezed with `tr -s ' \t\n' ' '`, as the fuser field is (`:406`).
- The new test (`test_cut_record.sh:889`) feeds `ps` a tab inside a command's arguments. It gets eight fields with the arguments joined by a space.
- The plant that puts the old `tr` back fails it.
- No field of a row can hold a tab now:
  - mount points come from `/proc/mounts`, which writes a tab as `\011`;
  - the session, the try, the wait and the two times are the script's own.

#### D6, D7 and D8

- **D6.** `busy_failed` is unchanged and still compares the clear with the last try's start (`:2387`). End to end at the head:
  - a clear during the last try gives exit 2 with no verdict;
  - a clear during the fourth try gives exit 1 with `busy_exported`, and the summary reads "a verdict on the retry".
- **D7.** The lower bound is unchanged. The plants that use `>` or drop it are caught.
- **D8.** End to end, five refusals give five rows: try 5 has wait `-` and both times, and the log says "no try after it", before `rig_error`. The summary reads "5 refused tries in busy (5); still busy after every wait in busy (the rig's error)". The plant that drops the row is caught.
- **D5 and N7.** `cut_summary.py` and N7's message are unchanged, and the summary's 11 tests pass.

### Plants

Each was made alone in the head's `cut-record.sh`, run against `test_cut_record.sh`, and restored with `git checkout`.

| plant | result |
|---|---|
| D9: the return's bound dropped | caught, 7 FAIL |
| D9: a return at `busy-releasing` counted (`<=`) | caught, 1 FAIL |
| D9: the bound on the start again, as at 5ff5d74 (`$7 < r`) | caught, 3 FAIL |
| D9: no number check on the return | caught, 2 FAIL |
| D9: the return's time taken after `cat` | caught, 1 FAIL |
| D9: no return time taken | caught, 2 FAIL |
| D9: an unknown return written empty, not `-` | caught, 1 FAIL |
| D9: the row's format with seven fields | caught, 4 FAIL |
| D9: the row without the return's value | caught, 2 FAIL |
| D7: a try at `busy-held` not counted (`>`) | caught, 1 FAIL |
| D7: the start's bound dropped | caught, 1 FAIL |
| D7: no number check on the start | **survives**, harmless as at 5ff5d74: `-`, empty and `x` convert to 0 and fall before the hold |
| N8: tabs kept in the processes' field | caught, 1 FAIL |
| tabs kept in the fuser field (`:406`) | **survives**: no test puts a tab in fuser's output. This commit did not change that line. A tab there moves the times and gives ERROR, never a false PASS |
| D8: no row for the last refusal | caught, 1 FAIL |
| D6: `busy_failed` compares the clear with the return | caught, 1 FAIL |
| D6: a clear at the try's start counted (`<=`) | caught, 1 FAIL |

**N9 (nit).** `busy_failed`'s tests set only `EXPORT_TRY_AT` (`busy_hook`). So the plant that compares the clear with the return is caught only because the return is unset. A D6 case with a try begun before the clear and returned after it would hold the start on purpose.

### Run locally at f5a21bc

- **Shell tests:**
  - `test_cut_record.sh`: 209 ok (6 more than at 5ff5d74);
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
- **shellcheck 0.9.0:** no new note against 5ff5d74 on the two changed files.

### The `busy` dispatch at this head

Run [47328018708](https://github.com/skyzfs/skyzfs/actions/runs/47328018708), on the two amd64 images. I read its artifacts and ran the head's `cut_summary.py` on them:

| image | refused tries begun, into the hold | each refused in | last refusal before the clear began | clear took | exported after the release | result |
|---|---|---|---|---|---|---|
| ubuntu-26.04 | 0.39, 1.65, 3.92 s | 0.13 s | 1.96 s | 0.127 s | 2.19 s | `busy_refused` PASS 3 of 3, `busy_after_release` PASS, exit 0 |
| ubuntu-24.04 | 0.39, 1.63, 3.87 s | 0.11 s | 2.02 s | 0.114 s | 2.11 s | the same |

- **The rows** have eight fields each, with a numeric start and return, and the holds are 6.006 s and 6.003 s.
- **The summary** reads "Busy exports: 3 refused tries in busy (3), each exported when tried again" on both.
- **This is the first kernel run that records the returns,** and it shows them where the design says: far inside the window, with about 2 s to spare.

### The `slog` `sessions` line

- **It passes on all four images again,** in run [47328001441](https://github.com/skyzfs/skyzfs/actions/runs/47328001441), read from the tables:
  - ubuntu-26.04: "2 sessions as committed: 26 of 33 cuts …";
  - ubuntu-26.04-arm: 24 of 30;
  - ubuntu-24.04: 20 of 26;
  - ubuntu-24.04-arm: 25 of 31.
- **The group-40 shape did not occur.** As at 5ff5d74, no committed group in the four `slog` records has nothing dirty and less than 64 KiB written, which is the shape group 40 had at f4ed019. The proxy in `cut_check.py`'s `committed_txgs` is unchanged, so it is still a flake that can come back, as testing's [comment](https://github.com/skyzfs/skyzfs/pull/226#issuecomment-7409146613) says. This pull request does not touch it.

### CI at f5a21bc

Read at 12:25 UTC. Every run is at f5a21bc, and nothing was still running. The times are when each job ended.

| run | result |
|---|---|
| ci [47328001406](https://github.com/skyzfs/skyzfs/actions/runs/47328001406) | green: chart-lint 11:47, shellcheck 11:47, s3-backends 11:56, lint 12:02 (it runs `test_cut_record.sh` and `test_cut_summary.py`), unit-arm64 12:05, test 12:06 |
| coverage [47328001393](https://github.com/skyzfs/skyzfs/actions/runs/47328001393) | green 12:07 |
| e2e [47328001392](https://github.com/skyzfs/skyzfs/actions/runs/47328001392) | green: e2e-tier-a 11:51 |
| cut rig [47328001441](https://github.com/skyzfs/skyzfs/actions/runs/47328001441) | green: the reference 11:46; record and check on ubuntu-26.04 12:17, ubuntu-26.04-arm 12:18, ubuntu-24.04 12:21, ubuntu-24.04-arm 12:24 |
| cut rig, `busy` dispatch [47328018708](https://github.com/skyzfs/skyzfs/actions/runs/47328018708) | green: record and check on ubuntu-24.04 and ubuntu-26.04 11:46, the reference 11:46 |
| cache rig [47328001375](https://github.com/skyzfs/skyzfs/actions/runs/47328001375) | green: the logic 11:46; cache volume on ubuntu-26.04-arm 11:55, ubuntu-26.04 11:57 |
| skyzfs-ci on the push [47327991355](https://github.com/skyzfs/skyzfs/actions/runs/47327991355) | the gate only; its jobs skip a branch with an open pull request |

**I read the cut rig's tables, not only its colour.** I ran the head's `cut_summary.py` on all four artifacts:

- 10 recordings each, all checked and `exit 0`;
- no FAIL, FAILED, ERROR, NOT JUDGED or NOT CHECKED line;
- "Busy exports: none", since `busy` runs by dispatch only.

**Cancelled by the author,** as before: the kernel probe and the cut-daemon, node B, publish, replay, daemon, restore and agent rigs on the pull request, with the push's duplicates. None of them runs a line this commit changed that the cut rig does not run.

### What I could not verify

- **D10 on a kernel.** The pause it needs cannot be made to happen on demand. I showed it only with a stand-in `lim`.
- **Clock steps on the runners.** The window and D10's fix both rest on one clock that does not step backwards during a course.
- **`busy` on arm64.** The dispatch ran the two amd64 images only.
- **gawk.** I did not run it. The `busy_check` expression is plain POSIX awk.
- **The tests I did not run:** the other `tests/kernel/test_*.sh` files. This pull request does not touch them.

---
_Generated by [Claude Code](https://claude.ai/code)_
