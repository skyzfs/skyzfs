## Review of #226 at 16c5cb20bb3134e2d6f00bdcbf7e25930fcb0aae (begun at 389e83b; 761c55f and 16c5cb2 came during it)

**Verdict: it cannot merge yet.**

- **D2 blocks.** `test_clone_record.sh` still fails at 16c5cb2, in the cache rig's logic job and in `ci`'s `lint`.
- **D1 is fixed.** It made `shellcheck` fail at 389e83b and 761c55f. 16c5cb2 fixes it, and `shellcheck` is green there.
- **D3 should be fixed in the same push,** though it would not block alone.
- **D4: two summary labels are wrong** (low).
- **Otherwise the package does what it says.** #220's D2 and D3 and #222's S5 and N6 are fixed and tested. Every new behaviour I planted against fails a test, except the two in S1 and S2.

**Head moved after this review.** The head is now e06d6f5, one commit after 16c5cb2: it changes the one line of `test_clone_record.sh` that D2 names, to `\( \$[A-Z_]*\)*` before the closing quote. I ran that pattern on `cut-record.sh` at the new head and it matches once, so D2 looks fixed. I have not seen CI at e06d6f5: its jobs had only just started. D3, D4 and the suggestions are untouched by it.

- **The head moved twice while I reviewed.** I read `git diff origin/zfs-topology...389e83b` before the description. Then three commits came:
  - **67e42fb** (08:05 UTC) is an agent rig fix (A-old), which the description does not mention (N4);
  - **761c55f** (08:05 UTC) replaces the busy course's open zvol with a zinject fault handler;
  - **16c5cb2** (08:17 UTC) answers D1.

  Every finding below but D1 holds at 16c5cb2. The line numbers are 16c5cb2's, except in D1.
- **The busy course has now made the retry run on a runner, for the first time.**
  - At 389e83b its premise failed, and the check said so with exit 2, as it was built to: [run 47292557258](https://github.com/skyzfs/skyzfs/actions/runs/47292557258).
  - At 761c55f, [run 47294744778](https://github.com/skyzfs/skyzfs/actions/runs/47294744778) on ubuntu-24.04 and ubuntu-26.04 got three refusals each. Each export then succeeded 2.1 s and 2.2 s after the handler was cleared, and the check ended 0. Details under "What the busy runs show".
- **The author's three questions** are answered below the findings.

---

### D1 (defect, blocked; fixed in 16c5cb2). `shellcheck` failed in CI at 389e83b and 761c55f

- **Where:** CI runs `git ls-files '*.sh' | xargs -r shellcheck` at the default severity, so notes fail the job (exit 123). Its version reports:
  - `cut-record.sh:380`: SC2016, on the single-quoted `bash -c 'exec fuser -vm "$1" 2>&1'` (the quotes are meant);
  - `test_cut_record.sh:721`: SC2030, where `phangup_with`'s subshell sets `HERE=/h`;
  - `test_cut_record.sh:911`, `:950` and, at 761c55f, `:1019` (twice): SC2031, the new reads of `$HERE` after that line;
  - `test_cut_record.sh:950`: SC1091, a `. "$HERE/../lib/lim.sh"` with no `# shellcheck source=` directive (`:911` has one).
- **Runs:** `shellcheck` failed in `ci` [47292551708](https://github.com/skyzfs/skyzfs/actions/runs/47292551708) at 07:53 UTC, and in [47294591842](https://github.com/skyzfs/skyzfs/actions/runs/47294591842) at 08:07, with the five notes and then seven. At the base, none of these lines has a note.
- **Why it was missed:** the description's "`shellcheck -x -S warning` … clean" filters out notes. CI's command does not.
- **Fix:**
  - a directive above `:380` (`# shellcheck disable=SC2016 # $1 is the inner shell's`);
  - `# shellcheck source=tests/lib/lim.sh` above `:950`;
  - for HERE, a directive at each line, or have the new code read a copy of `HERE` taken at the top.
  - Then run CI's own command.
- **Certainty:** certain. shellcheck 0.9.0 here reports the same notes on the same lines.
- **16c5cb2 fixes it this way:** a directive at the `fuser` line, `KDIR` for the tests' reads, and the `source=` directive.
  - CI's `shellcheck` is green there ([47296293124](https://github.com/skyzfs/skyzfs/actions/runs/47296293124), 08:18 UTC).
  - 0.9.0 here reports nothing on the touched lines.
  - `test_cut_record.sh` still passes, 182 ok.

### D2 (defect, blocks the merge). `test_clone_record.sh` fails at every head: the new `$BUSY_NAMED` breaks its pattern

- **Where:**
  - `test_clone_record.sh:207` greps for `KNOWN=… $CLONE_NAMED"; }` at the end of the line;
  - `cut-record.sh:210` now ends `$CLONE_NAMED $BUSY_NAMED"; }`.
- **Result:** "FAIL cut-record.sh knows them with the uploads: got '0', want '1'", at all three heads, in two jobs:
  - the cache rig's "the course's and the check's logic" ([47292551673](https://github.com/skyzfs/skyzfs/actions/runs/47292551673), [47294592102](https://github.com/skyzfs/skyzfs/actions/runs/47294592102), and [47296293116](https://github.com/skyzfs/skyzfs/actions/runs/47296293116) at 08:19 UTC);
  - `ci`'s `lint` (08:03 and 08:13 UTC; at 16c5cb2 it was still running at 08:21).

  `lint` stops at that step. So the new `test_cut_summary.py`, `test_bound_record.sh` and the Python tests after it have not run in CI at any head.
- **Fix:** widen that one pattern (for example `\$CLONE_NAMED( \$BUSY_NAMED)?"; }$`), or put `$BUSY_NAMED` before `$CLONE_NAMED`. The test was not among those the description ran.
- **Certainty:** certain. It fails locally at all three heads too.

### D3 (defect, low; fix it in the same push). A failure that was not a refusal reads as "still refused after the holder let go", exit 1

The automatic review's [first P2](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4797088107) is right. I reproduced it.

- **Where:**
  - `busy_failed`, `cut-record.sh:2339-2348`;
  - `busy_exports`, `cut_summary.py:41-57`;
  - both match "busy refusal" anywhere in `export_pool`'s message.
- **Why:** once one try was refused, `export_pool` adds ", after one busy refusal" or ", after N busy refusals" to every final error (`:333-340`), whatever the last try's error was.
- **Scenario,** with the real `export_pool`, `rig_error` and `busy_failed` at 761c55f (unchanged at 16c5cb2), `busy-released` present, and a stand-in `zpool`:
  1. Try 1 gets `cannot export 'skzcut': pool is busy`.
  2. Try 2 gets `cannot export 'skzcut': I/O error`.

  **Result:** the recording ends 1, with the verdict `busy_exported` "zpool export skzcut failed (status 1, after one busy refusal), still refused after the holder let go".
  - The same happens when a later try is cut by `lim` (status 124).
  - In any recording, the summary line then reads "…; still busy after every wait, the rig's error, in clkill".
- **Fix:**
  - have `export_pool` say whether the last try was the refusal, for example "still busy after N refusals" only when the exact line was the last error;
  - match that wording in both places;
  - add a test of a refusal followed by another error. The hook's test today uses "(status 124)" with no suffix, which `export_pool` never writes after a refusal.
- **Certainty:** certain (run). It needs a refusal followed by a different failure, so it is rare.
- **The second P2 is answered by 761c55f.** It said the release mark was written while the zvol was still open. Now `busy-released` is written after `zinject -c all` returns (`:2323-2324`). The mark can still lag the clear, and no test holds the order (S2).

### D4 (defect, low; does not block). Two labels in the new summary say the opposite of how the recording ended

- **(a) Every `NAME/*/verdicts.tsv` line of an unchecked recording is printed `course_PIN FAILED`** (`cut_summary.py:28-38`, `:82-83`).
  - The restore course's `r/verdicts.tsv` lines are the rig's error, not verdicts (`restore-record.sh:29-33`, `:49-50`). `restore_check.py:314-317` prints them ERROR, and the restore rig runs this summary.
  - **Scenario:** rlater's publish fails (verdict `publish_exit`), and a later step calls `rig_error` before the check. The table then shows `| rlater | course_publish_exit | FAILED | … |` for a recording that ended 2. I rendered it from a fixture.
  - The docstring's "which made the recording end 1 and not 2" holds only for courses with a hook (cache, clone, busy). The bound courses' `b/verdicts.tsv` holds verdicts, but those recordings end 2.
- **(b) Busy's own verdict is called the rig's error.** When the retry fails after the release, the recording ends 1 and the table shows `course_busy_exported | FAILED`. The line under it says "still busy after every wait, the rig's error, in busy". The same holds in a cache or clone course: when its export fails this way after the course has recorded a verdict, the recording ends 1 through `cache_judged`, and the line still says "the rig's error".
- **Fix:**
  - print a course's lines as its own check would (ERROR for `r/`), or keep each recording's exit and print FAILED only beside a 1;
  - drop "the rig's error" from the line, or make it depend on the exit.

---

### S1 (suggestion). `busy_check`: a failed premise still prints a PASS, and one of its exits is untested

- **A PASS under a failed premise** (`cut-record.sh:2365-2375`). Without a refusal, `busy_after_release` is still judged.
  - In run 47292557258 the table read:
    - `busy_refused ERROR no export was refused: the course did not hold the pool, the rig's error`;
    - `busy_after_release PASS exported 0.1 s after the holder let go`.
  - That PASS is the line a reader takes for a pass. And "did not hold the pool" was not what happened:
    - the zvol was opened at 07:54:06.16 and let go at 07:54:12.17;
    - the export returned at 07:54:12.25, having started within 0.5 s of the open, with nothing refused.

    So on ZFS 2.4.1 the export waited about 5.6 s for the zvol instead of refusing.
  - **Suggestion:** without a refusal, write `busy_after_release` as NA, and say how long the export took. That tells "the export waited" from "the hold did nothing".
- **No test pins exit 2 for "no refusal, exported before the release".** Planting `rc=1` in place of `[ "$rc" = 2 ] || rc=1` (`:2374`) passes every test.
- **Refusals followed by an export before the release** give FAIL and exit 1. That means ZFS exported while the handler was still in place, or the marks are off. It contradicts the premise rather than judging the retry, so ERROR (2) would say it better.

### S2 (suggestion). The release mark: no test holds its order, and it lags the clear

- **No test holds the order.** Swapping `:2323` and `:2324`, which writes `busy-released` before `zinject -c all`, passes every test. The holder's test greps only the `lim` and `sleep` lines. Yet `busy_failed` and `busy_check` both read that mark as "the handler is gone".
- **The mark lags the clear.** The automatic review's [P2 on 761c55f](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4797205691) is right in principle.
  - The mark is taken after `lim` returns from `zinject -c all`, so it lags the kernel's clear by up to `lim`'s 0.1 s poll.
  - An export that succeeds inside that gap reads "exported before the holder let go": FAIL, exit 1.
  - In both runs of 47294744778, the try that succeeded came about 2 s after the mark, so it is unlikely with these waits.
  - A mark taken before the clear as well, with an export between the two read as neither, would close it.
- **Its other P2** ([`-c all` clears every handler](https://github.com/skyzfs/skyzfs/pull/226#discussion_r4797206003)) is true. On a throwaway runner nothing else injects, so I would not hold the merge for it. Clearing only this handler by its id would be tidier.

### S3 (suggestion). Say what busy's exit 1 means, and where busy can run

- The workflow's header (`skyzfs-cut-rig.yml:13-15`) says exit 1 is "a cut that is not a complete pool".
  - For busy, 1 is a verdict on `export_pool`'s retry, the rig's own code.
  - A line in the header, or the summary, would keep a red busy run from being read as a finding about the design.
- `busy` is in `KNOWN` for every server, but only the cut rig installs `zfs-test`.
  - Elsewhere, for example in the cut rig on the daemon, it ends 2 after the 30 s wait for `busy-held`.
  - That is safe. A "needs zinject" refusal with 64 at the start would be clearer.

### Nits

- **N1.** `cache_check.py:125`: "FAILED for `row_token none`, which here can only be version 1" is not right. Node B prints `row_token none` for a row of version 2 as well (`bins/skyzfs-nodeb/src/main.rs:490-506`), so it can be version 1 or 2.
- **N2.** `test_cache_check.py:796` still hands the nodesc row a `row none` text. Since the D2 fix, a real run cannot produce that (the course ends first). A row of version 2 is reachable there and would hold what the docstring now says.
- **N3. The description is behind the branch.**
  - It still describes the zvol holder and says "While the zvol is open, `zpool export` is refused". Run 47292557258 refutes that.
  - It does not mention 761c55f (zinject, the conditional `zfs-test` install) or 67e42fb.
  - Its shellcheck line is not CI's command (D1).
- **N4.** 67e42fb, the agent rig's A-old wait, is another work package riding on this pull request. Whether it stays here, named in the description, or gets its own pull request is the lead's call.
  - I read it only briefly: `await_point`'s pattern fits `trace_line`'s four fields.
  - Its dispatch, [47294756436](https://github.com/skyzfs/skyzfs/actions/runs/47294756436): `rt` on ubuntu-26.04 green at 08:23 UTC; ubuntu-24.04 still running at 08:24.
- **N5.** `cut_summary.py:56` writes "1 refused tries" for a single refusal.

---

### The author's questions

**(1) `export_held` as one stream, `mountpoint(1)` under `lim`.** It holds. Each case below was run with the real `lim.sh`, psmisc 23.7's `fuser`, util-linux 2.39's `mountpoint` and the head's `export_held`, under `set -euo pipefail`, with a stand-in `pool_mounts`.

| case | record |
|---|---|
| two `sleep`s with their cwd on `/dev/shm` | `/dev/shm: /dev/shm: root kernel mount /dev/shm root 22745 ..c.. sleep root 22933 ..c.. sleep ;`. The PIDs survive: psmisc keeps them in order in one stream |
| a plain directory (`mountpoint` 32) | `not mounted` |
| a path that is gone (`mountpoint` 1) | `gone` |
| a hung `mountpoint` | `/dev/shm: limit;` |
| a hung `fuser` that had printed one PID | `/dev/shm: /dev/shm: 4242 limit;` |
| a hung `ps` | `limit` in the ZFS-commands field |

- **No failure ends it.** Each `lim` call ends in `|| rc=$?`. The pipelines after them (`tail`, `tr`, `cut`, `awk`) read all their input, so they cannot fail under `pipefail`. The function returned in every case.
- **One label is loose.** `lim`'s own 125 (its `mktemp` failed) would read `gone`. That is cosmetic.
- **The match is still the exact line** (`:334`, `grep -qxF "cannot export '$POOL': pool is busy"`). In run 47294744778, zpool 2.2.2 and 2.4.1 each printed exactly that line, and it matched three times per image.
- **On a runner, only the empty case has run.** There the record read `mounts: none; open in them: none; ZFS commands: none`: zpool unmounts before the ioctl refuses. The `fuser` branch and the PID fix are shown only locally.

**(2) `busy_check` and its hook.**

| outcome | exit |
|---|---|
| at least one exact refusal, then an export after the release | 0 |
| the last try still refused with the release mark present (`busy_failed`: verdict `busy_exported`; the recording is not checked) | 1 |
| at least one refusal, then an export before the release (`busy_after_release FAIL`) | 1 (S1: should be 2) |
| no refusal, whatever the times | 2 |
| a time missing | 2 |
| the hold never placed: zinject failed, so the holder exits 3 and `rig_error` comes after 30 s, before the hook is set | 2 |
| an export failure without the busy text, or with it while the hold was still on | 2 |
| `zinject -c all` failed (`wait` → `rig_error`) | 2 |
| a refusal, then a different failure after the release | 1, wrongly (D3) |

- **A pass needs the retry to have run.**
  - `export-busy.tsv` lines come only from `export_held`, which runs only after the exact refusal with a wait left.
  - `busy-exported` is written only after `export_pool` returns 0.
  - So exit 0 means at least one exact refusal, then a successful export.
- **A failed premise is 2,** as run 47292557258 showed. It is not a pass, apart from the PASS line in S1.
- **The hold at 389e83b.** A background subshell held the zvol open on fd 3. Its `sleep` did not inherit the descriptor, and the cleanup's kill let it go.
- **The hold at 761c55f.** The subshell adds a delay handler (`zinject -d "$DEV" -D 1:16`), sleeps 6 s, clears every handler, and only then writes the release mark.
  - The cleanup kills the holder and runs `zinject -c all` before its own `zpool export -f` (`:461`).
  - Each recording is a subshell of its own, so nothing reaches the next one unless the job itself is killed.
  - bash 5.2 does not run the record's EXIT trap in `( … ) &`, so a holder that fails does not run the cleanup twice.

**(3) `cut_summary`'s busy line, for each outcome.**

- **The pass reads right.** Rendered from run 47294744778's artifact:
  - `busy_refused PASS 3 refused tries while the fault handler was in place`;
  - `busy_after_release PASS exported 2.2 s after the holder let go`;
  - `busy_record INFO 1 1 1 none none none`;
  - the line under the table: "Busy exports: 3 refused tries in busy (3), each exported when tried again."
- **A failed premise:** `busy_refused ERROR … the rig's error` beside `busy_after_release PASS`, and "Busy exports: none."
  - No line says "no premise" or NA.
  - The PASS beside the ERROR is the one that looks like a pass (S1).
- **A retry that failed after the release:** "NOT CHECKED" with the rig's error and `course_busy_exported FAILED`. But the line under the table says "the rig's error" (D4b).

---

### The answers to #220's and #222's findings

| finding | state |
|---|---|
| #220's D2: at nodesc, `row none` or an unreadable row was the rig's error | **Fixed as suggested** (`cache-record.sh:298-308`): the verdict `nodesc_row`, the row kept in `c/`, and exit 1 through `cache_judged`. Two tests run it through the real `rig_error`, `cache_verdict` and `cache_judged`. The recording is then not checked, and the summary shows `course_nodesc_row FAILED` |
| #220's D3 and #222's D2: `fuser`'s PIDs lost | **Fixed** (above) |
| #222's S5: `mountpoint` under `lim` | **Fixed:** 0 runs `fuser`, 124 is `limit`, 32 is `not mounted`, anything else is `gone` |
| #222's N6: a limit with no reason | **Fixed** for `mountpoint`, `fuser` and `ps` |
| #222's S3: nothing read `export-busy.tsv` | **Answered** by the summary's line; D3 and D4 concern its wording |
| #222's D1: `export_held` could end the recording under `set -e` | **The fix still holds** with the one-stream `fuser` and `mountpoint`: every `lim` call ends in `\|\| rc=$?` (question 1) |

### Plants

Each plant was made alone and restored, with bytecode caches cleared. The first column says where.

| plant | result |
|---|---|
| `export_held`: `fuser` back in two streams | caught, 3 FAIL |
| `export_held`: `mountpoint` without `lim` | caught, 3 FAIL |
| `export_held`: `ps`'s status not reset, so a `mountpoint` limit reads as a `ps` limit | caught, 2 FAIL |
| `export_held`: `tail -n +1` (header kept) | caught, 3 FAIL |
| `export_held`: `mountpoint`'s 1 read as a mount | caught, 1 FAIL |
| `busy_check`: `busy_after_release` held against the hold's time | caught, 1 FAIL |
| `busy_check`: PASS with no refusal | caught, 1 FAIL |
| **`busy_check`: FAIL always exit 1 (`:2374`)** | **passes (S1)** |
| `busy_failed`: verdict whatever the release mark | caught, 1 FAIL |
| 389e83b's holder opening `/dev/null` | passes. Only a kernel run can show it, and the check then says ERROR, 2 |
| **761c55f: release mark before `zinject -c all`** | **passes (S2)** |
| 761c55f: cleanup without `zinject -c all` | caught, 1 FAIL |
| `cut_summary`: no `NAME/*/verdicts.tsv` | caught, 1 FAIL |
| `cut_summary`: course lines not printed | caught, 1 FAIL |
| `cut_summary`: NOT CHECKED without the rig's error | caught, 2 FAIL |
| `cut_summary`: refusals counted per recording, not per line | caught, 2 FAIL |
| `rec_cnodesc`: no verdict | caught, 2 FAIL |
| `rec_cnodesc`: the row not kept in `c/` | caught, 2 FAIL |
| `rec_cnodesc`: no `rig_error`, so the course goes on to node B's commit | caught, 2 FAIL |

### Run locally

16c5cb2 changes only a directive in `cut-record.sh` and the tests' reads of `HERE`, so I re-ran `test_cut_record.sh` and `test_clone_record.sh` there; the rest were run at 389e83b and 761c55f.

- **Shell tests:**
  - `test_cut_record.sh`: 180 ok at 389e83b, 182 at 761c55f and at 16c5cb2;
  - `test_cache_record.sh`: 42 ok;
  - `test_agent_record.sh`: 284 ok, then 287 with 67e42fb;
  - `test_bound_record.sh`, `test_restore_record.sh` and `test_zfs_cli_record.sh`: pass;
  - `test_clone_record.sh`: 1 FAIL at each head (D2).
- **Python tests,** with `python3 -B -I` and caches cleared, all OK:
  - `test_cut_summary`: 6;
  - `test_cut_check`: 42;
  - `test_cut_plan`: 12;
  - `test_cut_daemon_main`: 44;
  - `test_publish_agent`: 44;
  - `test_cache_check`: 70;
  - `test_clone_check`: 57;
  - `test_agent_check`: 118.

  `test_restore_check` has one failure here, caused by a directory that an earlier run left on this machine. Its file is untouched.
- **shellcheck 0.9.0:** see D1. At 16c5cb2 it reports nothing on the touched lines.

### What the busy runs show

- **[47292557258](https://github.com/skyzfs/skyzfs/actions/runs/47292557258), 389e83b, ubuntu-26.04 (ended 07:54 UTC): exit 2.**
  - No `export-busy.tsv`, and `export.err` is empty.
  - The export returned 0.08 s after the zvol was let go (S1).
  - So with the 2.4.1 module, an open zvol makes `zpool export` wait, not refuse.
- **[47294744778](https://github.com/skyzfs/skyzfs/actions/runs/47294744778), 761c55f, ubuntu-24.04 and ubuntu-26.04 (ended 08:08 and 08:07): exit 0 on both.**
  - Versions: zpool 2.2.2 on 24.04 and 2.4.1 on 26.04, both over the 2.4.1 module.
  - zinject added its handler on each, and the log has three "pool is busy" lines per image.
  - Refused at tries 1 to 3, the export succeeded at try 4, 2.1 s and 2.2 s after the clear.
  - **This is the first run of the retry on a runner.** arm64 has not been dispatched.

### CI

**At 389e83b.** Every run had ended or been cancelled by 08:07 UTC.

| run | state |
|---|---|
| `ci` [47292551708](https://github.com/skyzfs/skyzfs/actions/runs/47292551708) | `shellcheck` failed (D1) and `lint` failed (D2). `chart-lint` and `s3-backends` green. `test` and `unit-arm64` were cancelled by the push |
| cache rig [47292551673](https://github.com/skyzfs/skyzfs/actions/runs/47292551673) | the logic job failed (D2). `cache volume, ubuntu-26.04` green at 08:05: all nine courses checked with exit 0, the same counts as at #220's head, and no `export-busy.tsv`. `-arm` was cancelled by the push |
| cut rig [47292552043](https://github.com/skyzfs/skyzfs/actions/runs/47292552043) | the reference green. All four record jobs were cancelled by the push, so none ended |
| `e2e` [47292551807](https://github.com/skyzfs/skyzfs/actions/runs/47292551807) | green |
| `coverage` [47292551808](https://github.com/skyzfs/skyzfs/actions/runs/47292551808) | cancelled by the push |

**At 761c55f.** Every pull request run had ended or been cancelled by 08:19 UTC.

| run | state |
|---|---|
| `ci` [47294591842](https://github.com/skyzfs/skyzfs/actions/runs/47294591842) | `shellcheck` failed (D1, seven notes) at 08:07 and `lint` failed (D2) at 08:13. `chart-lint` and `s3-backends` green. `test` and `unit-arm64` were cancelled by the push, at 08:19 |
| cache rig [47294592102](https://github.com/skyzfs/skyzfs/actions/runs/47294592102) | the logic job failed (D2). `cache volume`, ubuntu-26.04 and ubuntu-26.04-arm, green (08:12 and 08:16) |
| cut rig [47294591935](https://github.com/skyzfs/skyzfs/actions/runs/47294591935) | the reference green. The four record jobs were cancelled by the push at 08:18, so none ended |
| busy dispatch [47294744778](https://github.com/skyzfs/skyzfs/actions/runs/47294744778) | green on ubuntu-24.04 and ubuntu-26.04 |
| agent rig dispatch [47294756436](https://github.com/skyzfs/skyzfs/actions/runs/47294756436) | its logic job green; `rt` on ubuntu-26.04 green at 08:23; `rt` on ubuntu-24.04 **running** at 08:24 |
| `e2e` [47294591954](https://github.com/skyzfs/skyzfs/actions/runs/47294591954) | green |
| `coverage` [47294591832](https://github.com/skyzfs/skyzfs/actions/runs/47294591832) | cancelled by the push, at 08:19 |

**At 16c5cb2, read at 08:24 UTC.**

| run | state |
|---|---|
| `ci` [47296293124](https://github.com/skyzfs/skyzfs/actions/runs/47296293124) | `shellcheck` green (D1 fixed), `chart-lint` green. `lint`, `test`, `unit-arm64` and `s3-backends` **running**. `lint` runs `test_clone_record.sh`, which fails at this head (D2) |
| cache rig [47296293116](https://github.com/skyzfs/skyzfs/actions/runs/47296293116) | the logic job **failed** at 08:19 (D2). `cache volume, ubuntu-26.04-arm` green at 08:23, worst exit 0, with every course's state line ok. `ubuntu-26.04` **running** |
| cut rig [47296293121](https://github.com/skyzfs/skyzfs/actions/runs/47296293121) | the reference green. The four record jobs **running** |
| `e2e` [47296293122](https://github.com/skyzfs/skyzfs/actions/runs/47296293122) and `coverage` [47296293092](https://github.com/skyzfs/skyzfs/actions/runs/47296293092) | **running** |
| `skyzfs-ci` push [47296281648](https://github.com/skyzfs/skyzfs/actions/runs/47296281648) | green |

- **The cancellations are fair.** The author cancelled the agent, publish, replay, restore, daemon, node B and cut-daemon rigs and the kernel probe's image jobs, at each head.
  - `export_held` runs only on a refusal.
  - The summary's new code shows only on an unchecked recording or a refusal. D4a is in that code, but no run at these heads would have reached it.
  - The cut rig and the cache rig drive the changed recorder.

### What I could not verify

- The `fuser` branch of `export_held` on a runner. No refused export there had a pool mount left.
- The busy course on arm64.
- The cut rig's four record jobs have not ended at any head: they were cancelled at 389e83b and 761c55f, and were running at 16c5cb2 at 08:24 UTC. So the changed recorder has not yet been through a full cut rig run, and the cut summary's new lines have not rendered on a real recording set.
- At 16c5cb2, also still running at 08:24 UTC: `ci`'s `lint`, `test`, `unit-arm64` and `s3-backends`, `e2e`, `coverage`, and the cache rig's ubuntu-26.04 job. `ci`'s `test` and `unit-arm64` have not ended at any head.
- The agent rig dispatch's `rt` on ubuntu-24.04 (for 67e42fb).
- 67e42fb beyond a brief read.

---
_Generated by [Claude Code](https://claude.ai/code)_
