## Review of #189 at `fd1a89f`

**Nothing blocks the merge. The code is right: the new report is told where the send is skipped and nowhere else, on standard error, and the test's new rows kill the look's C1e as claimed. One doc finding (D1) should be fixed, preferably here, because it is the very point of nits 3 and 4: with F1(a) and a busy channel the margin left is 10 s plus the unused slack, not `HOLD_MARGIN`.** Whether D1 holds the merge is the lead's call; I would not hold it. All 47 checks on the head completed: 45 succeeded, and 2 were skipped as expected (the reference replay jobs, which this change's paths do not trigger, and coverage's badges). I read the tables, not the colour (below).

I read the code before the description, built the head in a clean worktree on rustc 1.100.1 (current stable), and planted mutants one at a time in a second worktree, restoring each.

### Doc finding

**D1 (fix, preferably here; does not block): the docs state `HOLD_MARGIN` whole where F1(a) leaves 10 s.** `crates/skyzfs-agent/src/plan.rs:287-292` ("accepted, if at all, by `ASK_LIMIT` after, and expires `HOLD_MARGIN` before the hold ends"; "Two conditions hold that bound") and `crates/skyzfs-agent/src/engine.rs:1797-1803` ("accepted, if at all, within the channel's wait after that, since skyzfsd drops a request whose client has hung up ... So its expiry falls before this `held_until` by the hold's margin").
- Re-derived from the code, with `c` the check and `w` the moment skyzfsd has read the request whole:
  - the asking `held_until` is `sent + 10 + 40 + e + 40` (`engine.rs:1805-1811`);
  - the client reads its deadline before it connects and closes by `c + 40` (`skyzfs-control/src/client.rs:40-42`);
  - skyzfsd drops the request only if the client has closed by `w` (`control/server.rs:330-353`);
  - the handler's 30 s (`ANSWER_LIMIT`) start when it is asked, after that test (`control/handler.rs`, `began`);
  - the uploader accepts at once when it takes the ask while the handler still waits (`skyzfs-upload/src/uploader.rs:479-491`).
- So the expiry falls `60 - s - (w - c)` before `held_until`, `s` being the save's time:
  - channel free (`w - c` at most 10 s): at least 40 s, plus the unused slack. The margin is whole.
  - channel busy, with F1(a) (`w - c` under 40 s): at least `20 - s`, that is **10 s**, less the instructions between the check and the client's `deadline()`.
  - the agent stopped while its connection waits in the queue: no bound (a stopped client cannot hang up, so F1(a) does not drop it).
- Scenario: the save takes 10 s. Another client's publish holds the channel while its handler waits 30 s on an uploader in a long step. The agent's request is read 39 s after the check; its client is still waiting, so POLLHUP is not set. Its handler is asked, and the uploader takes and accepts the ask 29 s later. The agent's client gave up at 40 s, so the answer is lost. The request expires at `sent + 78 + e`; the hold ends at `sent + 90 + e`. **12 s of margin, not 40.**
- Not a fault of the code: the margin stays positive without a stop, as F1(b)'s closing assumed. skyzfsd's own module doc says that a client whose budget ends while the handler works can still have its publish made.
- Bullet 1 of the plan doc also puts "the connect, the write" outside the bound. They are inside the client's deadline. What is outside every limit is the few instructions from the check to `deadline()`, and a stop of the agent while it is connected.
- Suggested text for `ASKING_SLACK`: "Where skyzfsd reads the request within `IO_LIMIT` of the check, it is accepted, if at all, within `ASK_LIMIT` of the check, and it expires at least `HOLD_MARGIN` before the hold ends. Where the channel is busy, F1(a) bounds the read by the client's wait, and the handler may then take up to `ANSWER_LIMIT` (30 s). The expiry then falls at least `HOLD_MARGIN - ANSWER_LIMIT` (10 s), plus what the save left of the slack, before the hold ends. Not bounded: a stop of the agent between the check and its client's deadline, or while its connection waits in skyzfsd's queue." The engine comment can point there instead of saying "by the hold's margin".
- **For the lead:** the notes close F1(b) with "the gap between the hang-up check and the handler, which only enqueues". The handler enqueues and then waits up to 30 s, and the uploader accepts when it takes the ask. That gap is what the margin absorbs here.
- Certainty: certain in the code. It was not run end to end, since no fake reproduces skyzfsd's queue.

### Test gaps (none blocks)

- **T-a. The 10 s boundary is pinned only to the second.** Plants with the check 500 ms late (C1c3) and 999 ms late (C1c4) survive; 1 s late is killed (96 rows). The fake clock counts ms, so a row at 10 001 ms would pin the boundary exactly. The test doc's "the boundary at 10 s moved" is true only for moves of a second or more.
- **T-b. The report's value, and how often it is told, are not pinned.** `NotSent(0)` (R4) survives, and so does the wall clock's time in place of the steady clock's (R5). Each row has at most one skip, so no row can tell "told at each skip" from "told once a process". Under R4, a production run would print one line per publish however many skips there are.
- **T-c. The wall-clock step lasts only until the first send of a row whose answer is lost.** `LostAnswer::ask` sets `agent_skew_ms = self.skew_ms` (`engine/tests.rs:3992`), which is 0 in `c1_run`, so it undoes the step. The kept rows, where a step would last, run only unstepped.
  - T3 is still met: each course kills C1e on its own. With the back rows turned forward (T1e), 72 rows fail; without the 2 h course (T2e), the 96 back rows fail.
  - But "stepped forward two hours" overstates the row. Say "until the first send", or run the kept rows stepped too.
- **T-d (optional).** The kept rows (T5) do not check that the publish was made.

### Nits

- **N1.** `Report::NotSent`'s doc (`plan.rs:503-511`) says "where each save is that slow, it ends `Why::NoProgress`". That holds only on a pool where no cut is counted. Probe, with every asking save slow:
  - Idle and Abandoned: 9 askings, `NoProgress(3)` reported, then `abandoned no-progress`.
  - Busy: a skipped ask counts no stall, so the publish ended `too-old` after `AGE_MAX`, with no `no-progress` line. That took 600 skips at 11 s and 172 at 41 s.
- **N2. "Told once per distinct value" is in effect "told at each skip, except an exact repeat of the ms".** `tell` (`engine.rs:2124-2133`) drops a report equal to one already kept for the name. The probe's clock steps the same at every save, so its 600 skips print one line. In production the ms rarely repeat, so a publish whose saves are all slow prints a line at each skip, at most one a round, up to `AGE_MAX`. That is fine, but the doc of `NotSent` should say which of the two is meant. Every skip kept also adds an entry to `reports` while the publish is under way; that is bounded by `AGE_MAX`.
- **N3.** The description cites 3ea9be9 and aad248a "(#160)" for #157's R1. The fix is 214c69c (#160, "the manifest's list limit counts the snapshots"). 3ea9be9 is #161 (`holds -r` and `tagged.lua`), and aad248a is #159 (testing's recorder). The claim holds.

### Your points

**1. `not-sent <ms>` (`engine.rs:1838-1842`).** It is told only on the skip, and the return follows it, so it is never told for a request that was sent. It goes through the report sink, which is standard error (`program::wired`, pinned for M4 and M5 by `the_wiring_sets_the_agent_as_the_program_runs_it`), and it is told before the round goes on.
- Dedupe: see N2.
- Consumers: in `tests/` and `.github/`, only `agent_retain_check.py` parses report lines, and only `not-retired`. No judge fails on a report word it does not know.
- No rig reaches the skip. The agent rig's only SIGSTOP (case `late`) is at `asked:after`, after the send, so no course stops the agent between the asking save and the check.
- The line's format is pinned in `each_outcome_report_and_exit_is_told_apart`.

**2. The C1 test's rows.** 552 rows, which the test asserts. T3, T4 and T5 are done as described; the gaps above are about how far they reach.

| Plant | Result |
|---|---|
| C1e of the look (the check on the wall clock) | **killed, 144 rows**: the 48 two-hour rows at 0 and 10 s, and the 96 step-back rows past the slack. 12 of them release the hold while a request pends |
| C1a, no check | killed, 384 rows (every row past the slack); early release in 36 rows, all at 200 s with uploads stuck. So nit 7's 90 s is right: none at 81 s |
| C1b, the slack left out of the deadline | killed, 552 (the span) |
| C1c, twice the slack / C1c2, 1 s late | killed, 96 each (the rows at 11 s) |
| C1c3, 500 ms late / C1c4, 999 ms late | **survive** (T-a) |
| C1d, `>=` / C1d2, half the slack | killed, 96 each (the rows at 10 s) |
| C1e2, wall clock with the sign reversed / C1h, the steady clock's operands swapped | killed, 384 each |
| C1e3, the larger of the two clocks | killed, 48 (the two-hour rows within the slack) |
| C1e4, the smaller of the two clocks | killed, 96 (the step-back rows) |
| C1f, the steady clock read after the save | killed, 384 |
| C1g, the check before the point `Ask` | survives; equivalent in production, as before |
| R1, the skip not told | killed, 384 |
| R2, told but sent all the same | killed, 384; 36 early releases |
| R3, told at every ask | killed, across many engine tests |
| R4, told as `NotSent(0)` / R5, told with the wall clock's time | **survive** (T-b) |
| T1, the test's back course turned forward (head code) | passes, as it should |
| T1e, the same with C1e / T2e, no two-hour course with C1e | killed, 72 / 96 (T-c) |

**3. `ASKING_SLACK`'s doc.** Nit 3 is done. Nit 4 names F1(a)'s condition correctly ("but for the handler's own time after that test"), but the conclusion still claims the whole margin: see D1. The residual window is right in kind, and wider in its list than it needs to be. Nits 5, 6 and 7 are done and match the code: the `Phase::Asked` field docs give `held_until` as `asked + slack + ASK_LIMIT + expiry + margin`, as the code computes it.

**4. #187 G1.** `channel_shown` (`serve.rs:957`) now destructures `ChannelFigures` with no `..`. The type is the crate's own and not `#[non_exhaustive]`, so a new figure stops the build:
- with a fifth figure, `cargo build -p skyzfsd` fails with E0027 at the destructure (plant G1a);
- with the base's field access and the same fifth figure, it builds (G1b), which was the gap.

The other direction already held, since the `ChannelShown` literal there names every field. Correct, and the build is the test.

**5. Earlier items.** Checked against `zfs-topology`:
- **S1:** `Agent::set_outcome_sink` and `an_outcome_is_out_before_the_record_forgets_it`, in 99e00ae (#167).
- **S8 and T2:** `program::wired`, `configured` and `volume_of`, with `the_wiring_sets_the_agent_as_the_program_runs_it` (the expiry for M2, the streams for M4 and M5, the volume's id for M8), in 99e00ae; `an_agent_whose_directory_another_holds_exits_8` (M1) in 1cf1428 (#149).
- **#157's R1:** see N3.

All confirmed.

### Gates at `fd1a89f`

| Gate | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo clippy --all-targets -D warnings`: workspace plain; `skyzfsd --features test-hooks`; `skyzfs-ublk-sys --features control-test-program`; `skyzfs-agent-cli --features test-hooks` | clean, each |
| `cargo test -p skyzfs-agent` | 379 passed |
| `cargo test -p skyzfsd` plain / `--features test-hooks` | 149 + 3 / 205 + 3 passed |
| `cargo test -p skyzfs-ublk` | 162 + 1 + 1 passed |
| `cargo test -p skyzfs-agent-cli --features test-hooks` | 8 passed |
| `RUSTDOCFLAGS='-D warnings' cargo doc --no-deps` for `skyzfs-agent`, `skyzfsd`, `skyzfs-agent-cli` | clean |

I did not run the workspace-wide tests; CI's `test` does.

### CI on `fd1a89f`

Read from the job logs:
- **Daemon rig** (24.04, 26.04, 26.04-arm): each reads 53 PASS, 1 WAITING (`pin_failed_volume_while_a_request_is_held`) and 2 NA (`pin_c_kill_with_applied_unacknowledged`, `ctl_delay_before_apply`), with the five controls failing as they must. That is the expected table, as on earlier heads.
- **Agent rig:** all eight parts end with worst exit 0 and no FAIL. Ok lines, pins plus premises: r 99, d 96, a1 150, a2 148, f 21, fz 21, rt 114, k 1086.
- **Publish rig:** 177 ok, worst exit 0. **Cut-daemon rig** (26.04, 26.04-arm, 26.04-upload): worst exit 0.
- **Replay through skyzfsd** (pull-request budget): 0 failed among the prefixes checked (120 of 2082 on 26.04, 123 of 2197 on 24.04), and every control as `EXPECTED`. Write into a hole: 0 violations, `withheld` caught, on both images.
- `ci` (lint, test, unit-arm64, s3-backends), `coverage`, `e2e`, `k3s-smoke` and the push run of `skyzfs-ci`: success.

Codex had posted nothing on the pull request when I looked.

---
_Generated by [Claude Code](https://claude.ai/code)_
