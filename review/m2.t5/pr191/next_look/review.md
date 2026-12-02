# Next look at #191, head 8cd4fca

The review at 339c64f is `../review.md` and `../comment.md`. The author's
answer is https://github.com/skyzfs/skyzfs/pull/191#issuecomment-7334018044.
One commit, 8cd4fca, on top of 339c64f. It changes only comments in
`engine.rs`, `plan.rs`, `record.rs` and `program.rs`, and the tests in
`engine/tests.rs`. I checked that no line of code outside the tests
changed (`git diff 339c64f..8cd4fca`, with comment lines left out, is
empty).

Files here:
- `plants191b.py`: the plant table of `../plants191.py`, with the C1
  test's new anchors (`want`, `rows`, `skew_ms: None`; T3e's count;
  T4e and H1t now plant `Some(0)`), and a dry run (`DRY=1`).
- `plants191b.out`: its output at 8cd4fca, every plant run alone in a
  clean worktree and restored after.
- `probe191b_retain.rs`: a probe for P1's retention clause, appended to
  `engine/retain/tests.rs` in the plant worktree, after the plants.
- `probes191b.out`: that probe's output, and that of `../probe191.rs`
  run again at 8cd4fca.
- `comment.md`: the comment to post.

## Outcome

Nothing blocks the merge. P1 and n1 to n5 are taken as claimed. Two new
nits about doc wording, neither of which blocks:
- n6: the module docs of `program.rs` still state the old cost of a
  restart, now in disagreement with `run`'s docs in the same file.
- n7: a test's doc repeats the phrase that n1 replaced.

## P1

`program.rs:1591-1602` is the suggested text, with "(the daemon is
away, say)", "(`no-progress`)", the link to `Agent::restart` and the
references added. Right against the code:
- `Agent::restart` (`engine.rs:756-768`) clears `swept`, `stopped`,
  `reported` and `retention.told`, and keeps `reports`.
- `tell` dedupes on `reports` (`engine.rs:2123-2132`).
- `no-progress` is guarded by `reported` in the ask anew
  (`engine.rs:1932-1943`).
- Retention's `say` dedupes on `retention.told` (`retain.rs:707-717`),
  and `retire_ref` says `NotRetired` on an error (`retain.rs:413-417`).

Probes at 8cd4fca (`probes191b.out`):
- `probe191.rs` prints the same lines as at 339c64f. With the daemon
  away, four rounds of begin, restart, settle and forget:
  - the stop of the publish recorded stopped for a person is told every
    round;
  - `HeldAway` is told in round 1 only;
  - `no-progress` is not told;
  - there is one sweep a round.
  With the daemon back and one restart, the stop is told and
  `NoProgress(4)` is told. With no restart after that, nothing is told.
- `probe191b_retain.rs`: two published names, keep 1, and the daemon
  away, so the retire is not answered. Four rounds of restart, retain
  and forget tell `not-retired` once each round (`[1, 1, 1, 1]`). Four
  rounds without the restart tell it once (`[1, 0, 0, 0]`). This
  confirms the retention clause, which at 339c64f rested on the code
  only.

Other docs:
- The implementation notes are not touched by the pull request. Their
  M2.7a line has the stall-report gap, and the author has sent that to
  the lead.
- `program.rs:130-134` (module docs, from #167, not in the diff) still
  says the old thing. See n6.
- No other doc in `crates/`, `bins/` or `docs/` states what a restart
  tells again.

## n1 to n5

- n1: `plan.rs:522-526` now reads "as the engine's `tell` tells a
  report". Right. The test doc still repeats the old phrase (n7).
- n2: `engine.rs:1798-1804` now reads "at least 10 s on a busy one". It
  names both windows that are not bounded: a stop before the client
  reads its deadline, and a stop while the connection waits. Right.
- n3: `record.rs:329-331` now reads "but in the cases
  [`crate::plan::ASKING_SLACK`] calls not bounded". Right.
- n4: `each_send_skipped_for_the_slack_is_told_with_its_time` now also
  runs saves of `[11_000, 11_000, 12_000]` and expects `[11_000,
  12_000]`.
  - R9 (an exact repeat told again) is KILLED by this test alone. It
    SURVIVED at 339c64f.
  - R6 (told once in a process for each publish) is still KILLED by it.
- n5: a kept row runs `no_answer = false` only.
  - `LostAnswer` reads `no_answer` only inside `!self.lost`
    (`tests.rs:3990-4003`), and a kept row starts with `lost: kept`
    (`tests.rs:4308`). So the 240 rows that were dropped repeated other
    rows exactly.
  - `rows == want == (2 + 3 * 6) * (24 + 12) == 720`.
  - `LostAnswer::skew_ms` is an `Option`:
    - `c1_run` passes `None`, so the hook's step at the first asking
      (`tests.rs:4351`) lasts. This is the same as the old
      `Some(step_ms)`, which set the skew to the step it already had.
    - The other user passes `Some(skew_ms)` (`tests.rs:4041`).

### The plant table again

Every plant applies at 8cd4fca (dry run). Compared with
`../plants191.out` at 339c64f:
- every verdict is the same, except R9, which is now KILLED;
- every group of rows that are not kept fails the same number of rows;
- every kept group fails exactly half as many, because the dropped rows
  were duplicates: 24 became 12, and TD's 4 became 2;
- the same number of rows release a hold early;
- the same tests fail.

No plant became weaker. Counts at 8cd4fca (from `plants191b.out`):

| Plant | At 339c64f | At 8cd4fca |
|---|---|---|
| C1a | 720 + new test, 36 early | 540 + new test, 36 early |
| C1b | 960 | 720 |
| C1c, C1c2 | 288 + new test | 216 + new test |
| C1c3, C1c4, C1c5 (T-a: 500, 999, 1 ms late) | 144 | 108 (the 10 001 ms rows) |
| C1d, C1d2, C1d3 | 144 | 108 (the 10 000 ms rows) |
| C1e | 576, 12 early | 432 (144 kept, 288 others), 12 early |
| C1e2, C1h | 720 + new test, 36 early | 540 + new test, 36 early |
| C1f | 720 + new test | 540 + new test |
| C1e3 / C1e4 | 336 / 240 (C1e4: 12 early) | 252 / 180 (C1e4: 12 early) |
| C1g | survives | survives (equivalent in production) |
| R1, R4, R7 | 720 + new test | 540 + new test |
| R2 | 720 + new test, 36 early | 540 + new test, 36 early |
| R3 | 27 tests, 600 rows | the same 27 tests, 450 rows |
| R5 | 480 | 360 |
| R6 | new test | new test |
| R8 | 144 | 108 |
| R9 | **survives** | **killed: new test** |
| T1 | passes | passes |
| T1e / T2e / T3e / T4e | 624 / 240 / 288 / 576 | 468 / 180 / 144 / 432 |
| H1 | 3 tests + 44 rows (all early) | 3 tests + 44 rows (all early) |
| H1t | 3 tests + 10 rows (all early) | 3 tests + 10 rows (all early) |
| TD | 80 + new test | 40 + new test |

"new test" is `each_send_skipped_for_the_slack_is_told_with_its_time`.
H1's and H1t's rows are all rows that are not kept, so their counts do
not change.

The author's figures (answer and Gemini threads) match this file:
- 108 for 1 ms late and for 500 ms late;
- 540 and the new test for `NotSent(0)`;
- 432 for C1e;
- R9 and R6 fail the new test.

## Gemini

There are four comments on 339c64f, each answered on its thread by the
author, and all four threads are resolved:
- 4764035799, the restart doc: fixed with P1's text. The answer is
  right.
- 4764035810, the skew as an `Option`: taken. The answer's figure, "C1e
  still fails 432 rows", matches.
- 4764035816, the duplicate kept rows: taken. Its table (108, 108, 540,
  432) matches.
- 4764035821, a repeat of the same ms: taken. "A `tell` with no dedupe
  fails this test" is R9, and "per kind" is R6. Both match.

Gemini's second review, at 8cd4fca, has no findings.

## n6 (doc, new; fix preferably here; does not block)

`crates/skyzfs-agent/src/program.rs:130-134`, in the module docs, from
#167: "it has a cost while the daemon is down: each round that fails
reads the record again, walks the pool's holds again at its sweep, and
tells again every `stopped` line and every report of a stall that the
restart made it forget."

This is wrong in two ways:
- **The stall report.** While the daemon is down, a stall report is not
  told again. It needs the ask anew, which needs the daemon's count. In
  `probe191.rs`, no `no-progress` is told in rounds B1 to B4, and it
  comes back once, in phase C.
- **Retention's reports.** They are told again each round
  (`probe191b_retain.rs`), and the sentence leaves them out.

`run`'s docs in the same file (1591-1602) now say the right thing, so
the two disagree. This is the same gap as the notes' M2.7a line. I
missed it at 339c64f, because my search there was for the new
sentence's words.

Suggested text: "...and it has a cost while the daemon is down: each
round that fails reads the record again, walks the pool's holds again at
its sweep, and tells again the stops of publishes stopped for a person
and retention's reports. A stall report is told again only at the first
ask anew after a restart, which needs the daemon (`run`'s docs)."

Certainty: certain, from the code and the two probes.

## n7 (test doc, new; optional)

`crates/skyzfs-agent/src/engine/tests.rs:4553-4555`: "(11, 11 and 12 s
tell two), as the engine tells every report (`Report::NotSent`'s doc;
the coverage note on #191)". This is the phrase n1 replaced in
`NotSent`'s doc, and it cites that doc, which now says "as the engine's
`tell` tells a report". The same words would do here.

## Gates at 8cd4fca

These ran in a clean worktree on rustc 1.100.1 (current stable):

| Gate | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| clippy `-D warnings`, all targets: the workspace plain; `skyzfsd --features test-hooks`; `skyzfs-ublk-sys --features control-test-program`; `skyzfs-agent-cli --features test-hooks` | clean, each |
| `cargo test -p skyzfs-agent` | 380 passed |
| `cargo test -p skyzfsd`, plain / `--features test-hooks` | 149 + 3 / 205 + 3 passed |
| `cargo test -p skyzfs-ublk` | 162 + 1 + 1 passed |
| `cargo test -p skyzfs-agent-cli --features test-hooks` | 8 passed |
| `RUSTDOCFLAGS='-D warnings' cargo doc --no-deps` for `skyzfs-agent`, `skyzfsd` and `skyzfs-agent-cli` | clean |

## CI at 8cd4fca

There were 27 check runs, all complete: 23 succeeded and 4 were
skipped. The skipped ones are as expected:
- coverage's badges;
- the `lint`, `test` and `unit-arm64` jobs of the `skyzfs-ci` push run.
  Its `gate` sees the open pull request, and `ci`'s own `lint`, `test`
  and `unit-arm64` ran and succeeded.

Only `crates/skyzfs-agent` changed, so the daemon, replay, control,
publish and cut-daemon rigs did not run.

**Agent rig.** I read each part's job log, not the colour. All eight
parts end with "done: worst exit 0", and every pin and premise line
reads `ok`:

| Part | Lines at 8cd4fca | Lines at 339c64f |
|---|---|---|
| r | 99 | 99 |
| d | 96 | 96 |
| a1 | 150 | 151 |
| a2 | 148 | 149 |
| f | 21 | 21 |
| fz | 21 | 21 |
| rt | 131 | 131 |
| k | 1051 | 1051 |

The pin names were compared after taking the timestamps out of the
publish names:
- r, d, f, fz, rt and k have the same pins as before.
- a1 lacks `pin_A-taken-before-1_name_not_given_up`, and a2 lacks
  `pin_A-manifest-after-1_name_not_given_up`. `agent_check.py` makes
  that pin only where the retry published under T's own name
  (`obs_*_name_reused`), and that depends on the second the retry ran
  in. The same cases have no `obs_*_name_reused` line this time (a1: 1
  such line, against 2 before; a2: 0, against 1). So no check was lost.

Codex had posted nothing when I looked, after CI ended. The pull request
reads mergeable (`clean`).
