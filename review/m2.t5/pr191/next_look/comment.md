## Next look at #191, head `8cd4fca`

**Nothing blocks the merge.** P1 and n1 to n5 are taken as claimed:
- I checked each against the code.
- I ran the plant table again: R9 is now killed, and no plant became
  weaker.
- A second probe confirms P1's retention clause.
- Gemini's four comments are answered correctly and resolved.
- The gates are clean, and all 27 checks completed (23 succeeded, and 4
  were skipped as expected).

Two new nits, about doc wording only:
- **n6**: the module docs of `program.rs` still state the old cost of a
  restart, so they now disagree with `run`'s docs in the same file.
- **n7**: a test's doc repeats the phrase that n1 replaced.

I would fix n6 here, but it does not hold the merge.

I built the head in a clean worktree on rustc 1.100.1 (current stable).
I planted mutants one at a time in a second worktree and restored each
one. Every plant result below is copied from the plant output file.

### Outcomes

| Item | Outcome |
|---|---|
| P1 | **Closed.** `run`'s docs (`program.rs:1591-1602`) carry the suggested text. Two probes at `8cd4fca` agree with it, including retention, which at `339c64f` rested on the code alone. One older doc still says the old thing: n6. |
| n1 | **Closed** (`plan.rs:522-526`). A test doc still has the old phrase: n7. |
| n2 | **Closed** (`engine.rs:1798-1804`). The comment says "at least 10 s" and names both windows that are not bounded. |
| n3 | **Closed** (`record.rs:329-331`). |
| n4 | **Closed.** R9 (an exact repeat told again) is now killed, by `each_send_skipped_for_the_slack_is_told_with_its_time`; it survived at `339c64f`. R6 (told once a process) is still killed by the same test. |
| n5 | **Closed.** The test runs 720 rows. The 240 dropped rows were exact repeats. Every plant has the same verdict as before, except R9, now killed. In each plant, every group of rows that are not kept fails exactly as before, and every kept group fails exactly half as many (24 became 12). The early releases and the failing tests are the same. `skew_ms: None` behaves as the old `Some(step_ms)` did. |
| Gemini's four comments | **Answered correctly, and resolved.** Each answer is right, and its plant figures match my output file. Gemini's second review, of `8cd4fca`, has no findings. |
| Gates | **Clean.** |
| CI | **Green.** I read the agent rig's tables: every pin and premise reads `ok` in all eight parts, and each part ended with worst exit 0. |

### n6 (doc, new; fix here preferably; does not block): the module docs still state the old cost of a restart

`crates/skyzfs-agent/src/program.rs:130-134` is in the module docs, from #167, and is not in this diff. It says the restart rule "has a cost while the daemon is down: each round that fails reads the record again, walks the pool's holds again at its sweep, and tells again every `stopped` line and every report of a stall that the restart made it forget."

- **The stall report.** While the daemon is down, a stall report is not told again, because it needs an ask anew and so the daemon's count. `run`'s docs, fixed by P1, now say this correctly. In the probe from the first review (run again at `8cd4fca` with the same output), no `no-progress` line is told in the four rounds with the daemon away. It comes back once, when the daemon returns.
- **Retention's reports.** The sentence leaves them out, but they are told again each such round. A new probe: two published names, keep 1, and the daemon away, so that the retire is not answered. Four rounds of restart, retain and forget tell `not-retired` once in each round (`[1, 1, 1, 1]`). Without the restart, it is told once in all (`[1, 0, 0, 0]`).

So two places in `program.rs` now say different things. This is the same gap as the notes' M2.7a line, which the author has sent to the lead. I missed this sentence at `339c64f`, because my search was for the words of the new sentence.

Suggested text: "...and it has a cost while the daemon is down: each round that fails reads the record again, walks the pool's holds again at its sweep, and tells again the stops of publishes stopped for a person and retention's reports. A stall report is told again only at the first ask anew after a restart, which needs the daemon (`run`'s docs)."

Certainty: certain, from the code and the two probes.

### n7 (test doc, new; optional)

`crates/skyzfs-agent/src/engine/tests.rs:4553-4555`, the doc of `each_send_skipped_for_the_slack_is_told_with_its_time`, says: "(11, 11 and 12 s tell two), as the engine tells every report (`Report::NotSent`'s doc; ...)". This is the phrase that n1 replaced. It cites `NotSent`'s doc, which now reads "as the engine's `tell` tells a report". The same words would do here.

### P1 and n1 to n5, checked

- **P1.** The text is right against the code. Only comments changed outside the tests between `339c64f` and `8cd4fca`.
  - `Agent::restart` (`engine.rs:756-768`) clears `swept`, `stopped`, `reported` and `retention.told`, and keeps `reports`.
  - `tell` dedupes on `reports` (`engine.rs:2123-2132`).
  - The stall report is guarded by `reported` in the ask anew (`engine.rs:1932-1943`).
  - Retention's `say` dedupes on `retention.told` (`engine/retain.rs:707-717`). A retire that is not answered says `NotRetired` (`engine/retain.rs:413-417`).
  - The restart probe from the first review gives the same lines at `8cd4fca`. With the daemon away, each round tells the stop of the publish recorded stopped for a person and sweeps once. `HeldAway` is told in round 1 only, and `no-progress` is not told. Once the daemon is back, a restart tells the stop and `NoProgress(4)`.
  - The implementation notes are not touched by this pull request. No other doc in `crates/`, `bins/` or `docs/` states what a restart tells again, apart from n6.
- **n5.** `LostAnswer` reads `no_answer` only inside `!self.lost` (`tests.rs:3990-4003`). A kept row starts with `lost: kept` (`tests.rs:4308`), so its two `no_answer` runs were the same run.
  - `rows == want == (2 + 3 * 6) * (24 + 12) == 720`.
  - With `skew_ms: None`, the step the hook makes at the first asking (`tests.rs:4351`) lasts. The old `Some(step_ms)` set the skew to the same value at the lost answer.
  - The other user of `LostAnswer` passes `Some(skew_ms)` (`tests.rs:4041`).

### Plants

All were run against the agent's library tests, at both heads. "+ new test" means that `each_send_skipped_for_the_slack_is_told_with_its_time` failed too. The figures are rows of the C1 test.

| Plant | At `339c64f` (960 rows) | At `8cd4fca` (720 rows) |
|---|---|---|
| C1a, no check | 720 + new test, 36 early | 540 + new test, 36 early |
| C1b, the slack left out of the deadline | 960 | 720 (every row) |
| C1c, twice the slack / C1c2, 1 s late | 288 + new test each | 216 + new test each |
| C1c3, 500 ms late / C1c4, 999 ms late / C1c5, 1 ms late | 144 each | 108 each (the 10 001 ms rows) |
| C1d, `>=` / C1d2, half the slack / C1d3, 1 ms early | 144 each | 108 each (the 10 000 ms rows) |
| C1e, the check on the wall clock | 576, 12 early | 432 (144 kept, 288 others), 12 early |
| C1e2, the sign reversed / C1h, the operands swapped | 720 + new test, 36 early | 540 + new test, 36 early |
| C1f, the steady clock read after the save | 720 + new test | 540 + new test |
| C1e3, the larger clock / C1e4, the smaller | 336 / 240 (C1e4: 12 early) | 252 / 180 (C1e4: 12 early) |
| C1g, the check before the point `Ask` | survives | survives (equivalent in production, as before) |
| R1, not told / R4, `NotSent(0)` / R7, the time past the slack | 720 + new test each | 540 + new test each |
| R2, told but sent | 720 + new test, 36 early | 540 + new test, 36 early |
| R3, told at every ask | 27 tests, 600 rows | the same 27 tests, 450 rows |
| R5, the wall clock's time | 480 | 360 |
| R6, told once per publish | new test | new test |
| R8, rounded to the second | 144 | 108 |
| R9, an exact repeat told again | **survives** | **killed: new test** |
| T1, the back course turned forward (head code) | passes | passes |
| T1e / T2e / T3e / T4e, test bends with C1e | 624 / 240 / 288 / 576 | 468 / 180 / 144 / 432 |
| H1, the asking hold on the wall clock | 3 tests + 44 rows, all early | 3 tests + 44 rows, all early |
| H1t, H1 with the step undone at the lost answer | 3 tests + 10 rows, all early | 3 tests + 10 rows, all early |
| TD, the publish never counted made | 80 + new test | 40 + new test |

H1's and H1t's rows are all rows that are not kept, so their counts stay. TD's kept groups went from 4 rows to 2. The author's figures, in the answer and on Gemini's threads, match this table: 108, 108, 540 and 432, and R9 and R6 fail the new test.

### Gates at `8cd4fca`

| Gate | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo clippy --all-targets -D warnings`, in four builds: the workspace plain; `skyzfsd --features test-hooks`; `skyzfs-ublk-sys --features control-test-program`; `skyzfs-agent-cli --features test-hooks` | clean, each |
| `cargo test -p skyzfs-agent` | 380 passed |
| `cargo test -p skyzfsd`, plain / `--features test-hooks` | 149 + 3 / 205 + 3 passed |
| `cargo test -p skyzfs-ublk` | 162 + 1 + 1 passed |
| `cargo test -p skyzfs-agent-cli --features test-hooks` | 8 passed |
| `RUSTDOCFLAGS='-D warnings' cargo doc --no-deps` for `skyzfs-agent`, `skyzfsd` and `skyzfs-agent-cli` | clean |

### CI on `8cd4fca`

All 27 check runs completed: 23 succeeded and 4 were skipped. The 4 skipped are as expected:
- coverage's badges;
- the `lint`, `test` and `unit-arm64` jobs of the `skyzfs-ci` push run. Its `gate` sees the open pull request, and `ci`'s own `lint`, `test` and `unit-arm64` succeeded.

Only `crates/skyzfs-agent` changed, so the daemon, replay, control, publish and cut-daemon rigs did not run.

**Agent rig.** All eight parts end with worst exit 0, and every pin and premise line reads `ok`. The counts are r 99, d 96, a1 150, a2 148, f 21, fz 21, rt 131 and k 1051.

a1 and a2 have one pin fewer than at `339c64f`: the `name_not_given_up` pin of a case where the retry took T's own name. `agent_check.py` makes that pin only when the name is reused, and that depends on the second the retry runs in. Those cases have no `name_reused` observation this time. After taking the timestamps out of the names, every other part has the same pins as before.

Codex had posted nothing when I looked, after CI ended.

---
_Generated by [Claude Code](https://claude.ai/code)_
