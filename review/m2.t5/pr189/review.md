# Review of #189 at fd1a89f (M2.6c-3f: `not-sent`, the slack test's rows, #187 G1)

Base `zfs-topology` at fcb0b78; one commit, fd1a89f. Follow-up to the
look at 6ec5909 on #149 (T3, T4, T5, S10, nits 3 to 7) and G1 of #187.

Read the code before the description. Clean worktrees of the head, of
the base, and one for plants. rustc 1.100.1 (current stable).

## 1. `not-sent <ms>` (engine.rs:1838-1842, plan.rs:503-512, program.rs:1031-1036)

- Told through `tell` (engine.rs:2124-2133), which drops a report equal
  to one already in `self.reports` for the same name. `NotSent(took)`
  carries the steady clock's ms, so the dedupe is per (name, value):
  in production nearly every skip is told; two skips of one publish with
  the same ms are told once (probe below: with a fake clock that steps
  by the same amount at every save, N skips give 1 line).
- `self.reports` keeps entries of a publish under way across `forget`
  and `restart`, so the entries grow by one per skip until the publish
  leaves the record; bounded by the planner (NoProgress, or AGE_MAX).
- Never told for a request that was sent: the tell is followed by the
  return. No skip without a tell except for the dedupe above.
- Stream: the sink of reports is standard error (`program::wired`,
  pinned by `the_wiring_sets_the_agent_as_the_program_runs_it`'s M4/M5).
  Told before the round returns, like the other reports.
- Consumers: `grep` of `tests/` and `.github/`: only
  `agent_retain_check.py` matches report lines, and only
  `not-retired`; no judge fails on an unknown report line. The agent
  rig's SIGSTOP (case `late`, d6) is at `asked:after`, after the send,
  so no rig course reaches the skip.

## 2. The C1 test's rows and plants

`plants189.py`, results in `plants189.out` (R2 and R5 rerun with fixed
anchors). 552 rows: past the slack 384 (11, 41, 81, 200 s x 4 courses x
24), within 168.

- C1e (wall clock, the look's plant): KILLED 144 = 48 two-hour rows at
  0 and 10 s (never sent at the first record, so `sent != askings`) + 96
  step-back rows past the slack (sent, not told); 12 of them release
  the hold while a request pends.
- C1a: 384; early releases 36, all at 200 s with uploads stuck (12 per
  non-kept course; `c1a-full` breakdown), none at 81 s: nit 7's 90 s
  holds.
- C1b 552; C1c, C1c2 96 (11 s); C1c3 (+500 ms), C1c4 (+999 ms) SURVIVE:
  the boundary is pinned to the second.
- C1d (>=), C1d2 (half) 96 (10 s). C1e2, C1h 384. C1e3 (max of clocks)
  48. C1e4 (min) 96. C1f 384. C1g survives (equivalent in production).
- R1 (not told) 384. R2 (told, sent) 384, 36 early. R3 (told at every
  ask) many engine tests. R4 (`NotSent(0)`) and R5 (wall-clock value)
  SURVIVE: the value and the count of lines are not pinned.
- T1 (back course turned forward, head code) passes; T1e (that with
  C1e) 72; T2e (no two-hour course, with C1e) 96: each course kills C1e
  alone.
- The step is undone at the first lost answer: `LostAnswer::ask` sets
  `agent_skew_ms = self.skew_ms` (tests.rs:3992; 0 in `c1_run`). Kept
  rows run only with step 0.

Probe (`probe189.rs`, `probe189.out`): every asking save slow, no
request ever sent. Idle and Abandoned: 9 askings, NoProgress(3), then
Abandoned(NoProgress). Busy: 600 askings (11 s) or 172 (41 s), no
NoProgress, Abandoned(TooOld). One `not-sent` line in every case: the
fake's ms repeat, so `tell`'s dedupe drops the rest. So `NotSent`'s doc
("where each save is that slow, it ends NoProgress") holds only where no
cut is counted.

## 3. `plan::ASKING_SLACK`'s doc: re-derived window

Constants: ASKING_SLACK 10 s, IO_LIMIT = REQUEST_LIMIT 10 s,
ANSWER_LIMIT 30 s, ASK_LIMIT 40 s, HOLD_MARGIN 40 s.

- `sent` (t0) read before the asking save; asking `held_until` =
  t0 + 10 + 40 + e + 40 (engine.rs:1805-1811, plan.rs:517-522).
- Check at c = t0 + s, s <= 10 (engine.rs:1838).
- Client: `skyzfs_control::ask` reads its deadline before connecting
  (client.rs:40-42): d = c + delta, closes by about d + 40.
- skyzfsd: one connection at a time; the request read whole at w within
  REQUEST_LIMIT of its accept; POLLHUP tested at w; dropped if the client
  closed (server.rs:316-353). So w < d + 40 unless the client cannot
  close (its process stopped while connected).
- The handler's limit starts when it is asked (handler.rs `began`), and
  the uploader accepts synchronously when it takes the ask, if the
  handler still waits (uploader.rs:479-491): accept <= w + 30.
- Latest expiry = accept + e <= w + 30 + e. Margin left =
  held_until - latest expiry = 60 - s - (w - c).
  - Channel free (w - c <= 10): >= 40 + (10 - s), HOLD_MARGIN whole.
  - Channel busy, F1(a): w - c < 40 + delta: >= 20 - s - delta >= 10 s - delta.
  - Agent stopped while its connection is queued: unbounded.
- skyzfsd's own control.rs says the same ("a client whose budget ends
  while the handler works can still have its publish made after it
  stopped waiting").

So: the plan doc's bullet 2 names the handler's time, but the headline
("expires HOLD_MARGIN before the hold ends", "Two conditions hold that
bound") and the engine comment (1797-1804: "So its expiry falls before
this held_until by the hold's margin") do not carry it: with F1(a) and a
busy channel the margin can be 10 s plus the unused slack. Bullet 1's
"the connect, the write" are inside the client's deadline; what is
outside it is the check-to-`deadline()` instructions and a stop of the
agent while connected.

## 4. #187 G1

`channel_shown` (serve.rs:957-973) destructures `ChannelFigures` with
no `..`; the struct is the crate's own, not `#[non_exhaustive]`, so a
new field fails to build there (plant G1a). The other direction was
already held: the literal `ChannelShown { .. }` in `channel_shown` names
every field (the `..ChannelShown::default()` uses at 931 and 947 are
for the states with no figures). At the base's field access a fifth
figure builds (plant G1b), which was the gap.

## 5. Claims of work done earlier

- S1: `Agent::set_outcome_sink` and `an_outcome_is_out_before_the_record_forgets_it`, both 99e00ae (#167). Confirmed.
- S8/T2: `program::wired`, `configured`, `volume_of` and
  `the_wiring_sets_the_agent_as_the_program_runs_it` (M2 expiry, M4/M5
  streams, M8 volume id) in 99e00ae (#167);
  `an_agent_whose_directory_another_holds_exits_8` (M1) in 1cf1428 (#149).
  Confirmed. (M6 is not claimed.)
- #157 R1: done, but by 214c69c (#160: "the manifest's list limit counts
  the snapshots"). 3ea9be9 is #161 (holds -r and tagged.lua, R1-reach of
  #160's review) and aad248a is #159 (testing's recorder). The
  description's commits are off; the claim holds.

## Gates (rustc 1.100.1)

fmt clean; clippy -D warnings clean (workspace plain, skyzfsd
test-hooks, skyzfs-ublk-sys control-test-program, skyzfs-agent-cli
test-hooks); tests: skyzfs-agent 379, skyzfsd 149+3 plain and 205+3
test-hooks, skyzfs-ublk 162+1+1, skyzfs-agent-cli test-hooks 8; doc -D
warnings clean for skyzfs-agent, skyzfsd, skyzfs-agent-cli.

Method note: the plant worktree and the head worktree shared one target
directory. This cargo reuses a unit across worktree paths, judged by
mtime, so a head run after a plant run can pick up the plant's build (a
head `cargo test -p skyzfsd` replayed G1b's `fifth` warning). All head
gates were rerun after touching the head's sources; the figures above
are from that run, and `cargo build -p skyzfsd -v` then read Fresh with
no `fifth` warning. Plants are unaffected (each edit is newer than any
artifact, so it is rebuilt).

## CI at fd1a89f (all 47 checks complete: 45 success, 2 skipped)

- Daemon rig 24.04 / 26.04 / 26.04-arm: 53 PASS, 1 WAITING, 2 NA, 5
  controls FAIL each, the expected table.
- Agent rig: eight parts, worst exit 0, no FAIL; ok lines (pins +
  premises) r 99, d 96, a1 150, a2 148, f 21, fz 21, rt 114, k 1086.
- Publish rig 177 ok, worst exit 0; cut-daemon rig 3 jobs worst exit 0.
- Replay through skyzfsd (PR budget): 0 failed (120/2082 on 26.04,
  123/2197 on 24.04), controls as EXPECTED; write into a hole 0
  violations, withheld caught, both images.
- Skipped: the reference replay jobs (paths) and coverage's
  "Publish badges".
- Codex: nothing posted when looked.

## Verdict

Nothing blocks. D1 (the margin under F1(a) is 10 s plus unused slack,
not HOLD_MARGIN; the docs claim it whole) should be fixed, preferably
here. Gaps T-a (boundary to the second), T-b (value and count of
`not-sent` unpinned), T-c (the step undone at the first lost answer),
T-d (kept rows check no outcome). Nits N1 (`NotSent` doc: Busy ends
too-old), N2 (dedupe per value), N3 (R1's commits). Text posted as
`comment.md`.
