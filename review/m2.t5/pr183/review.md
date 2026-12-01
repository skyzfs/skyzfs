# Review of skyzfs/skyzfs#183 (M2.T5: retire lines name their commits, R-rewind's first ask, #181's follow-ups)

Head at the start and at the end: 95f1b01 (five commits on 4223317, which
is zfs-topology's tip: #181's merge). Test and rig code only: the checks,
the recorder and their tests. No product code, workflow or EXPECTED table
changed.

View formed from the diff, `crates/skyzfs-agent/src/engine/retain.rs`,
`program.rs` (`schedule`, `points`), `bins/skyzfs-agent/src/main.rs` (the
trace file) and `bins/skyzfsd/src/record.rs`, `control.rs` (the request
log's retire lines) before the description was read. No comments on the
pull request when read.

## Verdict

Nothing blocks. F1's fix holds in the sense asked: no input a correct
agent can leave gives S a FAILED; a slipped settle gives premise_S_held
ERROR (exit 2). But the premise reads the agent's own `snap/` lines, so a
broken agent whose stuck name stalls its rounds is now a premise ERROR
where the base called it FAILED (F1a), and the wait for `retired` almost
never turns a slipped case into a judged one (F1b). G1 and G2 fail on the
broken agents described (exit 1), checked against `retain.rs` and on the
kernel run. T1 to T4: every plant of #181's review is now caught, each by
the test aimed at it. pin_retire_lines' strictness cannot fail the head's
daemon, and pin_R-rewind_first_ask_accepted is what `sync_past` does.
Kernel runs at the head: agent rig rt 103 ok, 2 CAUGHT, exit 0; r 99 ok,
exit 0; k 1067 ok; publish rig 176 ok, 2 CAUGHT, exit 0; the daemon rig,
daemon and stand-in, as EXPECTED on every image. Every check is complete
and green (`ci.md`).

## Findings, most severe first

### F1a (test gap, low to medium, not blocking): a stuck name that stalls the rounds is now the rig's error, not a verdict

`agent_retain_check.py:524-538` (premise_S_held) calls the case the rig's
error when t1 or t2 was due, by the rounds of the agent's own `snap/`
lines, after the release. A broken agent whose stuck name holds up the
whole round while held (no retire of the others and no settle) prints no
`snap/` line while held. One such regression: `destroy_members` returning
ZFS's refusal as an error instead of `Destroyed::Failed`. Any error from
`retain_while` but Full or Premise restarts the engine (`program.rs:1676`,
`restarts` at 1345), and the round's settle (1685) is skipped, so every
round while held fails, retires nothing after the stuck name (retry_stuck
runs first) and settles nothing. astamp then waits its 120 s, the hold goes after round 16, t3's
`snap/` line comes in round 17, and the check says:

    premise_S_held ERROR: s2 was due in round 18 (s3 published in round 17),
    after the hold was let go after round 16

exit 2, and none of S's pins is judged. The base's check gave
`pin_S_others_go_on FAILED` (exit 1) on the same lines, and on the lines
the base's recorder would have left (release after round 4). No other case
has a name stuck, so nothing else in the course fails such an agent. The
job is still red, but its summary names the rig. Inputs: `f1.py` cases
"stuck name stalls its rounds" (head: exit 2; base: exit 1), `f1.out`.

Suggested: the slip is the rig's error only when it looks like a store's:
the rounds while held were `ok` (read_out drops `ok|failed`; judge_rounds
in agent_check.py already holds the run courses to it) and each name begun
while held was printed published by the round after. Otherwise a verdict
(for example `pin_S_rounds_held`). Certainty: high for the mechanism; the
broken agent is a plausible regression, not one seen.

### F1b (low, not blocking): the wait for `retired` makes a slipped case judgeable only by a race

`agent-record.sh:1497` waits for t2's `retired` line, which a round prints
in its retention, before its settle and its round line. When t2 was due in
round 5 (round 3's settle slipped), astamp returns in the middle of round
5, and `released.rounds` is counted after the dump, the snapshots and node
B's snap-row. If round 5's line is not out by then (its settle is about
1 s; the rig's three reads are usually faster), released is 4 and the
premise says t2 was due after the release: ERROR, as with no wait at all.
Only when the rig is slower than the rest of the round is released 5 and
the case judged (all ok). `f1.py`: "round 3 slipped" with released 4 is
exit 2, with released 5 exit 0. So the description's "the hold stays until
it is said" does not, in practice, make the slipped case a verdict; the
premise alone carries F1. Suggested: when the `retired` line came after the
last round line, wait (bounded) for that round's line before the dump and
the release, so that released is the round t2 was retired in.

The same race makes S's verdict on an agent that keeps N + 2 (each retire
a round late) depend on timing: released 4 gives pin_S_others_go_on FAILED,
released 5 gives ok. K's pin_K_retired_in_round fails such an agent
whatever the timing, so nothing escapes the course.

### G1r (test gap, low): the young run shows the default keep, not a keep given by the flag

`agent-record.sh:1552` runs young with the default --abandoned-keep-s (a
constant), and the 5 s run comes after more than 5 s have passed. An agent
that takes a given --abandoned-keep-s as 0 (in `program.rs:789`,
`kept.abandoned_keep = keep` planted to `Duration::ZERO`) leaves the same
lines as a correct one in both runs. The broken agents described (destroy
at once whatever the keep; destroy with no look) each fail; `g.py`,
`g.out`. Suggested: young with an explicit `--abandoned-keep-s 3600`.

## Test gaps and nits (none blocks)

- N1 `publish_check.py:105-108` (module docstring): "Where the lines name
  commits (M2.7b-2), ... a daemon from before writes neither, and both
  forms are read." Both forms are no longer read. `judge_retire_lines`'
  docstring keeps a vestigial "where the lines name commits".
- N2 `agent-record.sh:1355-1397` (the course's header): the files list has
  no young.{out,err,rc}, young-snaps.txt, young-dump.txt, and the S and
  A-* bullets do not say that S waits for t2's `retired` or that
  A-members runs young first and traces the run. The functions' own
  comments do.
- N3 `test_agent_retain_check.py` test_a_trace_line_of_another_form: its
  line `x\tlook-given-up\tafter\tm1` gives exit 2 with read_trace's check
  removed too (int('x') raises, the generic handler gives 2). A side that is
  neither before nor after is not tested; asserting
  premise_A-members_files would pin the check.
- N4 `agent_retain_check.py:484`: the digit clause on late's GUID
  (`others[0][3]`) has no test (test_a_guid_not_read changes only the
  remade line). Without it an empty late GUID gives pin_K_others_kept
  FAILED, exit 1, for the rig's own read.
- N5 `agent_retain_check.py:719`: young-dump.rc is not read; a dump that
  failed reads as "the record no longer has t given up" (FAILED). Same
  pattern as given-up and stuck-dump before this pull request.
- `lim` left off the course's `zfs` calls: agreed with the reason given.

## The questions asked

1. **F1.** Holds for a correct agent: every input built (`f1.py`) gives
   either ok or premise ERROR, never FAILED. Inputs with a broken agent
   that get only a rig error: F1a. The bounded wait: F1b.
2. **G1, G2.** `retain_given_up` destroys a name given up only once
   `now - at_ms >= abandoned_keep` (or early for room, not reachable with
   one name), and a person's give-up goes through `looked_absent`, whose
   `point(LookGivenUp)` calls bracket the daemon's `Look`; `destroy_members`
   brackets each `destroy_one` with `point(DestroyMember)`; `self.at` is the
   name in both. The trace file is opened for append
   (`bins/skyzfs-agent/src/main.rs`), so the killed publish's points are in
   it too, none of them a look or a destroy. The daemon's request log has no
   `look` lines (`record.rs` writes asked, withdraw, retire, ended), so the
   trace is the only witness, as the description says. A broken agent that
   destroys at once: kept_young FAILED (said `retired m1`, the record lost
   it, 0 of 4 @m1), and A-members_retired and looked_first FAILED too. One
   with no look, or the look after: looked_first FAILED. Residual: G1r; an
   agent that looks and ignores the answer stays unit-only (snap/t absent).
3. **T1 to T4.** The 62 plants of #181's review re-run at the head: 60
   caught, each T1 to T4 plant by the test aimed at it
   (`plants181-at-head.out`). The two that survive were not claimed: K's
   others checked by GUID rather than presence (no agent can make a
   snapshot of that name with another GUID), and A-members' record clause
   (redundant with pin_A-members_retired_gone). The isolations of #181
   still give FAILED on the check and ok with the plant.
4. **pin_retire_lines, first ask.** `record.rs` `publish()` appends
   ` commit=H` to every `retire` line and ` found=H2` whenever
   `other_commit` parses the `refused other` text, which `retired_reply`
   always writes with the commit; `Code::Other` is made nowhere else. The
   publish rig's other side is `publish_agent.py`, a stand-in for the agent
   only: the lines are the daemon's. The kernel's lines at the head have
   both forms right. `sync_past` (engine.rs:899) clears only when the newest
   cut opens as itself with `count > rewound` (or there is none), and the
   begin's count is read after it, so the first ask is from above any mark
   the rig read earlier (the mark only grows), and no later cut can move
   it: `judge_first_ask` is what the code does. "round 1 asked no publish"
   fails only where pin_R-rewind_synced_past and _rounds already fail.
5. **Hygiene.** Every new wait is bounded (astamp 120 s; young's
   run_rounds_then_term). premise_S_held, premise_A-members_young and a
   malformed trace (RigError, per case) are exit 2; the new pins exit 1.
   No workflow, trigger, apt-fallback or timeout change; EXPECTED tables
   untouched; RETIRES changed in its comment only.

## Plants in the new clauses

`plants.py`, `plants.out`: 39 plants in copies of tests/ (and the agent's
source, which test_agent_check.py reads), the four suites passing
unplanted. 36 caught by the test aimed at them. 3 survive: N3, N4, and
the recorder's `*[!0-9]*` arm for g0 (only the empty GUID is tested;
premise_K_others' digit check backs it in the check).

## Gates run

- `python3 -I` test_agent_retain_check.py 133 OK, test_agent_check.py 112,
  test_agent_fail_check.py 63, test_publish_check.py 48,
  test_publish_check_main.py 71.
- `bash tests/kernel/test_agent_record.sh`, `test_cut_record.sh`: all
  passed.
- shellcheck 0.9.0 (older than CI's): the same counts on the changed
  scripts at the base and the head. CI's lint is the verdict.

## CI at the head

See `ci.md`.
