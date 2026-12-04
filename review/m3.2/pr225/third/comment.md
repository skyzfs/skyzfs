## Third look at #225 at 70b16e411e6591688697c46200f6f4a6506e1779

The head has not moved since this look was asked for. I read `git diff 5a8295c..70b16e4` first: one commit, four files under `tests/kernel/`. Then I read the two answered threads, and checked each claim against the code.

**Verdict: nothing blocks.**
- N1 to N4 are fixed, and so is Astra's N1 (the file `remote` held as bytes).
- For Astra's N2, the other name is now read through before the pair.

**Can it merge: not yet, only because two things are still open.**
- **CI was still running** at 10:06 UTC: `ci`'s `lint`, `test` and `unit-arm64`, and `coverage`. The cache rig is green on both 26.04 images, and so is `e2e`.
- **One review thread is unanswered.** Astra posted a new P2 on 70b16e4 at 09:57 (`clone_check.py:534`). I agree with it, as a hardening that does not block (D2).

**One finding I would like fixed, though it does not block (D1).** When the other name does not reach the bucket, `ctl_dremote` reads ERROR. A FAILED of `here_dremote` does too, though it is the daemon's own. So that case can turn a verdict into the rig's error.

### Defects (none blocks)

**D1. A failed read through the other name turns real verdicts into ERROR.**
- **Where:** `clone_check.py:892-895`.
- **Certainty:** sure. I ran a probe on the test's own fixture.

When `other_name_reaches` returns a reason, both lines are put as ERROR and nothing of the pair is judged. Each line needs a different answer:
- **`ctl_dremote` does not use the other name at all.** It is the same command with the course's own endpoint. Its verdict holds whatever the other name does.
- **`here_dremote`'s FAILED does not rest on the premise either.** At the tip the look refuses before any request to the store. So every reason `judge_remote` can give for FAILED is something the daemon did or said:
  - another reason, or the kept sentence;
  - `--manifest-out` written;
  - the directory, record or `remote` changed;
  - the course's bucket changed (read through the course's own endpoint).

  A daemon that went to the store through a name that does not serve the bucket was wrong to go there.
- **Only `here_dremote`'s ok lacks the premise**, since its effect pins can pass for want of a store.

What the probe gave, with the read through the other name refused (`of-dremote-ep.rc` 3):

| the daemon did | the name reaches | the name does not reach |
|---|---|---|
| the control ended 1 | `ctl_dremote` FAILED | both ERROR |
| `dremote` wrote `--manifest-out` | `here_dremote` FAILED | both ERROR |
| `dremote` added the kept sentence | `here_dremote` FAILED | both ERROR |

**Scenario.** A set-up where the other name does not serve the bucket, and a daemon that refuses a finished clone with the right endpoint. Two examples of such a set-up:
- an `https` endpoint whose address fails TLS by IP;
- a `localhost` that a node B cannot reach on `::1`.

The course then ends with exit 2, "the rig's own error, not a verdict", where it should end with exit 1.

**Why it does not block:**
- No run turns green through it: the job is red either way.
- In CI the read reaches the bucket. Both lines read ok on both images at 70b16e4, which `other_name_reaches` allows only when the read matched.

**Fix:**
- Judge both lines as usual.
- Turn only an ok of `here_dremote` into ERROR when `reach` is not empty.
- Leave `ctl_dremote` alone.
- `test_the_other_name_must_reach_the_courses_bucket` (`test_clone_check.py:926`) would then expect `here_dremote` ERROR alone. A case with the name not reaching and a daemon fault should still give FAILED.

**D2. Two matching reads that both find nothing pass** (`clone_check.py:522-536`; Astra's P2 on 70b16e4). I agree; it is low.
- `clone-of` ends 0 and prints `superblock none` and `clone_base none` for a volume that is not there.
- The volume id comes from the name. So an empty bucket behind the other name matches a course bucket that has lost clr-mb's superblock and clone base.
- `judge_remote`'s own premise requires a head and a pin before the run, so the course's bucket would have to keep those and lose only the superblock and the clone base. That is far-fetched.
- Even then no wrong daemon passes. A daemon that places first is refused by the empty bucket in words `REMOTE_WHY` does not match.
- Fix: in `other_name_reaches`, require `read_of(of-dremote-0)` to show a superblock and a clone base.

### Each claim, checked

| claim | at 70b16e4 | how I checked |
|---|---|---|
| N1: `remote` held as bytes | yes | `judge_dremote` reads both copies with `read_bytes` and compares the bytes. `remote_place` decodes a copy. Q6 (a text read) and Q13 (no compare) are caught, and so are the new tests for CRLF and for no last newline. |
| N1: a `remote` the rig cannot read is this line's ERROR | yes | the `RigError` is caught at `clone_check.py:897-903` and `ctl_dremote` is still judged. Q8 (not caught) fails two tests. |
| N2: the other name is read through before the pair | yes | `clone-record.sh:536-537`: node B's `clone-of` with `S3_ENDPOINT=$ep`, after `dremote-0`'s facts and before the run, with its output and status kept. T3 (read after the run), T4 (through the course's endpoint) and T5 (status lost) are caught. In `other_name_reaches`, Q1, Q2 and Q3 (each check off) and Q4 (compared with the facts after the run) are caught. What to do when it fails: D1. |
| N3: manback's `remote` checked before `dother`, a missing one after it is `here_dother` | yes | `clone-record.sh:490-494` and `:520-523`. T1 (the first check dropped) and T2 (the second named manback) are caught. |
| N4: `judge_found`'s status and the manifest's last newline | yes | the new tests catch both of my survivors from the last look: Q11 (`rc` ignored) and Q12 (the last newline ignored). |

`clone-of`'s output is the volume id, the superblock's size and shard, and the clone base's volume and commit. It names no endpoint (`bins/skyzfs-nodeb/src/main.rs`, `clone_of_lines`), so a byte compare of two reads is meaningful. Node B writes nothing to stderr when it succeeds, so `2>&1` on one read and not the other would not matter.

### Plants, tests and shellcheck

- I applied 21 plants one at a time, ran the suite, and restored the file each time. The worktree was clean after.
  - 14 are in `clone_check.py` (Q1 to Q14, with no Q10), run with `test_clone_check.py`.
  - 7 are in `clone-record.sh` (T1 to T7), run with `test_clone_record.sh`.
- 17 are caught. Q5 (ERROR for `here_dremote` alone) fails `test_the_other_name_must_reach_the_courses_bucket`, which pins the behaviour D1 asks to change.
- Three survive, all harmless:
  - Q7: `absent` compared as text, which reads "changed" for "gone", still FAILED.
  - Q9: undecodable bytes replaced. Such a file still fails to parse, and the daemon cannot write one.
  - T7: the read's stderr not kept, which is empty on success.
- Results:
  - `test_clone_check`: 72 tests, OK.
  - `test_cache_check`: OK.
  - `test_clone_record.sh`: 85 checks, ok.
  - `test_cut_record.sh`: 166, ok.
  - `test_cache_record.sh`: 40, ok.
  - shellcheck 0.11.0 over `git ls-files '*.sh'`: exit 0, and with `-x` on the clone and cut files.

### CI at 70b16e4 (read at 10:06 UTC)

**The cache rig** ([run 47310500398](https://github.com/skyzfs/skyzfs/actions/runs/47310500398)) succeeded.
- `cache volume, ubuntu-26.04`: success, 09:59 to 10:04.
- `cache volume, ubuntu-26.04-arm`: success, 09:56 to 10:01.
- The job without a kernel succeeded at 09:56.
- On each image: 179 ok, 8 CAUGHT, 10 INFO, no FAILED or ERROR, and "worst exit 0".
- These read ok, so the read through `localhost` matched the course's: `here_dother`, `here_dremote` and `ctl_dremote`.

**`ci`** ([run 47310500457](https://github.com/skyzfs/skyzfs/actions/runs/47310500457)):
- Succeeded: `changes`; `shellcheck` at 09:55; `chart-lint`; `s3-backends` at 10:05.
- Still running: `lint` (since 10:01), `test` (since 10:01) and `unit-arm64` (since 09:52).

**Other runs:**
- `coverage` ([run 47310500607](https://github.com/skyzfs/skyzfs/actions/runs/47310500607)): running since 10:01.
- `e2e` ([run 47310500404](https://github.com/skyzfs/skyzfs/actions/runs/47310500404)): success at 10:02.

**Cancelled by the author** at 10:00 to 10:02: the pull request's replay, daemon, kernel probe, cut, cut-daemon, node B, publish, restore and agent rigs, and the push run of the cache rig. This is fair, as before: this commit touches only the clone files, which only the cache rig runs.

**At 5a8295c** `ci` and `coverage` ended green, at 10:00 and 09:54.

**So:** it can merge once `ci` and `coverage` are green at 70b16e4 and Astra's thread on `clone_check.py:534` is answered. D1 and D2 are worth one small commit, but neither blocks.

---
_Generated by [Claude Code](https://claude.ai/code)_
