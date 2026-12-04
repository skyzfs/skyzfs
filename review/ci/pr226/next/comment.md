## Next look at #226 at e06d6f53d6880bb20872ffbc5bb75ff8cb618d89

**Verdict: D2 is fixed, and no finding blocks the merge now.**

- **It can merge once CI is green at this head.** At 08:46 UTC, `ci`'s `test`, `coverage` and the cut rig's four record jobs were still running. Everything else that ran here is green, and the cut rig's tables are the lead's to read.
- **D3, D4, S1 and S2 are unchanged.** Each needs an answer on the pull request: a fix, or a reason not to. D3 was to be fixed in the same push as D2, and this push does not fix it.
- **(1) `rec_busy`'s holder and cleanup are sound.**
  - Every path I could make clears the handler before the cleanup's `zpool export -f`.
  - A killed holder writes no release mark.
  - The one way to leave a handler behind needs a `zinject` that hangs for 30 s and then completes (details below).
  - Two gaps remain. No test holds the hold's length against `EXPORT_WAITS` (S6), and S2 still stands.
- **(2) The A-old wait added in 67e42fb cannot hide a fault in the agent.**
  - The wait only decides when the record is read. `pin_A-old_left` judges the record itself.
  - I tried a point that never comes and a point that comes early, against the real `await_point` and the real retention check. Each fault gives `pin_A-old_left FAILED`, exit 1. None passes silently, and none is reported as ERROR.
  - The weakness is diagnostic. A wait that ran out leaves no trace, and every fault reads `why=- left=-`, the same words as the race it fixes (S4 below).
  - One test gap: its test of a wait that runs out passes with the `|| true` removed (S5).

---

### What changed since 16c5cb2

One commit, e06d6f5, changes one line of `test_clone_record.sh`. `cut-record.sh`, `cut_summary.py`, `agent-record.sh` and the workflows are as they were at 16c5cb2, so the first look's line numbers still hold.

### D2: fixed

- **The fix.** The pattern at `test_clone_record.sh:207` is now `\$CLONE_NAMED\( \$[A-Z_]*\)*"; }$`, so it matches `$CLONE_NAMED $BUSY_NAMED"; }`.
- **Local run:** `test_clone_record.sh` passes, 45 ok.
- **Plants.** Each was tried against both tests:
  - with `$CLONE_NAMED` taken out of the `KNOWN` line, both fail;
  - with `$BUSY_NAMED` taken out, `test_clone_record.sh` passes (as it should), and `test_cut_record.sh`'s "busy: by name only" fails.
- **In CI:**
  - the cache rig's logic job is green ([47297456624](https://github.com/skyzfs/skyzfs/actions/runs/47297456624), 08:26 UTC). Its log has "ok   cut-record.sh knows them with the uploads" and "all passed";
  - `ci`'s `lint` is green ([47297456585](https://github.com/skyzfs/skyzfs/actions/runs/47297456585), 08:45 UTC). It ran `test_clone_record.sh`, and then `test_cut_summary.py` and the Python tests after it, which no earlier head of this pull request reached in CI. All passed.
- **N6 (nit).** The commit message says the old pattern "used ( ... )* as a group" and failed at 761c55f.
  - The old line had no group.
  - It failed at every head from 389e83b on, because `$BUSY_NAMED` now follows `$CLONE_NAMED`.
  - The history is the record, so the next commit's message could correct it.

### (1) `rec_busy`'s holder and cleanup (`cut-record.sh:2312-2337`, the cleanup at `:461`)

**Every path I could make clears the handler before the cleanup's `zpool export -f`.**

| what happens | the holder | the course, and its exit | the cleanup |
|---|---|---|---|
| refused, then exported after the clear (both runs of 47294744778) | adds the handler, marks `busy-held`, sleeps 6 s, clears, marks `busy-released`, ends 0 | `wait` ok, `BUSY_PID` emptied, `busy_check` 0 | nothing of the holder's left |
| `zinject -d` fails, or reaches `lim`'s 30 s | exits 3 with no `busy-held` | `rig_error` after the 30 s wait, before the hook is set: 2 | the holder has ended; the clear finds nothing; then `export -f` |
| the clear fails | exits 4 with no `busy-released` | every try is refused, the last a `rig_error`; `busy_failed` finds no release mark: 2 | clears again, then `export -f` |
| the course fails while the holder sleeps | killed by SIGTERM: no release mark, no EXIT trap | as the failure | kill, wait, clear, then `export -f` |
| killed during its own clear | `lim` leaves that `zinject -c all` running | as the failure | its own clear runs too; an error from either is ignored (`\|\| true`) |

- **The kill.** With bash 5.2, I checked that `kill` on `( sleep 3; date > mark ) &` writes no mark and does not run the parent's EXIT trap.
- **The order in the cleanup is right.**
  - The clear comes before `zpool export -f`. A handler still in place would refuse that export too: as I read `spa_export_common`, force does not skip the `spa_inject_ref` check.
  - The test holds the order: a plant with no `kill` of the holder is caught.
- **One way to leave a handler behind.** Suppose `zinject -d` hangs past `lim`'s 30 s, `lim` leaves it running, and it completes only after the cleanup's clear. Its handler then stays, and every later export in the job is refused.
  - This needs a hung `zinject`, so I would not act on it.
  - Clearing by id, as Codex's P2 asks, would not help here either: there is no id yet.
- **S2 still stands:** the release mark lags the clear, and `-c all` clears every handler.

#### S6 (suggestion, low). Nothing holds the holder's timing

Four plants each pass every test, in both `test_cut_record.sh` and `test_clone_record.sh`:

- `BUSY_HOLD_S=16`, past the waits' sum (1 + 2 + 4 + 8 = 15 s);
- `BUSY_HOLD_S=0`;
- no wait for `busy-held` before the export (`:2327`);
- no `rig_error` when `busy-held` is missing (`:2328`).

**What a kernel run would show** (by reading the code; these were not run on a kernel):

- **A hold longer than the waits:** every try is refused, and `busy_failed` finds no release mark: exit 2. With 16 s it depends on how long the tries and their records take.
- **A hold of 0 s, or no wait for the hold:** most likely no try is refused, and `busy_check` says ERROR: exit 2.
- **No `rig_error` when `busy-held` is missing:** the export succeeds, then `wait` gets the holder's 3. The result is `rig_error` "zinject did not clear its fault handler": exit 2, with the wrong words.

So each is a rig error, not a false verdict, and the first kernel run would show it. A test that `BUSY_HOLD_S` lies between the first wait and the sum of `EXPORT_WAITS` would keep the premise from drifting when either changes.

### (2) The A-old wait (67e42fb; `agent-record.sh:1201-1208`, `:1669`)

- **What it does.** After the `abandoned` line, the course waits up to 60 s for a trace line with `\tabandon\tafter\t`. It then dumps the record, whatever the wait returned (`|| true`).
- **The agent's order.**
  - The engine writes that point after the save that moves the name to those given up (`engine.rs:2125`, through `commit` at `:2171-2178`).
  - It tells the line before that save (`:2123`). That order is by design (D3 of #167's review).
  - Each trace line is one `write_all` and a flush on an unbuffered file (`program.rs`, `points`), so a line the course sees is whole.
- **On runners.** Dispatch [47294756436](https://github.com/skyzfs/skyzfs/actions/runs/47294756436) at 761c55f, which has 67e42fb, ended green on both images.
  - `abandon after` came 0.5 ms (ubuntu-24.04) and 0.7 ms (ubuntu-26.04) after `abandoning after`.
  - The dump read `abandoned … why=too-old … left=members:5`, and `pin_A-old_left` read ok.
- **The faults you asked about,** against the real `await_point` and the real retention check.
  - A stand-in agent wrote the trace and the record on the schedule in the first column.
  - Each dump was then judged by `agent_retain_check.py`, through its test's model.

| the agent | the wait | the dump | `pin_A-old_left` |
|---|---|---|---|
| right: the save 0.5 s after the line, then the point | 0, after 0.5 s | `abandoned a1 why=too-old … left=members:3` | ok, exit 0 |
| the point never comes, because the save never comes; the record stays at abandoning | 1, after 60 s | `publish a1 phase=abandoning …` | FAILED "why=- left=-", exit 1 |
| saved, but no point; the name retired 15 s later | 1, after 60 s | nothing for a1 | FAILED, the same words, exit 1 |
| the point early, before the save; the save 2 s later | 0, after 0.1 s | still abandoning | FAILED, exit 1 |
| the point early, and the save never comes | 0, after 0.1 s | still abandoning | FAILED, exit 1 |

- **A wait that runs out is a FAIL, not a silent pass.** The course goes on, and the check judges the record as it finds it. The rig reports no ERROR for it either.
- **The rig catches a point that comes early only by chance:** when the read lands before the save, as with the race before 67e42fb.
  - The order of save and point is held in the agent's own test. It stops at `abandon after` and asserts that the record has moved, both in memory and for the next run (`crates/skyzfs-agent/src/program/tests.rs:2293-2333`).
  - I read that test; I did not build or run it.
- **What the wait could hide** is a slow save of the give-up, up to 60 s after the line. Nothing pinned that save's speed before 67e42fb either.
- **N4 is unchanged.** Whether 67e42fb stays in this pull request is the lead's call.

#### S4 (suggestion). Say when the A-old wait ran out

- **The problem.** All four faults above read "the record had a1 given up why=- left=-", the words of the race in run 47287916567. A reader cannot tell "the save never came" from "read too early" or "read after the name was retired".
- **The fix I suggest.**
  - Keep `await_point`'s status and time in the case's directory, for example as `given-up.wait`.
  - Have `pin_A-old_left` say "no `abandon after` within 60 s", or "still abandoning". The dump's `publish t1 phase=abandoning` line already shows the second.
- **The pattern names no publish.** In A-old only t1 is given up before the dump, so that is fine today. The trace's fourth field is the name, so the wait could be tied to t1 if the course changes.

#### S5 (suggestion, low). The test of a wait that runs out does not hold the `|| true`

- **Plant:** `|| true` removed after `await_point` (`agent-record.sh:1669`). `test_agent_record.sh` still passes, 287 ok.
- **Why it passes.** "A-old: no point after the save within its bound: the dump all the same" runs the course in `rtscen`, without errexit. The rig runs each recording under `set -e` (`cut-record.sh:2418-2423`).
- **What it would cost on a runner.** Without `|| true`, a wait that ran out would end `aretain` with "a command failed (status 1)", exit 2, and the cases after A-old would not run.
- **Fix:** `set -e` in that `rtscen` call, or a grep for the line.
- **The other four plants are caught:**
  - no wait: 2 FAIL;
  - `abandoning after` as the point: 2 FAIL;
  - a 6 s bound for 60: 2 FAIL;
  - `await_point` returning 0 at its limit: 1 FAIL.

### D3, D4, S1, S2, S3 and the nits

- **Unchanged.** e06d6f5 touches none of their files, so the first look's line numbers hold.
- **Codex's four threads have no answer yet,** and none is resolved:
  - [r4797088107](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4797088107), which is D3;
  - [r4797088465](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4797088465), answered by 761c55f;
  - [r4797205691](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4797205691) and [r4797206003](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4797206003), which are S2.

### Run locally at e06d6f5

- **Shell tests:**
  - `test_clone_record.sh`: 45 ok;
  - `test_cut_record.sh`: 182 ok;
  - `test_agent_record.sh`: 287 ok.
- **The plants.** Each was made alone and restored with `git checkout`, and the tree was clean after.
  - five in `agent-record.sh`, against `test_agent_record.sh`;
  - five in `cut-record.sh`'s busy course;
  - two in its `KNOWN` line, each against `test_cut_record.sh` and `test_clone_record.sh`.

### CI at e06d6f5

Read at 08:46 UTC.

| run | state |
|---|---|
| `ci` [47297456585](https://github.com/skyzfs/skyzfs/actions/runs/47297456585) | `shellcheck` (08:26), `s3-backends`, `chart-lint`, `unit-arm64` (08:43) and `lint` (08:45) green. `test` **running** |
| cache rig [47297456624](https://github.com/skyzfs/skyzfs/actions/runs/47297456624) | green: the logic job (08:26), and `cache volume` on ubuntu-26.04-arm (08:32) and ubuntu-26.04 (08:33) |
| cut rig [47297456501](https://github.com/skyzfs/skyzfs/actions/runs/47297456501) | the reference green. The four record jobs **running**, since 08:26 |
| `e2e` [47297456523](https://github.com/skyzfs/skyzfs/actions/runs/47297456523) | green |
| `coverage` [47297456490](https://github.com/skyzfs/skyzfs/actions/runs/47297456490) | **running** |
| kernel probe [47297456527](https://github.com/skyzfs/skyzfs/actions/runs/47297456527) | "kernel against flag" green; the image jobs cancelled |
| `skyzfs-ci` push [47297445035](https://github.com/skyzfs/skyzfs/actions/runs/47297445035) | green |

- **The cancellations are as at the earlier heads.** They cover the agent, publish, replay, restore, daemon, node B and cut-daemon rigs. This commit changes one test line, which only `lint` and the cache rig's logic job run.
- **At 16c5cb2, for the record.**
  - `lint` failed at 08:25 on D2, and the cache rig's logic job had failed at 08:19.
  - Both cache volume jobs were green.
  - `test`, `unit-arm64`, `coverage` and the cut rig's four images were cancelled by this push.

### What I could not verify

- **The cut rig's four record jobs** have not yet ended at any head. They were cancelled at 389e83b, 761c55f and 16c5cb2. At e06d6f5 they were running at 08:46 UTC. So the changed recorder has not yet been through a full cut rig run, and the busy course has run only by dispatch, at 761c55f.
- **The faults in (2) on a kernel.** The stand-in agent is a schedule in shell, not `skyzfs-agent`. The check and `await_point` are the real ones.
- **The agent's order test.** I read it but did not build or run it.
- **S6's outcomes on a kernel.** They are reasoned from the code.

**CI read again at 08:47 UTC at this head:** `ci` `test`, `coverage` and the cut rig's four record jobs were still running, and the other rigs that this pull request triggers (agent, replay, daemon, restore and publish jobs) show as cancelled, which I have not looked into. So this is not yet "can merge": that needs the running jobs green, and the lead to say whether the cancelled rigs matter.

---
_Generated by [Claude Code](https://claude.ai/code)_
