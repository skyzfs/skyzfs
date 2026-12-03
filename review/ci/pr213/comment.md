## Review of #213 at 54f774c (the forced stop's follow-ups from #209's review)

**Ready to merge: nothing blocks.** I found no defect in the rig, the judge or the harness. There is one suggestion, about a timing margin in the harness, and two notes on the description.

Every answer to #209's review holds:
- **D1:** the control's text now says what it judges, and the new pin judges the orderly stop.
- **D2:** with the "client still waited" condition removed, the harness catches it every time.
- **S1:** the new pin is a real orderly-stop pin, and it fails all three partial wrong firings that D1 listed.
- **S2:** the lower bound is now the limit itself.
- **S3:** `commands_failed` is read after the forced stop and after the take-over, and is 0 both times on the kernel.
- **S4:** each scenario of the made-up server now has one wrong thing. Every condition of both predicates is caught by its own scenario.

I read `git diff 85f2cd8...54f774c` and formed my view from `daemon-rig.sh`, `daemon_check.py`, `test_daemon_forced.sh` and the daemon's code before I read the description. The pull request records 85f2cd8 as its base. `zfs-topology` has since moved to 826491b, which is #211. That change touches none of these files and does not touch the daemon: it changes `bins/skyzfs-nodeb` and the cut and cache rigs. The merge is clean. The daemon is unchanged since 85f2cd8, so the rig run here also holds for the current base.

### Findings

**Defects:** none.

**S1 (suggestion): the `early` scenario ends 40 to 100 ms before the look of `serve_wait` that would read it as on time.**

At `tests/kernel/test_daemon_forced.sh:66`, the made-up server sleeps 1.65 s and then exits 11. `serve_wait` (`tests/kernel/daemon-rig.sh:224`) looks once at once and then once every 0.25 s.
- **When the server ends.** I ran the scenario 15 times with a copy of `serve_wait` that looks every 10 ms. The made-up server ended 1664 to 1728 ms after `t0`. The variation comes from its TERM trap, which runs only after the loop's current `sleep 0.05` ends.
- **When the rig sees it.** With the rig's own `serve_wait`, every one of 70 readings came at the eighth look: 1769 to 1829 ms.
- **What can go wrong.** A trap that runs about 50 to 100 ms later than in these runs is seen at the ninth look, at about 2020 ms. The rig then reads the early stop as PASS. The harness's two checks of `early` (lines 256 and 257) fail, and the unit job goes red with nothing wrong in the rig or the daemon.
- **How likely it is.** I did not see it in 40 runs of the harness and 41 runs of plants, ten at a time, with a load average of up to 12 on 4 CPUs. So it is unlikely, but the margin is narrow.
- **The fix.** Use `sleep "$((limit - 1)).55"`. The server then ends at about 1.56 to 1.63 s, well before the eighth look.
- **The other side is harmless.** If a run reaches the seventh look (about 1.52 s), `early` still fails as it should, and both checks still pass. Only the plant that puts back the old 250 ms of slack would go uncaught in that run.

I am sure of the mechanism. I cannot measure the rate of the flake on a CI runner from here.

### The questions I was asked to judge

**(1) `pin_queue_hold_stops_in_order` (`tests/kernel/daemon-rig.sh:2408`).**

It is a real orderly-stop pin. It holds only when all of these hold:
- the exit is 0;
- there is no forced-stop line;
- the status says `stop_forced 0`, `stop_left 0` and `commands_failed 0`, and the volume is not failed;
- `ms` is under 1000;
- the client had ended with exit 0 before the take-over, and read what was written;
- the take-over's stop gives exit 0, `stop_forced 0` and `commands_failed 0`.

It fails each partial wrong firing that D1 listed:
- **The limit waited, then exit 0.** `ms` is at least 2000, so the pin fails. The scenarios `qslow` and `qline0` show this.
- **Exit 11 while the status says `stop_forced 0`.** `rc` is not 0, so the pin fails. The scenarios `qstatus0` and `qrc11` show this.
- **A serve that never ends.** `FS_ORDER_V=1` is set before the kill (line 2374), so when `serve_wait 60` gives up, the pin reads FAIL. The judge then ends with 1, a verdict and not a rig error. The control still reads its expected FAIL in that case, which is why the pin is needed. I checked this one by reading; no scenario runs it, since it would cost about 90 s.

**Is half the limit right?**
- **What it allows in practice.** Because of the 0.25 s look, `ms < 1000` means the stop must be seen by the fourth look, at about 0.75 s.
- **What the daemon took.** On this run it was seen at the second look: 257, 261 and 266 ms on 24.04, 26.04 and 26.04-arm. #209's run read 257 to 261 ms. So the stop ended within about 0.27 s, and there are two looks of room, about 0.5 s, before the pin fails.
- **The other side.** Any stop that waits the limit reads at least 2000 ms.

The bound fits the runners, the arm64 runner included.

**The client's status, `[[ $waited = "had ended (0 "* ]]`.**
- **It is not too loose.** `waited` is built in the same function (line 2393) from the client's status file, which holds the exit status and then the time ("0 537"). The pattern matches exit 0 and nothing else.
- **It does depend on the wording of that sentence and the file's layout.** A change to either makes the pin read FAIL. It cannot make it read PASS by mistake.
- **It is pinned on its own.** The scenario `clientfail` on the queue, and my plant that drops the `0` from the pattern, both show this.
- Splitting the file into two variables would be tidier, but it is not needed.

**(2) `commands_failed 0` after the forced stop and after the take-over.**

Pinning 0 is right. It follows from the design, not from the hook.
- **What the counter counts.** `commands_failed` counts the queue's commands that the driver ended with a result other than OK and other than its abort at a stop (`count_unfetched`, `crates/skyzfs-ublk/src/pump.rs:734`).
- **The forced end issues nothing for the held read.** It leaves through `last_flush` (`pump.rs:896`), which only hands over the commits already made. The held read's fetch completed when it arrived, so no command for its tag is outstanding.
- **A refusal would change the exit.** If the driver refuses a commit or fetch at that hand-over, the end becomes `CommitRefused` or `FetchRefused` (`driver_refused`, `pump.rs:715`), that is exit 8 or 9, not 11. So once exit 11 is required, the count could only move for a command of another kind.
- **The take-over is ordinary.** It receives the read again as an ordinary fetch. Any refusal of its start or of its stop would show as exit 9 or 8.
- **So the reads guard something narrow but real.** They catch a forced end, or a take-over, that fails a command outside the pump's classification. That is the rig's general rule (M1.3aa, `pin_commands_failed_zero_*`) applied at these two points. A cache volume whose read waits on object storage takes the same path.
- **On the kernel.** All three images read `commands_failed 0` after the forced stop and `commands_failed 0` at the next stop.

**(3) The `early` edge.**
- **A correct daemon cannot be read as early.** `t0` is taken before the kill, at `daemon-rig.sh:2375`. The pump starts its clock at the wait that brings the stop (`pump.rs:811`), which is after the signal. `serve_wait` can only add time. So a daemon that waits its limit reads at least 2000 ms, and in fact 2271 to 2285 ms on this run.
- **The harness can flake on the other side.** See S1.

**D2.**
- **The plant.** With `[ "$waited" = "still waited 2 s after" ]` removed, the harness caught it 10 times out of 10. Each time `answered` was the only line that failed.
- **The loop.** The unchanged harness passed 30 of 30 runs, in three rounds of ten in parallel.
- **The discarded round.** One further round of ten failed together. All ten failed in the same few scenarios at the same moment, each with the rig's own error: the made-up server did not say `live` in 5 s, or the hold was not seen in 30 s. Another build was loading the shared machine at the time. The next round of ten, under the same load, passed. I count that round as a stall of the machine, not of the harness.

**S4 and the plants.** Each plant replaced exactly one condition in a copy of `fs_course` with `true` and then ran the harness. Every plant was caught. In each case only the scenario meant for that condition failed.

| plant | caught by |
|---|---|
| forced pin: `rc` 11 / line / `ms ≥ limit` / `ms ≤ limit + 5 s` | `exit3` / `noline` / `early` / `late` |
| forced pin: the old bound `limit − 250` put back | `early` |
| forced pin: `stop_forced 1` / `stop_left 1` / `commands_failed 0` | `notforced` / `notleft` / `cmdfail` (r03, r04 of #209 now caught) |
| forced pin: not failed / QUIESCED / still waited | `failed` / `live` / `answered` (r07, 10 of 10) |
| forced pin: client exit 0 / data / next stop 0 / `stop_forced 0` / `commands_failed 0` | `clientfail` (r13 now caught) / `lost` / `stop1` / `forced2` / `cmdfail2` |
| orderly pin: `rc` 0 / no line / `ms` / `stop_forced 0` / `stop_left 0` / `commands_failed 0` | `qrc11` / `qsays` / `qslow` / `qflag` / `qleft` / `qcmdfail` |
| orderly pin: not failed / client ended with 0 / data / next stop 0 / `stop_forced 0` / `commands_failed 0` | `qfailed` / `qkeep` and `clientfail` / `qlost` / `stop1` / `qforced2` / `cmdfail2` |
| orderly pin: `"had ended ("` without the `0` | `clientfail` on the queue |
| the orderly pin recorded from the control's status | the daemon's wiring line |
| `FS_ORDER_V=1` removed | 17 lines (they read 2, ERROR) |
| the stand-in's WAITING line for the orderly pin removed | the stand-in's wiring line |

In the judge, each of these plants was caught by `test_daemon_check.py`:
- the new pin's expected result set to FAIL;
- its WAITING on the stand-in removed;
- its check letter changed;
- the row removed;
- the control's old text put back.

### CI on 54f774c

**The daemon rig, run 47195050467.** I read the tables in the summaries and the logs.

| job | `pin_forced_stop_ends_11` | `ctl_forced_stop_with_a_queue_hold` | `pin_queue_hold_stops_in_order` |
|---|---|---|---|
| ubuntu-24.04, daemon | PASS: exit 11 at 2271 ms | FAIL, as expected | PASS: exit 0 at 257 ms, client ended (0, 537 ms) |
| ubuntu-26.04, daemon | PASS: exit 11 at 2283 ms | FAIL, as expected | PASS: exit 0 at 261 ms, client ended (0, 553 ms) |
| ubuntu-26.04-arm, daemon | PASS: exit 11 at 2285 ms | FAIL, as expected | PASS: exit 0 at 266 ms, client ended (0, 557 ms) |
| ubuntu-24.04, stand-in | WAITING, with its reason | WAITING, with its reason | WAITING, "it cannot hold a read in its queue" |
| ubuntu-26.04, stand-in | WAITING, with its reason | WAITING, with its reason | WAITING, "it cannot hold a read in its queue" |

- **The daemon rows also read:**
  - after the forced stop: `stop_forced 1, stop_left 1, state waiting, commands_failed 0`;
  - after the orderly stop: `stop_forced 0, stop_left 0, state waiting, commands_failed 0`;
  - QUIESCED in both cases;
  - the next stop: exit 0, `stop_forced 0, commands_failed 0`.
- **The judge.** Every job says "Every pin and every control is as the table `EXPECTED` ... has it", and the judge step exited 0.
- **Against #209's run 47168515144,** each daemon summary has one more PASS row and each stand-in summary one more WAITING row.
- **The unit job,** "the table and its judge (no kernel)", passed. It ran `test_daemon_forced.sh` in 3.5 min.
- **Other runs.** `ci.yml` (lint, shellcheck, test, unit-arm64, s3-backends, chart-lint), coverage and e2e are green.
- **The cancelled runs.** The replay rig and the kernel probe were cancelled by the author. I checked that neither workflow runs or imports any of the four files changed here.

### Run locally

- `python3 tests/kernel/test_daemon_check.py`: 100 tests, OK.
- `bash tests/kernel/test_daemon_forced.sh`: all passed (see D2 for the loop).
- These passed:
  - `test_daemon_refused.sh`, `test_daemon_fetch.sh` and `test_c_evidence.sh`, which take functions from `daemon-rig.sh`;
  - `test_looks.sh`, `test_klog.sh`, `test_zfs_stuck.sh`, `test_devnode.sh`, `test_ublksrvd_look.sh` and `test_blktrace.sh`;
  - every other `tests/kernel/test_*.py`, except `test_restore_check.py`. That one failed only because the shared machine I ran on has a stray `/alt/skzcut`, and this pull request does not touch it.
- The local shellcheck (0.9) gives info-level notes only. CI's shellcheck is green.

### Notes on the description

- **The S2 edge is pinned, not "only tested in part".** The description says `ms` lands "between about 1.65 and 1.95 s" and that the old bound "would have caught it only some of the time". Neither is so. The eighth look comes after seven sleeps of 0.25 s, so `ms` is never below 1750: it was 1769 to 1829 in 70 readings. The old bound therefore never fails `early`, and putting it back is caught on every run, as the description's own 3 of 3 shows. The real risk is on the other side; see S1.
- **"`commands_failed 0` at a forced stop is an assumption until the rig runs it on the kernel."** This run answers it: 0 after the forced stop and 0 after the take-over, on all three images. The reason it holds is under (2).
- **CLAUDE.md's PASS counts.** The line on check e in CLAUDE.md gives counts of PASS. The lead may want to bump them by one on the daemon after the merge, since this adds one PASS on the daemon and one WAITING on the stand-in.

---
_Generated by [Claude Code](https://claude.ai/code)_
