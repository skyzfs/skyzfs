## Review of #209 at 536555f (the daemon rig's forced-stop course)

**Ready to merge: nothing blocks.** There are two defects, and neither blocks:
- **D1:** the control's row in `EXPECTED` claims more than the line judges.
- **D2:** a race in the made-up server of `test_daemon_forced.sh` sometimes lets one of its wrong scenarios fail for the wrong reason.

There are four suggestions. The pin is sound on all three images, arm64 included, and its timing bounds have room on both sides. Every plant in the judge is caught, and so is every plant in the recorder, apart from the four listed under "Plants".

I read `git diff origin/zfs-topology...536555f` against the base the pull request records, 240de57, and formed my view from the rig, the judge and the daemon's hooks before I read the description. `zfs-topology` has since moved to 9a53614, which is #208. That change touches only `bins/skyzfs-blkcheck/src/device.rs`, which is in the daemon rig's path filter. No file is in common with this pull request, and the merge is clean. As CLAUDE.md says, the rig run here drove the merge with 240de57, so dispatch the rig on `zfs-topology` after the merge.

### Findings, most severe first

**D1 (defect, does not block): the control's row claims "serve stops in order with 0", and the line does not judge that.**

`ctl_forced_stop_with_a_queue_hold` reads FAIL whenever any one of the pin's thirteen conditions fails. On a queue hold most of them fail whatever the daemon does. For example, the stop lets the read go, so the client has ended before the take-over, and "still waited 2 s after" fails on its own.

As a control of the pin's test, it is fair:
- **It differs from the pin only in where the read is held.** That also decides how the hold is seen: the hook's line on stderr for the store, `held` in the status for the queue. The volume's name differs too. The rest is the same: `--stop-limit-s 2`, the same write and then read at `FS_AT`, the same 600 s hold, the same SIGTERM and the same predicate.
- **It catches the wrong firing that matters most.** Take a daemon that applies the limit to a queue hold as it does to a store hold. It gives exit 11 with its line, `stop_forced 1` and `stop_left 1`, and leaves the read for the take-over. The control then reads PASS, and the judge ends with 1.

It does not catch a partial wrong firing. I ran the rig's own `fs_course`, unchanged, against the made-up server of `test_daemon_forced.sh`, with wrong queue-hold behaviours added. The full wrong firing above read PASS. Each of these read FAIL, which is what `EXPECTED` wants:
- a stop that waits the limit, prints the forced-stop line and then exits 0 (2022 ms);
- a stop that exits 11 with its line after the limit while its status says `stop_forced 0`;
- by reading `fs_course`: a serve that never ends. `serve_wait 60` gives up and returns 1, which reads FAIL.

On the CI runs the control's text does say exit 0 at 257 to 261 ms, with no forced-stop line and `stop_forced 0`. That is evidence in the text of a line, not a judged line. The `has` checks in `test_daemon_forced.sh` on that text check the made-up server, not the daemon.

The fix is one of two:
- Reword the claim to what is judged, as `ctl_g_old_content_after_good_sync` does. For example: "the pin's test then fails, because the stop lets the read go and the client has ended before the take-over".
- Better, judge the orderly stop (S1).

The description says the same thing ("the control must FAIL: serve stops in order with 0").

**D2 (defect in the test harness, does not block): the made-up server says `live` before it sets its TERM trap.**

In `test_daemon_forced.sh`, the server's script writes `live` to `$T/state` on its first line. It sets `trap on_term TERM` only after it has defined `st` and `on_term`.

In two cases the client has already ended when the take-over starts: the `answered` scenario and the queue control. There the rig sends the take-over its SIGTERM a few milliseconds after `serve_start` sees `live`. If the signal comes first, the made-up server dies by it: exit 143, and `stop_forced` still 1 from the serve before.

The `answered` scenario then still reads FAIL, as it should, but for "the next stop" and not for the client that did not wait. So the harness does not reliably pin the condition `[ "$waited" = "still waited 2 s after" ]`. I removed that condition from the pin's predicate and ran the harness five times. It passed twice. The scenario's text was printed in one of those two runs, and it read "the next stop: exit 143, stop_forced 1".

This does not touch the rig, and it cannot turn CI red: every scenario the race reaches wants FAIL anyway. The fix is to move the line that writes `live` to just after `trap on_term TERM`. I tried that in a copy of the harness:
- with the same condition removed, the harness caught it 4 times out of 4, and each time the next stop read "exit 0, stop_forced 0";
- against the rig as it is, the harness passes.

**S1 (suggestion): judge the orderly stop from the control's own run.**

Add a pin such as `pin_queue_hold_stops_in_order`, from the same course, with no extra run time. It would hold when:
- serve exits 0;
- there is no forced-stop line;
- the status says `stop_forced 0` and `stop_left 0`;
- serve ended well before the limit (seen at 257 to 261 ms);
- the client was answered before the take-over, with what was written.

It catches all three cases above. It is also the line that shows the claim B4 makes about the queue hook: a stop lets that hold go.

**S2 (suggestion): the lower time bound can be the limit itself.**

`t0` is taken after `kill -TERM`, and `serve_wait`'s 0.25 s poll can only add to `ms`. The pump starts its clock when it sees the stop (`stop_asked`, in `crates/skyzfs-ublk/src/pump.rs`), which is after the signal. So a daemon that waits its limit reads at least 2000 ms, less the time of one `date`.

The 250 ms of slack accepts a stop that ends up to 250 ms early. One such stop is a limit counted from when the store took the read: in this course the SIGTERM follows that within one 0.25 s look. Take `t0` before the kill and require `ms` at least `FS_LIMIT_S * 1000`. The made-up server's `early` scenario ends at once, so this edge is not tested either.

**S3 (suggestion): read `commands_failed` after the forced stop and after the take-over.**

The pin reads `stop_forced`, `stop_left` and `state` from the forced serve, but not `commands_failed`. `pin_commands_failed e` reads that count only at the end of the hold course.

Take a forced end that tries to commit or abort the held tag on its way out, and the driver refuses. It would still leave the read for the take-over, and it would pass every condition here. Only `commands_failed` would show it. The fix is two `vol_stat` reads in the predicate.

**S4 (suggestion): give the made-up server one wrong thing per scenario.**

The `notforced` scenario sets both `stop_forced 0` and `stop_left 0`. So the harness passes with either condition removed from the predicate (plants r03 and r04 below). Two scenarios, one for each count, would pin both.

The client's exit status (`crc = 0`) is not pinned on its own either (plant r13). A client whose read fails leaves `got` empty, since the rig empties it first, so `cmp` fails as well. That condition is close to redundant, so this one is a judgement call.

### The questions I was asked to judge

**(1) Is the control fair?** As a control of the pin's test, yes; see D1. It would fail if the limit fired on a queue hold in full. Its claim that the stop is orderly is not judged.

**(2) The timing tolerance.**

The pin wants `ms` between `limit*1000 - 250` and `limit*1000 + 5000`, that is 1750 to 7000 ms. Measured on this pull request's run 47168515144:

| image | `ms` | margin under 7000 |
|---|---|---|
| ubuntu-24.04 | 2269 | 4.7 s |
| ubuntu-26.04 | 2283 | 4.7 s |
| ubuntu-26.04-arm | 2287 | 4.7 s |

Up to 250 ms of each overshoot is the poll.
- **Lower bound.** It rules out a stop that ends for another reason. The made-up server's `early` scenario is caught, and so is plant r01. S2 would tighten it.
- **Upper bound.** It is about eighteen times the observed overshoot, so CI jitter is not a worry, and the arm runner is no slower here. It is tight enough to reject the default limit of 10 s, so it shows `--stop-limit-s` was applied. The `late` scenario (limit + 6 s) is caught, and so is plant r02.
- **A hang.** The upper bound does not need to catch it: `serve_wait 60` does, and the line reads FAIL with "serve did not end in 60 s".

**(3) What B4 promises beyond the exit code.** The pin judges:
- exit 11 with its line;
- `stop_forced 1` and `stop_left 1`, and a volume that is not failed;
- the device QUIESCED;
- the client still waiting 2 s later;
- the take-over answers the held read with the bytes of the acknowledged write before it, with client exit 0 and `cmp`;
- the next stop is orderly, with exit 0 and `stop_forced 0`.

So no acknowledged write is lost on the path driven. The gaps:
- `commands_failed` (S3).
- A write held at a forced stop, and several held requests. The store's hook holds reads only, and the description lists both as not done. Neither is a defect of this pull request.

**(4) Tables, exit codes, workflow.**
- **On the stand-in**, both rows have `WAITING` as the stand-in's expected result. The rig writes WAITING with a reason ("the stand-in has no test hooks..."), and the run shows it on 24.04 and 26.04.
- **On the daemon**, the judge treats these lines like the other rows:
  - WAITING is the rig's error (2);
  - an NA that `EXPECTED` does not name is the rig's error (2);
  - a missing line is the rig's error (2);
  - a flip of either row is a verdict (1).

  `test_daemon_check.py`'s new class `ForcedStop` tests WAITING on the daemon, a pin that FAILs and a control that PASSes.
- **In `fs_course`**, the rig's own failures return 2 and so read ERROR:
  - a volume not served (a build without the hook);
  - the write before the read failing;
  - the hold not seen in 30 s.

  A serve that does not end in 60 s, or a take-over that does not become ready, returns 1. That is a verdict on the daemon, which is right.
- **The workflow** gains one step in the unit job, `bash tests/kernel/test_daemon_forced.sh`. Path filters and concurrency are unchanged. That job installs nothing, so no apt-fallback step is needed.
- **`NOT_RUN`**, which `control_check.py` imports, is unchanged.

### Plants

Each plant was made by exact replacement in a worktree at 536555f, followed by the test, then the file was restored. The Python bytecode cache was cleared before and after each, and bytecode writing was turned off.

**Judge** (`daemon_check.py`, run with `test_daemon_check.py`):

| plant | result |
|---|---|
| control expected PASS | caught |
| pin expected FAIL | caught |
| the pin's `WAITING` on the stand-in removed | caught |
| the control's `WAITING` on the stand-in removed | caught |
| the pin put in check g | caught |
| the pin put in `WAITS_FOR_THE_DAEMON` | caught |

**Recorder** (`daemon-rig.sh`, run with `test_daemon_forced.sh`). Each plant either removes one condition from `fs_course`'s last test or changes which hook a course uses:

| plant | result |
|---|---|
| r01: no lower time bound | caught (`early`) |
| r02: no upper time bound | caught (`late`) |
| r03: no `stop_forced 1` | **survives** (S4) |
| r04: no `stop_left 1` | **survives** (S4) |
| r05: no "not failed" | caught |
| r06: no QUIESCED | caught |
| r07: no "the client still waited 2 s" | **survived** the plant run; with the made-up server as it is, the harness passed 2 of 5 times (D2) |
| r08: no check of the data read | caught |
| r09: no "the next stop exits 0" | caught |
| r10: no "the next stop says `stop_forced 0`" | caught |
| r11: no check of the forced-stop line | caught |
| r12: no exit 11 | caught |
| r13: no client exit 0 | **survives** (S4) |
| r14: the control holds in the store | caught (control PASS) |
| r15: the pin holds in the queue | caught (pin FAIL) |
| r16: the control with no hook | caught (the rig's error) |

### CI on 536555f

**The daemon rig** ran as run 47168515144. I read the table in each job's log.

| job | pin | control |
|---|---|---|
| ubuntu-24.04, daemon | PASS, exit 11 at 2269 ms | FAIL, exit 0 at 257 ms |
| ubuntu-26.04, daemon | PASS, exit 11 at 2283 ms | FAIL, exit 0 at 260 ms |
| ubuntu-26.04-arm, daemon | PASS, exit 11 at 2287 ms | FAIL, exit 0 at 261 ms |
| ubuntu-24.04, stand-in | WAITING, with its reason | WAITING, with its reason |
| ubuntu-26.04, stand-in | WAITING, with its reason | WAITING, with its reason |

- **Each daemon PASS also reads:**
  - `stop_forced 1, stop_left 1, state waiting`;
  - QUIESCED, with the client still waiting 2 s later;
  - client exit 0 after the take-over, with what was written;
  - the next stop: exit 0, `stop_forced 0`.
- **Each control** ended before the take-over: the client had ended (exit 0) at 225, 235 and 559 ms.
- **The unit job** ("the table and its judge (no kernel)") passed.
- **Other runs green:** `ci.yml` (lint, shellcheck, test, unit-arm64, s3-backends, chart-lint), coverage, e2e and the kernel probe, all on 536555f.

The replay rig, run 47168515046, was cancelled after about 38 s. The description gives the reason: none of the files it runs changed. I checked this. None of `replay-rig.sh`, `replay_check.py`, `replay_daemon.py`, `hole-rig.sh`, `replay_hole.py` or the `test_replay*.py` sources or imports a file this pull request changes. Whether that is enough is the lead's call.

The push runs of skyzfs-ci, the agent rig and the power-cut rig on the branch were also cancelled. They were pushes from before the pull request opened, and the pull request's own `ci.yml` run covers fmt, clippy and the tests.

### Run locally

- `python3 tests/kernel/test_daemon_check.py`: 98 tests, OK.
- `bash tests/kernel/test_daemon_forced.sh`: all passed.
- These passed as well:
  - `test_daemon_refused.sh` and `test_daemon_fetch.sh`, which also take functions from `daemon-rig.sh`;
  - `test_c_evidence.sh` and `test_looks.sh`;
  - `test_klog.sh`, `test_zfs_stuck.sh`, `test_devnode.sh`, `test_ublksrvd_look.sh` and `test_blktrace.sh`.
- The local shellcheck is older than CI's and only gives info-level notes. CI's shellcheck job is green.

### Notes on the description

- **Runner coverage.** It says "one run on the daemon, on ubuntu-26.04 only" and that the timing "has not been seen on a slow runner". This pull request's own run answers both: 24.04, 26.04 and 26.04-arm, all within 2269 to 2287 ms.
- **Status version.** It names status version 22. The base is now at version 23. The rig reads no `status_version`, so nothing depends on it.

---
_Generated by [Claude Code](https://claude.ai/code)_
