## Next look at M2.T4 (#190): head 0caa1ea

I read `git diff 7046aa3 0caa1ea` (tests/bench only) against the [first review](https://github.com/skyzfs/skyzfs/pull/190#issuecomment-7332428056), the [answers](https://github.com/skyzfs/skyzfs/pull/190#issuecomment-7332877030) and premise (e) as the lead ruled it. Line numbers are at 0caa1ea.

**Verdict: nothing blocks the merge.** B1 and B2 are fixed as asked, and (e) is the lead's list, implemented exactly. G2, G3 and the nits are fixed. What remains:
- G4, a gap that needs the lead's word: settings outside (e)'s list still let a false HOLDS through;
- two small nits, N6 and N7.

CI is green on the head, every job included.

### Outcome of each earlier finding

- **B1: fixed.** `agent_noise.py:176-197`.
  - The first review's example now gives NO VERDICT. That example is N 50, 51, 52 and 62 ms (the 62 ms row's daemon pid changed in its window) against A 62, 62, 63 and 63 ms. The reason given is "(e) row 8 (zfs-skyzfsd [N8]) was not a window of one daemon that uploads: its daemon was not shown to be the same at the window's two ends (pid 4242 and 9999)".
  - The same row with no uploads and 2 clients gets two reasons, each naming it. The original eight rows, with the fourth N row at 51.5 ms, still FAIL.
  - Every premise only adds to `why`, and a verdict is given only when `why` is empty (`:227-228`). So a premise failure is always NO VERDICT, never FAILS or HOLDS.
- **B2: fixed.** `:198-203`, `:232-254`.
  - The machine is (d)'s field: boot id and host name (`topology-bench.sh:3104`). It is set only when every row shares it. A job without one machine is already NO VERDICT under (d) and counts no machine.
  - The same directory twice, and two directories of one machine, each give NO VERDICT with "one runner counted twice". Tests cover both.
  - Keeping a duplicate's FAILS is right: the criterion fails where it fails on any runner, and FAILS is not counted, so nothing is counted twice.
- **G2: fixed.** The agent runs with `--every-s 60` (`topology-bench.sh:2016`, pinned by the beside test). (b)'s floor is the criterion's minute (`agent_noise.py:116-123`), and a tick other than 60 is NO VERDICT (`:134-136`). There is one nit, N7.
- **G3: fixed.**
  - A line at either edge of the window counts and one just outside does not; both edge plants are caught.
  - `asked` is asserted.
  - `rc=0; wait ... || rc=$?` is tested under `set -e`, and the old line is caught.
  - One overclaim remains, N6.
- **Nits N1 to N5: fixed.**
  - N1: a NaN, infinite or bool p99.9 counts as no p99.9.
  - N2: the wait after SIGKILL is bounded at 30 s, then `agent_exit not ended ...` is written with no `wait`.
  - N3: the comment matches the run.
  - N4: the description says 45 tests, and CI ran 45.
  - N5: the header's lines 344-352 say the check compares the refs as named.

### Gap (not blocking; a decision for the lead)

**G4. The row records settings that (e) does not compare, and each of them lets a false HOLDS through.**
- What I ran: N rows at 11, 11.5, 12 and 11.2 ms against A rows at 13.5, 13.5, 14 and 14 ms FAIL (noise 1.0, delta 2.4). I then put row 8, an N row, at 13.8 ms and gave it one of the settings below. Each time the result is **HOLDS**, with no reason given (noise 2.8, delta 2.0).
- **An N row that takes the benchmark's own snapshots.** An entry with `TB_SNAP_MODES=sync` runs `zfs snapshot -r` every `TB_SNAP_INTERVAL` (60 s) inside its window (`topology-bench.sh:2694-2700`, `:3501-3503`). Its row says `snap.mode` `zfs`. That is a snapshot every minute in the row without the agent.
  - Only A rows refuse a snapshot mode (`:1163`).
  - `bracket.enclose` already passes over model rows that have snapshots (`bracket.py:77`).
- **A seed row.** An entry with `TB_SKZ_UPLOAD_FROM_LOAD=window` (or `=1`) seeds the volume in or just before its window.
  - `bracket.not_uploading` returns None, by design, for a row whose seed committed inside its window, although that row's lease was `none` at the window's start. The docstring's account of the check (`agent_noise.py:17-20`, "the lease held under one epoch") is therefore not what is checked for that row.
  - `bracket.seed_row` says such rows are not in design §9's median: the lead's decision on #132.
- **The daemon's other start settings** in `skyzfsd.info`: `mem_max` (`TB_SKYZFSD_MEM`), `create_args` and `upload_from_load`.
- **The A rows' `agent.keep`.** The lead ruled 2. Three A rows with keep 60 (no retire in their windows) also turn a FAILS into a HOLDS.
- How likely: each case needs a sequence entry that names the setting. The round's entries, as the description gives them, name none, so I see nothing wrong with the round's rows.
- Suggested, if the lead agrees:
  - make `snap.mode != 'none'` and `bracket.seed_row(r)` reasons under (e), since both have precedent in `bracket.py`;
  - add `info.mem_max`, `info.create_args` and `info.upload_from_load` to `SAME`;
  - require the same `agent.keep` on every A row;
  - correct the docstring's account of `not_uploading`.
- Settings that the row does not record cannot be checked by the judge at all. These include `TB_SCALE`, `TB_WARMUP`, `TB_SHARED_BUFFERS`, `TB_PG_CONF` and `TB_ZFS_*`; only the entries can keep them alike.

### Nits

- **N6. "Safe under set -e" (`topology-bench.sh:2049`) holds only for an agent that is still running.**
  - What happens: if the agent has already ended, `kill -TERM "$SKZ_AGENT_PID"` (`:2038`) fails and ends a `set -e` shell before `agent_exit` is written. I ran the beside test's ended agent (the stand-in with its `die` file) through start and stop inside `(set -e; ...)`: the subshell exits 1 at that line.
  - Why it is safe today: the one caller, `teardown_topology`, runs `set +e` first (`:1493`).
  - Suggested: add `|| true` on the `kill -TERM` and on the `kill -9` at `:2042`, and run the beside test's ended-agent case under `set -e` too.
- **N7. The row's `every_s` is a constant of the row code** (`'every_s': 60`, `topology-bench.sh:3137`). It is not read from the agent or from the skzinfo line.
  - So the tick check at `agent_noise.py:134-136` can only fire on a row someone writes by hand.
  - What turns a slower tick into NO VERDICT is the floor of 9 publishes in 600 s. The answer's "a row whose agent ticked otherwise is NO VERDICT" holds through that floor, not through the field.
  - Nothing is wrong while `--every-s 60` is a literal pinned by the test. A comment saying so would do.

### How I checked

- **Tests at 0caa1ea:**
  - `python3 -I tests/bench/test_agent_noise.py`: 45, OK.
  - `python3 -I tests/bench/test_embedded_python.py`: 9, OK.
  - `bash tests/bench/test_agent_beside.sh`: all passed.
  - shellcheck: nothing new.
- **Plants:** 37, one at a time, each restored; 34 caught.
  - Caught: each part of (e); the upload checks; the machine and the count of machines, including a duplicate's FAILS and its verdict; the tick and the floor; `isfinite` and `bool`; both window edges; `asked`; the old `wait` under `set -e`.
  - Survived: the three plants on N2's 30 s loop. Testing it needs an agent that outlives SIGTERM by 120 s, so like the 150 s bound it is left untested, which I accept.
- **Probes of the judge, beyond B1's example:**
  - A key missing from one row counts as a difference, a stricter rule than `bracket.unlike`'s; missing from every row, it compares equal.
  - `upload` `{}` or `skyzfsd` None counts as a row that does not upload.
  - Rows of one kind only fail on the count.
  - The build string carries the binary's sha256, so two refs of one commit differ. That is the safe direction.
  - A duplicate turns an otherwise SHOWN set into NO VERDICT, with the reason, rather than being dropped. That is what the first review asked for.
  - In hand-made files only: `True` and `1` compare equal in `SAME`, and a NaN `duration_s` raises in `floor_published`. No change asked.
- **The real rows of [run 46787354557](https://github.com/skyzfs/skyzfs/actions/runs/46787354557):**
  - Both have the same build and `info.serve_args` `''`; each row's own `serve_args` names its own volume.
  - The head's judge gives NO VERDICT for the count only and names the machine. Given twice, it says "one runner counted twice". No (e) reason fires on real rows.
  - The row code did not change in this delta, so this judge applies to the rows of the round dispatched at 7046aa3. I did not wait for that round; it was still running.
- **CI at 0caa1ea:**
  - All green: `lint` (shellcheck clean, and the three suites with the counts above), `test`, `unit-arm64`, `coverage`, `e2e-tier-a`, `s3-backends` and `chart-lint`.
  - Codex has posted nothing.

### Question for the lead

**Q2 (G4).** Should (e) also cover these four cases?
- an N row with snapshots (`snap.mode` other than `none`);
- a seed row (`bracket.seed_row`);
- the daemon's `mem_max`, `create_args` and `upload_from_load`;
- the A rows' keep.

None of them affects the round as described. They would close the remaining ways one entry's setting turns a FAILS into a HOLDS.

---
_Generated by [Claude Code](https://claude.ai/code)_
