## Third look at #226 at f0915e3f22cb77f1c9458eae37a8c6215675485a

**Verdict: nothing blocks the merge. It can merge once CI is green at this head.** @@CISTATE@@

- **The answers hold.** I read the diff before the [answers](https://github.com/skyzfs/skyzfs/pull/226#issuecomment-7406854863), and then checked each answer against the code.
  - D3, S1 to S6, N1, N2 and N5 are fixed as they say.
  - D4 is fixed for what it named, but leaves one label wrong (D5 below).
  - Each of Codex's four threads is answered correctly.
- **`busy_check` now ends 0 or 2.** The only exit 1 is `busy_failed`'s: the last try still refused once `busy-released` is written. The two clear marks close the lag that Codex's P2 found.
- **The summary's NOT JUDGED is safe.** A recording that ends 1 with no results comes only from a hook that returns 1 because the course recorded a verdict. So course verdicts are FAILED exactly where they ended the recording. The `exit` row cannot be forged by a message: `rig_error` turns tabs and newlines into spaces.
  - Two things are worth knowing.
  - D5 (low): the line under the table calls a still-busy export "a verdict on the retry" in any recording that ended 1. Outside `busy`, that 1 comes from the course's own verdicts.
  - S7: the bound courses have no hook. So a verdict they recorded before the rig's error now reads NOT JUDGED.
- **`given-up.wait` works as the answer says,** and the errexit test now holds the `|| waited=$?`.
- **One run I would ask for before the merge:** `busy`, dispatched once at this head.
  - The holder was rewritten: it now clears by id and writes two marks.
  - This pull request's own cut rig never runs `busy`, so none of the new code has run on a kernel.
  - I checked the id parse against zinject's real output from dispatch 47294744778, and it matches. That is not a run.

---

### D5 (defect, low; does not block). The busy line calls a still-busy export "a verdict on the retry" wherever the recording ended 1

- **Where:** `busy_exports`, `cut_summary.py:50-74`. The label comes from the recording's `exit` row alone: `{'1': 'a verdict on the retry', '2': "the rig's error"}`.
- **Why it is wrong outside `busy`.**
  - Only `busy_failed` turns a still-busy export into a verdict on the retry.
  - In a cache or clone course, the same `rig_error` goes to `cache_judged`. That hook ends the recording 1 because the course had already recorded a verdict (`cache-record.sh:96-100`). The export's failure is still the rig's error there.
  - The agent courses end 1 through `agent_judged` when their check fails.
- **Shown.** I ran the head's `cut_summary.py` on a fixture: `cput` with a course verdict in `c/verdicts.tsv`, a `rig error` row "zpool export skzcut failed (status 1, still busy after 5 refusals)", `cput exit 1`, and five refusals.
  - The table rightly reads `course_cupload_bad | FAILED`.
  - The line under it reads "still busy after every wait in cput (a verdict on the retry)".
- **Fix:** call it a verdict on the retry only where the recording has the verdict `busy_exported` (or is `busy`). Anywhere else, say the rig's error, and the recording's exit if it is not 2.
- **Certainty:** certain of the label. It needs a still-busy export in a course that had already found a verdict, so it is rare.
- **Why it does not block:** it is one line under the table, and the table's own lines are right.

### The questions you asked me to judge

#### `busy_check` ends 0 or 2; the two clear marks (`cut-record.sh:2328-2421`)

**Every outcome, read from the code and held by the tests:**

| outcome | exit |
|---|---|
| refusals, then an export at or after `busy-released` | 0 |
| no refusal (`busy_after_release` NA, with the export's time after the hold and after the release) | 2 |
| a mark or the export's time missing | 2 |
| refusals, then an export between `busy-releasing` and `busy-released` | 2 |
| refusals, then an export before `busy-releasing` | 2 |
| the last try still refused once `busy-released` exists (`busy_failed`; the recording is not checked) | 1 |
| the last try still refused with no `busy-released` | 2 |
| a refusal, then another failure, whatever the marks ("after N busy refusals and then another failure") | 2 |
| `zinject` added no handler, or printed no id (the holder ends 3 or 5; `rig_error` after 30 s) | 2 |
| the clear failed (the holder ends 4; no `busy-released`) | 2 |

- **The marks are on the right sides of the clear** (`busy_hold`, `:2332-2343`).
  - `busy-releasing` is written just before `lim 30 zinject -c "$id"`, and `busy-released` once it has returned.
  - The kernel clears the handler between the two. An export can succeed only after that clear, and `busy-exported` is written later still. So an export reads either after the release (PASS) or between the marks (ERROR). It never reads as a false FAIL.
- **The id parse fits zinject's real output.**
  - Both runs of dispatch [47294744778](https://github.com/skyzfs/skyzfs/actions/runs/47294744778) logged "Added handler 1 with the following properties:" in `busy-inject.txt`: zpool 2.2.2 on ubuntu-24.04 and 2.4.1 on ubuntu-26.04.
  - The sed takes `1` from that line.
- **The cleanup keeps `zinject -c all`,** for the reason given on Codex's thread. The holder can be killed after the handler was added and before its id was read. I agree.
- **A killed holder writes no mark and runs no trap.** With bash 5.2, I checked that a function run with `&` and then killed during its `sleep` writes nothing after the `sleep`, and does not run the parent's EXIT trap. A function's `return 3` in the background is the status `wait` gets.
- **One window is left, and I would not act on it.**
  - `busy_failed` asks whether `busy-released` exists, not whether it came before the last try began.
  - A clear that ran long would let a refusal during the clear read as a verdict: it would have to end inside the last try's fraction of a second, with the mark written before the hook reads it.
  - `lim` allows the clear 30 s, while the clear begins 6 s in and the last try comes about 15 s in.
- **N7 (nit).** When the holder ends 5 (a handler added, but no id printed), the course's `rig_error` still says "zinject did not add a fault handler".
  - The message quotes `busy-inject.txt`, so the reader can tell.
  - The cleanup's `-c all` does clear that handler.

#### NOT JUDGED and the `exit` row (`cut_summary.py`, `cut-record.sh:2477-2478`)

- **Where FAILED can come from.** A recording that was not checked shows its course's verdicts as FAILED only where its `exit` row says 1. A recording ends 1 without results only through a hook that returns 1:
  - `cache_judged`, only when the course's `verdicts.tsv` is not empty;
  - `busy_failed`, together with its own `busy_exported` verdict;
  - `agent_judged`, which runs the check, so a `results.tsv` exists;
  - the course checks turn any exception into 2, so a crashed check cannot end one 1.

  So FAILED appears exactly where a verdict ended the recording.
- **The `exit` row is written once the status is final,** after the main loop's "a command failed" rewrite to 2 and before `WORST`. The test holds that order, and a plant that drops the row is caught.
- **It cannot be forged.** Only the main loop writes `NAME exit N`. `rig_error` and the cleanup write `NAME rig error MESSAGE`, with tabs and newlines in the message turned into spaces, so no message can add a row. The loop's own `rig error`/`checked` test ignores the new row.
- **A missing row** (an older artifact, or a job killed mid-recording) gives NOT JUDGED with "the recording's end is not recorded". That is right: such a recording did not end.
- **What it can hide: S7.**

#### S7 (suggestion). The bound courses' verdicts now read NOT JUDGED after a later rig error

- **What changed.** `abound` and `aboundd` write verdicts against the agent and the daemon to `b/verdicts.tsv`, for example `publish_exit` (`bound-record.sh:140-147`). The course then goes on to `export_pool`.
  - It sets no `ON_RIG_ERROR`, so a rig error after a verdict ends it 2.
  - Before f0915e3 the summary showed that verdict FAILED beside an exit of 2. Now it shows NOT JUDGED with the text: "the recording ended 2: the agent's publish of t ended 1: …". I rendered it from a fixture.
- **Is that a hidden FAILED?**
  - The summary now follows the exit, which is right.
  - The exit itself is what disagrees with the cache and clone courses, where `cache_judged` makes the same order of events end 1 (#220's D2).
  - Giving the bound course that hook would make it end 1, and the summary would say FAILED.
- **That is older than this pull request.** Whether it belongs here or in the bound rig's next package is the lead's call.

#### `given-up.wait` (A-old)

- **The course** (`agent-record.sh:1671-1674`) keeps `await_point`'s status in `given-up.wait`: 0 at the point, 1 at the limit. It then dumps the record.
- **The check** (`agent_retain_check.py:874-882`) adds to a FAILED `pin_A-old_left` one of:
  - "read after the point `abandon after`";
  - "read with no `abandon after` in the trace within 60 s";
  - "the wait for `abandon after` not recorded".

  That tells apart the cases my stand-in runs could not.
- **The new errexit test** runs `rtscen` under `set -e` with the wait running out. The plant without `|| waited=$?` now fails.
- **Left as it was, without an answer:** the wait's pattern still names no publish. That is fine while A-old gives up only t1 before the dump.
- **On the kernel at this head:** the `rt` dispatch [47303343400](https://github.com/skyzfs/skyzfs/actions/runs/47303343400) is green on ubuntu-24.04 (09:20 UTC) and ubuntu-26.04 (09:26). On each, `given-up.wait` reads 0, `abandon after` came 0.3 ms and 2.1 ms after `abandoning after`, `pin_A-old_left` reads ok (`left=members:5`), and `aretain` has no FAILED or ERROR line. That is one run per image.

### The answers, checked against the code

| finding | state |
|---|---|
| D3 | **Fixed.** "still busy after N refusals" only when the last try's error was itself the exact refusal; otherwise "after N busy refusals and then another failure", with that failure's status. `busy_failed` and the summary match only the first. |
| D4 | **Fixed** for what it named: the restore course's lines read NOT JUDGED beside an exit of 2, and the busy line follows the exit. The label is still wrong outside `busy` (D5). |
| S1 | **Fixed:** 0 or 2, NA with times, and a test of exit 2 for no refusal. |
| S2 | **Fixed:** two marks, the export between them ERROR, and the clear by id. |
| S3 | **Fixed:** 64 at the entry when `zinject` is missing, and the workflow header says what busy's 1 means. |
| S4, S5 | **Fixed** (above). |
| S6 | **Fixed:** tests for the hold's length against `EXPORT_WAITS`, and for the wait for `busy-held` and its `rig_error`. |
| N1, N2, N5 | **Fixed.** |
| N3, N4 | The description names every commit, 67e42fb included. Whether 67e42fb stays in this pull request is still the lead's call. |
| N6 (next look: e06d6f5's commit message) | Not answered. It is a nit. |
| Codex [r4797088107](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4797088107) (D3) | Right, and fixed |
| Codex [r4797088465](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4797088465) (the zvol's descriptor) | Right: there is no zvol since 761c55f |
| Codex [r4797205691](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4797205691) (the mark's lag) | Right, and fixed with two marks |
| Codex [r4797206003](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4797206003) (`-c all`) | Right for the holder, which now clears by id. The cleanup keeps `-c all` for a good reason. The answer parses the verbose line instead of using `-q`, which is just as good |

None of the four threads is resolved yet. Resolving them is the author's step.

### Plants

Each was made alone in the head's file and restored with `git checkout`. The test named is the one run.

| plant | file | result |
|---|---|---|
| D3: "still busy" whatever the last try said | `cut-record.sh` | caught, 7 FAIL |
| D3: the hook also takes the old "busy refusal" | `cut-record.sh` | caught, 1 FAIL |
| S1: an export before `busy-releasing`, after refusals, ends 1 | `cut-record.sh` | caught, 1 FAIL |
| S1: no NA without a refusal | `cut-record.sh` | caught, 2 FAIL |
| S2: an export between the marks reads PASS | `cut-record.sh` | caught, 2 FAIL |
| S2: the holder clears `all` and not its id | `cut-record.sh` | caught, 2 FAIL |
| S2: `busy-releasing` written after the clear | `cut-record.sh` | caught, 2 FAIL |
| S2: `busy_failed` reads `busy-releasing` and not `busy-released` | `cut-record.sh` | caught, 1 FAIL |
| S2: no exit 5 when zinject printed no id | `cut-record.sh` | caught, 1 FAIL |
| S3: `busy` without zinject ends 2, not 64 | `cut-record.sh` | caught, 1 FAIL |
| S6: `BUSY_HOLD_S=16` | `cut-record.sh` | caught, 1 FAIL |
| S6: `BUSY_HOLD_S=0` | `cut-record.sh` | caught, 1 FAIL |
| S6: no wait for `busy-held` | `cut-record.sh` | caught, 1 FAIL |
| S6: no `rig_error` when `busy-held` is missing | `cut-record.sh` | caught, 1 FAIL |
| D4: no `exit` row | `cut-record.sh` | caught, 1 FAIL |
| D4: FAILED whatever the exit | `cut_summary.py` | caught, 1 FAIL |
| D4: a missing `exit` row read as 1 | `cut_summary.py` | caught, 1 FAIL |
| S4: the course writes 0 always | `agent-record.sh` | caught, 1 FAIL |
| S4: the check leaves out the wait | `agent_retain_check.py` | caught, 1 FAIL |
| S5: `await_point` with no `\|\| waited=$?` | `agent-record.sh` | caught, 2 FAIL (the errexit test among them) |

### Run locally at f0915e3

- **Shell tests:**
  - `test_cut_record.sh`: 196 ok;
  - `test_clone_record.sh`: 45;
  - `test_cache_record.sh`: 42;
  - `test_bound_record.sh`: 35;
  - `test_restore_record.sh`: 18;
  - `test_agent_record.sh`: 289;
  - `test_zfs_cli_record.sh`: 732.
- **Python tests,** with `python3 -B -I` and caches cleared, all OK:
  - `test_cut_summary`: 10;
  - `test_agent_retain_check`: 223;
  - `test_cache_check`: 70;
  - `test_cut_check`: 42;
  - `test_clone_check`: 57;
  - `test_agent_check`: 118.
- **shellcheck 0.9.0:** no new note against e06d6f5 on the four touched shell files, leaving out the unreachable-code notes that only old versions give. CI's newer shellcheck is green (below).

### CI at f0915e3

@@CITABLE@@

### What I could not verify

- **`busy` at this head on a kernel.** It has not been dispatched since 761c55f (see the verdict).
@@NOTVERIFIED@@

---
_Generated by [Claude Code](https://claude.ai/code)_
