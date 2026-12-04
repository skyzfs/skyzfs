## Review of #218 at 174456226e7e1399e7bd4786f7f399c00a1863b5

**Verdict: nothing blocks the merge.** I found no defect. There are four suggestions (S1 to S4) and four nits, and none of them blocks.

- **Node B's half of the 82-byte cross-test is right, and it is what catches node B's codec drifting from the uploader's at version 3.** Every plant I made in `decode_row` and `encode_row` fails `the_row_codec_is_the_uploaders`. Four of them fail that test and no other: version 3 read at 100 bytes, version 1 read at 50, version 3 with its high byte ignored, version 1 in either byte order. One kind of plant survives: a version accepted in both byte orders, for 2 or 3 (S2). #217's list has the same gap.
- **The row the new pin reads is the daemon's own whenever the check runs with no `course_uploads` verdict.** Nothing writes the row between C's head swap and node B's read. When C uploaded nothing, the row is the seed's (version 2), and the pin then says FAILED with a text that names the wrong row; `course_uploads` FAILED is in the same results (S3).
- **The pin's verdicts are classed right:** `row_token none` is FAILED (exit 1); no token line, or a malformed one, is ERROR (exit 2). An absent or unreadable row never reaches the pin: the course stops at `rowcut` as the rig's error, as it did before this pull request.
- **The pin's presence and its file reading are not tested** (S1). A plant that never prints the ok line, and one that reads a constant token, each pass all 45 tests. The cache rig has no `EXPECTED` table or list of required lines either, so a kernel run without the line would still end 0. The description lists `nodesc_facts` as not done; the missing ok line is not listed.
- **#216's items are done.** Each plant of S1, S2 and N1 fails the new or changed tests. One plant survives (N4): it changes the wording only, after three fetches of one cut.
- **CI:** the cache rig ran all six courses on `ubuntu-26.04` and `ubuntu-26.04-arm`, and `nodesc_row_v3` reads ok with a token on both. The cut-daemon rig and the node B rig are green. When I read the runs, `ci`'s `test` and `unit-arm64` and `coverage` had not finished; read them before the merge.

**How I formed this view.**
- Base `zfs-topology`. The merge base is ea25fd3; `zfs-topology` is at 1c3ff2e now, a notes commit only.
- Head: four commits on the merge base: 9b03d01, the merge 3e8b5e0, 994f72c and 1744562. The diff has 10 files.
- I read the diff and formed my view of it before I read the description. Then:
  - I read #217's test at 00d8cf5 for the version and length sets;
  - I ran the suites and the plants;
  - I ran `cache_check.main()` on cnodesc directories I built;
  - I read the CI job logs.

---

### Findings

**Defects:** none.

#### S1 (suggestion, low to medium). Nothing tests that the pin is printed, or that it reads the row from the course's file

- **Where:**
  - `tests/kernel/cache_check.py:616-620` (`nodesc_facts` reads `row_token` from `nodesc-row.txt`);
  - `:517-525` (the pin);
  - `tests/kernel/test_cache_check.py:474-476` and `:493-498`.
- **What the tests cover.** `test_c_row_must_be_of_version_3` gives `judge_nodesc` a token of `none`, `missing` and 30 hex digits. It never asserts the ok case. `test_as_it_should_go` asserts only that no line is other than ok, so a line that is not there passes it.
- **Plants that pass all 45 tests:**

| plant | what a kernel run would then show |
|---|---|
| the ok branch appends nothing | no `nodesc_row_v3` line at all, exit 0 |
| `nodesc_facts` ignores the file and sets the token to 32 zeros | `nodesc_row_v3 ok … token 000000000000` on any row |
| `nodesc_facts` reads `row-after.txt` (node B's own row of version 2) | FAILED on a correct daemon |
| `nodesc_facts` skips a `row_token none` line | ERROR (exit 2) in place of FAILED (exit 1) on a daemon that writes version 2 |

- **No list of lines catches the first plant.** The cache rig has no `EXPECTED` table (`cut_daemon_check.py` and `publish_check.py` have one for their controls). `cut_summary.py` prints whatever lines are written. Neither the check nor the summary refuses a missing line or an unknown one.
- **The description says** `nodesc_facts` "is tested only through the kernel run". That is right, but the first plant is in `judge_nodesc`, which is unit-tested.
- **What I suggest:**
  - In `test_c_row_must_be_of_version_3`, assert `self.nf()['nodesc_row_v3'] == 'ok'`. That closes the first plant.
  - A `Main`-style test that runs `main()` on a cnodesc directory. I ran one (scenarios under (b) below). It needs about a dozen fixture files and closes the other three plants.
  - A cheaper control, which also runs on each kernel run: apply the same reader to `c/seed-row.txt`. That is the complete seed's row, already recorded in each course, of version 2. It must read `none`: CAUGHT, else FAILED. It would show, on node B's real output, that the pin tells version 2 from version 3. The second and fourth plants would fail it.
- **Certainty:** certain (plants run).

#### S2 (suggestion, low). The refusal loop's versions are hand-listed and miss the byte-swapped 2 and 3

- **Where:** `bins/skyzfs-nodeb/src/main.rs:1506-1509`. #217's `VERSIONS` (`crates/skyzfs-upload/tests/row_codec.rs` at 00d8cf5) has the same gap.
- **What the lists hold:**
  - Both lists have 0x0100, version 1 with its bytes swapped.
  - Neither has 0x0200 or 0x0300, versions 2 and 3 with their bytes swapped.
- **Plants that pass all 39 tests:**
  - `(ROW_LEN_V3, Some([3, 0] | [0, 3]))`: version 3 read in either byte order;
  - the same for version 2.
  
  The same plant for version 1 is caught, by 0x0100.
- **The fix is cheap.** I replaced the list by `0..=u16::MAX` and kept the lengths 0 to 120 and both fillers.
  - The test then took 1.44 s here and passed.
  - With the plant for version 3 added, it failed at "version 768, 82 bytes".
  
  A generated set also ends the question of which hand-picked versions each side lists.
- **Certainty:** certain (plants run). No codec does this today: both read the version as `u16::from_le_bytes` or match `[3, 0]`.

#### S3 (suggestion, low). When C uploaded nothing, the pin names the seed's row as C's

- **Where:**
  - `tests/kernel/cache-record.sh:286-287`: no upload in 300 s is a `cache_verdict uploads`, and the course goes on;
  - `:296`: node B's read;
  - `tests/kernel/cache_check.py:521-522`: the FAILED text.
- **Why this is the only case.** The status counts `uploaded` only after the commit lands (`driver.rs:1002`, after `remote.commit` returns Ok). That commit writes head and the row in one transaction. The seed's serve is stopped, and the watcher with it, before C is created. Node B's `move-head` does not write the row, and its `set-row` comes after the read. So once `uploaded` is at least 1, the row node B reads is C's. If C uploaded nothing, it is the seed's.
- **The failing scenario.** I ran `main()` on a cnodesc directory whose `nodesc-row.txt` is the seed's row: same head as `seed-row.txt`, `row_token none`.
  - The result is rc 1 and `nodesc_row_v3 FAILED C's row before node B's commit names no token: not of version 3`.
  - In the rig, `course_uploads` FAILED comes with it, so the verdict is right. The text, though, points at the version-3 writer, which never ran.
- **What I suggest.** When the row's head line equals `seed_head` (already in the facts), say "the seed's row: C committed nothing before node B's read (see course_uploads)" and keep it FAILED.
- **Pre-existing, for the record.** A row from C that is absent or unreadable ends the course at `rowcut` as the rig's error (`cache-record.sh:298`). That is exit 2, or 1 if a verdict was already recorded, and the pin never sees it. Since node B and the uploader read the same bytes, such a row would be the daemon's. A `cache_verdict` before that `rig_error` would make it exit 1. This pull request does not change that path.
- **Certainty:** certain about the text (run); the scenario needs a daemon that uploads nothing.

#### S4 (suggestion, low). Only cnodesc judges the token; the five kill courses only record it

- The lead's note on run 47226240994 (1c3ff2e) says the five kill courses' `end-row.txt` carry a token "only as a recording".
- In those courses `end-row.txt` is serve 3's row after its last commit: C's, of version 3.
- The same pin on `end-row.txt` in `judge_course` would judge it in all six courses.
- **Certainty:** an observation, not a fault.

#### Nits

- **N1. An all-zero token passes** (`cache_check.py:518`, run through `main()`: ok, `token 000000000000`). That is right by the row's definition: #217's doc calls all zeros a token, and the daemon draws 16 random bytes (`driver.rs:1052`). The pin's ok therefore shows a row of version 3 with a token. It does not show that the token is fresh or is the pending record's: a daemon that wrote a constant token would pass it. This is worth a word in the docstring.
- **N2. The ERROR text** says "node B's row says no token line ('0f0f…')" also when the line is there but malformed (30 digits, upper case). Something like "no token line, or not 32 hex digits" would be exact.
- **N3. #214's N-2 is not quite done:**
  - The module doc at `main.rs:121` still says `STATE:NUMBER:GROUP` "holds for a row of either version". The description says `--expect-row`'s doc was changed, but that is `RowSpec::Cut`'s doc at `:497`.
  - The reflowed line `main.rs:76` is 102 characters long; the lines around it are 72.
- **N4. #216's S1: the reason is right, but three fetches are not tested.** `daemons_fetches` (`cut_daemon_check.py:1791-1794`) assigns "at head under two commits" and only `setdefault`s "its row rewritten", so the more serious reason wins. That is right. Writing the second reason with `=` instead also passes all 43 tests: then fetches under heads H1, H2, H1 would read as "its row rewritten". The docstring (`:1750-1755`) also names only the token as the cause of a re-fetch under the same head; since N1, a commit alone is pinned too.

---

### The questions asked

#### (a) Node B's cross-test against #217's

**The two sets of inputs:**

| | node B (this pull request) | uploader (#217 at 00d8cf5) |
|---|---|---|
| versions | 0, 1, 2, 3, 4, 5, 0x0100, 0x0101, 0x0102, 0x0103, 0x0201, 0x0202, 0x0301, 0x0302, 0xffff (15) | 0, 1, 2, 3, 4, 0x0100, 0x0101, 0x0102, 0x0103, 0x0201, 0x0302, 0xffff (12) |
| lengths | 0 to 120 | 0 to 100 |
| fillers | `k*37+11`, all 0xff | the same two |
| how the versions are chosen | by hand | by hand |
| what is read | (1, 34), (2, 66), (3, 82), written out by hand in a `matches!` | the same, in `expected()` |
| why a row is refused | not pinned: node B prints `row unreadable HEX` for both reasons | pinned: `Length` or `Version` |
| round trip | 4 cuts × 3 commits × 3 tokens, both ways through the other's codec | 5 cuts (one with every byte distinct) × 3 commits × 3 tokens, against bytes laid out by hand |

- **Node B's set contains #217's.** It adds 5, 0x0202 and 0x0301, and the lengths 101 to 120. Neither set has 0x0200 or 0x0300 (S2).
- **#217's named cases are all in node B's loop.** Those cases are: version 3 cut to 66 and 34 bytes, version 2 with a token (82), version 1 with a commit and a token (82, and cut to 66). Node B decides on the length and the first two bytes alone, and every pair of a listed version and a length up to 120 is in its loop.
- **Independence.**
  - The new cross-test takes its version-3 bytes from the uploader's `row::encode_with`, not by hand. It holds the two codecs to each other.
  - Node B's own per-version tests (`a_row_of_version_{1,2,3}_…`, from #214) build their bytes by hand (`cut_bytes`, `v3_bytes`).
  - #217 holds the uploader to bytes laid out by hand.
  - With both merged, a shared mistake in the layout would have to pass hand-written bytes on each side. Node B's `cut_bytes` uses a state of one repeated byte, but number 7, group 4242 and a token of 16 different bytes still catch every offset shift I tried.

**Plants in node B's codec:** each applied alone, then restored; 39 tests in all.

| # | plant | failing tests |
|---|---|---|
| A1 | token read at 65..81 | the cross-test and 3 others |
| A2 | version 3 read only as `[0, 3]` (big-endian) | the cross-test and 3 others |
| A3 | version 3 read in either byte order | **none** (S2) |
| A4 | version 3 read at 83 bytes too | the cross-test, `a_row_of_version_3_names_its_commit_and_token` |
| A5 | version 3 read at 66 bytes as version 2 | the same two |
| A6 | version 4 read at 82 | the cross-test, `a_row_of_version_4_is_refused` |
| A7 | version 3 read at any length from 82 (trailing bytes) | the cross-test, the version-3 test |
| A7b | version 3 read at 100 bytes too | **the cross-test alone** |
| A8 | version 1 read at 82 with a commit and token | the cross-test, the version-1 test |
| A8b | version 1 read at 50 bytes (34 + a token) | **the cross-test alone** |
| A9 | number read big-endian | the cross-test and 6 others |
| A10 | version 3's high byte ignored (`[3, _]`) | **the cross-test alone** |
| A11 | `encode_row` tags a row with a token as version 2 | the cross-test and 3 others |
| A12 | `encode_row` drops the token | the cross-test and 3 others |
| A13 | version 2 read in either byte order | **none** (S2) |
| A14 | version 1 read in either byte order | **the cross-test alone** (0x0100) |
| A15 | `row_line` prints a zero token for a row of version 2 (a version-2 row presented as version 3 to the rig) | `a_row_of_version_2_names_its_commit` |
| A16 | `encode_row` writes the token before the commit | the cross-test and 3 others |
| A17 | token read at 50..66 | the cross-test and 3 others |

A4 and A16 are the description's two plants, and both are confirmed. Before this pull request, the loop stopped at 80 bytes and its list had no 0x0100, 0x0103, 0x0301 or 0x0302. So A7b, A8b, A10 and A14 would have passed then.

#### (b) Is `nodesc-row.txt` always the daemon's row?

**Who writes the row before node B reads it.**
1. The seed is a complete volume, so its swaps write version 2 (`row_token none`). `cache_seed` stops its serve and the watcher and detaches it.
2. C is created on the remote volume `cut-cnodesc`. That name is used by this course alone, and the bucket is new on each run (`skyzfs-cache-<run>-<attempt>`).
3. The course waits for `uploaded` ≥ 1. That counter moves only after a commit has landed, with the row in the same transaction. The course then stops the writer, syncs the pool and drains to idle.
4. Node B reads the row and moves head under `--expect-row`. Up to five times, the read is redone if the row moved, and the file kept is the last read, the one the guard held.
5. `move-head` without `--row` does not write the row. `set-row` comes after the read.

So node B cannot read a row it wrote, a row from another course, or a row from an earlier run. It reads the seed's row only when C uploaded nothing (S3).

**What the pin says in each case.** I ran `cache_check.main()` on a cnodesc directory I built, changing only `nodesc-row.txt`:

| `nodesc-row.txt` | rc | line |
|---|---|---|
| C's row, version 3, token `0f…` | 0 | `nodesc_row_v3 ok … of version 3, token 0f0f0f0f0f0f` |
| C's row, version 2 (`row_token none`) | 1 | FAILED, "names no token: not of version 3" |
| the seed's row (C uploaded nothing) | 1 | FAILED, same text (S3); in the rig `course_uploads` FAILED too |
| a token of 32 zeros | 0 | ok, `token 000000000000` (N1) |
| no `row_token` line (a node B from before #214) | 2 | ERROR |
| a token of 30 digits, or in upper case | 2 | ERROR (N2) |
| no `nodesc-row.txt` | 2 | `rig_error` ERROR |
| `row none` or `row unreadable` | — | never reaches the check: `rowcut` finds no cut, and `rig_error` ends the course, exit 2 (or 1 with a verdict) |

- **The pin has no NA.**
- **The exit is right.** `Report.rc` is 1 when any line is FAILED, otherwise 2 when any is ERROR. So a version-2 row from C is a verdict, and a node B that prints no token line is the rig's error.
- **"A token equal to another row's token" cannot be seen.** The pin reads one row.
- **Other plants.**
  - The judge always ok: caught.
  - `none` → ERROR: caught.
  - `none` → ok: caught.
  - The pattern loosened to 16 digits or more: caught.
  - The ones that pass are in S1.
- **What it rests on.** The pin learns the version only from node B. Node B prints a token only for 82 bytes that start `[3, 0]`, and A15 shows that node B's tests catch a token printed for version 2.

#### (c) #216's items (9b03d01)

| plant | result |
|---|---|
| S1: the old text "cuts [n] were at head under two commits" | caught: `test_a_cut_under_two_commits`, `test_a_row_rewritten_under_the_same_head` |
| S1: always "two commits" | caught: `test_a_row_rewritten_under_the_same_head`, `test_a_row_of_version_1_over_the_daemons_cut` |
| S1: always "row rewritten" | caught: `test_a_cut_under_two_commits`, `test_the_daemons_fetches` |
| S1: `=` in place of `setdefault` | **passes** (N4) |
| S2: `int(c1['txg']) < g1` (only below) | caught: `test_c1_above_the_group_the_sync_left_open_is_the_rigs_error` |
| S2: `g1 + 1` let through | caught: the same test |
| N1: the commit left out of the watcher's "fetched before" comparison | caught: `test_a_commit_alone_that_moved_after_a_fetch_fetches_again` |

- **N2** reads "open before the sync" in the premise text and the header, and the docstring is re-wrapped.
- **N3 and N4** were answered on #216. This description gives the clippy gate with `--all-targets`.

---

### CI at 1744562, read job by job (from the job logs; the summaries are not served by the API)

Every rig job built the merge 325b089: this head merged into ea25fd3. The cache rig built `skyzfsd` from that checkout (no `daemon_ref`), so it is #212's daemon, which writes version 3.

**Cache rig, run 47249057358:**

| image | cput, cpend, cswap, cadv | ckill | cnodesc | `nodesc_row_v3` | worst exit |
|---|---|---|---|---|---|
| ubuntu-26.04 | 16 ok, 1 INFO, CAUGHT 1 each | 14 ok, 3 INFO, CAUGHT 1 | 6 ok, 1 INFO | ok, token `f892e68cb9b9` | 0 |
| ubuntu-26.04-arm | the same | the same | the same | ok, token `243efc9bb70e` | 0 |

- **Each CAUGHT is the control `ctl_whole_base`.** No line is FAILED, ERROR or missing.
- **The pin's row on 26.04 is the daemon's.** I read `cnodesc/c/` in the artifact:
  - `nodesc-row.txt` names head `58113bc9…` (generation 11), the seed's head being `cf4b3019…` (generation 7);
  - its row's state is `d43b9d5e…`, the seed's `3225728b…`;
  - `row_commit` is head, and `row_token` is `f892e68cb9b996a672978bae8e964193`;
  - `nodesc-before.txt` says `uploaded 4`, `upload_state idle`, `cuts_held 0`.
- **The data S1's control and S4's pin would read is there.**
  - In all six courses, `seed-row.txt` says `row_token none`.
  - In the five kill courses, `kill-row.txt` and `end-row.txt` each carry a token, and all ten differ.

**The other runs:**
- **Cut-daemon rig, run 47249057242:**
  - `ubuntu-26.04` recorded all 15 courses, worst exit 0, with no FAIL, ERROR or DIFFERS (PASS 160, CAUGHT 141, SAME 69, INFO 108).
  - `ubuntu-26.04-upload`, the job that runs the watcher and the changed `daemons_fetches`, passed all eight upload courses (life, umoved, urow, ukill, ulease, ulost, uv1, uv1moved). Every `upload_*` line PASSed, worst exit 0, with no FAIL, ERROR or DIFFERS.
  - `ubuntu-26.04-arm` is green.
- **Node B rig:** both images green.
- **`ci`:**
  - `lint` is green: fmt; clippy `--workspace --all-targets` and with each feature; doc; `test_cache_check` 45, `test_cut_daemon_main` 43, `test_cut_watch` 17, `test_agent_bound_check` 85, `test_cut_daemon_check` 104; `test_cache_record.sh`, `test_cut_record.sh` and `test_bound_record.sh`.
  - `shellcheck`, `s3-backends` and `chart-lint` are green.
  - **`test` has finished green** (it is the job that runs the new node B tests in CI). **`unit-arm64` and `coverage` were still running when I posted this**: say "ready to merge" only once both are green.
- **`e2e-tier-a`:** green.

**What was cancelled, and why that is right.** The author's comment lists it: the push runs, and on the pull request the agent, daemon, replay, cut (reference), publish and restore rigs and the kernel probe. I agree that none of them runs what changed:
- `daemons_fetches` and `upload_lines` are used by `cut_daemon_check` alone. The publish and agent checks import only `parse_log`, `read_row`, `read_marks` and `records_of`.
- `agent_bound_check.py` changes only in a premise's ERROR text, and its suite runs in `ci`'s `lint`.
- `bound-record.sh` changes only in comments.
- I also ran `test_publish_check` and `test_publish_check_main` locally, since their logic job was cancelled: both OK.

**Codex** had posted nothing on #218 when I read it.

---

### Run locally at 1744562

- **Rust**, stable 1.100.1 after `rustup update stable`:
  - `cargo fmt --all -- --check`: clean;
  - `cargo clippy -p skyzfs-nodeb --all-targets -- -D warnings`: clean;
  - `cargo test -p skyzfs-nodeb`: 39 passed.
- **Python**, with bytecode caches cleared before and after each run and each plant:
  - `test_cache_check` 45 OK;
  - `test_cut_daemon_check` 104 OK;
  - `test_cut_daemon_main` 43 OK;
  - `test_cut_watch` 17 OK;
  - `test_agent_bound_check` 85 OK;
  - `test_publish_check` 48 OK;
  - `test_publish_check_main` 73 OK;
  - `test_nodeb_check` 46 OK.
- **Shell:**
  - `test_cache_record.sh`, `test_cut_record.sh` and `test_bound_record.sh`: all passed.
  - shellcheck 0.9 on `bound-record.sh`, `cache-record.sh` and `test_cache_record.sh`: clean.

---
_Generated by [Claude Code](https://claude.ai/code)_
