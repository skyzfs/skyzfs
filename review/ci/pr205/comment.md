## Review of #205, at a9738bec2ab63f62090a7f1b16d498c011d4b5fc

**Verdict: nothing blocks the merge.** The fixes for N1 to N4 of #201's third look do what they say, and each one fails a test when it is planted away. 620e4d1 adds an INFO line and judges nothing. CI is green job by job, and the tables match the colour.

Five points do not block (R1 to R5): two test gaps, one correction to the description, one diagnostic and two nits. On `pin_delta` in part `bd`, my view is that it should be noted, not blocked on (R3).

**How I formed this view.**
- The base is `zfs-topology` at c75433f. The diff `origin/zfs-topology...a9738be` holds two commits, 620e4d1 and a9738be, across 9 files in `tests/kernel/`, and no product code.
- I read it, ran the tests and 30 plants, and read the rigs' artifacts before I read the description.

---

### Not blocking

#### R1. The name test does not fail closed for every way of writing a pin

- **Where:** `tests/kernel/test_agent_bound_check.py:845-851`. The regex is `'((?:pin|ctl)_[a-z_]+)'` over `agent_bound_check.py`'s source.
- **Certainty:** certain, from plants 10, 11, 12 and 14.

**Where it fails closed.** The table and the precedence fail a test for each of these plants:

| plant | what fails |
|---|---|
| `pin_no_mismatch` taken out of `FREE_PINS` | the table test, and the name test |
| `pin_published` taken out of `FREE_PINS` | the table test, and the name test |
| `pin_delta` added to `FREE_PINS` | the table test, and the name test |
| `ctl_digest` added to `FREE_PINS` | the table test, and the name test |
| in `rc`, the premise checked before the free pins | the table test, at every free pin |
| in `rc`, the free pins ignored | the table test, at every free pin |
| `holds()` never marks a free pin | the table test, at every free pin |
| a pin renamed at its call | the name test, and the course tests |
| a new pin written `'pin_extra'` | the name test |
| the `pin_handover` call written in double quotes | the name test (it is the only single-quoted mention) |

**Where it fails open.** Every test passes for each of these plants:

| plant | why the regex misses it |
|---|---|
| a new pin written `"pin_extra"` | double quotes |
| a new pin written as an f-string, `f'pin_{...}'` | the `{` ends the match |
| a new pin with a digit, `'pin_w2'` | the class `[a-z_]` has no digits |
| `pin_published` written FAILED by `put()` and not through `holds()` | the table test checks `Judge.holds`, and no test checks the call sites of `pin_published` and `pin_no_mismatch` beside a failed premise |

The last row is the call-site half of #201's N1.

- **The scenario.** A later edit adds `j.holds("pin_rule", ...)` to `judge_aboundd`. Nobody has decided whether it is free or gated, and nothing fails. Beside a failed premise, a FAILED there gives exit 2.
- **Why it does not block.** Today every key is a single-quoted lowercase literal, and `agent_bound_check.py:448` is the only place a FAILED line is written. Nothing is misclassified now.
- **Suggestion.** Put the classification in the code and make it fail closed at run time.
  - Add a `GATED_PINS` beside `FREE_PINS`.
  - Have `Judge.holds` raise on a key that is in neither table and is not a `course_` key. The course fixtures reach every pin, so a new one fails the suite whatever its spelling.
  - Assert in the name test that `'FAILED'` occurs once in the source.

#### R2. `pin_handover` "every block": not too strict, but the description's premise is not quite right

- **Where:** `tests/kernel/agent_bound_check.py:704-714`.
- **Certainty:**
  - that the stricter pin is sound: high;
  - the composition of `only1` below: certain. I computed it from both runs' `requests.tsv` with the module's own `handover_blocks`.

**What `only1` holds.** The description says the pin rests on "the blocks being random data". Most are, but not all. Each block below is sorted by the size of the C1 write that last wrote it:

| run | `only1` | from 128 KiB writes | from other sizes | in the labels |
|---|---|---|---|---|
| 47074831179 (#201) | 42309 | 42067 | 242 (128 from 256 KiB writes; the rest from 4 to 88 KiB writes) | 0 |
| 47088276252 (this head) | 44245 | 44132 | 113 (4 to 256 KiB) | 0 |

- **The 128 KiB writes** are the data of A and the kept files. They are random, written by `dd if=/dev/urandom`, and the pool has `compression=off`.
- **The other sizes** are ZFS metadata (always compressed) or aggregated I/O.
- **The uberblock slots** of C1's group (blocks 41, 105, 262057 and 262121) were all written again before U, so none is in `only1`.
- **In both runs**, every one of these blocks differed from the base.

**Could a block equal the base without a lost map? Not in a way I can construct.**
- **For a data block**, it would take random data equal to the base's content at that address: probability nil.
- **For a metadata block**, ZFS would have to write a byte-identical block (the same birth txgs and the same checksums of its children) to the very address where an identical older copy still lay at K0. ZFS rewrites a block only when it is dirtied, and the block pointers inside it carry the birth txgs, so I see no path to it.
- **A write-zeroes onto zeros** would also make a block equal the base. `changed()` counts write-zeroes, but ZFS does not issue them here.
- **A label block** would need C1 to be within 32 groups of U for its uberblock slot to stay in `only1`. Even then the slot holds C1's txg, which the base's does not.

So a flaky red from this pin is not a risk I can name. It does not block.

**Suggestion, cheap insurance.** When the pin fails, name the first few blocks that equal the base, and the size of the C1 write that last wrote each. On a first red run, that tells one coincidental metadata block from a lost range of the map.

#### R3. `pin_delta` in part `bd`: a note, not a block

- **Where:** `tests/kernel/agent_bound_check.py:306-321` (`judge_delta`).
- **Certainty:** high.

**What happened.** Both runs read two commits in the first read after the thaw: "2 commits in the first read that counts one, none whole (the rule of the last not judged)". The description shows it is systematic (two runs of two).

**What is lost is less than the line suggests.**
- `upload_rule` has three values: none yet, delta and whole (`crates/skyzfs-ublk/src/status.rs:171`).
- `uploaded_whole` was unchanged across the read. So every commit in the read went up as a delta, U among them.
- The counts agree. The two commits together put 119813 blocks (and in #201's run, 117934). A whole cut reads every block of the volume, which is 262144 blocks here (part `b`'s `obs_read_whole` shows that "every block" reading). So neither commit was whole.
- What the course does not get is a second, independent reading of the same fact from `upload_rule`.
- `pin_handover` and `pin_carried` show the handover itself from the content and the counts.

**Suggestion.** In the two-commit case, the note could say that `uploaded_whole` unchanged across the read shows each commit in it went up by delta. Then a reader does not take "not judged" to mean "not shown". The lead has accepted the course as it is, and I agree.

#### R4. Nothing pins that the check reads `reopen-ps.txt`

- **Where:** `tests/kernel/agent_fail_check.py:705`. 620e4d1 adds `c['reopen_ps'] = text_of(...)`.
- **Certainty:** certain, from plant 30. With that line deleted, every test passes, and `obs_W_reopen` would read "not recorded" on every run.
- **Why.** `test_the_reopen_listing` builds the case dict directly, so the file-to-check wiring is never exercised. `write_case` writes the file, but no test reads it back through `judge_course`.
- **Severity:** low, because the line is INFO.
- **Suggestion:** one assertion through `judge_course` that `obs_W_reopen` carries the listing.

#### R5. Nits

- **Blank lines in `test_powercut_check.py`.** At `:503-504` there are two blank lines inside class `Later`, and only one before `class Serve` (`:521`). No CI job checks this.
- **A dead exclusion.** `- {'ctl_' + 'stages'}` at `test_agent_bound_check.py:848` removes a name the source never writes in single quotes.

---

### What I checked, and holds

**N4: `pin_handover` requires every block.**
- `test_a_map_handed_over_in_part_fails` fails for each of these plants:
  - back to "at least one";
  - one block allowed to equal the base.
- `test_a_snapshot_with_the_base_in_every_block_only_c1_named_fails` fails when the plant sends the dropped map's message to the partial branch.
- On this head's run, `pin_handover` reads 44245 of 44245, and `ctl_handover` is caught at copies.

**N3: `judged_so_far` guards `judge()`.**
- `test_a_judge_that_raises_leaves_the_rigs_line_alone` fails for each of these plants:
  - no guard;
  - a guard that catches `RigError` only;
  - a guard that exits 1;
  - a guard that falls through.
- In `main`, a fault in the last `judge()` call now reaches the guard and ends with exit 2, with `rig_judge` and `rig`. Before, it ended in a traceback with exit 1.

**N2: the wait for the group.**
- `test_run_waits_for_the_group_to_end_after_the_kill` fails when the wait is replaced by `while False`.
- An unbounded wait (`while others:`) hangs the older test with a survivor that never ends. My harness stopped it at 240 s; in CI it would stop at the job's limit.
- Plant 25 (one extra poll per round) is not a fault, and passes.

**620e4d1: the reopen listing.**
- **It judges nothing.**
  - `obs_W_reopen` goes through `j.info`.
  - Its text comes from `reopen_listing`, which turns an empty or unreadable file into words and never raises.
  - Making it a pin fails `test_the_reopen_listing`, which requires `j.status() == 0` with a D-state process listed.
- **The recorder.**
  - `reopen_ps` runs in the background beside `afinish` and is waited for. Running it in the foreground, or dropping the wait, fails `test_agent_record.sh`.
  - Its read of `cmdline` goes through `lim`. `lim` writes to files of its own, so the command substitution around it cannot be held by a reader left behind.
  - `status` and `wchan` are read without `lim`, as elsewhere in the rig.
  - With no lost line it waits about 95 s before it lists, and `fail_wait` waits for it. That is bounded, but the loop could stop when the publish has ended.
- **On 26.04**, parts f and fz both read "no zpool reopen process 3.0 s after the lost line". There, the reopen took about 1 s and had returned ("reopen=ok") by the lost line.

### CI on a9738be, job by job

- **Totals:** 65 check runs: 50 success, 1 skipped, 14 cancelled.
- **The 14 cancelled jobs** belong to the push-event runs that the pull request's runs superseded:
  - skyzfs-ci 47088212291: lint, test, unit-arm64;
  - skyzfs-agent-rig 47088212366: ten parts and its logic job.
- **The skipped job** is coverage's "Publish badges".

| what | run | table |
|---|---|---|
| ci: lint, shellcheck, test, unit-arm64, chart-lint, s3-backends | 47088276278 | green |
| agent rig, ten parts, 26.04 | 47088276252 | no FAILED, ERROR or MISSED in any `results.tsv`; every control CAUGHT; `bd` as in R2 and R3; f and fz carry `obs_W_reopen` (INFO 8, ok 21 each) |
| power cut, push, budget 8, 26.04 | 47088212478 | every line holds: 8 prefixes, `ctl_map` CAUGHT |
| daemon rig, 24.04 and 26.04 daemon and stand-in, 26.04-arm daemon | 47088276113 | "Every pin and every control is as the table `EXPECTED` has it", all five |
| replay rig | 47088276187 | both layouts: every checked prefix imported and verified, and the negative controls as expected. Daemon jobs: "Exit 0: passed" on the pull-request budget (124 of 2221 and 122 of 2173 prefixes), which is not design §9's full run |
| restore rig, 26.04 and 26.04-arm | 47088276273 | ok 21, CAUGHT 7, INFO 6, NA 3 (each NA line says why it does not apply yet) |
| kernel probe, e2e, coverage | 47088276923, 47088276111, 47088276125 | green |

### Local, on a9738be

- **Python tests, as root:**
  - `test_agent_bound_check` (77 tests), `test_powercut_check` (67), `test_replay` (69), `test_agent_fail_check` (64), `test_agent_check` (118), `test_nodeb_check` (46) and `test_agent_retain_check` (222): OK.
- **Shell tests:** `test_agent_record.sh`, `test_bound_record.sh` and `test_cut_record.sh`: "all passed", exit 0.
- **shellcheck 0.11.0** on `git ls-files '*.sh'`: exit 0. `bash -n` is clean on every file.

### Plants

There were 30 plants, each applied alone and restored before the next. 24 were caught, 5 were not (R1: 10, 11, 12, 14; R4: 30), and 1 was not a fault (25).

| fix | plants | caught | not caught |
|---|---|---|---|
| N1, the table and the precedence | 1-9, 13, 15 | 11 | |
| N1, keys the regex does not see, and FAILED outside `holds()` | 10, 11, 12, 14 | 0 | 4 (R1) |
| N4 | 16-18 | 3 | |
| N3 | 19-22 | 4 | |
| N2 | 23-25 | 2 | 25 (not a fault) |
| 620e4d1 | 26-30 | 4 | 30 (R4) |

There were no review comments or Codex findings on the pull request when I read it.

---
_Generated by [Claude Code](https://claude.ai/code)_
