## Review of #201 at 3059f358e0cef36ffe232d5399507e267058f5cb

**Verdict: changes requested.** Four findings block the merge:

- B1: the head's own run of the new power-cut rig hung on its control and was cancelled at the job's limit. On the head there is no table.
- B2: CI is red.
- B3: `pin_carried` cannot fail for the reason it gives.
- B4: the power-cut judge reports a verdict against the daemon as the rig's own error.

D5 is the same fault as B4, in the bound course, and is best fixed with it. D6 is part of the fix for B1. Everything else is a suggestion or a gap in the tests.

I formed this view from `git diff origin/zfs-topology...3059f35`, design §5.2, §9 and D7, and the product code the pins rest on, before I read the description.

---

### Defects that block the merge

#### B1. The head's own power-cut run hung for two hours on its control and was cancelled, with no table

- **Where:**
  - `tests/kernel/powercut_check.py:501`: node B on the control prefix;
  - `tests/kernel/nodeb_check.py:316-377` (`snapshot_files`): the kernel import, the mount and an in-process read of the files;
  - `replay_check.run`: it uses `subprocess.run(timeout=)`, which kills a child at the timeout and then waits for it to exit.
- **Certainty:**
  - the hang and where it happened: certain, from the log and the artifact;
  - the mechanism: high, but not proven, because the rig keeps no kernel log.

**What happened.** Push run 47041021840, job 144029164592, ran on 26.04 with budget 8.
- The eight prefixes passed at about 4 s each, from 05:15:44 to 05:16:11.
- The log says `ctl_map at prefix 456` at 05:16:15. After that it prints nothing until the job's 120-minute limit cancelled it at 07:14.
- The step summary says "The rig did not get as far as a summary".
- The artifact's `prefixes/456-ctl/` shows that the control was built as intended: `intent_state taken_up`, `intent_named_at_start 0`, a delta of 507 blocks, and the publish `done`.
- It also shows that node B had fetched the image (`nodeb/img/nodeb.img`, written at 05:16). Nothing in the artifact was written after that.

**Why.** This time the cleared map lost MOS blocks, not only file data.
- `zdb -e -bbbbb skzcut` on the artifact's image aborts in userland at `zap_lookup(spa->spa_meta_objset, spa->spa_feat_enabled_txg_obj, ...) == 0 (0x34 == 0)`, `module/zfs/zfeature.c:293:feature_get_enabled_txg()`. That is a VERIFY on a checksum error in the feature ZAP.
- Node B's kernel steps have no bound that holds against a kernel thread that does not return. Those steps are the import, `zfs list`, the mount, the in-process read of the files, the umount and the export.
  - In the kernel, a VERIFY like this one is an SPL panic, which parks its thread for good.
  - `run(..., timeout)` then kills a child that cannot die and waits for it.
  - The in-process read has no timeout at all.
  - I cannot tell which of these steps it was. The rig keeps neither `dmesg` nor a stack.
- CLAUDE.md names this case: "A command on a suspended pool may never return and cannot be killed ... use `lim`".
- **It can happen again.** The three earlier controls, at prefixes 454, 479 and 481 on 9e90fa2, damaged file data only and were caught by EIO. Which blocks a cleared map loses depends on the interval. So far 1 of 4 controls has hung.

**Consequence.**
- On the head, gap (1) has no kernel result.
- A hang ends as "cancelled", which is neither a verdict nor exit 2.

**One possible fix.**
- Judge the control image in userland first. `zdb` can be killed, and `nodeb_check` already counts its abort on a damaged image as a catch (`ZDB_ABORT` with `damaged=True`, see D6).
- Import the control image in the kernel only when zdb has finished.
- Run the control's kernel steps under `lim`, and record a hang as a hang.
- After a hang, end the run without touching ZFS again. A parked import can keep the pool namespace's lock held.

#### B2. The `shellcheck` job in `ci.yml` fails on the head

- **Where:** `tests/kernel/powercut-rig.sh:93-94` and `tests/kernel/test_bound_record.sh:7`, with the reports at lines 45-47 and 53-55.
- **Certainty:** certain.
- **What fails:** the job (check run 144029105007) exits 123. It reports SC2329 ("This function is never invoked") at `powercut-rig.sh:94`, which is `cleanup()`. It reports it again at `test_bound_record.sh:45, 46, 47, 53, 54, 55`, which are the stand-ins defined inside `$( )`.
- **Why:** the runner's shellcheck reports SC2329 where 0.9 reported SC2317, and both lines disable only SC2317. I reproduced it with shellcheck 0.11 in CI's form (`git ls-files '*.sh' | xargs -r shellcheck`): exit 123 on the head, exit 0 on the base.
- **Contradicts:** the description says "shellcheck in CI's form: clean".
- **Fix:** the repository already does this in `c-repeat-rig.sh:125`, `control-rig.sh:249` and `bound-record.sh:53`. Write `# shellcheck disable=SC2317,SC2329` on both lines.

#### B3. `pin_carried` holds for any whole first commit, so it does not show that the abandoned seed's map reached the heir

- **Where:**
  - the claim: `tests/kernel/agent_bound_check.py:40-47`;
  - the pin: `agent_bound_check.py:166-181`;
  - the keys it reads: `tests/kernel/bound-record.sh:56`.
- **Certainty:**
  - the identity: certain, from the code;
  - the heir's state with the map dropped: shown in the store's model;
  - that the whole course would then pass: inferred from the uploader's code. I did not run it on a kernel.

**The identity.** `CutState::map_from` (`crates/skyzfs-local/src/inplace/state.rs:2477-2493`) returns `0..blocks` for any cut that `is_whole`, whatever its maps. So for a whole cut, `upload_blocks + upload_zero_blocks == DEV_BYTES / BLOCK` always holds on a volume with no holes. `pin_whole` already requires the first commit to be whole. `pin_carried` therefore adds nothing to `pin_whole`. The docstring's sentence "the blocks the pool's create wrote ... are on node B only through the seed's map that the cut after it took" is not what the pin tests.

**A failing scenario: the seed's map is dropped at the abandonment.** This is the case the course is meant to catch (D7: "at the bound that cut is abandoned and its map goes to the next").

1. **The heir.** I ran the store's model with its `ABANDONED_MAP_DROPPED` mutant and the steps Cut, Flushed, a write, Cut, Flushed, then writes up to the bound.
   - Correct store: the heir is `lo 0`, `is_whole_cut` true, and its map names 200 of 200 blocks.
   - With the mutant: the heir is `lo 1`, not whole, and its map names 1 block.
2. **The uploader.** After the thaw, `judge` in `crates/skyzfs-upload/src/check.rs:105-140` meets a cut that is not whole and has no row, and returns `Mismatch::NoRow`.
   - `driver.rs:596-601` then calls `abandon_all` and counts `upload_mismatches` and `upload_abandoned_at_mismatch`.
   - The next cut holds the whole volume, so the first commit has rule whole and `uploaded_whole 1`, with every block.
3. **The pins.**
   - `pin_whole` and `pin_carried` hold.
   - `pin_first_after` holds: U is read from the read before the first commit, which names the new cut, and its group is at or past T's createtxg.
   - `pin_published`, `pin_nodeb` and `ctl_digest` hold.
   - The course ends with exit 0.

**What would discriminate.** The status already has the keys.

- `upload_mismatches` 0 and `upload_abandoned_at_mismatch` 0 in every read from the thaw to the first commit. Add both to `BOUND_KEYS`; they are not in it now.
- U is a cut that was already held at the abandonment, that is, not newer than `cuts` in `status-frozen.txt`.
  - In the head's run of part b (job 144029147402), U is 40 and `status-frozen` reads `cuts 48`, `upload_mismatches 0`.
  - So the correct daemon would pass these pins today. The mutant would fail both: U is a cut taken after the thaw, and the mismatch count is 1 or more.

Either add those pins, or restate `pin_carried` as what it is: the whole cut read every block. In that case, drop the claim about the map from the docstring and the description.

**A question for the lead (scope).** In this course the seed is the volume's first cut, so the only part of the handover that matters is `lo`. A seed abandoned on top of a committed base, whose heir must go up as a delta, is the case where the map itself, and not only `lo`, decides what reaches the bucket. Gap (2) as written ("no uploaded cut that follows an abandoned cut has been imported on node B") is closed by part b. The handover of a delta's map is not shown.

#### B4. `powercut_check.py`: a verdict against the daemon comes out as exit 2, "the rig's own error, not a verdict"

- **Where:** `tests/kernel/powercut_check.py:570-578`, `:524-527`, `:653-664`.
- **Certainty:** certain. I ran cases (a) and (b) through `judge`. For (b), prefix 10 FAILED and the control at prefix 20 failed at import: the result was `pin_every_prefix FAILED`, `ctl_map ERROR`, exit 2. I ran case (c) through `main`, with the step for each prefix stubbed: prefix 10 FAILED at files, then prefix 11 `rig: import timed out`. The summary's heading was "the rig's own error, not a verdict", its only line was `rig ERROR`, and the exit was 2.
- **The rule broken:** `replay_daemon.verdict` says "A verdict against the daemon comes before the rig's errors". This judge breaks that rule in three ways.

(a) **No prefix can carry the control.** `choose_control` picks only a prefix that passed, so when the daemon fails every prefix, `ctl` is None. Then `judge` writes `ctl_map ERROR` and sets `code = 2`, after `pin_every_prefix FAILED` has set 1. I ran `judge` with three prefixes failed at node B: the result was `pin_every_prefix FAILED`, `ctl_map ERROR`, exit 2. The same holds when one prefix fails and the others passed but began the map anew. That is itself a daemon behaviour this rig exists to see.

(b) **The control is NOT BUILT.** `:576-578` sets `code = 2` over a FAILED pin. This happens, for example, when the control prefix fails at import, or when the daemon begins the cleared map anew.

(c) **A later prefix's rig error hides an earlier verdict.** `one()` raises `RigError` for any `rig:` stage (`:526-527`), and `main` catches it around the whole loop (`:662`).
- So if prefix k fails at `files` and prefix k+1's import times out, the run's lines are just `rig ERROR`, with no `pin_every_prefix` line, the heading "the rig's own error", and exit 2.
- An import that does not end, on a device the daemon serves, is the kind of failure a broken daemon produces after a power cut. `powercut-rig.sh:136` (`pool_step`) counts the same timeout as a verdict.

**What the workflow does with it.** `.github/workflows/skyzfs-powercut-rig.yml:159` turns 2 into "the rig itself failed ... this is not a verdict on the daemon", so a reader who follows CLAUDE.md ("Exit 2 is an error of the rig and not a verdict on the server") would rerun instead of looking at the daemon.

**Fix:**
- Let a failed prefix set 1 whatever the control does. `ctl_map` can stay ERROR in the table.
- Collect rig errors per prefix and go on, as `replay_daemon` does.
- Add unit tests for (a) to (c). None of the 40 tests covers a FAILED pin together with a missing control.

### Defects that should be fixed (not blocking alone)

#### D5. `agent_bound_check.py`: a daemon that never commits after the thaw is reported as the rig's error

- **Where:** `tests/kernel/agent_bound_check.py:274-277` and `:224-230`, and the unit test `tests/kernel/test_agent_bound_check.py:192-200`, which asserts exit 2 for it at line 198.
- **Certainty:** certain.
- **Scenario:** after the thaw the heir is never committed, for example because the handover leaves it unuploadable.
  - `first_commit` returns `keys None`, so `premise_seen` is ERROR (rc 2).
  - `pin_published` is FAILED (rc 1), and `max` keeps 2.
- **Fix:** make `premise_seen` a premise only when a commit was seen, and change the test to expect 1.

#### D6. The control prefix's node B is judged with `damaged=False`

- **Where:** `tests/kernel/powercut_check.py:501`.
- **Certainty:** certain about the code path. The head's run (B1) shows that the control can damage the MOS, so this case is not far-fetched.
- **Scenario:** the cleared map loses only blocks that the due files do not read, so `files` passes, and `zdb` aborts on the damaged image. With `damaged=False`, `nodeb_check.NodeB.verify` raises `RigError` (`nodeb_check.py:302-310`), and the run ends with exit 2 instead of `ctl_map CAUGHT`.
- **Fix:** pass `damaged=(CTL_HOOK in hooks)`, as `nodeb_check`'s own controls do (`nodeb_check.py:461-493`).

### Gaps in the unit tests

I ran textual plants one at a time and restored each. 29 plants were tried; the unit tests caught 24.

| Plant | Where | Missed because |
|---|---|---|
| `files_verdict` ignores a file that differs (`if missing or differ` to `if missing`) | `powercut_check.py:305` | The only test of a difference also has a missing file. |
| `PowerCut.serve` skips `s3_reset` | `powercut_check.py:372` | Not tested. Without it, each prefix starts on the bucket the previous prefix's publish left, which is not a power cut. |
| `serve` uses the kernel's boot id | `powercut_check.py:391` | Not tested. Nothing asserts that each prefix gets a new boot id and an empty run directory. |
| The `taken_up` count dropped from `obs_rules` | `powercut_check.py:563` | INFO line only. |
| `ctl_digest` counted as caught at any stage | `agent_bound_check.py:311` | No test has the control caught at a stage other than files. |

Two of these carry the question "is each prefix the node after a power cut": the bucket reset and the new boot id. Neither has a test. A small test of `serve`'s setup, with `run` stubbed, would pin both.

**Caught by the tests:**
- in `clear_map`: no reseal, nothing cleared, the page number cleared, and the wrong CRC polynomial;
- in `choose_control` and `control_verdict`: the control chosen without `taken_up`, caught at any stage, built without `named_at_start 0`, and a MISSED control that is not a verdict;
- the due files without the fsync marks, a commit in the interval, flushes from before the freeze, and a failed prefix counted as ok;
- `in_boot` without private propagation;
- in `pin_carried`: the zero blocks ignored, and the pin always holding;
- the cut number in `pin_first_after`, U taken from the commit read, the abandonment count, the rule in `pin_whole`, `damaged=True`, and `agent_check`'s arguments;
- in `bound-record.sh`: writes that go on past the abandonment, a freeze after the pool, and a sparse volume in `abound`.

### Answers to what was asked

**(1) Is each prefix the node after a power cut?** Yes, as far as the code goes, and nothing in it is more lenient.

- **The disk** is the lower log replayed to the prefix under a snapshot, and its file system is mounted with its journal replayed.
- **The bucket** is restored from the copy made at the freeze (`s3_reset`). Since the store is down for the whole interval, that is the bucket at every prefix in it.
- **The boot** has a new uuid4 boot id and an empty run directory under `/run`, so `cuts.state` is gone as after a reboot.
- **The `in_boot` trick:**
  - It is sound. `unshare -m --propagation private` keeps the bind mount out of the host's namespace, and the `&&` chain means a failed bind fails the command instead of reading the kernel's id.
  - Status then gives no counters, which is `rig: status`. That is an honest rig error.
  - `detach`'s result is ignored in the `finally`. That is acceptable for cleanup.
  - It hides no failure. Its weakness is that, as said above, nothing pins it.

**(2) Is `clear_map` the wrong rule it claims to be?** Yes.

- **What it models.** It clears bits [8, 4092) of every bit page and reseals the CRC-32C over [0, 4092). The test's check value is 0xE3069283. The daemon takes the map up, and `control_verdict` requires `intent_named_at_start 0`. So the control is exactly a daemon that wrote into regions without setting their bits, or that lost them.
- **It fails for the right reason.** The first delta after the start omits the interval's blocks. On both 26.04 images, node B read EIO from the files and 8 of 172 or 175 copies failed their checksum.
- **A correct daemon passes:** every real prefix passed on both images.
- **When the damage reaches the MOS, the check hangs instead of catching (B1).** That is a fault in how the control is judged, not in what it models.
- **Two limits:**
  - It clears every bit, so it shows that the map is load-bearing, not that a single missing region is found.
  - `CAUGHT` accepts a failure at any node B stage. Requiring `files` or `copies` would make it exact.

**(3) Does `pin_carried` show that the seed's blocks reached the bucket?** No. See B3.

**Exactness of the tables in both directions:**
- `ctl_digest` is exact: caught at files only.
- `ctl_map` is exact in that it requires node B. It is loose in that any node B stage counts.
- There is no `EXPECTED` table for either new rig. The judges' lines are the table. Apart from B4 and D5, a missing line comes with an exit code that says why.

### Suggestions and scope (not defects)

- **Prefixes are only at the lower disk's flush boundaries and the marks.** The ordering rule the intent map rests on (§5.2: a region's bit "is made durable before the first write into a region that was clean") is about states *between* flushes, and the rig never checks one.
  - Take a daemon that wrote the data first and the bit after, within one flush interval. It would pass every prefix this rig checks.
  - The replay rig's full budget checks every record prefix, through `skyzfsd`, but with no uploads.
  - A budget that adds prefixes between flushes, in completion order, would cover it.
- **The store is down for the whole interval.** So the rig shows a power cut with cuts held and none committed. It does not show:
  - a cut in the middle of its upload;
  - the clearing of bits behind a commit inside the interval.
- **The power-cut rig runs on 26.04 and 26.04-arm only, and only by dispatch or a push of its own files.** The description says so. Part b of the agent rig has run on 26.04 amd64 only.
- **The pool has no log device** in either new course.
- **An import that times out is a rig error.** `powercut_check.py:448-449` makes it one (`replay_check.stage`), while `powercut-rig.sh:136` makes it a verdict. The precedent is shared with the replay rig, but within this PR the two halves disagree.

### How I checked

- **Unit tests,** as root and as an unprivileged user, with no bytecode cache: all pass. That covers `test_powercut_check.py`, `test_agent_bound_check.py`, `test_agent_check.py`, `test_nodeb_check.py`, `test_bound_record.sh`, `test_cut_record.sh` and `test_agent_record.sh`.
- **Static checks:** `bash -n` passes on the new scripts, the Python parses, and the workflows parse as YAML.
- **shellcheck:** 0.11 reproduces CI's failure (B2).
- **The store's model,** with and without `ABANDONED_MAP_DROPPED`, for B3.
- **`zdb` in userland** on the control image from the head's power-cut artifact (artifact 15695545389, `prefixes/456-ctl/nodeb/img/nodeb.img`), for B1. `-u` reads txg 25, and `-bbbbb` aborts at `feature_get_enabled_txg`.
- **`judge` and `main` with stubbed prefixes,** for B4.

### CI on the head (the tables, not the colour)

These are the head's own runs. I read each job's table or verdict lines, from its log or its artifact's `summary.md`.

**`ci.yml`:**
- `shellcheck`: **failed**, exit 123 (B2).
- `test`, `lint`, `unit-arm64`, `s3-backends` and `chart-lint`: passed.
- `skyzfs-ci` was cancelled, as it is while a pull request is open.

**The new courses:**
- **Agent rig part b, the bound course, 26.04 (job 144029147402): exit 0.**
  - `premise_first_cut`, `premise_abandoned` and `premise_seen` ok; U is cut 40.
  - `pin_published` ok. `pin_first_after`: cut 40, group 60, createtxg 13.
  - `pin_whole` ok. `pin_carried`: 131072 + 0 of 131072 blocks.
  - `pin_nodeb`: 16 files, 2054 blocks, 2202 copies. `ctl_digest` caught at files.
  - `obs_bound`: the abandonment after 8 files; 30937088 bytes of copies afterwards against a bound of 268435456; T named published 9 s after the thaw.
  - From the artifact: `status-frozen` has `cuts 48`, `cuts_abandoned 1`, `upload_mismatches 0`. After the thaw, `upload_cut 40` is read, then the first commit, whole. This run took the correct path, but no pin requires it (B3).
- **The power-cut rig, push run, 26.04, budget 8 (job 144029164592): no table (B1).**
  - The eight prefixes passed in the log, then the control hung.
  - The job was cancelled at its 120-minute limit, and the summary says "The rig did not get as far as a summary".
  - I could not read a judge's table for the head, because the rig did not write one.

**The rigs this PR's paths trigger (shared libraries, no daemon change):**
- Agent rig parts a1, a2, d, f, fz, k, r and rt: worst exit 0 each.
- Cut rig on the reference, 24.04, 24.04-arm, 26.04 and 26.04-arm: worst exit 0 each.
  - Controls as expected, for example `ctl_early` and `ctl_withheld` CAUGHT in each recording, and `ctl_later` CAUGHT or NOT BUILT, as allowed.
- Cut rig on the daemon, 26.04, 26.04-arm and 26.04-upload: worst exit 0, every check line PASS.
- Daemon rig, 24.04 and 26.04 on the daemon and the stand-in, and 26.04-arm on the daemon: each judge says "Every pin and every control is as the table `EXPECTED` ... has it". `pin_failed_volume_while_a_request_is_held` is WAITING, as expected.
- Replay rig through `skyzfsd`, 24.04 and 26.04: no failed prefix.
  - 122 of 2162 and 122 of 2223 record prefixes checked (the pull-request budget), with every fsync and sync mark.
  - Every control as expected.
  - Not design §9's every-prefix criterion, and the summary says so.
- Replay rig on the reference, both layouts: every control as expected. The write-into-a-hole jobs on 24.04 and 26.04: no violation.
- Kernel probe 24.04 and 26.04, and the probe against its flag: passed. The 24.04 `zinject_flush` line is an observation.
- Node B, restore and publish rigs: passed, with every control caught at its stage.

### What each result shows against §9

- **The power-cut runs.**
  - **What they show:** the full dispatch at 9e90fa2 (run 47039810890; 18 and 16 prefixes, every flush boundary of the interval) shows "a power cut in the middle of an interval" for one pool layout (whole pool, no log device), with cuts held and the store down. At each flush boundary the node starts, imports with every fsynced file, publishes, and node B verifies every copy.
  - **What they do not show:** states between flushes; a power cut during an upload; Ubuntu 24.04; a pool with a log device.
  - The head's own run differs from 9e90fa2 only in a line's wording, and it left no table (B1). So this evidence stands on 9e90fa2 and on no run of the head.
- **Agent rig part b.**
  - **What it shows:** "an uploaded cut that follows an abandoned cut, imported on node B", which is gap (2) as written, with the copies of the abandoned seed let go. The bound was 256 MiB, and 30.9 MB of copies were held after the abandonment.
  - **What it does not show:** that the abandoned cut's map is handed to the next (B3). Its only effect here is `lo`, and the run's tables cannot tell the handover from an abandon-all and a fresh whole cut. Not on arm64 or 24.04.

---
_Generated by [Claude Code](https://claude.ai/code)_
