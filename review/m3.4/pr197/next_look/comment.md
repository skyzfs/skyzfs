## Next look at #197: 441713a (from b47095b; base `zfs-topology` 9666ce1)

I read the diff b47095b..441713a and `tests/kernel/blktrace.sh` before the answers. I then read the artifacts of the held-request rerun at 860b37e and of the store-delay jobs at 860b37e and 441713a, all three images each, from the files and not the colours.

**Verdict: nothing blocks.** B1 is fixed, and the rerun shows the arm write course right. N1's judge now has a control that can fail and a ceiling on the kept connection. All six of the first look's surviving plants are caught. Below are four gaps (G1–G4) and three nits. None needs a rerun before merging.

### B1: fixed

How the hold is now read: `hold_times` takes the first `block_rq_issue` whose rwbs has the course's letter and whose sectors cover the held sector. It pairs that with the first `block_rq_complete` of the same letter and the same `start + n`. I checked this against the kernel and the traces:

- **Direction.** `blk_fill_rwbs` writes `R` only for a read and `W` only for a write. Flushes (`FF 0 + 0`, about 900 to 1350 per write trace) and readahead (`RA`) fall where they should. The write traces also hold the import's label reads of sector 312 (`R 312 + 8`), and the `W` test skips them.
- **Merging and the window.** The daemon's `MAX_IO_BYTES` is 1 MiB, so no request can start more than 2048 sectors before the held one. The 8191-sector window is ample. The filter is on `dev` as `major << 20 | minor`, which is the kernel's dev_t.
- **Order.** The trace is on before `zpool events -c` and the import, so it cannot start late. The daemon's hold is armed at `serve`, before the trace. In the write course nothing writes the exported pool in that gap. In the read course only udev's probe of the new device reads in that gap, and in all three runs the covering read was the application's. A request that stood in for the held one would also show itself in the record, as a duration near 0 s instead of `HOLD_S`.
- **The traces themselves.** In each of the six, exactly one issue covers the held sector:
  - read: `R 9248/9184/9272 + 256` by `gnudd`/`dd`/`gnudd`;
  - write: `W 312 + 8` by `z_null_iss`.

  There are no `LOST` lines. Each trace has the same number of issues as completions (read 167/242/120, write 1278/949/1392), and every line parses.

| run 46986935767 (860b37e) | 26.04 | 24.04 | 26.04-arm |
|---|---|---|---|
| `read_held` | -0.0 s → 660.0 s | -0.0 s → 660.0 s | -0.0 s → 660.0 s |
| `write_held` | 20.0 s → 680.0 s | 10.8 s → 670.8 s | 18.3 s → 678.3 s |
| write timeline: `held` 0 through | t=15 (`in_flight` 0) | t=0 (`in_flight` 8) | t=15 (`in_flight` 7) |
| write timeline: last sample | t=688, `held` 0 | t=671, `held` 0 | t=688, `held` 0 |
| writer's longest gap / deadman ereports (write) | 660 s / 7 | 660 s / 7 | 660 s / 7 |
| `courses_run` | 2 of 2 | 2 of 2 | 2 of 2 |

On arm the in-flight count was 10 and 7 at the first two samples while the trace said nothing was held. That is the misreading B1 was about, and it no longer ends the sampling. The old failure cannot recur as long as the trace works: the loop stops only once the held request's completion is in the trace (and the reader has ended), or once 300 s pass with no covering issue, or at the cap of `(HOLD_S + 600) / 15` samples. The held write came 10.8 to 20.0 s after the import.

The "never issued in 300 s" guard is real. Only a request of the right direction covering the sector counts, so ordinary I/O cannot trip it. The trace needs no package: it uses the kernel's tracefs, it worked on arm, and the job has its `apt-fallback` step. The course was not dispatched at 441713a. I agree with the answer that it does not need to be: the loop at 860b37e broke on a completion it had read from the file, so the last reading, taken before the trace was off, already had it.

### N1: the control and the ceiling

**The control fails when it should.** Removing or bending it is caught by `test_a_control_not_caught_is_exit_1` (exit 1 asserted): always CAUGHT, SAME dropped from exit 1, judged on the `before` phase (the old control), or inverted. Judging it on the `delayed` phase or against MS/2 is caught by `test_a_delayed_store_passes`. On real data I took the 441713a 26.04 artifact and replaced its half phase with its delayed phase. The judge then gives exit 1, `ctl_half_delay SAME (at 5 ms: the least of 60 waited 10.61 ms)`.

**The ceiling** (`pin_delay_not_doubled`, kept median < 1.5 × MS) is right, with room on both sides:
- the kept medians were 10.41, 10.75 and 10.81 ms at 860b37e, and 10.77, 10.75 and 10.79 ms at 441713a, against 15;
- the same artifact with every MinIO GET 10 ms longer gives exit 1, `kept connection median 20.77 ms, against 15`;
- 90 ms longer gives exit 1 at 100.77 ms.

**D3: the plant table, rerun on 441713a.** One change at a time on copies of the judge, with results copied from the output file:
- the first look's 23 plants: **23 caught** (17 before);
- the six that survived then are now caught as follows:
  - P7 (host bound at MS): `test_the_host_is_held_under_half_the_delay (host=5.0)`;
  - P9 (store bound at MS): `test_a_store_slow_by_itself_is_the_rigs_error (before=5.0)`;
  - P14 (`premise_reuse` as `> 1`): `test_premises (connects=0)`;
  - P17 (SAME not in exit 1): `test_a_control_not_caught_is_exit_1`;
  - P4b and P21 (the pin skipping the 4 MiB GETs or the new connections): `test_one_get_under_the_delay_fails_whichever_kind (kind='large')` and `(kind='small')`.
- Dropping a kind from `STORE` is now a FAIL and no longer a KeyError in the fixture.
- 19 new plants on the control, the ceiling, the argument and parse checks and the premises: **18 caught**. The survivor is G4.

### Gaps, not blocking

**G1. `held-pool-obs.sh:335`, `:349-351`: an empty or unreadable trace reads as "never issued to the device in 300 s".** Suppose the trace has no events (a filter that matches nothing, `cat` gone) or the file is missing (`hold_times` fails, then the `- - -` fallback). The course still counts as run and exits 0. If the hold did begin, the sampling also ends at 300 s, in the middle of it, which is B1's shape in a degraded case. The record would say "never issued", which is wrong, and "the reader had not ended 120 s after the sampling", which is right. A positive control comes free: each trace had 120 to 1392 requests in its window. Record in `<course>_held` how many requests the trace saw, and record 0 as the course's own error rather than as "never issued".

**G2. `skyzfs-store-delay.yml:77` accepts `gets` 1 and 2, and with them the judge returns a false exit 1.** The kept series' first GET opens the connection and waits about 2 × MS (20.35 to 20.66 ms in the six jobs), and the ceiling's median (`:123-124`) includes it. I cut the 441713a 26.04 artifact to its first N transfers of each kind:
- `--count 1`: exit 1, `pin_delay_not_doubled FAIL (kept connection median 20.43 ms, against 15)`, and `ctl_half_delay SAME (the least of 3 waited 10.36 ms)`;
- `--count 2`: exit 1, ceiling at 15.54 ms;
- `--count 3`: exit 0.

Either require `gets` ≥ 3, or take the ceiling over the kept series without its connecting GET (the one with `connects` 1).

**G3. `store_delay_check.py:132-133`: the control's second claim rests on a margin of 0.08 ms, and a half phase with no delay passes.**
- **The kept-connection claim.** The docstring and the description say the control shows "that it looks at the kept connection". In the half phase, the fastest new-connection GET waited 10.08, 10.45 and 10.46 ms at 860b37e, and 10.19, 10.41 and 10.18 ms at 441713a, against 10. I made that GET 0.3 ms faster (10.19 → 9.89) in the 441713a 26.04 artifact and ran a judge whose rule skips the kept series. It passed with exit 0, CAUGHT through `small #20 at 9.89 ms`; on the data as it is, the same judge gives exit 1, SAME. The unit tests catch that judge (P5b), so the code is pinned. The control line alone does not show it.
- **A half phase with no delay.** The same artifact with its half phase replaced by its `before` phase gives exit 0, CAUGHT. Only `minio.sh delay`'s qdisc check stands between this and a run.
- **Suggested fix.** Add a premise that the kept median at MS // 2 is at least MS // 2 (5.32 to 5.69 ms against 5 in the six jobs). Also put per-kind counts in the control's words (`small-reuse 19, small 0, large 0`).

**G4. `store_delay_check.py:89-90`: the tests do not pin that `premise_reuse` covers every phase.** Restricting it to the delayed phase passes all 14 tests. In a run, a half phase whose kept series opened a connection per GET would wait about MS, and the control would read SAME. That is exit 1, a verdict against the delay, where the code as written gives exit 2. One more `subTest` with the half phase's `reuse_connects=1` covers it.

### Nits

- **D7, as answered:** "a judge that cannot read its files … exit 2 with a line in the summary"; the description says the same for "an argument the judge cannot use". `main()` returns 2 on those paths (`:170`, `:173`, `:181`) before it writes the summary. I ran it with a missing `--half` file and with `--delay-ms 1`: exit 2 and no summary file in either case. The workflow checks the arguments first, so only an unreadable or unparsable phase file is left. Write the table's head on that path, or drop the claim.
- **D6, as answered:** "The header and the workflow say so". `skyzfs-held-pool.yml` is not in the diff and still says "the job is green unless the script could not set up". The description says the same. A run in which both courses end early, for example with no block trace, is now red. One line in each would match the script's header.
- The B1 thread's answer and the description say the hold is the first covering request "after the import". The trace starts before the import, and the times count from a point after the reader has started, hence the read course's "-0.0 s". This is wording only.

### Checked, as claimed

- **D4:** `lim 120 sync -f` on the target (`:265`).
- **D5:** the writer's loop also ends on `stop-all` (`:196`).
- **D6:** `courses_run N of M`, and exit 2 when no course ran (`:407-408`).
- **D7:** a failed `minio.sh up` and a failed `delay` or probe in any phase give exit 2 with a summary line; 64 stays for no netem. `probe` cleans up through its `EXIT` trap, checks `kill -0` on the host server, and now waits for it.
- **The nits from the first look:** all as listed in the answers.
- **Judge tests:** `python3 -I tests/bench/test_store_delay_check.py` gives 14 tests OK. They also ran in `ci`'s lint job ("Ran 14 tests").
- **Shell checks:** `shellcheck -x` (0.9.0) is clean on `held-pool-obs.sh`, `minio.sh` and `blktrace.sh`, and `bash -n` is clean on all three.
- **The automated review's nine threads** (signed Gemini): all resolved, and each answer matches the code:
  - the pid check in `in_minio`;
  - delays held to 0–999 ms with the escaped regex;
  - the probe's trap and its wait;
  - `--count` and `isfinite`;
  - `stop-all`;
  - the `+ 4096` guard (it tests the DVA's asize, which equals psize rounded up on this uncompressed, single-device pool);
  - the trace replacing the count;
  - the trace being off before the last reading.

  Its review of 441713a raises nothing new.

### CI at 441713a

Read at 23:37 UTC. **Still running: `coverage`.** Everything else had finished:
- **Store delay at 441713a:** run 46994369620 on 26.04 and 26.04-arm, and push run 46994356426 on 26.04. Exit 0 on each, with every premise holding:
  - the least delayed GET waited 10.61, 10.64 and 10.63 ms;
  - the kept medians were 10.77, 10.75 and 10.79 ms;
  - `ctl_half_delay` was CAUGHT with 19 GETs under 10 ms, all on the kept connection (its least 5.52, 5.55 and 5.53 ms);
  - the host medians were 0.34, 0.45 and 0.31 ms.
- **`ci`:** `lint`, `test`, `unit-arm64`, `s3-backends` and `chart-lint` succeeded. `e2e-tier-a` succeeded too. `skyzfs-ci`'s three jobs were skipped because the pull request is open.
- **The held-request course:** not dispatched at 441713a. Its last run is the 860b37e run above.

---
_Generated by [Claude Code](https://claude.ai/code)_
