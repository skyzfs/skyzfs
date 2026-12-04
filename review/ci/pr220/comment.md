## Look at #220: 557f2afe186a148b3024346e12e34f2cef3ddbea

**Verdict: nothing in this pull request blocks the merge, but CI is not green at this head, so it cannot merge yet.**

- **The cache rig's ubuntu-26.04 job failed** ([run 47264183262](https://github.com/skyzfs/skyzfs/actions/runs/47264183262)) with exit 2, the rig's own error.
  - It failed in `clkill`, one of the clone courses #219 brought in. This pull request does not touch them.
  - The error: `zpool export skzcut failed (status 1)`, "cannot export 'skzcut': pool is busy". It came in `clone_read` of the `again` clone, after a read-only import that read ct's 12 files.
  - Every course this pull request judges passed on that image, and the new lines read ok there (CI, below). The arm64 job passed with worst exit 0.
  - The job needs a rerun. Attempt 2 of the run was in progress when I wrote this. Once it is green, this pull request can merge as it stands. I would also report the busy export to the testing session as a flake of #219's course (see CI).
- **Everything else that ran at this head is green:** `lint`, `test`, `unit-arm64`, `coverage`, `e2e-tier-a` and node B's rig on both images. The cancellations listed in the [author's comment](https://github.com/skyzfs/skyzfs/pull/220#issuecomment-7400869798) hold (CI, below).
- **S4/S5, S6, S7 and N5 are done**, and each fails a test when broken. I tried the six plants in the description and sixteen of my own.
- **The "still the seed's" branch is right at the kill and at the end**, at all five points. It is neither too strict nor too lenient (below).
- **One suggestion and two nits.** None blocks.

---

### Findings

**Defects:** none.

#### S1 (suggestion, low). The row at the kill is serve 1's only at put:1 and pending:1

- **Where:**
  - `tests/kernel/cache_check.py:90-92`: "the row at the kill (kill-row.txt, serve 1's last row: the course waits for serve 1's upload before the kill)";
  - the description: "The course waits for serve 1's upload before it kills, so this is serve 1's row."
- **What the rig does:**
  - **put:1 and pending:1.** No commit of serve 2's has landed, so the row is serve 1's last. `head_at_kill` holds head to serve 2's base.
  - **swap:1.** The hook fires once serve 2's first commit has landed: `swap:N` counts commits over the serve (`bins/skyzfsd/src/kill.rs:9-11`, `bins/skyzfsd/src/cli.rs:789-798`). So the row at the kill is serve 2's first.
  - **advance:1.** The same: `head_at_kill` requires head's parent to be serve 2's base.
  - **ckill.** The rig kills serve 2 once its status counts an upload (`cache-record.sh:219-220`), so the row is one of serve 2's.
- **On the kernel at this head:**

  | course | head at the kill | its parent | serve 2's base |
  |---|---|---|---|
  | cswap, 26.04 | `f8268f134c12` | `f3731830de60` | `f3731830de60` |
  | cadv, 26.04 | `dcb9443541de` | `5a0abd3131b0` | `5a0abd3131b0` |
  | ckill, 26.04 | `ff6c96d8b73c` | — | `81ffb1c5fe5e` |
  | cswap, 26.04-arm | `e2fcd6970b4f` | `13323da6e275` | `13323da6e275` |
  | cadv, 26.04-arm | `655874be29e3` | `654813734f3e` | `654813734f3e` |
  | ckill, 26.04-arm | `1807f36d11c8` | — | `e42f6ac8bd69` |

- **Why it matters.** The two lines pin more than the text says: rows from the head swaps of serves 1, 2 and 3. A reader who trusts the text would think serve 2's swap is unpinned, and might add a line for it.
- **What I suggest:** "serve 1's last row at put:1 and pending:1, serve 2's first at swap:1 and advance:1, one of serve 2's in ckill", in the docstring.
- **Certainty:** certain (the hook's definition, `head_at_kill`, both jobs' lines).

#### Nits

- **N1.** `cache_check.py:750` is 122 characters long. Before this pull request the file's longest line was 120. No linter in CI checks this.
- **N2.** `uploads_said` (`cache_check.py:700`) is any `uploads` pin. In ckill that pin can be serve 2's ("serve 2 of the cache volume uploaded no cut", `cache-record.sh:222`) while serve 1 did upload.
  - Then a row at the kill that is still the seed's would read ERROR "C committed nothing, course_uploads says so", though serve 1 counted an upload: the case the FAILED branch is for.
  - It is unreachable unless the daemon is wrong (next section), and the run ends with rc 1 either way, from `course_uploads` FAILED. I ask for no change.
  - Two plants survive here, for the same reason: `uploads_said` from any pin, and from any pin that starts with `upload`. Any pin is a FAILED line, so rc does not move.

---

### The "still the seed's" branch at each point

**What the row at each point can be**, with no `uploads` verdict:

| point | the row at the kill (`kill-row.txt`) | the row at the end (`end-row.txt`) | can either be the seed's? |
|---|---|---|---|
| put:1 | serve 1's last | serve 3's last | no |
| pending:1 | serve 1's last | serve 3's last | no |
| swap:1 | serve 2's first | serve 3's last | no |
| advance:1 | serve 2's first | serve 3's last | no |
| kill (ckill) | one of serve 2's | serve 3's last | no |

**Why it cannot be the seed's:**
- **The course waits for C's upload.** `cache_kill` (`cache-record.sh:203-204`) waits for serve 1's status to count an upload before the kill. If none comes, it records `uploads`.
- **The count follows the commit.** The uploader counts `uploaded` (`crates/skyzfs-upload/src/driver.rs:1013`) only from its two callers: where the commit came back as landed (`:984`), or where a failed call found the row naming this upload's cut with its token (`:925`). Either way the commit swapped head and the row in one transaction.
- **So head has moved.** With no `uploads` verdict, head at the kill and at the end is a commit of C's. Head still the seed's is the daemon's fault, and FAILED is exact.
- **With `uploads`,** ERROR beside `course_uploads` FAILED is right: no row of C's is there to judge. Rc is 1 either way.

**No torn read.** Node B reads head and the row in two requests. But:
- at the kill, no daemon runs: `serve_end` comes before `nbrow` (`cache-record.sh:235-237`);
- at the end, `end_row` reads until two reads in a row agree (`cut-record.sh:1197-1210`).

**Not too strict.** No run that goes right leaves a row of version 2 at either point.
- All 20 rows at this head carry a token: 10 courses, 2 images, 2 rows each. #218's two runs carried tokens too.
- Every token differs from every other.

**Not too lenient.**
- A version 2 row written by any of the three serves reads FAILED. Each serve's swap is under one of the two lines at some point.
- `Main.test_the_rows_are_read_from_their_files` (`test_cache_check.py:520`) shows that from the files: rc 1.

**No per-point table is needed.** The expectation is ok at all five points, and `test_each_point_reads_two_rows_of_version_3` (`:410`) holds each of them.

---

### Each point of #218's next look

| point | at 557f2af | plants (each alone, restored, bytecode caches cleared) |
|---|---|---|
| S4/S5 | done: `kill_row_v3` and `end_row_v3` on the five kill courses, through `judge_row_v3` | see below |
| S6 | done: `ctl_row_v2` is ERROR when the seed's row names no cut and no 64-hex commit (`row_names_cut`). It reads `CAUGHT` on both images at this head, so the real seed row names both. | see below |
| S7 | done: `NoDescentMain.test_cs_row_still_the_seeds` (`:768`). The rule now also says FAILED where no `uploads` verdict was given, as I suggested. | my #218 plant (`c_row_head=None`) is now caught by that test |
| N5 | done: the `--expect-row` paragraph of `bins/skyzfs-nodeb/src/main.rs:137-146` is at most 72 columns | — |

**The description's six plants.** I got the same failure counts. For the first, I also negated `uploads_said` where it is read, which fails 2 tests:

| plant | failures |
|---|---|
| `uploads_said` negated in `judge_row_v3` | 4 |
| `uploads_said` negated where `start_facts` reads it | 2 |
| `end_row` read from `kill-row.txt` | 2 |
| `kill_row` read from `end-row.txt` | 1 |
| `row_names_cut` takes any `row` line | 1 |
| `row_names_cut` takes any `row_commit` | 2 |
| the `seed_row_cut` condition removed | 2 |

**My own plants**, all caught except the two in N2 and one harmless one:

| plant | result |
|---|---|
| no head check in `judge_row_v3` (the seed's row judged by its token) | caught, 4 |
| "still the seed's" with no `uploads` verdict → ERROR (S7's rule reverted) | caught, 4 |
| the kill row's head read from `end-row.txt` | caught, 1 |
| both rows' head taken from `kill_head` (wrong for the end row) | caught, 2 |
| the kill row's token read from the end row | caught, 3 |
| no row lines in ckill | caught, 1 |
| any length of hex accepted as a token | caught, 3 |
| `row_token none` → ERROR | caught, 4 |
| `uploads_said` defaulting to True in `judge_course` | caught, 1 |
| `uploads_said` not passed to `nodesc_row_v3` | caught, 2 |
| `seed_row_cut` a constant | caught, 1 |
| `seed_row_cut` read from `nodesc-row.txt` | caught, 2 |
| `row_names_cut` returns cut or commit | caught, 2 |
| `uploads_said` from any pin, or from any pin that starts with `upload` | **passes** (N2: rc does not move) |
| `row_names_cut` without `len(p) == 4` | passes, harmless: a `row` line that is not a cut has `row_commit none`, which the commit test refuses |

`test_clone_check` (57) stayed OK under every plant. `clone_check.py` uses none of the functions that changed.

---

### CI at 557f2af, job by job

- **Merge commit.** Every job built ef42c75: this head merged into 22fe7f6, the current `zfs-topology`, with #219 in it.
- **Where the figures come from.** I read the job logs and the 26.04 artifact.

**Cache rig, [run 47264183262](https://github.com/skyzfs/skyzfs/actions/runs/47264183262):**

| image | cput, cpend, cswap, cadv | ckill | cnodesc | clplain, clrefuse | clkill | worst exit |
|---|---|---|---|---|---|---|
| ubuntu-26.04 | 18 ok, 1 INFO, 1 CAUGHT each | 17 ok, 2 INFO, 1 CAUGHT | 6 ok, 1 INFO, 1 CAUGHT | exit 0 | **rig error**: `zpool export skzcut failed (status 1)` | **2** |
| ubuntu-26.04-arm | the same | the same | the same | exit 0 | 55 ok, 1 INFO | 0 |

- **The kill courses gained the two new lines.** Each has two ok lines more than at #218's head (16 ok there). Every `kill_row_v3` and `end_row_v3` reads ok with a token. Every `head_at_kill` is ok, or INFO in ckill.
- **cnodesc.** `nodesc_row_v3` is ok on both images (tokens `9dfc5abc…` and `c6fd427a…`), and `ctl_row_v2` is CAUGHT on both under the stricter S6 rule.
- **The clkill error.**
  - `recordings.tsv` reads `clkill rig error zpool export skzcut failed (status 1)`, and the check did not run on that course.
  - In the artifact, `read-again.sha256` holds 12 files, so the read went through; the export after it was refused as busy.
  - The replay rig already waits and tries again on this EBUSY (`replay_check.py:519-527`: it comes from the export ioctl after the unmount, run 44421456349). `export_pool` in `cut-record.sh:311`, which the clone courses use, does not.
  - #219's four cache rig runs passed. This looks like that transient, seen in a clone course for the first time. It is the testing session's to judge.
- **Node B's rig, [run 47264183267](https://github.com/skyzfs/skyzfs/actions/runs/47264183267):** green on ubuntu-26.04 and ubuntu-26.04-arm, worst exit 0. Each image has 2 PASS, 10 CAUGHT and 8 INFO, and no line FAILED or ERROR. Node B changed only in a doc paragraph.
- **`ci`, [run 47264183194](https://github.com/skyzfs/skyzfs/actions/runs/47264183194):**
  - `lint` is green; it ran `test_cache_check` (65 OK), `test_clone_check` (57 OK), `test_cache_record.sh` and `test_clone_record.sh` (all passed).
  - `unit-arm64` is green.
  - `test` is green.
  - `shellcheck`, `s3-backends` and `chart-lint` are green.
- **`coverage`** ([run 47264183179](https://github.com/skyzfs/skyzfs/actions/runs/47264183179)) and **`e2e-tier-a`** ([run 47264183350](https://github.com/skyzfs/skyzfs/actions/runs/47264183350)) are green.
- **The cancellations hold.** `cache_check.py` is run only by the cache rig (as `CUT_CHECK`) and by the unit jobs. No other rig imports it, and `clone_check.py` uses none of the changed functions. The node B binary changed only in a doc comment, and its rig ran. The two push runs repeat this pull request's runs.
- **Codex** had posted nothing on #220 when I wrote this.

---

### Run locally at 557f2af

- **Rust**, stable 1.100.1, unchanged by `rustup update stable`:
  - `cargo fmt --all -- --check`: clean;
  - `cargo clippy -p skyzfs-nodeb --all-targets -- -D warnings`: clean;
  - `cargo test -p skyzfs-nodeb`: 43 passed;
  - `RUSTDOCFLAGS="-D warnings" cargo doc -p skyzfs-nodeb --no-deps`: clean.
  - The diff touches neither `skyzfsd` nor `skyzfs-ublk-sys`, so I did not build their features.
- **Python**, with bytecode caches cleared before and after:
  - `test_cache_check` 65 OK;
  - `test_clone_check` 57 OK;
  - `test_cut_daemon_check` 104 OK;
  - `test_cut_daemon_main` 44 OK;
  - `test_cut_watch` 17 OK;
  - `test_nodeb_check` 46 OK;
  - `test_publish_check` 48 OK;
  - `test_publish_check_main` 73 OK;
  - `test_agent_bound_check` 85 OK.
- **Shell:** `test_cache_record.sh` and `test_clone_record.sh`: all passed. No shell file changed, so there was nothing new for shellcheck.

---
_Generated by [Claude Code](https://claude.ai/code)_
