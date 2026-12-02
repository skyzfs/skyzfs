## Review of #191 at `339c64f`

**Nothing blocks the merge.** D1 and T-a to T-d are closed, and I checked each one against the code and with plants. N1 to N3 are done. One doc finding remains: the sentence added to `run`'s docs (P1) says a restart tells every report again, and the code does not do that. It should be fixed, preferably here; whether it holds the merge is the lead's call, and I would not hold it. Gemini's review on this pull request found the same thing (its finding 1). All 26 checks on the head completed: 25 succeeded and 1 was skipped as expected (coverage's badges). I read the agent rig's tables, not just the pass/fail colour (below).

I built the head in a clean worktree on rustc 1.100.1 (current stable). I planted mutants one at a time in a second worktree, restoring each one, and ran a probe for P1. Every plant result quoted below is copied from the plant output file.

### Outcomes

| Item | Outcome |
|---|---|
| D1 | **Closed.** The three cases match a fresh derivation from the code, and so does "the connect and the write are inside [the deadline]" (below). |
| T-a | **Closed.** A check 1 ms, 500 ms or 999 ms late is killed by 144 rows each (the 10 001 ms rows). A check 1 ms early is killed by 144 rows (the 10 000 ms rows). |
| T-b | **Closed.** Each of these is killed: `NotSent(0)`; the wall clock's time; the time past the slack; the value rounded to the second; a report told once per publish. |
| T-c | **Closed.** The step lasts the whole row, and the kept rows run stepped. C1e is now killed by 576 rows; the kept rows alone kill it with 288. |
| T-d | **Closed.** The check is live on 80 rows and in the new test. |
| N1 | **Closed.** NoProgress where no cut is counted, TooOld where cuts are: matches `stalls` and my probe on #189. |
| N2 | **Closed**, with one nit (n1) on its new sentence. |
| N3 | **Closed** in this pull request's description (214c69c, #160). |
| `run`'s new sentence | **Not accurate**: see P1. |

### P1 (doc; fix, preferably here; does not block): a restart does not tell every report again

`crates/skyzfs-agent/src/program.rs:1593-1597` says: "a restart forgets what the process swept and told, so each such round walks the pool's holds again (the sweep) and tells again every stop and report of the publishes under way, one set of lines a round".

**What the code does:**
- `Agent::restart` (`engine.rs:756-768`) clears `swept`, `stopped`, `reported` and `retention.told`. It keeps `reports`, as its own doc says ("and so are the outcomes and reports not yet forgotten").
- `tell` drops any report already in `reports` (`engine.rs:2123-2132`). So every report of a publish under way that goes through `tell` is not told again after a restart. That is every kind except the stall report.
- The stall report (`no-progress`) is guarded by `reported` (`engine.rs:1932-1943`), so it is told again after a restart. But it is told only in `ask_anew`, after a count from the daemon, so it is not told again while the daemon is away.

**Probe** (`review/m2.t5/pr191/probe191.rs`; idle pool; four rounds with the daemon away, each doing what `schedule` does on a failed begin: begin, restart, settle, forget):
- t1 had been reported `NoProgress(3)` before the daemon went away. t2 was recorded as stopped for a person.
- t2's stop line: told every round.
- t1's `HeldAway` report: told in round 1 only.
- `no-progress`: never told while the daemon was away.
- The sweep (`tagged`): once a round. Round 1 had two, because of the restart just before it.
- With the daemon back and one restart: t2's stop was told again, and `NoProgress(4)` was told.
- With no restart after that: `NoProgress(5)` was not told, and there was no sweep and no stop line.

**Not probed:** `retention.told` is cleared too, and retention's reports (`say`, `engine/retain.rs:707-717`) depend on it. Retention runs after a failed begin's restart (`program.rs:1821-1830`), so its reports would also be told again each round. The sentence does not name them.

**Suggested text:** "The cost, where every round fails so (the daemon is away, say): a restart forgets the sweep, the stops and which stall and retention reports were made (`Agent::restart`). So each such round walks the pool's holds again, tells again the stop of each publish stopped for a person, and tells again retention's reports, one set of lines a round. The other reports of a publish under way are kept across a restart and not told again. A stall report is told again at the first ask anew after each restart, which needs the daemon's count." The implementation notes' line for M2.7a ("tells every stopped line and stall report again") has the same gap on the stall report.

Certainty: certain from the code and the probe for stops, `tell`'s reports, the stall report and the sweep. Retention is from the code only.

### D1, derived again

With `c` the check, `w` the moment skyzfsd has read the request whole, and `s` the save's time, the margin left is `60 - s - (w - c)`:
- The asking `held_until` is `sent + 10 + 40 + e + 40` (`engine.rs:1805-1811`).
- An accept falls at most `ANSWER_LIMIT` after `w`. The handler's limit runs from when it is asked (`control/handler.rs:86`), and the uploader accepts only while the reply is open (`uploader.rs:485`).
- The publish's deadline is its accept plus the expiry (`publish.rs:719`).

**Case 1 (free channel)**, `w - c <= IO_LIMIT`: at least `HOLD_MARGIN` plus the unused slack. The doc is right.

**Case 2 (busy channel)**: skyzfsd tests for a hang-up after the read and before the handler (`control.rs:199`, `server.rs:159-170`). The client hangs up at its deadline, so `w` falls within the client's wait, and the margin is at least `HOLD_MARGIN - ANSWER_LIMIT` plus the unused slack. The doc is right, less the few instructions from the check to `deadline()`, which case 3 names.

**Case 3 (not bounded)** is the right pair, and it is complete:
- `ask` reads its deadline first (`client.rs:41`), and the binary's limit is `ASK_LIMIT` (`bins/skyzfs-agent/src/main.rs:123-126`).
- `Deadline::write` returns `TimedOut` before writing once the deadline has passed (`client.rs:83-90`, `179-185`). So a stop before the write, resumed after the deadline, writes nothing, even though a first connect try can still succeed.
- A stop after skyzfsd has read the request is bounded by that read.
- What stays open is a connection that is still unread past the deadline: the agent stopped before `deadline()`, or stopped while queued. "The connect and the write are inside it" is right.

### Nits (optional)

- **n1.** `Report::NotSent`'s new sentence (`plan.rs:522-525`), "as the engine tells every report: once in a process for each value", is right for `NotSent`. It is not right for the stall report, which is told once per publish however its count grows (`reported`; the probe's `NoProgress(5)` was not told). Nor is it right for retention's reports, which are told again whenever they change. "as `tell` tells a report" would be exact.
- **n2.** The engine comment (`engine.rs:1800-1802`) says "10 s on a busy one"; "at least 10 s" would be exact. It also names only one of the two unbounded windows. It points to the plan doc, so this is fine as a summary.
- **n3.** `Phase::Asked` (`record.rs:328-329`): "the margin, which covers a request sent within the slack" holds except in the cases `ASKING_SLACK` calls not bounded. A pointer there would do.
- **n4.** The doc's "not told again" for an exact repeat of the value is not pinned. Plant R9, which tells the report at every skip including an exact repeat, survives. A row with saves `[11_000, 11_000, 12_000]` that expects `[11_000, 12_000]` would pin it. Gemini's coverage note says the same.
- **n5.** The kept rows run `no_answer` both ways, but `LostAnswer` reads it only behind `!lost`, so 240 of the 960 rows repeat other rows. This is Gemini's note, and I checked it against the code.

### Plants

All run against the agent's library tests. "+ new test" means `each_send_skipped_for_the_slack_is_told_with_its_time` failed too.

| Plant | Result |
|---|---|
| C1a, no check | killed: 720 rows (every row past the slack) + new test; 36 release the hold early |
| C1b, the slack left out of the deadline | killed: 960 (every row) |
| C1c, twice the slack / C1c2, 1 s late | killed: 288 each (the 10 001 and 11 000 ms rows) + new test |
| C1c3, 500 ms late / C1c4, 999 ms late / C1c5, 1 ms late | **killed: 144 each** (the 10 001 ms rows). C1c3 and C1c4 survived at #189's head |
| C1d, `>=` / C1d2, half the slack / C1d3, 1 ms early | killed: 144 each (the 10 000 ms rows) |
| C1e, the check on the wall clock | killed: 576 (288 kept rows, 288 others); 12 early releases. At #189's head: 144 |
| C1e2, the sign reversed / C1h, the operands swapped / C1f, the steady clock read after the save | killed: 720 each + new test |
| C1e3, the larger of the two clocks / C1e4, the smaller | killed: 336 (every two-hour row) / 240 (the step-back rows past the slack) |
| C1g, the check before the point `Ask` | survives; equivalent in production, as before |
| R1, not told / R2, told but sent | killed: 720 each + new test |
| R3, told at every ask | killed across many engine tests |
| R4, `NotSent(0)` | **killed: 720 + new test** (survived at #189's head) |
| R5, the wall clock's time | **killed: 480** (the stepped rows past the slack; survived at #189's head) |
| R6, told once per publish whatever the value | **killed: the new test** |
| R7, the time past the slack / R8, rounded down to the second | killed: 720 + new test / 144 (the 10 001 ms rows) |
| R9, an exact repeat told again | **survives** (n4) |
| T1, the back course turned forward (head code) | passes, as it should |
| T1e, T1 with C1e / T2e, no two-hour course with C1e | killed: 624 / 240 |
| T3e, only the kept rows, with C1e | **killed: 288**: the kept rows now run stepped (T-c) |
| T4e, the step undone at the lost answer (as at #189), with C1e | killed: 576, the same as without it |
| H1, the asking record's hold on the wall clock / H1t, H1 with the step undone at the lost answer | H1: killed by three dedicated tests and by 44 C1 rows (the two-hour rows at 0 and 10 000 ms, all early releases). H1t: the same three tests and 10 C1 rows (200 000 ms, step back) |
| TD, the publish never counted as made | **killed: 80 rows** (kept, Idle and Busy, not given up, not stuck: 4 for each save and step) + new test (T-d) |

So the persistence of the step adds no C1e row (T4e). C1e's gain comes from the kept rows now being stepped and from the value check. The persistence does show on H1, where it moves the rows that catch it into the two-hour course. The description's "96 before T-c" for C1e does not match my count at #189's head, which was 144; this is a detail.

### Gates at `339c64f`

| Gate | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo clippy --all-targets -D warnings`: workspace plain; `skyzfsd --features test-hooks`; `skyzfs-ublk-sys --features control-test-program`; `skyzfs-agent-cli --features test-hooks` | clean, each |
| `cargo test -p skyzfs-agent` | 380 passed (379 + the new test) |
| `cargo test -p skyzfsd` plain / `--features test-hooks` | 149 + 3 / 205 + 3 passed |
| `cargo test -p skyzfs-ublk` | 162 + 1 + 1 passed |
| `cargo test -p skyzfs-agent-cli --features test-hooks` | 8 passed |
| `RUSTDOCFLAGS='-D warnings' cargo doc --no-deps` for `skyzfs-agent`, `skyzfsd`, `skyzfs-agent-cli` | clean |

### CI on `339c64f`

Only `crates/skyzfs-agent` changed, so the daemon, replay, publish and cut-daemon rigs did not run.
- **Agent rig:** all eight parts end with worst exit 0. Every pin and premise line reads `ok`: r 99, d 96, a1 151, a2 149, f 21, fz 21, rt 131, k 1051. Compared with #189's head, rt carries #188's new `pin_O_*` lines, and k's kill points differ from run to run.
- `ci` (lint, test, unit-arm64, s3-backends, chart-lint), the push run of `skyzfs-ci` (gate, lint, test, unit-arm64), `coverage`, `e2e-tier-a`, the k3s smokes and the check's logic: success.

Codex had posted nothing when I looked. Gemini's review (posted at 02:45) has its four comments; the first is P1 here.

---
_Generated by [Claude Code](https://claude.ai/code)_
