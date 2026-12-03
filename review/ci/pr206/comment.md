## Review of #206, at c3e8509240511675eb38ddbbc022b44687ad7cdd

**Verdict: nothing blocks the merge.** Each of R1 to R5 does what the description says. Each fix fails a test when it is planted away, plant 30 of the last review included. CI is green job by job, and the tables match the colour.

Three points do not block (S1 to S3), and there is one nit:
- **S1:** a test gap in R2's sizes.
- **S2:** spellings that only the run-time refusal sees, not the name test.
- **S3:** an optional check for R3.

**How I formed this view.**
- The base is `zfs-topology` at 3815fb3, the merge of #205. The diff `3815fb3...c3e8509` is one commit, across 4 files in `tests/kernel/`, with no product code.
- I read it, ran the suites and 36 plants, and read the rigs' artifacts, all before I read the description.
- `zfs-topology` has since moved to b557b74 (#203, #204 and notes). None of those commits touches a file of this pull request, and the two merge cleanly.
- The rigs here drove the daemon of 3815fb3. As the guide says, the rig is dispatched on `zfs-topology` after the merge.

---

### R1 to R5, point by point

#### R1. Pins classified in the code, and a key in neither table refused: fails closed

**At run time.** `Judge.holds` (`agent_bound_check.py:472-473`) raises on any key in neither `FREE_PINS` nor `GATED_PINS` that is not a `course_` key. It raises before it looks at `bad`, so a new pin is refused on its first run even when it holds.
- `main` turns the `ValueError` into `rig_error` (`:778-779`), so the run exits 2, not 0. If a FAILED came earlier, it exits 1 with the ERROR line beside it.
- Both courses ran their whole path on a kernel with the refusal in place, with no rig error: part `b` (`abound`) gave 10 ok, and part `bd` (`aboundd`) 14 ok.

**In the tests.** These plants each fail a test:

| plant | what fails |
|---|---|
| the refusal removed | `test_a_key_in_neither_table_is_refused` |
| the refusal checks `FREE_PINS` only | 42 tests |
| the refusal lets every `ctl_` key through | `test_a_key_in_neither_table_is_refused` |
| the refusal lets every `pin_` key through | `test_a_key_in_neither_table_is_refused` |
| `pin_carried` taken out of `GATED_PINS` | 14 tests: the table test, the two pin-by-pin tests and 11 course tests |
| `pin_delta` moved to `FREE_PINS`, or put in both tables | the table test, and `test_each_pin_beside_a_failed_premise` |
| `pin_nodeb` moved to `GATED_PINS` | the table test, and two premise tests |
| an unused `pin_extra` added to `GATED_PINS` | the table test, and the refusal test |
| the precedence in `rc` swapped (a failed premise before `FREE_PINS`) | three premise tests |

**The spellings in question.** I planted each as a new `holds()` call in `judge_aboundd`, and reran the static tests (`FreePins`) alone as well as the whole file:

| plant | name test (`FreePins` alone) | whole file |
|---|---|---|
| `"pin_extra"` (double quotes) | fails | fails |
| `'pin_w2'` (a digit) | fails | fails |
| `f'pin_{name}'` | fails (the f-string check) | fails |
| `j.put('pin_published', 'FAILED', ...)` outside `holds()` | fails (the count of `'FAILED'`) | fails |
| the same with `"FAILED"` | fails | fails |
| `"pin_x"` through `put(..., 'ok', ...)`, or `'ctl_new'` through `put(..., 'ERROR', ...)` | fails | fails |

So the test reads both quotes, digits and f-strings as the description says, and catches `'FAILED'` written outside `holds()`. What it does not see is S2 below.

#### R2. The equal-block list: correct, bounded, changes no verdict

**Correct.** `last_writes` (`:417-427`) walks the records in (K0's cut, cut K0+1] with the same filter as `changed()` (`:328-336`), which made C1's map.
- Since `only1` is a subset of that map, every listed block has a size there. "no write of C1 found" cannot be reached unless the range is wrong, and plant 28 shows that a wrong range fails the tests.
- `same` is collected in block order, so "first" means the lowest blocks.
- On the fixture the text reads: `the first equal: 10 (8192 B write), 11 (8192 B write), 26 (40960 B write), 27 (40960 B write), 28 (40960 B write), ...` (every block equal) and `the first equal: 10 (8192 B write)` (one block equal). Both are right: block 10's last write in cut 2 is the 2-block write, and block 26's the 10-block write.

**Bounded.** It names at most five blocks, then `, ...`. `last_writes` is asked about those five only, and walks cut 2's records once. It runs only when the pin fails.

**No verdict changes.**
- `eq` is computed only when `n != len(only1)`, when `bad` is already non-empty, and it only lengthens that text.
- It reads the same record fields and the same `cuts[k0]`, `cuts[k0 + 1]` that `handover_blocks` already read without fault. It therefore adds no way to raise that would turn a FAILED (exit 1) into a rig error (exit 2).
- When `only1` is empty, the function has returned before `eq` (`:729-733`).

**On a kernel.** In run 47100674533, `pin_handover` held at 42442 of 42442: the third run in a row in which every block differed (42309, 44245, 42442). As the description says, the failing branch has not run on a kernel. See S1 for what its tests leave open.

#### R3. The two-commit note claims only what the counters show

The note (`:322-324`) is shown only when `pin_delta` holds, so `uploaded_whole` was said at both reads and equal.

"so each went up as a delta" follows from the daemon:
- `Rule` has two variants, `Delta` and `Whole` (`crates/skyzfs-upload/src/check.rs:12-20`).
- `uploaded` and `uploaded_whole` are counted together in one `&mut self` method, `uploaded_whole` exactly when the rule is `Whole` (`crates/skyzfs-upload/src/driver.rs:799-808`).
- The status reads those figures by reference (`driver.rs:384`).
- The base's later commits do not touch these figures.

"(upload_rule, which names the last only, not read apart)" is accurate: for more than one commit, `upload_rule` is not checked. In part `bd` the note now reads exactly so, with `uploaded` going from 2 to 4, `uploaded_whole` staying at 1 and `upload_rule=delta` at the read 7 s after the thaw. Plants 32 and 33 fail the new test. See S3 for an optional addition.

#### R4. The recorder's file reaches the check: plant 30 now fails

The new course test writes `cases/W/reopen-ps.txt` and runs `agent_check.py afail` as a subprocess, which is the rig's own entry point. Three plants each fail it:
- reading the file under another name (the old plant 30);
- deleting the read at `agent_fail_check.py:705`;
- passing `obs_W_reopen` an empty text.

On the kernel, parts `f` and `fz` read "no zpool reopen process 3.0 s after the lost line", not "not recorded". The recorder's half of the chain held there too.

#### R5. Nits: done

- The blank lines in `test_powercut_check.py` are right: one between methods at 503, two before `class Serve` at 519-520.
- The dead `'ctl_' + 'stages'` exclusion is gone.

---

### Not blocking

#### S1. The sizes in R2's list are not pinned by any test

- **Where:** `tests/kernel/test_agent_bound_check.py:633` and `:657`; the code at `agent_bound_check.py:417-427`.
- **Certainty:** certain, from plants 26 and 27.

Both tests match `\d+ B write`, and the fixture writes each block of cut 2 once. As a result, two plants pass every test:
- `last_writes` keeping the first write instead of the last (`out.setdefault`);
- `last_writes` keeping the offset instead of the size.

The text is diagnostic, and no verdict rests on it, which is why this does not block. But "the write ... that last wrote it" is a claim of the description that no test holds.

Suggestions:
- Assert the literal texts above.
- Add one block of cut 2 that is written twice, with two sizes, so that "last" is pinned.

#### S2. Spellings that only the refusal sees

- **Where:** `tests/kernel/test_agent_bound_check.py:861-873`.
- **Certainty:** certain, from plants 8 to 11, 16 and 17 run against `FreePins` alone.

| plant | name test | caught by |
|---|---|---|
| `fr'pin_{name}'` | misses (the f-check wants the quote right after `f`) | the refusal, at run time |
| `'pin_' + name` | misses | the refusal |
| `'pin_{}'.format(name)` | misses | the refusal |
| `'pin_A'` (a capital: the class is `[a-z0-9_]`) | misses | the refusal |
| `'FAILED'` through a module constant, used in `holds()` and in a `put()` | misses (the count stays 1) | only because my plant sat on a tested path |
| `j.failed = True` outside `holds()` | misses | only because my plant sat on a tested path |

The first four reach `holds()`, so the refusal catches them on any path a test or the rig takes, and the rig would read exit 2. A key on a path that neither takes would show up as a rig error the first time it ran: closed, but late.

The last two get past both the static tests and the refusal. They are deliberate ways round the table, not slips, so I note them and do not count them against R1.

If you want the static test to see what the refusal sees, these would do it:
- widen the class to `[A-Za-z0-9_]`;
- write the f-check as `\b[rRbBuU]?[fF][rR]?['"](?:pin|ctl)_`;
- forbid a bare fragment with `['"](?:pin|ctl)_(?=['"{%])`;
- require the one `'FAILED'` and the one `self.failed = True` to be in `inspect.getsource(abc.Judge.holds)`.

#### S3. Optional: the last commit's rule, when the read counts more than one

With `uploaded_whole` unchanged across the read, the last commit's `upload_rule` must read `delta` too. Checking it when `up > 1` costs one line. A status whose count and rule disagree would then fail, rather than pass with a note that says the rule was not read. In this run it read `delta`. The note is accurate as it stands.

#### Nit

`same[:5]` at `agent_bound_check.py:740` repeats `most=5` of `equal_said` (`:430`). If `most` were raised alone, the sixth block would read "no write of C1 found" although cut 2 wrote it. Plant 29 fails the tests only through the `, ...` regex. Taking the slice inside `equal_said` keeps the two together.

---

### CI on c3e8509, job by job

61 check runs: 45 success, 1 skipped ("Publish badges") and 15 cancelled. The cancelled ones are the push runs:
- skyzfs-ci 47100619984 (lint, test, unit-arm64) and the agent rig 47100619760 (ten parts and its logic job), both replaced by the pull request's runs;
- the kernel job of the power-cut rig 47100619720, cancelled about 70 s in, during its build. That rig has no pull-request trigger. This pull request changes only two blank lines in its test file, and its logic job passed.

**Agent rig 47100674533:**

| part | lines | FAILED / ERROR / MISSED / NA | worst exit |
|---|---|---|---|
| a1 | ok 150, INFO 39, the controls caught | 0 | 0 |
| a2 | ok 148, INFO 38, the controls caught | 0 | 0 |
| b | ok 10, INFO 3 | 0 | 0 |
| bd | ok 14, INFO 4 | 0 | 0 |
| d | ok 96, INFO 15, the controls caught | 0 | 0 |
| f | ok 21, INFO 8 | 0 | 0 |
| fz | ok 21, INFO 8 | 0 | 0 |
| k | ok 1077, INFO 114, the controls caught | 0 | 0 |
| r | ok 99, INFO 10, the controls caught | 0 | 0 |
| rt | ok 131, INFO 3, CAUGHT 3 | 0 | 0 |

In `bd`:
- `pin_handover` held at 42442 of 42442;
- `pin_delta` judged two commits, with R3's note;
- `pin_carried` held with 118004 blocks put against 116337 changed;
- `ctl_handover` was caught at copies;
- `premise_one_group` held: 107671 blocks in cut 19's map, against A's 106496.

The logic job ran `test_agent_bound_check.py` (79 tests) and `test_agent_fail_check.py` (65), and both passed.

**Daemon rig 47100674454:** all five tables say "Every pin and every control is as the table `EXPECTED`", with 87 rows and none marked.
- The daemon on 24.04, 26.04 and 26.04-arm: 54 PASS, 5 FAIL (the controls), 13 WEAKER, 12 NOT_EXERCISED, 2 NA, 1 WAITING.
- The stand-in on 24.04 and 26.04: 31 PASS, 5 FAIL, 15 WEAKER, 10 NOT_EXERCISED, 26 WAITING.

**Replay rig 47100674521:**
- **Product layout:** every checked prefix verified. The scrub covered 114 flush boundaries and the every-copy check 109 prefixes, with 0 failed. drop, reorder and data were caught, and intent is not built, all "as expected".
- **Whole-pool layout:** 491 flush boundaries and 851 fsync prefixes (373 of 373 fsync marks), and the every-copy check 113 prefixes, with 0 failed. The four controls were "as expected".
- **Through skyzfsd:** 120 of 2131 prefixes checked on 24.04 and 120 of 2158 on 26.04, the pull request's budget. Both end "Exit 0: passed", with withheld and stuck "as expected".
- **Write into a hole:** six layouts on each image, 0 violations, and withheld caught.

**Others:** ci (lint, test, unit-arm64, shellcheck, chart-lint, s3-backends), coverage, e2e-tier-a and the kernel probe (24.04, 26.04, flag) are green. #206 has no review or comment yet, and no Codex finding.

### Local, on c3e8509

- **Python:** every `tests/*/test_*.py` and `tests/*/*/test_*.py`, 33 files, each run by its exit code. 32 exit 0, among them `test_agent_bound_check.py` (79), `test_agent_fail_check.py` (65) and `test_powercut_check.py` (67).
  - `test_restore_check.py` fails one test here only because `/alt/skzcut` existed in this container before the review began.
  - With an empty `/alt` in a private mount namespace it passes all 58 tests. This pull request does not touch restore.
- **Shell:** `test_agent_record.sh`, `test_bound_record.sh` and `test_cut_record.sh` all passed.
- **Compile:** `py_compile` is clean on the four changed files.

### Plants

Each plant was applied alone and restored, with the bytecode cache cleared before each run and after each restore, and the tree was clean afterwards. 34 of 36 fail a test. The two that pass are S1.

A note for whoever reruns them: several plants leave the file's size unchanged (19, 21 and 23). Restored within the same second, such a file keeps a `.pyc` that Python still accepts, and the next run then judges the wrong code. I saw this happen once before I cleared the cache.

| # | plant | result |
|---|---|---|
| 1 | the refusal in `holds()` removed | caught: refusal test |
| 2 | the refusal checks `FREE_PINS` only | caught: 42 tests |
| 3 | the refusal lets `ctl_` through | caught: refusal test |
| 4 | the refusal lets `pin_` through | caught: refusal test |
| 5 | new pin `"pin_extra"` | caught: name test, and 11 course tests |
| 6 | new pin `'pin_w2'` | caught: name test, and 11 course tests |
| 7 | new pin `f'pin_{name}'` | caught: f-string check, and 11 course tests |
| 8 | new pin `fr'pin_{name}'` | caught only by the refusal (11 course tests); the name test misses it (S2) |
| 9 | new pin `'pin_' + name` | as 8 |
| 10 | new pin `'pin_{}'.format(name)` | as 8 |
| 11 | new pin `'pin_A'` | as 8 |
| 12 | `"pin_x"` through `put('ok')` | caught: name test |
| 13 | `'ctl_new'` through `put('ERROR')` | caught: name test |
| 14 | `pin_published` FAILED through `put()`, single quotes | caught: the count of `'FAILED'` |
| 15 | the same, double quotes | caught: the count of `'FAILED'` |
| 16 | FAILED through a module constant | missed by the static tests; caught by a course test only because of where it sat (S2) |
| 17 | `j.failed = True` outside `holds()` | as 16 |
| 18 | `pin_carried` out of `GATED_PINS` | caught: 14 tests |
| 19 | `pin_delta` moved to `FREE_PINS` | caught |
| 20 | `pin_delta` in both tables | caught |
| 21 | `pin_nodeb` moved to `GATED_PINS` | caught |
| 22 | an unused `pin_extra` in `GATED_PINS` | caught |
| 23 | the precedence in `rc` swapped | caught |
| 24 | the equal blocks not named | caught: both handover tests |
| 25 | `put_back` does not collect them | caught: both handover tests |
| 26 | `last_writes` keeps the first write | **missed** (S1) |
| 27 | `last_writes` keeps the offset | **missed** (S1) |
| 28 | `last_writes` over cut 2 to U | caught: both handover tests |
| 29 | `equal_said` names six | caught: the every-block test |
| 30 | `equal_said` without the sizes | caught: both handover tests |
| 31 | the list left out of the every-block branch | caught |
| 32 | R3's note reverted | caught: the new R3 test |
| 33 | `uploaded_whole` no longer compared | caught: two tests |
| 34 | `reopen-ps.txt` read under another name (the last review's plant 30) | caught: the new R4 test |
| 35 | the read of `reopen-ps.txt` deleted | caught: the new R4 test |
| 36 | `obs_W_reopen` given an empty text | caught: two tests |

---
_Generated by [Claude Code](https://claude.ai/code)_
