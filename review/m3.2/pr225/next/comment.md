## Next look at #225 at 5a8295c5da6bdde03738cbb3a2b8f50135ccf225

The head has not moved since this look was asked for. I read `git diff 09a4b96..5a8295c` first: a2bea50 and 5a8295c, four files under `tests/kernel/`. Then I read the answer and the threads, and checked each fix against the code rather than against the claim.

**Verdict: nothing blocks.**
- B1 and B2 are fixed. So are S1 to S5 and S7, and Astra's three findings on a2bea50.
- S6 is half done, as agreed: the workflow's words wait for its next change.
- Each fix holds in the code, and a plant in it fails a test.
- Four of my 40 plants survive. None of them hides a wrong daemon (N4).

**Can it merge: not yet.**
- CI at 5a8295c had not finished when I wrote this (see the end).
- Astra posted two more P2s on 5a8295c at 09:20 (`clone-record.sh:170` and `clone_check.py:852`). They are open and unanswered.
- I agree with both, as suggestions that do not block (N1 and N2 below). The author still answers them, as the process asks.

### Defects

None.

### Suggestions (none blocks)

**N1. `remote` is compared after newline translation** (`clone_check.py:852` and `:480`; Astra's second P2 on 5a8295c). I checked this with a probe.
- `cc.text` opens the file in text mode, so `\r\n` reads as `\n`.
- In the test's own full `clrefuse` fixture, I wrote `remote-dremote.after` with CRLF. `here_dremote` read ok, while a real rewrite (`endpoint E2`) read FAILED.
- The daemon never writes CRLF, so this is about keeping to the rule `records()` now follows ("a text read hides a changed line ending").
- Fix: read both copies with `read_bytes`, compare the bytes, and decode a copy for `remote_place`.
- Related, and even less likely: `remote_place` raises `RigError` on a file it cannot read (`:437-445`, called at `:469`). That ends the whole course's judgement, so `ctl_dremote`, `wunit_made_after` and `empty_*` go unjudged. It can only happen for a `remote` the daemon itself read, since `REMOTE_WHY` matched first. Still, the file is the daemon's, so S2's rule fits better: make it this line's ERROR.

**N2. The other name is not shown to reach the same store** (`clone-record.sh:161-173`; Astra's first P2 on 5a8295c). I agree it is a gap, a small one.
- **In CI** the endpoint is `http://127.0.0.1:9000` (the workflow's `SKZ_S3_ENDPOINT`), and `localhost` is the same MinIO.
- **For an address taken from `getent`**, nothing shows that the address serves the bucket.
- **What is lost.** Only the effect pins lose their premise: `--manifest-out` not written, and the bucket as it was.
- **Why no wrong daemon passes.** A daemon without the look, asked through an address that does not serve the bucket, is refused by the store, in words `REMOTE_WHY` does not match. That is FAILED.
- **Fix.** Before the pair, read the clone through `$ep` with `S3_ENDPOINT=$ep nodeb clone-of --volume "clr-mb-$NAME"`, keeping its status. Do not use `clone_facts` for this: it ends the course on a failure. Then make both lines ERROR when that read fails or differs from `dremote-0`'s.
- **An IP endpoint.** A set-up whose endpoint is an IP address with no other spelling (`http://10.0.0.5:9000`) now always ends `clrefuse` with exit 2. That is honest, but it never changes for that set-up. An optional variable naming the other spelling would let such a set-up run the pair.

**N3. A `remote` taken away by `dother` is blamed on manback** (`clone-record.sh:509-512`). Low.
- The check that manback left `remote` runs after `dother` (`:494`), which refuses a clone into manback's own directory.
- **Scenario.** A daemon removes `k-r-mb/remote` while refusing `dother`.
- **What happens.**
  - The course writes `ctl_manifest_back FAILED: … left no file remote` and ends 1. The exit is right, but the line is wrong.
  - `here_dother` is never judged, because `rig_error` ends the recording before the judge.
- **Fix.**
  - Check `remote` right after manback's status check (`:484`).
  - A `remote` missing at the dremote block then belongs to `dother`: it is the verdict `here_dother`, and then the rig's error.

**N4. Two plants of `judge_found` survive** (`clone_check.py:494-514`).
- **P5.** The `rc != 0` check is removed. No test gives a run that prints `FOUND_HERE` and ends non-zero.
- **P2.** `--manifest-out` is compared without its last newline. The code compares exactly, so this is only a gap in the tests.
- A test with `rc=1` and the found line in `out`, for `found_record` and `ctl_dremote`, would pin P5.
- The other two survivors are harmless:
  - P11 is `record_wrong` accepting a record the directory gained.
  - P12 is the same function accepting a record that is gone.
  - In both, the listing compare in the same judge fails the case anyway.

### What you asked in particular

**`clone_other_endpoint` and `dremote.skipped`.**
- **The mapping.**
  - `127.0.0.1` maps to `localhost` and back, with the port and path kept.
  - Any other host maps to the first line of `getent ahostsv4`, and to nothing where that address is the host itself.
  - With no scheme, there is no other name.
  - Plants R4 (127.0.0.1 mapped to itself) and R5 (the port dropped) are caught.
  - An IPv6 literal (`http://[::1]:9000`) parses its host as `[`. `getent` then fails and the pair is skipped. That is ERROR, which is acceptable.
- **The skip cannot hide a real failure of `dremote`.**
  - The skip is decided before either run, from `S3_ENDPOINT` and `getent` alone. Nothing the daemon does reaches that decision.
  - A `dremote.skipped` left from an earlier run is removed first. The test for it catches its plant.
  - In CI the endpoint is fixed, so the pair always runs. The run at 5a8295c shows the refusal naming `http://localhost:9000` as the place asked on both images, and `dremotectl` ending 0.
- **The skip is not quiet.**
  - Both lines are ERROR.
  - `Report.code` (`cache_check.py:187`) is 1 if any line FAILED, else 2 if any is ERROR. So a skip alone ends the course with exit 2: a red job, summarised as the rig's own error.
  - A FAILED elsewhere in the course still gives 1.
  - No path turns a verdict into ok.

**`records()`** (`clone_check.py:524-537`).
- **Bytes.** Both copies are read with `'rb'`. Plant P9 normalises CRLF, and it is caught by three tests.
- **A copy held against its listing.** A mismatch is that line's ERROR, and the lines after it are still judged. Plants P10 and P23 are caught.
  - The rig takes the listing and the copy one after the other from the same directory. So a daemon can reach that ERROR only by leaving `clone` as something that is not a regular file: `ls -A` names it, `[ -f ]` skips it. That is harmless.
- **A directory removed by the refusal.** The listing is None and no copy is expected, so the result is `(before, None)` and FAILED "is gone". A verdict, which is right.
- **A `dremote` that never ran.** It is `judge_remote`'s FAILED, and the records are not read (`:856`). Right. Only files the course did not write can reach this.

**`ctl_dremote`, and whether the control is still sharp.**
- **What it requires.** Exit 0, `FOUND_HERE`, and `man-dremotectl.out` equal to `manifest-ct.published` byte for byte. That is the comparison `shape_*` makes.
- **The daemon's path.** At the tip, a finished clone takes `Looked::Volume`, then `placed(…, FindOnly)`, then `finish_volume`. `finish_volume` calls `manifest_out` before `finish_found` (`commands.rs` at 15300fd). So the control writes the published manifest on a right daemon.
- **Plants.** All of these are caught:
  - P1: the manifest not compared;
  - P3: the control's file read from `dremote`'s;
  - P6: no expected manifest;
  - P25: `dremote`'s run judged as the control;
  - R1: the control asked under the other name;
  - R2: the control without `--manifest-out`.
- **Why it is sharp.** The pair differs in the endpoint alone. The control runs after the refusal, so a refusal that rewrote `remote` or the record makes the control fail as well.

**S1 now separates the two daemons by effect, not only by words.** I read this from the source, without running it (that needs a build and a kernel).
- **The old daemon (6c6a297), in its `Volume` arm:**
  - places first, at `localhost`, which is the same MinIO;
  - finds the clone;
  - writes `--manifest-out` in `finish_volume`;
  - is then refused in `finish_found` in the very words `REMOTE_WHY` matches;
  - and gets the kept sentence through `with_kept`.
- **So `here_dremote` at 5a8295c fails that daemon twice:** on "wrote --manifest-out", and on `KEPT_SAID`, which can fire now that B2 is fixed. Your description of S1 is right.

### The first look's findings, checked

| | at 5a8295c | how I checked |
|---|---|---|
| B1 | fixed | shellcheck 0.11.0 over `git ls-files '*.sh'` exits 0 at every severity, and with `-x` on the clone and cut files. CI's `shellcheck` job passed at 09:27. |
| B2 | fixed | `KEPT_SAID` is `Remote`'s `Display` inside the daemon's two sentences (`commands.rs:645`, `:1071` and `:1075`). The tests' `KEPT` strings are those sentences. P17 (the old pattern) fails three tests, and P19 and P19b (each use of it turned off) fail one each. |
| S1 | fixed | as above. The judge also holds the place named in the refusal to `remote` (P8 caught) and requires no `--manifest-out` (P7 caught). |
| S2 | fixed | `here_wunit` ERROR, and the later lines are judged (P18 caught). |
| S3 | fixed | the records are kept and compared as bytes. R6 (record before the run taken after it), R7 (a stale record kept) and R13 (`WUNIT_UP` not set) are caught. |
| S4 | fixed | `found_record`. R8 (no third run) and P15 (not judged) are caught. It read ok on both images at a2bea50 and at 5a8295c. |
| S5 | fixed | R14 (node B's failure ends the course under `set -e`) and R15 (no verdict before the rig's error) are caught. |
| S6 | half, as agreed | `clone-record.sh:43-46` now say FAILED. The workflow's words wait for its next change. |
| S7 | fixed | help is asked once, and its status is judged first. R9 (status ignored) and R10 (help asked twice) are caught. |

Astra's three findings on a2bea50 (records as bytes, a configured endpoint, the control's `--manifest-out`) are fixed. They are P9, P10, R2 and the mapping above.

### Plants, tests and shellcheck

- I applied 40 plants one at a time, ran the suite, and restored the file each time. The worktree was clean after every one.
  - 25 are in `clone_check.py` (P1 to P25, with P19b; there is no P16), run with `python3 -B -I test_clone_check.py`.
  - 15 are in `clone-record.sh` (R1 to R15), run with `bash test_clone_record.sh`.
- 36 are caught. P2, P5, P11 and P12 survive (N4).
- The numbering is new to this look.
- Results:
  - `test_clone_check`: 70 tests, OK.
  - `test_cache_check`: 70 tests, OK.
  - `test_clone_record.sh`: 81 checks, all ok.
  - `test_cut_record.sh` and `test_cache_record.sh`: passed.
  - shellcheck 0.11.0: clean, as above. The local 0.9.0 reports SC2317 false positives across the whole tree, so I took CI's version as the arbiter.

### What I could not verify

- The old daemon against the new course. I read it from the source only (above).
- The `getent` branch against a real endpoint that is not loopback.
- Whether `ci`'s `lint`, `test`, `unit-arm64` and `s3-backends`, and `coverage`, end green at 5a8295c. They had not finished when I read them (below).

### CI at 5a8295c (read at 09:43 UTC)

**The cache rig** ([run 47305217138](https://github.com/skyzfs/skyzfs/actions/runs/47305217138)), the only rig that runs the clone courses, succeeded.
- `cache volume, ubuntu-26.04`: success, 09:37 to 09:42 ([job](https://github.com/skyzfs/skyzfs/actions/runs/47305217138/job/144949888144)).
- `cache volume, ubuntu-26.04-arm`: success, 09:32 to 09:36 ([job](https://github.com/skyzfs/skyzfs/actions/runs/47305217138/job/144949888154)).
- The job without a kernel succeeded at 09:34.
- On both images, every line of every course is ok, CAUGHT or INFO, and the recording ends "worst exit 0".
- These lines read ok on both images:
  - `here_dremote`: "the directory, its record and its file remote as they were, no --manifest-out, the bucket as it was";
  - `ctl_dremote`: "--manifest-out the published manifest";
  - `found_record`, `kept_record`, and the five `here_*`;
  - `here_wunit`, with 131072.

**`ci`** ([run 47305217206](https://github.com/skyzfs/skyzfs/actions/runs/47305217206)):
- `shellcheck`: success at 09:27, so B1 is fixed in CI.
- `changes`: success. `chart-lint`: success at 09:34.
- `lint`, which runs the shell tests, started at 09:42 and was still running. So was `unit-arm64`, started at 09:43.
- `test` and `s3-backends` were queued.

**Other runs:**
- `e2e` ([run 47305217256](https://github.com/skyzfs/skyzfs/actions/runs/47305217256)): success at 09:36.
- `coverage` ([run 47305217276](https://github.com/skyzfs/skyzfs/actions/runs/47305217276)): running since 09:28.

**Cancelled by the author** at 09:18 to 09:20: the pull request's replay, daemon, kernel probe, cut, cut-daemon, node B, publish, restore and agent rigs, and the push runs of the cache rig and `skyzfs-ci`. This is fair, as at 09a4b96: none of them runs the clone courses. This pull request's only change to `cut-record.sh` is still the guarded cleanup line the first look checked, since a2bea50 and 5a8295c do not touch the file.

**At a2bea50** everything that ran succeeded:
- [cache rig](https://github.com/skyzfs/skyzfs/actions/runs/47298938444), with both images;
- [ci](https://github.com/skyzfs/skyzfs/actions/runs/47298938245), shellcheck included;
- coverage and e2e.

**So:** it can merge once `ci` and `coverage` end green at 5a8295c, and Astra's two open threads are answered. Nothing in this review blocks it.

---
_Generated by [Claude Code](https://claude.ai/code)_
