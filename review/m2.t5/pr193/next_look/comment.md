## Next look at #193, head 3d57992 (a86ba9a, 40b8a37, 3d57992 on db85f9e)

**Verdict: nothing blocks the merge.** D1, D2, D3, G1 and G2 from the first look are closed. I found nothing new that blocks.

Four plants survive. One of them, E18, leaves the lead's decision (a control that is not built fails the job) without a test. That test is one line and I recommend adding it before the merge. The other three are nits.

**CI on 3d57992 is still running.** The rigs this PR changes are green and their tables read as the table expects: agent k, agent rt, and the replay rig in both layouts. Still running at the time of writing: the daemon rig (5 jobs) and the cut rig's record jobs on 24.04, 24.04-arm and 26.04. This PR does not change their code. Read their tables before the merge.

I formed the view below from the code, the tests and my own probes and plants. I read the author's answers afterwards.

### The first look's findings

**D1 (a shim that does not hold): closed.**
- `pin_notsent_not_sent` is now judged only behind `if premise(...)`, as `runrewind` does (`agent_check.py:1183-1187`).
- I re-ran my course probe: `hold.tsv` empty, then absent, with a plain publish and no report. Both give exit 2, `premise_notsent_held` ERROR, the pin not put, and no FAILED line.
- `test_a_shim_that_never_stood_is_the_rigs_error_not_the_agents` covers all three conditions together.
- The plant "pin judged whatever the premise" (N16) is caught.

**D2 (a restart inside the round): closed.**
- `judge_stops` now gives each `stopped` line to the first `round` line after it. A repeat passes when a round has failed since the last stop, or when its own round fails.
- I fed `judge_o` these cases, for run2 and for held:

| case | pin_O_stopped |
|---|---|
| a repeat in an ok round, with no failed round since | FAILED |
| a repeat in an ok round that a failing round follows | FAILED |
| a repeat in the round that fails (D2) | ok |
| a repeat in the failing round, then one in the next ok round | ok |
| the same, then one more in a second ok round | FAILED |
| a repeat after a failed round, in an ok round (R1) | ok |
| two repeats in one failing round | ok |

- So a repeat in a round that did not fail still fails, including when the next round fails.
- Two points are not defects:
  - **Two repeats in one failing round pass.** The agent runs `retain_while` once a round, so it says a stop at most once a round. "At most one `stopped T` per round" would be tighter. This is a nit.
  - **A repeat in the round after a failing round passes, whatever the failure was.** After a `sync_past` or `begin` restart, the next round does not restart again (`program.rs:1735-1745`), so a second repeat there would be real. But the judge cannot tell that failure from a `retain_while` or `settle` failure by the round line. Lenience is the only safe choice there, and the old rule had the same lenience.
- Plants: 6 of 7 on `judge_stops` are caught, plus the first look's R1a re-aimed at the new condition. R5 survives: a stop after the last round line is counted as in a failing round, and no test has a stop after the last round line. This is a nit.

**D3 (the replay control's victim): closed. The pick is now by effect at flush A.**
- **My three constructed logs, re-run at 3d57992.** Each also has one write that changes the image.
  - Both controls now skip the no-op writes and take that write.
  - `set_aside` lists the writes skipped.
  - The victim's class is `block` in each case.
  - The image with the victim held back differs from the true one at 6 of 7 reorder points (all but the mark, after the late write) and at all drop points but one.
- **More constructed logs**, each with `--discard zero` and `--discard skip`: two writes that partly cover each other; a surviving part equal to the base; a write and then a discard of its place; a discard and then the same bytes as before. Each picks the write the model says it should. A group with no effective write gives "not built" for drop and reorder, with the reason.
- **400 random logs.** Each log's middle group had 1 to 7 writes and discards over 5 places, with few byte values, so identical rewrites are common; both discard modes were used.
  - `changes_at` agreed with an independent model of the whole device (the image at prefix A with and without the write) for every candidate write.
  - The counts equalled the model's.
  - 24 of these small logs had no effective write, and both controls were not built.
- **Is choosing by effect correct on real logs? Yes, as far as bytes go.**
  - It removes exactly the writes whose absence no image at A can show.
  - On real logs it sets aside a few writes a group:
    - the whole-pool job on 3d57992: 54 candidates, 48 of which change the image at A;
    - the product job: 51 candidates, 43 of which change it.
  - So about one write in seven of a group changes nothing at A, which is the shape #192 hit.
  - In both jobs the last write counted, so reorder took the same write as the old rule and was caught by the every-copy check at the first prefix after the uberblocks, as the table expects.
  - `EXPECTED` is unchanged since the base.
- **Two limits, neither a defect:**
  - **It settles bytes, not what a check reads.** For example, zeros that ZFS's write aggregation puts in a gap over freed space would count as an effect that no check can see. The class table (zdb's `never reached`, `block`) still decides what is expected, and the run now prints the counts and what was set aside, so a recurrence would be readable.
  - **The effect is taken at A, not at the mark, which is right:** both controls check prefix A. The plant "effect at the mark" (E6) survives because no test has a write between A and the mark over a candidate's place. This is a nit.

**G1 (the not-sent time): closed.**
- The pin now requires the stand's whole ms ≤ MS ≤ the time from the `asking before` line to the line after the first `ask before`, rounded up.
- Probe results:
  - `not-sent 999999`, `10001` and `11999` after a 12 s stand each fail.
  - `12001` (the bound in the tests' trace) passes, and `12002` fails.
- Plants N17-N23 are caught. They cover each bound, the unboundable case, the name of the `asking` line, both roundings, and the bound taken from `ask before` alone.
- On the k run at 3d57992: the stand was 12 000.09 ms, the agent told `not-sent 12001`, and the bound was 13 078. So 12 000 ≤ 12 001 ≤ 13 078.
- **Nit: in principle the upper bound can be 1 ms short.**
  - `mono_ms` floors both ends of `took`.
  - `sent_mono` is read before the `asking before` line's time.
  - So `took` ≤ ceil(end − sent), which can exceed ceil(next − asking) by 1 if the next trace line came within a fraction of a ms.
  - In the course the next line comes with the next round, 1.08 s later on both runs, so this cannot happen there. `most + 1` would make the bound exact.

**G2 (surviving plants): all four now killed.**
- N11 (asks of any name) is caught by `test_only_the_names_own_asks_count`.
- The first look's P-set planted in code that is gone. Its counterparts at 3d57992 are all caught:
  - P6 → E2 (drop ignores the effect);
  - P8 → E4 (None counted as no effect);
  - P9 → E15 (main passes no base) and E16 (main fixes the discard mode).
- E15 and E16 are caught by a test of `main`'s source text. That test breaks on a reformat, but it does kill them.

**Nits of the first look:**
- The data and intent controls are now built whatever happens to drop and reorder.
- The set-aside writes and the rule's position are printed.
- The `<`/`>` mismatch at exactly 10 s is fixed and tested (N24 caught).
- `same_as_before` now counts discards.
- The quadratic cost is answered.

### The last commit (3d57992): counts and effect computed once

- **The computed-once effect equals the old per-pick effect.**
  - `effects[w]` is `effect(w, a)`: the same function, the same arguments, no side effects.
  - The pick reads `effects[w] is not False` where it called `effect(w, a) is not False`.
  - On the 400 random logs and on my constructed logs, the victims, `set_aside`, `rule` and not-built reasons are identical at 40b8a37 and 3d57992.
  - The pick plants (E1-E5, E25) are all still killed at 3d57992.
  - It now computes every candidate's effect, not only up to the first that counts: about 50 short scans per log, which is negligible.
- **The counts print correctly.**
  - `qualified` counts True and `unsettled` counts None. They equal the model on all 400 logs, and a group with no uberblock gives zeros.
  - Both kernel jobs print them in the log and the summary, for example: "`reorder` had 54 candidate write(s): 48 change the image at flush A, 0 the log does not settle."
  - Plants E21-E24 (on the counts, the summary line, and the zeros of an unbuilt group) are caught.

### Failing the job when no write qualifies

The lead has decided; **I agree.**
- A run in which drop or reorder is not built has not shown that the rig catches a lost or late write. Passing it would make that run look like one that did, which is what the table's "strict in both directions" rule forbids.
- It is not flaky: for a given log the answer is fixed. The new counts show how far a group is from it (43 and 48 qualifying writes on this head's runs).
- The exit is 1, as for a control "not run" or "not caught", which matches how the rig treats every other control result.

**The gap (E18): no test pins this decision.**
- Making a not-built control match the table (`match = name in unbuilt`) passes every test.
- The only test with unbuilt controls (`test_replay.py:378-392`) also has `intent` "not run", which keeps `ok` False on its own.
- A one-line test would pin it: `judge_controls` with drop and reorder not built, data caught and intent absent, then `assertFalse(ok)`.

### Nits

- **R5:** no test has a `stopped T` after the run's last round line.
- **E6:** no test has a write between A and the mark over a candidate's place.
- **E19:** `victim_facts` dropping the discard mode survives. It changes only the reported `same_as_before` fact, and only under `--discard skip`.
- **Two repeats in one failing round pass** (D2 above).
- **The G1 upper bound** could take 1 ms of tolerance (above).
- **One misleading message, never reached:** when the trace ends at the first `ask before`, `not_sent` says "the trace has no `asking before`" as its reason the time cannot be bounded. `main` never prints this, since the premise fails first.

### How I checked

- **Toolchain:** `rustup update stable` (rustc 1.100.1).
- **No Rust, shell or workflow changes since db85f9e.** The first look's clippy, nodeb tests and shellcheck still stand. `cargo fmt --check` is clean.
- **The shim** builds with `-Wall -Wextra -Werror`. Under a Rust std writer like the agent's, it stood 2 s once, at the first `\task\tbefore\t`, and logged the stand.
- **Python tests (`-I`):** all 22 modules under `tests/kernel` pass at 3d57992. These include:
  - `test_agent_check`: 118;
  - `test_agent_retain_check`: 220;
  - `test_replay`: 58;
  - `test_replay_daemon`: 54;
  - `test_publish_agent`: 43.
- **Shell tests:** `test_agent_record.sh` and `test_cut_record.sh` pass.
- **Plants at 3d57992:** each applied alone, the tests run, then restored.

| set | plants | caught | missed |
|---|---|---|---|
| notsent judge (N1-N24: the first look's 15, D1, G1, the slack boundary) | 24 | 24 | |
| `judge_stops` (R1-R7) | 7 | 6 | R5 |
| O and Z judges (the first look's 34, R1a re-aimed) | 34 | 34 | |
| `agent-record.sh` and the shim (S1-S8, H1-H4; H1 and H2 re-aimed at the atomics) | 12 | 12 | |
| replay: effect pick, model, counts, judge (E1-E25) | 25 | 22 | E6, E18, E19 |
| **at 3d57992** | **102** | **98** | 4 |
| first look at db85f9e | 75 | 71 | N11, P6, P8, P9 |

Node B's move-snap is unchanged since db85f9e, so its 4 of 4 stands. The first look's P1-P10 planted in code that has been replaced.

- **CI on 3d57992.** Tables read:

| job | table |
|---|---|
| the agent through skyzfsd, k | ok 1077, FAILED 0, ERROR 0, CAUGHT 1, CAUGHT_AT_SNAPSHOT 1, CAUGHT_AT_FILES 1, worst exit 0. notsent: `premise_notsent_held` ok, `pin_notsent_not_sent` ok ("with the time it stood"); stand 12 000.09 ms, `not-sent 12001`, bound 13 078. The 17 fewer ok lines than on db85f9e are case K's assist sweep finding fewer points, not a missing case |
| the agent through skyzfsd, rt | ok 131, FAILED 0, ERROR 0, CAUGHT 3, worst exit 0; `pin_O_stopped` ok; `pin_Z_one_a_round` ok (1 1 1 0) |
| replay, whole-pool layout | 483 of 483 flush boundaries, 0 failed; fsync 379 of 379; zdb 0. drop and reorder: 54 candidates, 48 change the image at A, none set aside; drop (1972) and reorder (1998, the last write) caught by copies at 2000; data and intent caught by fsync. All four as the table expects |
| replay, product layout | 116 of 116, 0 failed; zdb 0. 51 candidates, 43 change the image at A, none set aside; drop (1735) and reorder (1760, the last write) caught by copies at 1762; data caught; intent not built (layout). All as the table expects |
| record and check on node B (26.04, 26.04-arm), record and check (26.04-arm), record through skyzfsd, publish rig, the agent rig's other cases, unit tests, lint, coverage, e2e | green |
| daemon rig (24.04, 26.04, 26.04-arm daemon; 24.04, 26.04 stand-in), record and check (24.04, 24.04-arm, 26.04) | still running when this was written |

---
_Generated by [Claude Code](https://claude.ai/code)_
