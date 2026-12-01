# Review of skyzfs/skyzfs#185 (M2.T5: case Z pins #182's retire loop; #183's review carried)

Head at the start and at the end: 341a702 (five commits on 5adeee1, #182's
merge, and a merge of that same base; `zfs-topology` is now at eeb3562,
two notes commits after it). Both #182 and #183 are in the base. Test and
rig code only: `tests/kernel/agent-record.sh`, `agent_retain_check.py`,
`publish_check.py` (docstring) and their tests. No product code, workflow
or EXPECTED table changed. No tests/ or .github/ file differs between
0587e42 (the negative control's commit) and the head: the control ran the
head's rig and check on the agent before #182.

View formed from the diff, `crates/skyzfs-agent/src/engine/retain.rs`
(`retain_steps`, `retire_ref`, `Retention::refusing`), `program.rs`
(`schedule`), `bins/skyzfs-agent/src/main.rs` (the signal flag),
`skyzfs-control` (`ask`, its limits), `bins/skyzfsd/src/record.rs` and
`control/handler.rs` (when a `retire` line is written), and the kernel
runs' artifacts, before the description was read. No comments or reviews
on the pull request when read at the start or at the end (Codex had not
posted).

## Verdict

**Nothing blocks.** Z is sound: no input a correct agent leaves on this
rig gives `pin_Z_one_a_round` FAILED, and the negative control is a real
one (the head's rig and check, the agent before #182: only
`pin_Z_one_a_round` FAILED, 10 lines over 4 rounds, exit 1). F1a, F1b,
G1r and N1 to N5 are taken as described; the author's reason for leaving
out F1a's second condition holds. Kernel: the tip's dispatch (46747769906)
and the pull request's own run (46754256545) give rt 114 ok, 2 CAUGHT,
3 INFO, exit 0, and Z 3 retires over 4 rounds each; every other part
exit 0. CI: every check run at the head completed green (55 success,
coverage's badge job skipped); the daemon rig's tables have only their
controls failing, on all five jobs (`ci.md`).

What I would take, none blocking: TG1 (Z bounds the retires from above
only: an agent whose flag is never cleared passes it; #182's unit test
catches that one), TG2 (Z's premise lets an answer that sets no flag in
the window blame a correct agent; not reachable as the rig runs), TG3
(`rounds_then_term` has no test of its own), and the nits.

## Findings, most severe first

No defect found.

### TG1 (test gap, low): Z holds the retires while down from above only

`agent_retain_check.py:701-704` (`pin_Z_one_a_round`) fails more retire
lines than rounds, and nothing fails fewer. An agent whose `refusing` is
set and never cleared at the next round (`retain.rs:287` removed) asks one
retire in run2's round 1 and none after: 1 line over 4 rounds, ok; the last
run is a new process, so it retires everything and `pin_Z_retired_after`
is ok too. The same for a flag cleared every other round (2 over 4).
`z.py`, `z.out`: both exit 0. #182's unit test
`a_retire_refused_stopped_ends_the_round_s_retires`
(`engine/retain/tests.rs:1629`) asserts that the second round asks again
and names that mutant, so the code is covered; Z just does not show "the
next round asks again" on a kernel. Suggested: each `ok` round of run2
whose line came before the TERM (rounds 1 to 3) asked one retire. That is
safe for a correct agent: an `ok` round always runs retention
(`program.rs:1684`, skipped only on `restart`, which makes the round
failed), the names stay marked while nothing lands, and nothing halts it
before the TERM (no failure note in Z). Certainty: high.

### TG2 (test gap, low): an answer that sets no flag can blame a correct agent

`agent_retain_check.py:692` asks only that one line in the window be
`refused stopped` or `refused store`. `retain.rs:392-394` sets a flag on
those and on `no-answer`; any other refusal (`ended`, `asked`) lets the
round go on to the next name. So if the uploader ended during the outage
(`refused ended` from then on), a correct agent asks every name in each
later round and `pin_Z_one_a_round` fails "[server]" for the daemon's state
(`z.py`: "the uploader ended in round 2", 7 over 3, exit 1). Not reachable
as the rig runs: the lease (300 s) outlasts the ~35 s outage, and every
line in three kernel runs was `refused store`. Suggested: the premise
holds that every line in the window is `refused stopped`, `refused store`
or `refused no-answer`. Certainty: high on the mechanism, low on it
happening.

### TG3 (test gap, low): `rounds_then_term` is not tested

`agent-record.sh:732-741` is new and stubbed (`rtt`) in
`test_agent_record.sh`; it is not in the "is in the script" lists. Plants
that drop its SIGTERM, its `rounds` verdict or its `await_agent`, or make
its first wait unbounded, all survive (`plants.out`). The kernel runs show
it working (TERM 0.1 ms after round 3's line; round 4's line after it;
exit 0). A test like `run_rounds_then_term`'s (line 1060 on) would pin it.

### Residuals of the questions (information)

- F1a: a broken agent whose stuck name stalls the settles while its rounds
  read `ok` (a settle that runs out is `Unsettled`, which does not fail the
  round: `program.rs:1695`) still gets `premise_S_held` ERROR, exit 2
  (`f1.py`, "settles stalled with rounds ok"). A slow store leaves the same
  lines, so exit 2 is right for them; the author's reason for leaving out
  the second condition holds.
- F1a: a correct agent whose round failed while held for the rig's reason
  now gets `pin_S_rounds_held` FAILED (`f1.py`, "onefail"). On a healthy
  rig the rounds are `ok` (both kernel runs: rounds 2 to 4), and the run
  courses already hold rounds to `ok` (`judge_rounds`).
- A pre-#182 agent passes Z only if run2's rounds 1 to 3 each had
  `no-answer` first and the round after the TERM `refused store` (`z.py`,
  last line). Every refusal on the kernel came within 1 to 3 s as
  `refused store` ("dispatch failure"), so this is theoretical.

## Nits

- `agent-record.sh:160-161`: the file's header lists the rt cases without Z.
- `agent-record.sh:1543`: "# B: ten names kept, then --keep 1." now heads
  Z's comment and `ret_storedown`; `ret_backlog` (1560) has no comment.
- `agent-record.sh:1371-1373`: the course's files say `run.*` is "after a
  give-up"; Z has `publish`, `run2` and `run`, and its marks in
  `DIR/marks.tsv`; `term-at` comes from `rounds_then_term` too.
- `agent-record.sh:1582` and `agent_retain_check.py:159`: lines not
  rewrapped (about 103 and 130 columns in paragraphs wrapped near 72).
- `publish_check.py:476-479`: `judge_retire_lines`' docstring still says
  "where the lines name commits (M2.7b-2)" beside "Every line must name
  them" (N1's second half).
- `agent_retain_check.py:798-801`: `judge_young` parses young-dump.txt
  before it reads the status; a failed dump that printed a line the rig
  cannot read gives RigError (exit 2), not the verdict. `judge_common`
  guards the same (`read_dump('')` when the status is not 0).
- `agent_retain_check.py:560-563`: `pin_S_rounds_held` is put before
  `premise_S_held`; where released.rounds is not a number it reads
  "rounds 2 to 0 ok" beside the premise's ERROR.

## The questions asked

### 1. Z's window, and the controls

**A correct agent cannot fail it on this rig.**

- Clock: the marks are `python3 time.monotonic_ns()` (`cut-record.sh:270`)
  and the request log's `mono_ns` is `clock_gettime(CLOCK_MONOTONIC)`
  (`record.rs:239`), on one host.
- Marks: `freeze` stamps freeze-Z after `CUT_S3_DOWN` returned and before
  run2 starts; `thaw` stamps thaw-Z after run2 has ended (`await_agent`,
  kill -9 at 60 s) and after `CUT_S3_UP`. The first run (`--keep 60`)
  retires nothing; the last starts after thaw-Z.
- When a line is written: on the channel's thread when the handler returns
  (`record.rs:365`), so at the answer, at most the daemon's 30 s
  (`ANSWER_LIMIT`) after the ask and before the agent's 40 s
  (`ASK_LIMIT`). Every run2 retire is stamped before run2 ends; a later
  stamp could only fall after thaw-Z (fewer, not more). In the control,
  round 4's retire was asked just before the TERM and stamped about 3 s
  later (`window.out`).
- Retries: the client sends once (`skyzfs-control/src/client.rs:40`), one
  channel request is one line, and the uploader's own store retries add
  none.
- A slow runner: the pin compares lines with run2's round lines, not with
  time. `schedule` writes every round's line once begun (`program.rs:1727`)
  and begins none after the TERM (1496), so the round under way at the TERM
  is counted and asks 0 (both runs at the head) or 1 (the control).
- Per round a correct agent asks one: after the first refusal `refusing`
  (store, stopped) or `silent` (no-answer, no answer) skips every other
  name at `Retire::Ref` (`retain.rs:320`), and nothing else in run2 asks a
  retire (no stuck names, no given-up names).

**The negative control is real.** 46744512533 ran 0587e42: the head's rig
and check (no tests/ or .github/ difference) and the agent of 15950f5,
which has only `silent` (`retain.rs:302` there). Its window holds 10
`refused store` lines, 3+3+3 and one in the round after the TERM
(`window.out`); its table: 113 ok, 2 CAUGHT, 3 INFO, `pin_Z_one_a_round`
FAILED "10 retires asked while the store was down, over 4 rounds of run2",
nothing else FAILED or ERROR, exit 1. The right pin, for the right reason.

**Broken agents.** `store` not ending the retires (859ffe0's agent, before
d8c85cd): with every answer `refused store`, as on the kernel, it asks
three a round as the control did: FAILED (`z.out`, 9 over 4). The flag
never cleared: passes Z (TG1); the unit test catches it.

### 2. F1a

`f1.py`, `f1.out`: #183's F1a agent (each round while held fails and
settles nothing) now gets exit 1, `pin_S_rounds_held` and
`pin_S_others_go_on` FAILED, whether the hold goes after round 16 (this
recorder) or 4. The rig's error is left only where the rounds read `ok`
(residual above). A correct agent gets a verdict only through a round that
failed while held (residual above). The author's reason for not taking
"published by the next round" is right: with a slow store a correct agent
leaves the same lines, and that must not be a verdict.

F1b: `ret_stuck` (agent-record.sh:1522-1525) waits, bounded at 60 s, for
the line of the round that printed the first `retired`. Since t2 is
retired in round r only once t3 was printed by round r - 1, released >= r
makes the premise hold whenever `retired` came within astamp's 120 s:
`f1.out`, the slipped case with released 5, exit 0.

### 3. N5

Right. `adump` runs the agent's own `skyzfs-agent record` with nothing of
the rig's between but the redirect, and the other cases read
`record-after.rc` the same way (`pin_ID_record_reads`, a verdict). A rig
fault that made `record` fail (its directory, the disk) would fail every
case's record_reads as well. One nit (above).

### 4. The recorder

- `rounds_then_term`: `await_rounds` bounded at 120 s a round (360 s),
  then TERM, `await_agent` 60 s (kill -9 and a verdict), a last stamping
  pass with 0 s. With the store down a correct round takes at most its tick
  and two answer limits (about 70 s), so three rounds fit; fewer lines is
  the `rounds` verdict, exit 1, as in `run_rounds_then_term`.
- No pool command is added (`ret_storedown` has none; S's change is awk
  and `await_rounds`), so `lim` has nothing to wrap. Two waits that predate
  this pull request have no limit: `await_agent`'s `wait` after kill -9
  (an agent in an uninterruptible call on a suspended pool) and `adump`
  (no timeout); Z's pool is not suspended.
- F1b: bounded (60 s), and skipped when astamp did not find `retired`.
- G1r: the young run gives `--abandoned-keep-s 3600`; an agent that takes
  it as 0 destroys at once (said, the record loses t, the snapshots go:
  three clauses of `pin_A-members_kept_young`); one that ignores the flag
  keeps t in the 5 s run too (`pin_A-members_retired`). Kernel: "2 rounds
  with a keep of 3600 s: ... still given up, 5 snapshots ... left".

## Plants

`plants.py`, `plants.out`: 48 plants, one at a time, in copies of tests/
(and the agent's source, which test_agent_check.py reads), the suites
passing unplanted. 39 caught by the test aimed at them: every plant in
`pin_S_rounds_held`, the S premise's gate and `read_out`'s `ok` (F1a);
S's wait for the round (F1b: none, the round before, one round more, a
600 s bound); N3, N4 and N5's clauses; G1r (the young run back to the
default keep); the recorder's Z (not run, run2 between rounds, no freeze,
keep 60 in run2); and 19 of the 24 in Z's judge (`judge_z`, and the
marks as `judge_course` reads them). 9 survive:

- Z's judge, five, none of them reachable on this rig: the window open
  below freeze-Z (no test has a retire line before the freeze; the first
  run, keep 60, asks none); the premise's "both marks" clause (equivalent:
  with a mark missing the window is empty and the refusal clause fails);
  `retired` in `pin_Z_none_while_down` (only `gone` is tested); the filter
  to the case's names (no test has another name's line in the window; only
  Z's agent runs then); the first of two marks of one name instead of the
  last (one freeze-Z a course).
- `rounds_then_term`, four (TG3): no SIGTERM, no `rounds` verdict, no
  `await_agent`, an unbounded first wait.

#183's 39 plants re-run at the head (`plants183-at-head.out`): 32 caught
as written. 6 whose text the head changed (the S premise's due check, now
behind `not failed`; judge_young's record clause, now an `elif`; S's wait,
now an `if`; the young run's keep, now given) adapted in `plants2.py`: all
6 caught (`plants2.out`). 1 survives as at #183: the recorder's
`*[!0-9]*` arm for g0. N3's and N4's plants, which survived at #183, are
now caught (`test_a_trace_line_of_another_side`, `test_a_guid_not_read`).

## Gates run

- `python3 -I` test_agent_retain_check.py 150 OK, test_agent_check.py 112,
  test_agent_fail_check.py 63, test_publish_check.py 48,
  test_publish_check_main.py 71.
- `bash tests/kernel/test_agent_record.sh`, `test_cut_record.sh`: all
  passed.
- shellcheck 0.9.0 (older than CI's): the same counts on agent-record.sh
  and test_agent_record.sh at the base and the head. CI's lint is the
  verdict (green on the push run).

## Kernel runs and CI

`runs.md` (the tables' counts and Z's and S's lines), `window.out` (the
request log's retire lines around Z's marks and run2's rounds, control and
tip), `ci.md`.
