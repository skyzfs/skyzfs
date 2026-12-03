## Last look at #197: 0ff666a (from 441713a; base `zfs-topology` 9666ce1)

I read the diff 441713a..0ff666a before the answers. It touches five files: the held course's script, the judge, the judge's tests, the held-pool workflow's header, and the store-delay workflow's `gets` check. Nothing else changed.

**Verdict: nothing blocks, and it can merge.** CI on 0ff666a is green, including this head's run of the held course. G1 to G4 and the three nits are done as the answers say. I checked each against the code, the tests, the plants, real artifacts and this head's runs. One residual of G1 is below. It is not a blocker and I do not ask for it before merging.

### G1: done

- **How the count works.** `hold_times` now also prints how many requests the trace holds, and every `<course>_held` line ends with "(N requests traced)".
- **An empty trace is the course's own error.** With N = 0 the line says "the block trace saw no request in its window: the course's own error, not counted as run". The course returns 3, so `RAN` does not count it and it is not "ended early". If every course ends this way, `courses_run 0 of M` and exit 2. The workflow's header now says so.
- **Checked locally.** I ran `hold_times`, taken from the script, on four traces:
  - an empty trace: `- - - 0`;
  - a missing file: a traceback, then the fallback `- - - 0`;
  - the 860b37e arm write trace: `312+8`, 1392 requests;
  - the same trace cut before the held write: `- - - 941`.
- **Residual, not blocking.** A trace that stops partway still counts as a run. The cut trace above would be recorded as "never issued to the device in 300 s, by the block trace (941 requests traced)", because the count includes the requests from before the import. `cat` would have to die before the held request is issued: at once in the read course, 10 to 20 s in for the write. So this is unlikely. If it is ever wanted, printing the time of the last traced request would show it.

**This head's run of the course.** Push run 46997088630 on 26.04 gave `courses_run 2 of 2`. From its artifact:

| | read | write |
|---|---|---|
| `<course>_held` | -0.0 s → 660.0 s after the sampling began (sectors 9264+256), **129 requests traced** | 19.3 s → 679.3 s (312+8), **1340 requests traced** |
| the trace | 129 issues, 129 completions, no `LOST` line; one issue covers the sector (`gnudd`'s 128 KiB read) | 1340 issues, 1340 completions, no `LOST` line; one issue covers it (`z_null_iss`'s 4 KiB write) |
| timeline | `held` 1 at 44 of 45 samples, then 0 at t=672 | `held` 0 at t=0 and t=15, 1 from t=30 to t=672, 0 at t=687 |
| application, writer | the read exited 0 after 660 s and its data matched; the writer's longest gap was 1 s | the writer's longest gap was 660 s (2785 files, 0 failed) |
| events, kernel log | 6 deadman ereports and 1 delay; no I/O error, timeout or abort | 7 deadman ereports and 1 delay; no I/O error, timeout or abort; `txg_sync` reported blocked twice |
| scrub after | clean | clean |

Each record's count equals the number of issue lines in its trace. The figures match the 860b37e run on 26.04, where the write went from 20.0 s to 680.0 s.

### G2: done

- **The connecting GET is left out.** `kept_median` drops it (`connects` 1), and the ceiling and the new premise both use it.
- **Too few GETs is refused.** The judge refuses `--count` under 3 with exit 2 and a summary line, and the workflow takes `gets` from 3 to 9999.
- **My variants, on the new judge.** I took the first N transfers of each kind from the 441713a 26.04 artifact:
  - `--count 1` and `--count 2`: exit 2, and the summary reads `**Exit 2**: nothing judged: the count must be at least 3 (a kept series needs GETs besides the one that opens it).`;
  - `--count 3`: exit 0.
- **The ceiling still catches a doubled delay.** The same artifact with every MinIO GET 10 ms longer gives exit 1 at 20.76 ms against 15. With 90 ms more it gives exit 1 at 100.76 ms.

### G3: done

- **The premise's bound.** `premise_half_delayed` asks that the half phase's kept median, without the connecting GET, be at least MS // 2 (5 at 10 ms). The nine jobs I have read against 5:
  - 860b37e: 5.32, 5.69 and 5.64 ms;
  - 441713a: 5.63, 5.65 and 5.69 ms;
  - 0ff666a: 5.76, 5.71 and 5.75 ms.

  netem holds every answer for at least the delay, so a healthy run cannot fall below the bound. The least margin is 0.32 ms.
- **A half phase with no delay is now the rig's error.** That variant gives exit 2: `premise_half_delayed DOES NOT HOLD (kept connection median 0.60 ms at 5 ms, against 5)`.
- **The control's words count by kind.** All nine jobs read `(under 10 ms: small 0, small-reuse 19, large 0)`. The variant with one new-connection GET made 0.3 ms faster now reads `small 1, small-reuse 19, large 0`, so the case is visible. The docstring no longer claims that the control shows the kept connection.

### G4: done

`test_premises` has a subtest per phase (before, half, after) that asserts `premise_reuse` itself. My plant that read the reuse premise on the delayed phase only is now caught, in all three subtests.

### Nits: done

- **The judge's refusals now write a summary line.** I ran each one:
  - a missing `--half` file: exit 2, `**Exit 2**: nothing judged: [Errno 2] No such file or directory: '…'.`;
  - `--delay-ms 1`: exit 2, `**Exit 2**: nothing judged: the delay must be at least 2 ms (the control runs at half of it).`;
  - `--count 2`: exit 2, with its line as under G2.
- **When the held-pool job is red.** The workflow's header now says it: it is green when at least one course ran, and red when none did or the machine could not be set up. A course whose trace saw nothing does not count. The description says the same.
- **Wording.** "After the sampling began" is now used in the script's records, in the description (no "after the import" is left) and in the B1 thread's answer.

### Plants, unit tests, linters

- **Plants.** I reran my plant table on copies of 0ff666a's judge, one change at a time, and copied the results from the output file:
  - The first look's and the next look's 42 plants: **42 caught**, against 41 at 441713a; R1 is the newly caught one. Five of them were moved onto the changed lines: the ceiling on every GET, on new connections, on the half phase and on the kept series' maximum, and the count check removed.
  - 12 new plants on this commit: **11 caught**, among them:
    - the ceiling reading the connecting GET again (the old code);
    - the half premise always holding, at MS // 4, as `>`, or read on the delayed phase;
    - the count check at 1 or 2;
    - the words without counts;
    - a refusal with no summary line.
  - The survivor is the half premise reading the connecting GET as well. One GET in 20 moves that median by at most 0.02 ms in the nine jobs, so I would not change anything for it.
- **Unit tests.** `python3 -I tests/bench/test_store_delay_check.py` runs 17 tests, all OK.
- **Shell checks.** `shellcheck -x` (0.9.0) is clean on `held-pool-obs.sh`, `minio.sh` and `blktrace.sh`. `bash -n` is clean on both scripts. Both workflows parse as YAML.
- **Automated review.** The review of 0ff666a (signed Gemini) finds nothing. Its nine earlier threads are still resolved, and there is no new one.

### CI at 0ff666a

Read at 00:10 UTC. **Nothing was still running**, and every check was green or skipped:
- **Store delay.** Pull-request run 46997096099 (26.04 and 26.04-arm) and push run 46997088656 (26.04): exit 0 on each, every premise holding.
  - `premise_half_delayed`: 5.76, 5.71 and 5.75 ms against 5.
  - The least delayed GET waited 10.79, 10.68 and 10.81 ms.
  - The ceiling read 10.95, 10.74 and 10.95 ms against 15.
  - The host's median was 0.36, 0.50 and 0.37 ms.
  - `ctl_half_delay` was CAUGHT, `(under 10 ms: small 0, small-reuse 19, large 0)`.

  The job logs show the same lines as my local run of the judge on their artifacts.
- **`ci`.** `lint` (it ran the judge's 17 tests), `test`, `unit-arm64`, `s3-backends` and `chart-lint` succeeded.
- **`coverage` and `e2e-tier-a`.** Both succeeded.
- **Skipped.** `skyzfs-ci`'s jobs (a pull request is open) and Publish badges.
- **The held course.** Push run 46997088630 on 26.04 succeeded in 27 minutes. Its results are above, under G1.

---
_Generated by [Claude Code](https://claude.ai/code)_
