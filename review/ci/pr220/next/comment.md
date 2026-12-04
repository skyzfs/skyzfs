## Next look at #220: 8264dc214c6c3e9188c4ea20c9e93f9e0cfd9c3f

**Verdict: S1 and N1 are fixed, and the docstring is now true. Nothing from my review blocks. CI is green at this head, after one rerun of the cache rig's ubuntu-26.04 job, and nothing is still running. It can merge once the author has answered the open P2 inline finding at `cache_check.py:631` (below). As I read the code that finding is right, and the fix is small.**

- **What changed since 557f2af.** One commit, 8264dc2: `tests/kernel/cache_check.py`, 7 lines in and 4 out. I read `git diff 557f2af 8264dc2` before the [answer](https://github.com/skyzfs/skyzfs/pull/220#issuecomment-7401628057).
- **S1: fixed, and true.** For each kill point, the docstring at `cache_check.py:90-94` names whose row is read. It agrees with the hook's definition, with the course, and with every row on the kernel at this head (below).
- **N1: fixed.** `nodesc_facts` reads `seed-row.txt` once. The file's longest line is now 120 characters (line 567).
- **N2** is left as I asked.
- **The busy export came back.** Attempt 1 of the cache rig's ubuntu-26.04 job failed in `clkill` on "cannot export 'skzcut': pool is busy", the rig's own error, exit 2. Attempt 2 passed. #222 retries this export.
- **One open finding from another reviewer:** the P2 inline at `cache_check.py:631`, posted on this head. It needs the author's answer before the merge (below).

---

### S1: the docstring against the rig

The docstring now reads: "serve 1's last at put:1 and pending:1, serve 2's first at swap:1 and advance:1, one of serve 2's in ckill … at the end (end-row.txt, serve 3's last)". Each part checks out:

- **put:1 and pending:1.**
  - `put:N` fires once the Nth segment PUT has landed (`bins/skyzfsd/src/kill.rs:6-8`). `pending:N` fires once the map's header that records the cut as pending is synced, before the commit that swaps head (`:22-25`).
  - So no commit of serve 2's has landed, and the row is serve 1's last.
  - Serve 1 is stopped at rest: `drain … idle` and then `cache_stop 1` (`cache-record.sh:211-213`), after the course has seen it upload (`:203`).
- **swap:1.** It fires once the first commit has landed (`kill.rs:9-11`, `cli.rs:796-798`), so the row is serve 2's first.
- **advance:1.**
  - It counts every advance, including one that a check makes when it finds head at the pending cut's commit (`kill.rs:26-29`).
  - Serve 1 stops with nothing pending, so serve 2's first advance is the one after its first commit, and the row is serve 2's first.
- **ckill.** The rig kills serve 2 once its status counts an upload (`cache-record.sh:219-220`), so the row is one of serve 2's.
- **The end.** `end_row` reads after the export and the drain of serve 3, until two reads agree, so the row is serve 3's last.

On the kernel at this head, `head_at_kill` gives:

| course | 26.04 (attempt 2): head at the kill | its parent | serve 2's base | 26.04-arm: head at the kill | its parent | serve 2's base |
|---|---|---|---|---|---|---|
| cput | `a60a47797acc` | — | `a60a47797acc` | `8fb46747e53b` | — | `8fb46747e53b` |
| cpend | `b88860f1090d` | — | `b88860f1090d` | `24e9a7a1a73f` | — | `24e9a7a1a73f` |
| cswap | `29ebfaa090ad` | `cccc562d2fc5` | `cccc562d2fc5` | `09cf6e45137d` | `4927a3930535` | `4927a3930535` |
| cadv | `14b12dd5fe1d` | `3c7925facb67` | `3c7925facb67` | `5fc1a7489ade` | `26ebdcd2df30` | `26ebdcd2df30` |
| ckill | `23f84bcc8180` | — | `6acf6d8f9bba` | `ca2498619fb8` | — | `4e3dd5a75e16` |

- **One edge, no change asked.** `put:N` counts segment PUTs only. A cut of serve 2's whose blocks were all zero would commit with no PUT, and `put:1` would then fire after a commit of serve 2's. The course's writer writes random data, so this does not arise.
- **The description** says the same as the docstring.

### N1 and the refactor

- **Same reads as before.** `seed_row = text(cdir, 'seed-row.txt')` is the same read as before, with the same `must`. It now comes before `moved.txt` is read, so a run missing both files names `seed-row.txt` first. That is harmless.
- **The refactor is covered.** Reading `seed_row` from `nodesc-row.txt` instead fails 4 tests. I restored the file and cleared the bytecode caches after.
- **Nit.** The paragraph at `cache_check.py:90-97` was not reflowed: "version 3 and name a" stands alone on line 94.

### The open P2 at `cache_check.py:631`

The finding: "Bind the version 3 row to the head being checked." I checked it against the code, and both halves hold:

- **A row with no head reads ok.**
  - In `judge_row_v3`, `None` is not the seed's head, so the token alone decides.
  - The end row's head is read nowhere else: `base_is_head` takes the end log's commit (`cache_check.py:387`).
  - So a node B row read with no `head` line passes `end_row_v3`.
- **Nothing compares `row_commit` with `head`.**

**On the kernel, every row already meets the stricter rule.**
- I read the three artifacts of run 47268916516: ubuntu-26.04 attempts 1 and 2, and ubuntu-26.04-arm.
- All 30 rows, at the kill and at the end of the five kill courses, have a head, and `row_commit` equals it.
- At the kill no daemon runs (`serve_end` comes before `nbrow`). At the end, `end_row` reads until two reads agree (`cut-record.sh:1197-1210`). So a torn read is not expected at either point, and no retry is needed.

**My view.** It is worth the small fix: ERROR where the row has no head, and FAILED where `row_commit` is not head. It does not change what any run has shown. Either way, the author answers it before the merge.

### Tests, run locally at 8264dc2

With bytecode caches cleared before and after:

- `test_cache_check`: 65 OK;
- `test_clone_check`: 57 OK.

### CI at 8264dc2

**Cache rig, [run 47268916516](https://github.com/skyzfs/skyzfs/actions/runs/47268916516):**

- **ubuntu-26.04, attempt 1: failed, exit 2.**
  - Every course but `clkill` was checked with exit 0.
  - `clkill` hit the rig's error: `zpool export skzcut failed (status 1)`, "cannot export 'skzcut': pool is busy".
  - It came after the read-only import of the `manifest` clone, the seventh in the course. At 557f2af it was the first, `again`.
- **ubuntu-26.04, attempt 2: green**, worst exit 0, every course checked exit 0.
- **ubuntu-26.04-arm: green**, worst exit 0.
- **The verdicts are the same on both green jobs, and the same as at 557f2af:**
  - cput, cpend, cswap and cadv: 18 ok, 1 INFO, 1 CAUGHT each;
  - ckill: 17 ok, 2 INFO, 1 CAUGHT;
  - cnodesc: 6 ok, 1 INFO, 1 CAUGHT;
  - clplain: 11 ok, 1 INFO, 2 CAUGHT;
  - clkill: 55 ok, 1 INFO;
  - clrefuse: 9 ok, 1 INFO.
- **The new lines.** Every `kill_row_v3` and `end_row_v3` reads ok with its own token. `nodesc_row_v3` is ok, and `ctl_row_v2` reads CAUGHT.

**The busy export.** Two of the last three ubuntu-26.04 jobs of this rig failed on it, each time in `clkill`, at a different clone. No arm64 job has had it. It is not in this pull request's code. #222 retries it.

**The other runs:**
- **Node B's rig** [47268916435](https://github.com/skyzfs/skyzfs/actions/runs/47268916435): green on both images.
- **`ci`** [47268916432](https://github.com/skyzfs/skyzfs/actions/runs/47268916432): `lint`, `test`, `unit-arm64`, `shellcheck`, `s3-backends` and `chart-lint` green.
- **`coverage`** [47268916564](https://github.com/skyzfs/skyzfs/actions/runs/47268916564) and **`e2e`** [47268916479](https://github.com/skyzfs/skyzfs/actions/runs/47268916479): green.

**The cancellations hold.** The author's comment lists them: the agent, publish, daemon, replay, restore and cut-daemon rigs, the kernel probe, and the cache rig's push run. It is the same set as at 557f2af, and since then only `cache_check.py` has changed, which only the cache rig and the unit jobs run.

**Nothing is still running at this head.**

---
_Generated by [Claude Code](https://claude.ai/code)_
