## Next look at #218: d8c01675c19aff61548958a5622137c6715cb6cf

**Verdict: nothing blocks the merge, and it can merge.**

- CI at this head is green on every job that ran: 28 succeeded and none failed. That includes `lint`, `test`, `unit-arm64`, `coverage`, the cache rig on both images and the cut-daemon rig.
- The 28 cancelled jobs are rigs and push runs the author stopped. None of them runs what changed since 1744562 (CI below).

- **No defect.**
- **What changed since 1744562.** One commit, d8c0167, on 4 files: the node B codec test, `cache_check.py` and two test files. I read `git diff 1744562..d8c0167` and formed my view before reading the [answer](https://github.com/skyzfs/skyzfs/pull/218#issuecomment-7399317199).
- **Every survivor of my last look now fails a test:**
  - S1: the ok line never printed, and a token read as a constant;
  - S2: versions 2 and 3 read in either byte order;
  - N4: `=` in place of `setdefault`.
- **The new control `ctl_row_v2` is right.**
  - It reads `CAUGHT` on both images in the cache rig at this head.
  - It fails as it should when the seed's row names a token: FAILED, rc 1.
  - With no token line it is ERROR, rc 2; with no `seed-row.txt` the check is the rig's error.
  - It can be vacuous: a seed row that is absent, unreadable or of version 1 also reads `CAUGHT` (S6). None of these reaches the check while the rest of the run passes.
- **S3's fix does what was asked.** I ran `main()` on a directory where C uploaded nothing, so the row is the seed's. The result is rc 1, `course_uploads` FAILED, and `nodesc_row_v3` ERROR "still the seed's … no row of C's is there to judge". Nothing blames C's writer.
- **S4's deferral is fine, but its reason does not hold** (S5). At `put:1` the row at the kill is serve 1's, of version 3, not the seed's. The kernel shows it on both runs.
- **Three small suggestions and one nit are below.** None blocks.

---

### Findings

**Defects:** none.

#### S5 (suggestion, low). The reason given for deferring S4 is not what the rig does

- **The answer says:** "A kill course's row at the kill can still be the seed's (v2): a kill at the first put, for example. A token pin there needs a per-point expectation like `START_FOUND`'s."
- **What the rig does.** `cache_kill` (`tests/kernel/cache-record.sh:202-204`) waits for serve 1 to upload a cut before it stops serve 1 and starts serve 2 with the kill point. Without that upload, the course records `cache_verdict uploads`. So at `put:1`, serve 2's first put, C has already committed through serve 1. The row at the kill is serve 1's last row, of version 3. `end-row.txt` comes after serve 3's commits as well.
- **On the kernel:**

| run | courses | `kill-row.txt` | `end-row.txt` | `seed-row.txt` |
|---|---|---|---|---|
| 47249057358, ubuntu-26.04 (at 1744562) | cput (`put:1`), cpend, cswap, cadv, ckill | a token in each | a token in each | `none` in each |
| 47253990349, ubuntu-26.04-arm (at d8c0167) | the same | a token in each, e.g. cput `2677cf4c…` | a token in each, e.g. cput `95c93a7d…` | `none` in each |

  That is ten distinct tokens per run.
- **The rule this pull request adds already covers it.** Either row is the seed's only when C committed nothing, and then `course_uploads` is FAILED. That is S3's case, and S3's rule (the row's head is the seed's head → "still the seed's", ERROR) covers it. No per-point table is needed.
- Deferring the pin to the next cache package is the author's and the lead's call. I would only correct the reason, so that the next package does not build a table it does not need.
- **Certainty:** certain (the script and both artifacts).

#### S6 (suggestion, low). `ctl_row_v2` says CAUGHT for any seed row without a token, including no row

- **Where:** `tests/kernel/cache_check.py:534-541`.
- **What it checks.** The control looks only at `row_token`. Node B prints `row_token none` for `row none`, for `row unreadable …` and for version 1, as well as for version 2.
- **Run through `main()` on a cnodesc directory with this head's code:**

| `seed-row.txt` | rc | `ctl_row_v2` |
|---|---|---|
| version 2 | 0 | CAUGHT |
| version 3 (a token) | 1 | FAILED |
| `row none` | 0 | CAUGHT |
| `row unreadable …` | 0 | CAUGHT |
| version 1 (`row_commit none`) | 0 | CAUGHT |
| no `row_token` line | 2 | ERROR |
| no file | 2 | `rig_error` ERROR |

- **Why it does not matter today.**
  - A seed with no row has no head, so `skyzfsd create --cache-of-head` fails first and the course ends as the rig's error.
  - With an unreadable row, C uploads nothing, so `course_uploads` FAILED.
  - A complete volume that wrote version 1 fails the cut rig's own check ("not a row of version 2 naming its commit", `cut_daemon_check.py:1878`).
- **What I suggest.** CAUGHT only where the seed's row names a cut and a commit: a `row` line with a numeric number, and a `row_commit` of 64 hex digits. Anything else is ERROR. That makes the control say what its text says, "an ordinary volume's upload".
- **Certainty:** certain (run).

#### S7 (suggestion, low). S3's rule is tested in `judge_nodesc` but not from the files

- **Where:**
  - `cache_check.py:659`, `c_row_head=read_head(row)`;
  - `:524`, the rule;
  - `test_cache_check.py:548` (`NoDescentMain`), which has no case where `nodesc-row.txt` holds the seed's head.
- **Plant.** `c_row_head=None` (head never read from the file) passes all 53 tests. Under it, a C that uploaded nothing is again blamed with FAILED "names no token", and the S3 fix is gone.
- **What I suggest.** One `NoDescentMain` case with `nodesc-row.txt` equal to `seed-row.txt` and `uploads` in `verdicts.tsv`, expecting rc 1, `course_uploads` FAILED and `nodesc_row_v3` ERROR.
- **A smaller point, unreachable today.** The ERROR's premise is "course_uploads says so", but the rule does not check that it does. Head being the seed's with no `uploads` verdict means the status counted an upload whose commit is not head: the daemon's fault. It ends rc 2, the rig's error.
  - I ran it: rc 2.
  - The uploader counts `uploaded` only after `remote.commit` returns Ok (`driver.rs:1002`), so it cannot happen today.
  - FAILED there would be exact.
- **Certainty:** certain about the plant and the rc; the second point is theoretical.

#### Nit

- **N5.** `bins/skyzfs-nodeb/src/main.rs:122` is 83 characters long after the change to "any of the three versions". The lines around it are 72. The paragraph at `:76` was reflowed; this one was not.

---

### My earlier points, checked again

| point | at d8c0167 | plants (each alone, restored, bytecode caches cleared) |
|---|---|---|
| S1: the ok line never printed | done: `test_the_ok_line_names_the_rows_own_token`, and `test_as_it_should_go` now pins the set of lines that are not ok | caught: 2 tests |
| S1: a token read as a constant (32 zeros) | done: `NoDescentMain` runs `main()` on a cnodesc directory | caught: `test_a_row_of_version_2`, `test_as_it_should_go` |
| S1: the token read from `row-after.txt` | | caught: the same two |
| S1: a `row_token none` line skipped (FAILED → ERROR) | | caught: 3 tests |
| S1: `row_token()` returns a constant | | caught: 3 tests |
| S2: version 3 read in either byte order | done: every u16 at the lengths 0–3, 33–35, 65–67, 81–83 and 120; the listed versions, now with 0x0200 and 0x0300, at 0–120 | caught: `the_row_codec_is_the_uploaders` |
| S2: version 2 in either byte order | | caught: the same |
| S2: version 1 in either byte order | | caught: the same |
| S2: version 3 also read under 0x7f03, or under 0x1234, at 82 | | caught: the same |
| earlier codec plants: token at 65..81, version 3 at 83 and at 100, version 4 at 82, high byte ignored, version 1 at 50, token before commit | | each caught as before |
| S3: the seed's row blamed on C | done: ERROR "still the seed's" | rule removed: caught; ERROR → FAILED: caught; head not read from the file: **passes** (S7) |
| S4 | deferred | see S5 |
| N1 | left as it was, rightly | — |
| N2 | done: "no row_token line" and "not 32 hex digits or none" are separate texts | — |
| N3 | done, except one line (N5) | — |
| N4 | done: `test_two_commits_are_named_whatever_fetch_comes_after` (aa, bb, aa and aa, aa, bb) | `=` for `setdefault`: caught |

**The new control's own plants:**

| plant | result |
|---|---|
| always CAUGHT | caught: `test_control_the_seeds_row_reads_no_token`, `test_the_seeds_row_with_a_token` |
| a token read as CAUGHT | caught: the same two |
| a missing line read as CAUGHT | caught: `test_control_the_seeds_row_reads_no_token` |
| the line not printed | caught: 3 tests |
| the control reads `row-after.txt` (node B's own row) in place of `seed-row.txt` | caught: `test_as_it_should_go`, `test_the_seeds_row_with_a_token` |

- **Is the control independent of the pin?** It shares the reader (`row_token()`) and the 32-digit pattern with the pin, not the pin's branches. It shows, on node B's real output from a row the daemon wrote, that version 2 reads as `none` through the reader the pin uses. The pin's own branches are held by the unit tests.
- **"Refuse an unlisted line."** The cache rig still has no `EXPECTED` table, and neither the check nor `cut_summary.py` refuses a line it does not know. The tests now cover it instead:
  - `NoDescent.test_as_it_should_go` pins the lines that are not ok to exactly `{'ctl_row_v2': 'CAUGHT'}`;
  - `NoDescentMain` asserts both lines by name.

  As before, a kernel run that lost a line would still exit 0. I do not ask for more here.

---

### CI at d8c0167, job by job

- **Merge commit.** Every job built cb9d0bb, this head merged into 40c399b, the current `zfs-topology` with #210 and #217 in it. At 1744562 the base was ea25fd3.
- **Where the figures come from.** I read the rig figures in the job logs and the artifacts.

**Cache rig, run 47253990349, finished:**

| image | cput, cpend, cswap, cadv | ckill | cnodesc | `nodesc_row_v3` | `ctl_row_v2` | worst exit |
|---|---|---|---|---|---|---|
| ubuntu-26.04 | 16 ok, 1 INFO, 1 CAUGHT each | 14 ok, 3 INFO, 1 CAUGHT | 6 ok, 1 INFO, 1 CAUGHT | ok, token `b7d405f3ce26e17cc4e495b14307dc52` | CAUGHT | 0 |
| ubuntu-26.04-arm | the same | the same | the same | ok, token `d90c8b5977eccdf59508fe968dab10da` | CAUGHT | 0 |

- **The CAUGHT lines.** In the first five courses the CAUGHT is `ctl_whole_base`; in cnodesc it is the new `ctl_row_v2`. No line is FAILED, ERROR or missing.
- **On arm the pin judged C's own row.** In the artifact, `nodesc-row.txt` names head `9e33ca1d…` (generation 7), and the seed's row names `b098a4d6…` (generation 4).
- **The rows the kill courses leave.** They are the source of S5:
  - in each kill course, `kill-row.txt` and `end-row.txt` carry a token, and all ten tokens differ;
  - in each of the six courses, `seed-row.txt` reads `row_token none`.

**Cut-daemon rig, run 47253990174.** Green on all three jobs, worst exit 0, with no FAIL, ERROR or DIFFERS:

| job | courses | PASS | CAUGHT | SAME | INFO |
|---|---|---|---|---|---|
| ubuntu-26.04 | 15 | 160 | 142 | 68 | 108 |
| ubuntu-26.04-arm | 15 | 160 | 143 | 67 | not counted |
| ubuntu-26.04-upload | 8 | 79 | 72 | 40 | 40 |

**`ci`, run 47253990457:**
- `lint` is green. Among what it ran:
  - `test_cache_check` 53;
  - `test_cut_daemon_main` 44;
  - `test_cut_daemon_check` 104;
  - `test_cut_watch` 17;
  - `test_nodeb_check` 46;
  - `test_cache_record.sh` and `test_cut_record.sh`.
- `test` and `unit-arm64` are green, and both ran `the_row_codec_is_the_uploaders` (ok).
- `shellcheck`, `s3-backends` and `chart-lint` are green.

**The other runs:**
- **`coverage`, run 47253990265:** green.
- **`e2e-tier-a`:** green.
- **The kernel-against-flag job:** green.
- **Codex** had posted nothing on #218 when I read it, before writing this.

**What the author cancelled at this head, and why that holds:**
- **Cancelled:**
  - the publish, restore, agent, daemon, replay and cut (reference) rigs;
  - the node B rig;
  - the kernel probe;
  - the push runs.
- **Why it holds:**
  - Since 1744562, node B changed only in a test and in doc lines, and `test` and `unit-arm64` ran that test.
  - The Python changes are `cache_check.py` and two test files. The rigs that judge with them, the cache rig and the cut-daemon rig, ran green on the new merge.
  - At 1744562, the node B rig was green on both images, and the other cancellations were as my first look agreed.

---

### Run locally at d8c0167

- **Rust**, stable 1.100.1, unchanged by `rustup update stable`:
  - `cargo fmt --all -- --check`: clean;
  - `cargo clippy -p skyzfs-nodeb --all-targets -- -D warnings`: clean;
  - `cargo test -p skyzfs-nodeb`: 39 passed in 0.16 s, the codec test with the u16 sweep among them.
- **Python**, with bytecode caches cleared before and after:
  - `test_cache_check` 53 OK;
  - `test_cut_daemon_check` 104 OK;
  - `test_cut_daemon_main` 44 OK;
  - `test_cut_watch` 17 OK;
  - `test_agent_bound_check` 85 OK;
  - `test_publish_check` 48 OK;
  - `test_publish_check_main` 73 OK;
  - `test_nodeb_check` 46 OK.
- **Shell:** `test_cache_record.sh`, `test_cut_record.sh` and `test_bound_record.sh`: all passed.

---
_Generated by [Claude Code](https://claude.ai/code)_
