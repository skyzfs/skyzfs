## Next look at #203 at aa47762

Head checked: `aa4776274bcb8f3645d82479325eda472c104c7e`. I read the delta from f82324d before I read the answer. It has five commits:

- 8466f1f: B4.
- 3e65be8: the merge of 410feea, which is the ruling.
- de9e7b9: the kernel's twin of the presence test, plus `cargo fmt`. It changes no product code.
- 6205325: N1 to N4.
- aa47762: a clippy fix in a test.

**The base has moved twice.** The pull request was last pushed onto 410feea.
- **c75433f** (#201 and the M2 exit notes), before the push. #201 changes rigs, workflows and docs, and no Rust. CI's pull-request runs built the merge of aa47762 into c75433f; the checkout line of the jobs says so.
- **ee95147** (#204 and #205), during this look. These change `skyzfs-agent` and the rigs, and nothing #203 touches. The agent does not read `skyzfsd`'s exit statuses, so the new status 11 does not concern it. The only file both sides change is `.github/workflows/skyzfs-agent-rig.yml`.
- `git merge-tree` merges aa47762 with ee95147 with no conflict.
- CI has not run on that merge. As usual after other merges, the daemon rig should be dispatched on `zfs-topology` once this merges.

### Verdict

**Ready to merge: nothing blocks.** CI is green on the head: all 72 check runs ended, 68 succeeded, 4 were skipped and none failed. The automatic review's four threads, from a654e44, are all answered and resolved, and it has posted nothing since.

- B4 is built as the lead ruled.
- Every piece of it that I planted is caught: in the pump, the status file, the exit status and the main thread's wait.
- The exception is the three lines of `run()` that wire those pieces together. That is R1, and I do not hold it as blocking, but the lead may want it before the merge.
- N1 to N4 are fixed.
- The N2 test holds the order it claims. With the n2 mutant planted it failed in 4 runs of 4, with the second fetch reading `0xee`. On the clean code it passed 20 of 20.

### B4 as built: what I checked

- **The option and the help.**
  - `--stop-limit-s` takes 1 to 3600 and defaults to 10, for every volume. It refuses 0, 3601, `x`, `-1` and `1.5`.
  - The help explains the stop and exit 11. Exit 11 is in the table of exit statuses.
  - The memory bound appears under `--depth` and under `--read-ahead-kib`. Its figures are right: 3 × 64 × 256 KiB = 48 MiB, and 3 × 4096 × 1 MiB = 12 GiB.
- **The pump.**
  - The clock starts at the first wait that says stop, and later waits do not restart it.
  - A stop that drains ends `Orderly` before the limit is looked at.
  - Past the limit, it ends `Forced { left }`, where `left` is `in_flight`: the requests in the target and those in the backlog.
  - `last_flush` sends the commits already made, including one made in the very turn that finds the limit passed.
  - A refusal or a queue that is down at that flush still takes precedence over `Forced`, as it does over `Orderly`.
  - A request handed over at a wait after the stop is not taken and not counted. As in an orderly stop, it goes to the next server, and open question 9 says so.
- **serve.**
  - Once the limit has passed, the main thread wakes the queue's wait every 20 ms until the queue's thread ends.
  - `ended` gives 11 with its line.
  - Status version 22 puts `stop_left` at offset 1448. A version 21 file is read without it, and `status` prints `stop_forced` and `stop_left` only for version 22.
  - After `Forced` the volume is not failed, no note is written, the device is neither stopped nor deleted, and the lease is kept.
- **No hang.**
  - A cache read that waits for storage waits in its own lane (`Cache::reads`), not in `deferred`. The in-place store's `Drop` waits for busy jobs, deferred requests and the map's syncs, so it does not wait for that read.
  - The real `Fetcher`'s `Drop` calls `shutdown_background`, so a GET in its retry loop is dropped where it waits.
  - The new serve test drops the store in under 1 s with a fetch held.
  - A write stuck in the disk would still hold the `Drop`, as it would hold a killed process. That is not new.
- **No loss beyond `kill -9`.**
  - The binding asks for `UBLK_F_USER_RECOVERY_REISSUE`. So a request that was fetched and not committed when the process ends is requeued to the next server, not failed with EIO.
  - The binding's `flush` already relies on the same path for a fetch that completes during an orderly stop's last flush.
  - The kill courses show the device waiting for the next server.
  - The answers already made are sent before the end. What the forced end gives up is answers, and the kernel issues those requests again.
- **The rig's held-request courses.** `--hold-one-request` holds the commit in the test build's `Delayed` queue, after the pump's accounting, and `Delayed` releases everything at a stop. Those courses never meet the limit, so `e-rc-stop` still expects 8 and should still get it.
- **The limit applies to file volumes too.** On a file volume, a sync slower than 10 s at a stop now ends with 11 rather than 0, and the device waits for the next server. That is the ruling (open question 11), and the help says it.

### Plants

Each plant was made by exact replacement and the file was restored after it. Each ran against the tests of the crates it touches. A plant marked "caught" failed at least one of them; s1 caught as a hang.

| Plant | Where | Result |
|---|---|---|
| n2: the base taken when the task first runs | fetch `begin` | caught by `a_fetch_takes_its_base_at_its_begin_and_not_when_its_task_first_runs` (4 of 4) |
| b3: every waiting read widened at each arrival (code, not the mutant flag) | `ask_fetches` | caught by `another_read_does_not_widen_the_reads_that_wait` |
| s1: the pump ignores its limit | `stop_limit_passed` | caught by the pump test. The serve test **hangs** instead of failing (see R2) |
| s2: `run()` builds the pump without `with_stop_limit` | `run` | **survives** (skyzfsd plain and with hooks) |
| s3: `stop_limit_of` ignores `--stop-limit-s` | `run` | **survives** |
| w1: `run()` does not call `wait_for_stop` | `run` | **survives** (plain and with hooks) |
| w2: the main thread's wait never wakes the queue | `waited_for_stop` | caught |
| w3: the main thread's wait returns at once | `waited_for_stop` | caught |
| x1: `Forced` maps to exit 0 | `ended` | caught |
| x2: `StopForced` is numbered 1 | `Exit::code` | caught |
| x3: `Forced` falls to the error arm | `ended` | caught |
| f1: `stop_left` not encoded | status | caught |
| f2: `stop_forced` printed 0 whatever the count | status | caught |
| f3: `stop_left` not set in the counters | pump | caught (pump and serve tests) |
| f4: `stop_left` read only from version 23 | status | caught |
| p1: no flush at the forced end | pump | caught (pump and serve tests) |
| p2: the clock restarted at each wait | pump | caught |
| p3: the backlog left out of `left` | pump | caught |
| c1: the range takes 0 | cli | caught |

### Findings, most severe first

**R1 (not blocking; the lead may want it before the merge). The three lines of `run()` that wire B4 together are not tested.**

The pump's limit, the option and the main thread's wait are each tested, but through the test's own calls and not through `run()`'s. All three plants below pass every skyzfsd test, plain and with the test hooks. The description says no rig drives a forced stop.
- s2 (the pump built without its limit) brings back the hang at a stop that B4 fixes.
- s3 makes `--stop-limit-s` do nothing.
- w1 makes a stop with a held request wait for the kernel queue's 20 s idle time.

Either of these would close it:
- **(a) In the code.** Put the two steps in functions that both `run()` and the test call, for example `fn pump_for(queue, served, serve: &Serve) -> Pump<..>` and `fn stop_and_wait(stopper, ended, serve: &Serve)`. The serve test then builds its `Serve` from `serve --dir … --stop-limit-s 1` and goes through them. That pins s2, s3 and w1 without a kernel, at the cost of a test about 1 s longer.
- **(b) In the rig.** Add a test-build hook that holds one request in the target, not in the queue as `--hold-one-request` does. The daemon rig can then drive a forced stop now rather than at M3.2, and check:
  - after a SIGTERM with `--stop-limit-s 2`, exit 11 within the limit and one look;
  - `stop_forced 1`;
  - the device QUIESCED;
  - the next serve answers the held request with the right data.

  This is also the only way to show on a kernel that a queue's thread which ends with a tag held leaves the device as a kill does. The argument for that, from the REISSUE flag and the binding's `flush`, is sound, but nothing has observed it.

(a) is the coding session's work and (b) is the testing session's.

**R2 (minor). The serve test can hang instead of failing.** Under s1 (the pump ignores its limit), `a_stop_with_a_read_waiting_for_storage_ends_within_its_limit` does not fail. `waited_for_stop` loops until the queue's thread ends, and that thread never ends, so the test runs until the harness kills it. A time bound in the test's own `ended` closure would turn that hang into a failure in CI: `|| thread.is_finished() || asked.elapsed() > LIMIT + Duration::from_secs(5)`, then an error if the thread has not finished.

**R3 (nit, help). Which depth the bound uses.** The `--depth` paragraph says the bound is "about 3 x depth x the read-ahead", and the same paragraph says a device taken over keeps its own depth. So after a take-over the bound follows the device's depth, not the `--depth` given. The text is readable as it is; one clause would make it exact.

### N1 to N5

- **N1: fixed.** Only the read that has just arrived is widened. My code plant of the defect (not the mutant flag) fails `another_read_does_not_widen_the_reads_that_wait`. `the_tail_test_notices_a_waiting_read_widened_at_each_arrival` pins `CACHE_WIDEN_ON_ARRIVAL`.
- **N2: fixed, and the test holds its order.**
  - `Shared::end` calls the wake synchronously, inside the task, on the runtime's only worker (`worker_threads(1)`). A multi-thread runtime with one worker has nowhere else to run the second fetch's task.
  - So the base can change only after `begin(2, 1)`, and the task can run only after the test lets the wake go.
  - Clean code: 20 of 20 passed. The n2 plant: 4 of 4 failed, at the intended assertion, with the second fetch reading `0xee`.
- **N3: fixed.** The `use_emap` doc now names the lead's choice.
- **N4: fixed.** The refusal test adds `--kill-at-upload put:1` under `test-hooks`, and the hooks run passes it.
- **N5: not changed.** I agree it is bounded by arrivals and that it should be revisited if M3.T shows the cost. It is listed under Not done.

de9e7b9 adds a test and changes no product code. I read it and it tests what its message says.

### Gates (on aa47762, toolchain rustc 1.100.1 after `rustup update stable`)

- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean in all four sets (plain, `skyzfsd/test-hooks` with `skyzfs-local/test-hooks`, `skyzfs-ublk-sys/control-test-program`, `skyzfs-agent-cli/test-hooks`).
- `cargo test -p skyzfs-ublk -p skyzfsd -p skyzfs-local -p skyzfs-fetch`: 752 passed, 0 failed.
- The same for `skyzfsd` and `skyzfs-local` with both test hooks: 625 passed, 0 failed.
- `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`: clean, plain and with the hooks.
- Not run locally: the whole workspace's tests. `skynbd-engine` changed only in a doc comment. CI's `test` and `unit-arm64` cover the whole workspace.

### CI on aa47762 (the merge into c75433f)

All 72 check runs ended: 68 succeeded, 4 were skipped and none failed. The skipped four are `lint`, `test` and `unit-arm64` of `skyzfs-ci` (a branch with an open pull request) and "Publish badges". I read them job by job.

| Workflow | Jobs | Result |
|---|---|---|
| ci | changes, chart-lint, lint, s3-backends, shellcheck, test, unit-arm64 | all green |
| coverage, e2e, k3s-smoke | coverage; e2e-tier-a; UDS and install smoke | green |
| skyzfs-daemon-rig | daemon on 24.04, 26.04 and 26.04-arm; stand-in on 24.04 and 26.04; the judge's own tests | green |
| skyzfs-replay-rig | both layouts, through `skyzfsd` and a write into a hole on 24.04 and 26.04 | green |
| skyzfs-agent-rig | a1, a2, b, bd, d, f, fz, k, r, rt through `skyzfsd` | green |
| skyzfs-control-rig, skyzfs-kernel-probe | 24.04, 26.04, 26.04-arm; kernel against flag | green |
| skyzfs-cut-rig, skyzfs-cut-daemon, skyzfs-restore-rig, skyzfs-nodeb-rig, skyzfs-publish-rig | every image | green |

I read the daemon rig's logs for the stop:
- **On `skyzfsd`, on all three images:**
  - `orderly_stop_under_load` PASS, with exit 0 under load and no failed write;
  - `orderly_stop_keeps_device` PASS, with the device QUIESCED about 120 ms after serve returned;
  - `refused_commit_at_a_stop_ends_8` PASS, with exit 8 after about 260 ms (the hold is in the queue, not the store, so the limit does not touch it).
  - The status line on a kernel now ends `stop_forced 0; stop_left 0`.
- **On the stand-in:** the same pins read PASS or WAITING, as before.
- No job has an error line.

The job summaries cannot be read through the REST API, so I read the logs.

---
_Generated by [Claude Code](https://claude.ai/code)_
