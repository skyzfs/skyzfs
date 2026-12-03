## Review of #204 (M2.7c-f, a hung `zpool reopen` does not hold back the lost-volume report) at 953a175

Reviewed head `953a17541c9b8dcbae4b7dd6646ffeea6bce2734` against `zfs-topology` at a833837, its merge base (`git diff origin/zfs-topology...953a175`, one commit). I formed a view from the diff, design §9 (M2's "a lost volume reported within about two seconds"), the notes on M2.7c, the agent rig's afail course and the over-limit path of `host.rs` before reading the description.

**Verdict: not ready to merge, on tests alone.** One finding blocks:

- **B1**, the give-up's kill and its count are pinned by no test, and the lead's ruling that the step's commands are counted apart has lost its pin: the reopen no longer goes through `run_step`, the only method the ruling's test drives.

The code does what the description says. I found no way for it to give a reopen up on a pool that does not read SUSPENDED, and none for it to hang. F1 (a reopen about to return 0 is given up and reported `reopen=failed`) needs a decision from the lead, and does not block.

What holds up:

- The give-up reuses `abandon` as it is: the process group is killed, the child is left to the reaper, the step's count is raised once and lowered once when the child ends, and the call returns at once. The child cannot be reaped by anyone else meanwhile, so its pid is not reused under the kill.
- `run` and `run_step` behave as before: their stop never says yes, `ran_to_its_end` cannot fire, and a reopen past its limit still gives `NotRun` with the same words.
- A state that cannot be read gives nothing up: an absent file, a read error and a malformed word all answer `false`, so the stop is asked again a tick later.
- The stop is never asked while no child runs (not before the spawn, not after the child has ended).
- The poll adds no wake-up of its own: the ask rides the existing loop (at most 20 ms between looks), one read of a small procfs file every 100 to 120 ms, at most about a hundred per reopen.
- No `unwrap()` outside tests; the one new fallback is `checked_add(..).unwrap_or(until)`.

## Blocking

### B1. The give-up's kill and count are pinned by no test, and the step's separate count has lost its pin

*host.rs:312-318 (the stop's branch), host.rs:215-226 (`System::run_step_until`), host/tests.rs:160-188 (the new test). Certainty: high, plants run.*

**Plant P1**, the stop's branch with `drop(child)` in place of `abandon(child, stuck)`: the child is neither killed nor counted. All 385 tests of `skyzfs-agent` pass.

- The new test's only check of the aftermath is `soon(|| stuck_step() == 0)` (tests.rs:183-186). That holds at once when nothing was ever counted.
- It never checks that the `sleep 30` ended.
- On a kernel this mutant leaves a `zpool reopen` that hangs on the suspended pool running and uncounted. A pool that holds every reopen then takes a process slot and three threads per retried round, with no cap.

**Plant P2**, `System::run_step_until` counting in `STUCK_NOW` instead of `STEP_STUCK_NOW` (host.rs:223): all pass.

- In production that puts the step's reopen behind the children that retention and publish left running, and its own held children ahead of theirs. The lead's ruling on M2 of #179's review forbade exactly that.
- The ruling's test, `the_step_s_commands_are_counted_apart` (tests.rs:138), drives `run_step`. After this pull request no product code calls `run_step`: the reopen, the step's only command, goes through `run_step_until` (cli.rs:1694-1697). The pin now guards a method that nothing in the product uses.

**Fix, in the tests only:**

- In the give-up test, have the child write its pid (`echo $$ > F; exec sleep 30`) and assert `soon(|| ended(pid))`, as `a_program_past_its_limit_goes_with_what_it_started` does (tests.rs:82). That catches P1.
- Add `run_step_until` to the cap test: refused with `WouldBlock` at `STUCK_MAX` of the step's own children, run at `STUCK_MAX` of the others. That catches P2. The give-up's `abandon` uses the same `stuck` that the cap reads, so this test also pins which count the give-up raises.

The rise of the count itself cannot be seen with a child that SIGKILL ends at once. Plant P11 shows that a count raised twice is caught.

## Not blocking

### F1. A reopen about to return 0 is given up and reported `reopen=failed` (decision for the lead)

*host.rs:303-318, cli.rs:1692-1703, program.rs:1412 (`lost_line`: an error gives `failed`). Certainty: high that the window exists on these runners. The rate is an estimate.*

**The evidence.** On Ubuntu 24.04 the pool can suspend tens of milliseconds before a reopen that ends by itself returns. The times below are the rig's stamps and the pool's `io_failure` ereport (the suspension) in `zpool-events.txt`, both on the wall clock of one runner:

| Run, job | Round 1's line (the reopen begins) | Suspension | Lost line (reopen returned, `looked_ms=0`) | Window |
|---|---|---|---|---|
| 47034231947, f (zed off), base before this PR | 04:26:51.221 | 04:26:52.185 | 04:26:52.240, `reopen=ok` | about 55 ms |
| 47059106491, fz, this head | 07:38:59.382 | 07:39:00.338 | 07:39:00.392, `reopen=ok` | about 54 ms |

**What happens.** The stop is asked every 100 to 120 ms (`STOP_EVERY` plus at most one 20 ms poll). An ask lands inside a window of about 55 ms in roughly half such runs. In those runs:

- the child is killed tens of milliseconds before it would have returned 0;
- the lost line says `reopen=failed`;
- standard error says "not waited for: the pool reads SUSPENDED".

In 47059106491 the ask missed the window, which is why that line still reads `ok`. In testing's next run on this head, 47059705795, the reopen was given up about 44 ms after the suspension, at about 1.04 s of age, the same age as these two healthy reopens. 47060306365 gave its reopen up at the same age. Nothing recorded says whether either would have hung (last section).

**What does not change.** The verdict (`lost`), `looked_ms`, `pin_W_step_within` and the exit 11 are the same, and the rig accepts `reopen=ok` or `failed` (agent_fail_check.py:495). No rig goes red.

**What does change.** `reopen=failed` no longer means that the reopen was refused or ran past its limit. On these kernels it can mean that the reopen succeeded but returned 50 ms after the pool suspended, and on 24.04 the f course's `reopen=` becomes a coin toss.

The narrower form of the same race is harmless. A child that ends between `try_wait` and the stop's read (host.rs:304-313) is killed after its end and its output dropped. Its count goes up and straight back down.

**Options for the lead:**

- **(a)** When the stop says yes, keep polling `try_wait` for a short grace, say 250 ms, before `abandon`, and report a child that ends meanwhile as it ended. The hung case's report moves by at most the grace. The age at the suspension cannot tell the two cases apart: in the hung run (47034231947, fz) the pool suspended at about 0.97 s of the reopen's age, as in the healthy ones, and the reopen had not returned 9 s later. The healthy ones returned within about 55 ms of the suspension, so a grace of a few hundred milliseconds does tell them apart.
- **(b)** Ask the stop only once the reopen has run longer than a healthy one (1.0 to 1.1 s on both images), for example from 2 s. That is simplest, but on the hang it moves the lost line from about 1.7 s to about 2.6 s after the note, beyond §9's "about two seconds".
- **(c)** Keep the behaviour, and say in the `lost` line's docs that `reopen=failed` includes a reopen given up on SUSPENDED.

I would take (a) or (c).

### F2. A given-up reopen is `ZfsError::Other`, though `NotRun` is defined as this case (low)

*cli.rs:1698-1703 against zfs.rs:355-362 and cli.rs:70-72. Certainty: high, by reading.*

- `NotRun` is "the command did not run to its end, so what it did is not known: ... or it was killed at its limit ... Not ZFS's answer".
- The module docs say a command killed and not waited for gives `NotRun`.
- A given-up reopen is killed and not waited for, and what it did is not known, but it is `Other`, the variant the module uses for ZFS's own refusals (a status other than 0).

Nothing behaves differently today: the only caller turns the error into words (engine/lost.rs:351). A later caller that reads `NotRun` as "not ZFS's answer", as retention does under the lead's ruling on decision 4 of #179, would read this one as ZFS's. Suggest `NotRun` with the same words, or a line in `NotRun`'s docs that says why not. Plant P10 (`NotRun`) is caught by the adapter's test, so the choice is pinned either way.

## Suggestions and test gaps

**S1. "A state that cannot be read gives nothing up" is tested only with the file absent.** cli/tests.rs:508-513 has no state file, which reads as `Ok(None)`, "not imported", and not as an error.

- Plant P3 gives the reopen up on a read error or a malformed word (`Err(_) => true`), and every test passes.
- The fake already has `read_errors`. One sub-case with a read error on `STATE` and one with a state of two words would pin it.
- Plant P4, which gives the reopen up on an absent pool, is caught.

**S2. The first ask is not pinned.**

- Plant P5 (the first ask one `STOP_EVERY` after the spawn, not at once) and plant P6 (`STOP_EVERY` of 200 ms) both pass.
- The fake never asks the stop for a command that ends (fake.rs:140-143), while `System` asks within a millisecond of the spawn (host.rs:302, 312). The adapter and engine tests therefore cannot show `System`'s behaviour when the pool reads SUSPENDED as the reopen starts.
- Low value either way. Say so in the fake's comment if it stays.

**S3. Plant P8, the child killed and then waited for instead of left to the reaper, passes.** That is the same for the limit path: only a child held in the kernel shows the difference, and no host test can make one. This is not this pull request's to fix, and reusing `abandon` is the safest answer to it. I note it so that nobody reads the host tests as covering it.

**S4. Docs.**

- program.rs:226-238 (`run`'s docs and the `lost` line) and engine/lost.rs:21-31 still say that the step runs `zpool reopen` within 10 s and that "the reopen returns with status 0 before the pool suspends". Neither says that the reopen is given up at SUSPENDED, or what `reopen=failed` then covers (F1). The two runs above show the pool suspending about 55 ms before the reopen returned.
- host.rs:47-52 says "The step on a lost volume runs its commands with [`Host::run_step`]". Its only command now uses `run_step_until`.
- zfs.rs:473 says "It ends no later than the pool reads SUSPENDED". In fact it ends up to one ask later. A child that has ended while something still holds its output is also waited for up to the limit with no ask (host.rs:335-346), though `zpool` leaves no such helper.
- host.rs:160-165 could say that `stop` runs before the limit is checked (host.rs:312-320), so its own time is not bounded by the limit and it must be quick. The kstat read is quick: `spa_state_to_name` takes no pool lock, which is the premise M2.7c already rests on.
- `Zfs::reopen` now refuses a pool name that cannot be a kstat directory before it runs anything (cli.rs:1684). That cannot happen from `Agent::lose`, whose first look refuses such a name first, but the trait's docs do not say it.

**S5. Description.** The give-up test's limit is 60 s (tests.rs:169), not 10 s.

## What else I checked

**A pool SUSPENDED only briefly.** The reopen is given up. The step's look then reads ONLINE and looks for `LOOK_MAX`, which gives `Step::Reopened` with the error and the state ONLINE. The verdict is retry, and the cap counts it as a reopen that left the pool unsuspended (program.rs:1710), as the old path would have. Nothing in the rig or in OpenZFS resumes a pool whose device is gone short of `zpool clear`, so this is theoretical. It is checked by reading, with no test.

**After a give-up, the next step and a restart.** `run` ends 11 on the lost verdict, and a reopen held in the kernel stays behind as an orphan, as at the limit before. The child's pipes are its own, so it holds none of the caller's. A restart reads SUSPENDED first and makes no reopen: `pin_W_again` was ok in every fz run on this head, the one that gave the reopen up included. In the retry path the given-up child keeps the step's count up until it ends, exactly as at the limit.

**The step's deadline, `held_until` and `ASKING_SLACK`.**

- The stop is asked before the limit check, so at the limit's own tick a give-up wins over a time-out. Either way `abandon` runs once and the call returns.
- The step runs in a round that touches nothing but the step, so no publish's asking window spans the reopen, and the change only shortens the step.
- All times are `Instant`. The engine's `looked_ms` starts on its own clock after the call returns.

**Plants**, each a textual change with all 385 tests of `skyzfs-agent` run, then restored:

| Plant | Result |
|---|---|
| P1 the stop's branch drops the child (no kill, no count) | survives (B1) |
| P2 `run_step_until` counts in `STUCK_NOW` | survives (B1) |
| P3 a read error or a malformed state gives the reopen up | survives (S1) |
| P4 an absent pool gives the reopen up | caught: `a_hung_reopen_is_not_waited_for_once_the_pool_reads_suspended` |
| P5 the first ask one `STOP_EVERY` after the spawn | survives (S2) |
| P6 `STOP_EVERY` of 200 ms | survives (S2) |
| P7 a give-up returned as `TimedOut` | caught: `a_step_given_up_by_its_stop_does_not_wait_for_its_child` |
| P8 the child killed, then waited for | survives (S3) |
| P10 a given-up reopen as `NotRun` | caught: `a_hung_reopen_is_not_waited_for_once_the_pool_reads_suspended` |
| P11 a give-up counted twice | caught: the give-up test and two other host tests |

The description's M1 (the stop never asked, through `run_step`) and M2 (`if false && stop()`) were not repeated. The plants above that change the same lines (P4, P7, P10) are caught by the same tests.

**Gates**, on 953a175 with rustc 1.100.1 after `rustup update stable`:

- `cargo fmt --all --check` is clean.
- `cargo clippy --all-targets -- -D warnings` exits 0 for `--workspace`, `-p skyzfs-ublk-sys --features control-test-program`, `-p skyzfsd --features test-hooks` and `-p skyzfs-agent-cli --features test-hooks`.
- `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` exits 0.
- `cargo test -p skyzfs-agent`: 385 passed, twice, in two build directories.
- `cargo test -p skyzfs-agent-cli`, plain and with `test-hooks`: 8 and 8 passed.
- `cargo test -p skyzfs-agent --lib` 30 times in a row: 30 of 30 passed. The new host tests hold the lock on runs for about 0.3 s and 0.5 s, and two older timed tests count the wait for that lock, so I looked for a flake. None appeared.
- I could not run `cargo test --workspace` locally: the container ran out of disk during the build. CI's `test` job ran it on the head (below). The diff touches only `skyzfs-agent`, and the only crate that depends on it is `skyzfs-agent-cli`, tested above.

**CI on 953a175** (check-runs read through the REST API):

Everything that ran on the pull request is green:

- `ci`: lint, the four clippy sets and `cargo doc` on amd64; `test` with `cargo test --workspace` and the three feature sets; `unit-arm64` with the same.
- `coverage`, `e2e`, `k3s-smoke`, the restore rig on 26.04 and 26.04-arm, and `skyzfs-ci` (its gate; lint and test skipped because a pull request is open).
- The agent rig on 26.04, all parts: a1, a2, d, f, fz, k, r, rt.

On 26.04 both f and fz read `step=suspended` (the pool suspended before the step), so the changed path did not run there.

The daemon, replay and control rigs did not run: the diff touches none of their paths, which is right for a change confined to `crates/skyzfs-agent`.

Testing's fz dispatches on 24.04 are covered in the last section.

## What testing's four fz runs on 24.04 show, and what they cannot

All four ran on this head while I reviewed it, and all four are green.

**What such runs can show, on a kernel,** is that a reopen that hangs on the suspending pool is given up once the pool reads SUSPENDED:

- the lost line comes within 5 s of the note (`pin_W_step_within`), with `step=reopened reopen=failed state=SUSPENDED looked_ms=0 verdict=lost`;
- the run still ends 11 promptly with the killed child left behind (`pin_W_exit`);
- a restart on the same note ends 11 with `step=suspended` (`pin_W_again`).

Only standard error's "not waited for: the pool reads SUSPENDED" tells that the give-up ran. Count it per run: the hang came in 2 of 4 runs before this change, so four runs may hold none.

The fz runs on this head:

| Run | Step | Reopen | Lost line after the note | Note |
|---|---|---|---|---|
| 47057417906 | `step=suspended` | `-` | 0.43 s | zed suspended the pool first; no reopen |
| 47059106491 | `step=reopened` | `ok` | 1.32 s | returned by itself 54 ms after the suspension; the ask missed it |
| 47059705795 | `step=reopened` | `failed`, "not waited for" | 1.35 s | given up |
| 47060306365 | `step=reopened` | `failed`, "not waited for" | 1.82 s | given up at about 1.04 s of age; the suspension's time is not in the artifact (`zpool-events.txt` cut at 4000 lines) |

So the pin held 4 of 4, and the give-up ran in 2 of 4.

**Even a run with "not waited for" does not show that a hang was cut short.** In 47059705795 the pool suspended at 07:43:26.368, about 1.0 s after round 1's line (07:43:25.368), and the lost line came at about 07:43:26.411. So the reopen was given up within about 44 ms of the suspension, at the same age as the healthy reopens above (1.01 to 1.04 s). Whether it would have hung, or returned 0 a few milliseconds later as in 47059106491, the rig does not record. That is F1 seen from the rig's side.

To tell the two apart, the course could list `zpool reopen` processes a few seconds after the lost line:

- a hung one is still there, in state D (the pool stays suspended);
- one that was killed in a healthy ioctl is gone within milliseconds.

Without that, the runs show that no lost line came late (`pin_W_step_within`). They do not show that a hang occurred and was cut short. 47060306365 gave its reopen up at the same age, about 1.04 s, and is just as undecided.

**What they cannot show:**

- the kill, the reap or the count. The rig does not look for a leftover `zpool reopen` or at the agent's count, and `run` exits on 11 before any later step could reach the cap. That is B1's gap, and only unit tests can close it.
- the retry path after a give-up. No `verdict=retry` occurs on these kernels.
- an unreadable or absent kstat during the reopen, or a brief suspension.
- 26.04 or arm64. On this head both f and fz on 26.04 read `step=suspended`, so no reopen ran there at all.
- F1. Fz's reopens on 24.04 can show it, as 47059106491's 54 ms window does, but the course that shows it most often is **f** on 24.04 (zed off, where the reopen ran and returned 0 about 55 ms after the suspension). Four runs of f on 24.04, with the process check above, would give the lead F1's rate.

---
_Generated by [Claude Code](https://claude.ai/code)_
