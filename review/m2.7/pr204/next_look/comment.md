## Next look at #204 (M2.7c-f) at 867bf29

Reviewed head `867bf294f30854cfa8e588656dadd7802ffc8a1d`, the pull request's head as the REST API gives it.

Since 953a175 there are two commits:

- 3dff28f merges `zfs-topology` 410feea. It adds nothing to the pull request's own diff: against 410feea the diff still touches only `crates/skyzfs-agent`, in nine files.
- 867bf29 answers the review.

I read 867bf29 and ran my plants against it before I read the answer.

**Verdict: not ready to merge, because of one test defect that this pull request introduces.**

- **B2** (new, blocking, tests only). The new host tests hold the tests' lock on runs about 1.1 s longer in all. Two older tests count their wait for that lock inside a bound of 1.3 s.
  - Run alone (`host::`), the host tests fail 98 times in 100 at 867bf29, 3 in 100 at 953a175 and 0 in 100 at the base.
  - In the whole suite, 1 run in 100 failed.
  - A change of a few lines in each of the two tests fixes it, and I checked the fix.

Everything from the first look is settled:

- B1 is closed by tests that catch both of its plants.
- F1 is answered as the lead decided, with a grace of 250 ms. The code is correct, and I have nothing against the figure.
- F2, S1, S4 and S5 are done as suggested.

CI is green on the head. The product code does not block.

## Blocking

### B2. Two timed host tests count their wait for the lock, and the new tests now hold it long enough to fail them

*host/tests.rs:64-75 (`a_program_past_its_limit_is_killed_and_not_waited_for`) and host/tests.rs:268-276 (`an_output_held_open_past_the_end_is_waited_for_only_to_the_limit`). The new tests that hold the lock: host/tests.rs:174-210, 219-237 and 243-262. Certainty: high, measured.*

**What happens.**

- Both older tests start their clock (lines 66 and 270) and then call `sh`, which takes `runs()`. Their bound is the 300 ms limit plus 1 s, so it includes however long they wait for the lock.
- Before this pull request, the other host tests that hold the lock for long held it for about 0.6 s in all (two 300 ms limits).
- This pull request adds three more:
  - the give-up test, about 0.45 s (two asks and the grace; about 0.2 s at 953a175, before the grace);
  - the within-grace test, about 0.1 s;
  - `a_step_its_stop_does_not_give_up_gives_its_output`, 0.5 s.
- With four test threads, an older test that loses the lock to two of these waits for more than a second.

**Measured.** On a 4-core container, I ran the test binary of `skyzfs-agent` with the filter `host::` 100 times for each build:

| Build | Failed |
|---|---|
| base 410feea | 0 of 100 |
| 953a175 | 3 of 100 |
| 867bf29 | 98 of 100 (92 of 100 in an earlier batch) |

- Almost every failure is `an_output_held_open_...`; two, in the earlier batch, were `a_program_past_its_limit_is_killed_...`. The failing test took 1.32 to 1.75 s against its 1.3 s bound.
- In the whole lib suite, other tests interleave and the rate drops: 1 run in 100 failed (`a_program_past_its_limit_is_killed_and_not_waited_for`). Of those runs, 20 were plain, 20 had four busy loops beside them, and 60 ran the binary directly.
- CI's runs on the head happened to pass.

**Why it blocks.** Running a module's tests alone is the usual way to work on `host.rs`, and they now fail nine times in ten. A failure rate of about 1% in the full suite will turn other pull requests' CI red once this merges.

**Fix, in the two older tests: take the lock, then start the clock.**

```rust
let _runs = runs();
let began = Instant::now();
let e = System
    .run("sh", &["-c", "sleep 30 &"], &[], limit)
    .expect_err("its output stays open");
```

Make the same change in `a_program_past_its_limit_is_killed_and_not_waited_for`. The bound then measures the call, which is what both tests mean, and it is not loosened. The mutants they name (no limit; the child or its output waited for) still take 30 s.

I applied this change to 867bf29 and then reverted it. With it:

- the host tests alone failed 0 of 100;
- the whole lib failed 0 of 10 (386 passed each time).

## Settled

### B1

- **Re-planted P1** (the give-up arm drops the child, host.rs:333-336): caught by `a_step_given_up_by_its_stop_does_not_wait_for_its_child`, which reports that the pid still runs (host/tests.rs:205).
- **Re-planted P2** (`run_step_until` counts in `STUCK_NOW`, host.rs:240): caught by `the_step_s_commands_are_counted_apart`, which gets no `WouldBlock` at the step's cap (host/tests.rs:156).
- **Still not tested, as the first look said: the rise of the count at the give-up.** A plant that counts only the give-up in `STUCK_NOW` (host.rs:334) survives: the killed child is reaped at once, and the reaper lowers the same count. No host test can hold a child in the kernel, so this is not asked of this pull request.

### F1, the grace

**The loop (host.rs:320-363), checked by reading:**

- Once `stop` says yes, `give_up` is that moment plus `STOP_GRACE`, capped at the limit. `stop` is not asked again (the `Some(_)` arm).
- `try_wait` still comes first on each pass. A child that ends during the grace leaves the loop with its status and its output, and `abandon` never runs: the child is neither killed nor counted.
- A child still running at `give_up` is abandoned as before. The limit's check still follows it, so nothing runs past the limit.
- There is no new wake-up: the grace is watched at the existing poll of at most 20 ms.

**The figure.**

- On 24.04 the healthy reopens returned 54 and 55 ms after the suspension. The ask's own delay (0 to 120 ms) comes before the grace starts, so 250 ms covers them with room to spare.
- The cost falls on a hang: its report comes up to about 270 ms later. Testing's two given-up runs at 953a175 had their lost lines 1.35 s and 1.82 s after the note. With the grace they would have come at about 1.6 s and 2.1 s. Both are inside `pin_W_step_within`'s 5 s; the second is at the edge of §9's "about two seconds".
- The figure is the lead's call. It is documented at `STOP_GRACE` and proposed for the notes.

**Plants.** Four are caught:

- no grace (Q4);
- a grace of 2 s (Q6);
- a child that ends within the grace taken as given up (Q8);
- the stop asked again during the grace (Q12).

Three survive, all low:

- **A grace of 1 s (Q5).** The give-up test's docs (host/tests.rs:172) say it catches "a grace of a second or more", and the comment at host/tests.rs:199-201 says "a grace grown past a second fails here". With 1 s the call returns after about 1.2 s, under the 1.5 s bound. Only a grace above about 1.3 s fails it. Correct the wording.
- **A grace of 150 ms (Q11).** The within-grace test's child ends 100 ms after the yes, so any grace above about 110 ms passes. That is enough: the floor that matters is the 55 ms seen on 24.04, and the constant records it.
- **The cap at the limit removed (Q7).** Without the cap, a yes within 250 ms of the limit ends in `TimedOut` rather than `Ok(None)`. The adapter turns both into `NotRun` (cli.rs:1699 and 1703), so only the words of the error differ.
  - The comment at host.rs:340-341 ("a stop that said yes still wins over the limit at its own tick") holds for a yes that comes before the limit's tick, not for one that comes on it: that pass sets `give_up` and then returns `TimedOut`.
  - The consequence is the same, so none. This is not worth a test, but "a yes before the limit" would be the exact wording.

### F2

- cli.rs:1703 returns `NotRun` with the same words, and `NotRun`'s docs (zfs.rs:358-360) name the case.
- A planted `Other` is caught (cli/tests.rs:494).

### S1

- **Re-planted P3** (any error of the read gives the reopen up): caught by the read-error sub-case (cli/tests.rs:527).
- **A plant that gives up only on a state of more than one word:** caught by the two-word sub-case (cli/tests.rs:534).

### S2 to S5

- **S2:** the fake's comment (fake.rs:140-144) says it. Fine.
- **S3:** noted in the description. Fine.
- **S4:** all five points are done: program.rs:226-236, engine/lost.rs:24-31, host.rs:47-60, zfs.rs:475-485 and host.rs:161-171. The line on output that a helper holds open was not added, because `zpool` leaves no helper and that path is `run`'s as before. Agreed.
- **S5:** done.

## The author's plants

I re-planted all seven that the answer lists. Each was run against the 386 tests of `skyzfs-agent` and then reverted, and all are caught, as the answer says:

| Answer's plant | Mine | Caught by |
|---|---|---|
| P1 | Q1 | the give-up test: the pid still runs |
| P2 | Q2 | `the_step_s_commands_are_counted_apart`: no `WouldBlock` |
| P3 | Q3 | the adapter's test: the read-error sub-case |
| no grace | Q4 | the give-up test (it took 236 ms, below 450 ms) and the within-grace test |
| a grace of 2 s | Q6 | the give-up test (2.23 s, above 1.5 s) |
| the stop asked again during the grace | Q12 | the give-up test (asked 15 times) and the within-grace test (asked 9 times) |
| the give-up as `Other` | Q9 | the adapter's test |

My other plants:

- caught: Q8 and Q13 (above);
- survive: Q5, Q7 and Q11 (F1 above) and Q10 (B1 above).

## Gates

On 867bf29 with rustc 1.100.1 (the current stable), in build directories of my own that I have since removed:

- `cargo fmt --all --check` is clean.
- `cargo clippy --all-targets -- -D warnings` exits 0 for `--workspace`, `-p skyzfs-ublk-sys --features control-test-program`, `-p skyzfsd --features test-hooks` and `-p skyzfs-agent-cli --features test-hooks`.
- `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` exits 0.
- `cargo test -p skyzfs-agent`: 386 passed.
- `cargo test -p skyzfs-agent-cli`, plain and with `test-hooks`: 8 and 8 passed.
- The whole lib of `skyzfs-agent`, 100 times: 99 passed. The one failure is B2.
- I did not run `cargo test --workspace` locally. CI's `test` job ran it. Only `skyzfs-agent-cli` depends on the changed crate, and it is tested above.
- There is no `unwrap()` outside tests in the delta.

## CI on 867bf29

All 32 check-runs are complete: 28 succeeded and 4 were skipped.

- The skipped ones are `Publish badges` (it does not run on a pull request) and `skyzfs-ci`'s lint, test and unit-arm64, which skip while a pull request is open.
- The green ones include `ci` (lint, test and unit-arm64), coverage, e2e, k3s-smoke, the restore rig, and the agent rig on 26.04 (a1, a2, d, f, fz, k, r and rt).
- Codex has posted nothing. The one review on the pull request is an automated summary at 953a175, with no findings.

On 26.04, f and fz again read `step=suspended reopen=-` (jobs 144140792519 and 144140792601). The reopen never ran there, so neither the give-up nor the grace has run on a kernel.

## The rig: what the lead may want before the merge

No rig has run on 24.04 at 867bf29: testing's four fz dispatches were at 953a175. So far the grace has been seen only in unit tests. This is not a finding against the code, and whether the merge waits for such runs is the lead's call.

A few runs of fz and f on 24.04 at the new head would show two things:

- a reopen that returns 0 within about 55 ms of the suspension now reads `reopen=ok`, not "not waited for";
- a hang is given up about 250 ms later than at 953a175, still within `pin_W_step_within`.

To tell a hang from a healthy return, the course would still need to list the `zpool reopen` processes a few seconds after the lost line, as the first look suggested.

## What blocks the merge

Only B2, a fix of the two older timed tests in host/tests.rs. Nothing in the product code blocks. The rest is optional:

- the wording at host/tests.rs:172 and 199-201;
- the comment at host.rs:340-341;
- the lead's choice on runs on 24.04 at the new head.

---
_Generated by [Claude Code](https://claude.ai/code)_
