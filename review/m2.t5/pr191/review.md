# Review of #191 at 339c64f (M2.6c-3 follow-up: the slack's margin by case; its boundary to the ms)

Base `zfs-topology` at 346d98c; one commit, 339c64f. Answers the review
of #189 at fd1a89f (D1, T-a to T-d, N1 to N3), which merged before the
answer, and adds M2.7a's open follow-up (a sentence in `run`'s docs).

Clean worktrees of the head and one for plants; rustc 1.100.1 (current
stable). Gates first, then the plants, then the probe, in that order
(the plant worktree shares the head's target directory, so no head gate
ran after a plant).

## D1: `ASKING_SLACK` (plan.rs:284-317), engine.rs:1795-1803

Re-derived from the code:

- `held_until` of the asking record = sent + ASKING_SLACK + ASK_LIMIT +
  e + HOLD_MARGIN (engine.rs:1805-1811, plan.rs `held_until`).
- The check at c = sent + s (s <= 10 s, engine.rs:1838).
- `skyzfs_control::ask` reads `deadline(limit)` first (client.rs:41),
  `limit` = ASK_LIMIT in the binary (bins/skyzfs-agent main.rs:123-126).
  The connect is retried only until the deadline (client.rs:206-247; a
  first try after it can connect), and `Deadline::write` returns
  `TimedOut` before writing once the deadline has passed
  (client.rs:83-90, 179-185): nothing is written after the deadline. So
  "the connect and the write are inside it" is right.
- skyzfsd: one connection at a time; request read whole within
  REQUEST_LIMIT of the accept; `hung_up` (poll HUP|ERR, zero timeout)
  tested after the read and before the handler (control.rs:191-209,
  server.rs:159-170, 330-353).
- The handler's limit runs from when it is asked (handler.rs `began`);
  the uploader accepts at once if the reply is not closed
  (uploader.rs:479-491); a publish's deadline is its accept plus the
  request's expiry (publish.rs:717-719).
- With w the moment skyzfsd has read the request whole: accept <= w +
  ANSWER_LIMIT, so the margin left = held_until - (accept + e) >=
  60 - s - (w - c):
  - w - c <= IO_LIMIT: >= HOLD_MARGIN + (SLACK - s). Doc case 1: right.
  - w within the client's wait (w < c + delta + ASK_LIMIT): >=
    HOLD_MARGIN - ANSWER_LIMIT + (SLACK - s) - delta. Doc case 2: right
    (delta, the instructions from the check to `deadline()`, is case 3).
  - Unbounded only where the connection stays open, unread, past the
    deadline: the agent stopped between the check and `deadline()`, or
    stopped while its connection waits in the queue. Doc case 3: right,
    and complete (a stop before the write, resumed after the deadline,
    writes nothing; a stop after skyzfsd read the request is bounded by
    that read).
- engine.rs comment: right in summary; "10 s on a busy one" is "at least
  10 s"; it names one of the two unbounded windows. Points to the plan
  doc. Optional nit.
- record.rs:325-329 (`Phase::Asked`): "the margin, which covers a request
  sent within the slack" holds but for the cases the plan doc calls not
  bounded. Optional nit.

## The other docs

- `Report::NotSent` (plan.rs:507-526), N1: a stall is counted at the ask
  anew after a skip only where the count is at the same place
  (`stalls`, plan.rs:686-706). Idle/Abandoned end NoProgress, Busy
  TooOld (my #189 probe). Right.
- N2: "Told at each skip ... once in a process for each value ... At
  most one a round for each publish". Right for `NotSent` (`tell`,
  engine.rs:2123-2132; `reports` kept across `restart` and `forget` for
  a publish under way). But "as the engine tells every report" is not
  right for the stall report (`reported`, engine.rs:1932-1943: told once
  per publish however its count grows, until it resets; probe phase D:
  NoProgress(5) not told) nor retention's (`say`, retain.rs:707-717:
  again whenever it changes). Nit.

## program.rs:1593-1597 (run's docs, M2.7a's follow-up)

"a restart forgets what the process swept and told, so each such round
walks the pool's holds again (the sweep) and tells again every stop and
report of the publishes under way, one set of lines a round".

- `Agent::restart` (engine.rs:756-768) clears `swept`, `stopped`,
  `reported`, `retention.told`, keeps `reports` (its own doc says so).
  `tell` dedupes on `reports`. So the reports of a publish under way made
  through `tell` (all kinds but NoProgress) are not told again.
- The stall report (NoProgress) is told again after a restart, at the
  next ask anew (`reported` cleared), which needs the daemon's count
  (`ask_anew`, `count`): not while the daemon is away.
- Probe (`probe191.rs`, `probe191.out`): an idle pool, t1 reported
  NoProgress(3); t2 recorded stopped for a person; then four rounds with
  the daemon away, each begin (fails), restart, settle, forget, as
  `schedule` does:
  - the HeldAway report of t1: round 1 only;
  - t2's stop: every round;
  - NoProgress: never;
  - the sweep: once a round (twice in round 1, after the restart before
    it).
  Daemon back, one restart: the stop again and NoProgress(4). No restart
  after: NoProgress(5) not told, no sweep, no stop.
- Retention: `retention.told` cleared at a restart, so its reports
  (`say`) are told again after each; retention runs after a failed
  begin's restart (program.rs:1821-1830). From the code; not probed.
- Gemini's review on #191 (comment 4764035799) found the same.

## Plants (`plants191.py`, `plants191.out`)

960 rows; the new test `each_send_skipped_for_the_slack_is_told_with_its_time`.

- T-a closed: C1c3 (+500 ms), C1c4 (+999 ms), C1c5 (+1 ms) killed, 144
  each (the 10 001 ms rows); C1d3 (-1 ms) killed, 144 (10 000 ms rows).
- T-b closed: R4 (`NotSent(0)`) 720 + new test; R5 (wall clock's value)
  480; R6 (once a process per publish) new test; R7 (less the slack)
  720 + new test; R8 (rounded down to the second) 144.
- T-c closed: C1e 576 (288 kept, 288 not); T3e (kept rows only, with
  C1e) 288; T4e (the step undone at the lost answer, as at #189, with
  C1e) 576, the same: the persistence adds no C1e row. It shows on H1
  (the asking hold timed on the wall clock): C1 rows 44 with it, 10
  without (H1t); three dedicated tests kill H1 anyway.
- T-d closed: TD (the publish never counted made) 80 rows (kept, Idle
  and Busy, not given up, not stuck: 4 per save and step) + new test.
- As before: C1a 720 (+ new test; 36 early releases); C1b 960; C1c,
  C1c2 288; C1d, C1d2 144; C1e2, C1h, C1f 720; C1e3 336; C1e4 240; C1g
  survives (equivalent in production); R1, R2 720; R3 many tests.
- R9 (no de-duplication: an exact repeat told again) survives: the doc's
  "not told again" is not pinned. Gemini noted the same.
- T1 (back course forward, head code) passes; T1e 624; T2e 240.

The kept rows run `no_answer` both ways, which `LostAnswer` ignores when
nothing is lost: 240 of the 960 rows repeat others (Gemini's note,
checked: `no_answer` is read only in `LostAnswer::ask`, behind `!lost`).

## Gates (rustc 1.100.1)

fmt clean; clippy -D warnings clean in four builds (workspace plain,
skyzfsd test-hooks, skyzfs-ublk-sys control-test-program,
skyzfs-agent-cli test-hooks); tests: skyzfs-agent 380, skyzfsd 149+3
plain and 205+3 test-hooks, skyzfs-ublk 162+1+1, skyzfs-agent-cli
test-hooks 8; doc -D warnings clean (skyzfs-agent, skyzfsd,
skyzfs-agent-cli).

## CI at 339c64f (26 checks: 25 success, 1 skipped)

- Only `crates/skyzfs-agent` changed: the daemon, replay, publish and
  cut-daemon rigs are not triggered.
- Agent rig: eight parts, worst exit 0; every pin and premise line ok:
  r 99, d 96, a1 151, a2 149, f 21, fz 21, rt 131, k 1051. Against #189:
  rt has #188's new `pin_O_*` lines; k's kill points differ by run.
- ci (lint, test, unit-arm64, s3-backends, chart-lint), skyzfs-ci push
  (gate, lint, test, unit-arm64), coverage, e2e-tier-a, k3s smokes, the
  check's logic: success. Skipped: coverage's "Publish badges".
- Reviews: Gemini (posted under the author's account) at 02:45: no
  blocking issue; its finding 1 is P1 here. No Codex comment when I
  looked.

## Correction to my look at #189

My hand-off after #189 said R5 had not built in the plant file. Wrong:
`plants189.out` has the rerun, R5 SURVIVED, as the #189 comment said.

## Verdict

Nothing blocks. P1 (program.rs sentence) should be fixed, preferably
here. Nits: N2's "every report"; engine.rs comment "10 s"; record.rs
"covers"; R9's repeat not pinned; the duplicate kept rows.
