## Look at #222: ae69ee0d15eb06d5e4c9340cf39be6d95e612cfe

**Verdict: one defect blocks the merge. CI's `shellcheck` fails at this head, on a line of the new test (B1). With that fixed, and the rest of CI green on the new head, this can merge. I would fix D1, a one-line guard, in the same push.**

- **B1 (blocks).** `shellcheck` fails at this head, on SC1010 at `tests/kernel/test_cut_record.sh:823`. Quoting one word fixes it.
- **The retry hides nothing a course pins.**
  - No caller of `export_pool` expects the export to fail.
  - The match is exact on ZFS 2.2.2 and 2.4.x: only the export ioctl's EBUSY is retried. A hung writer, a process or a mount left in the pool fails at the unmount, with other words. A suspended pool fails at the limit or with other words. Neither is retried.
  - A holder that stays gives the same rig error, up to 15 s later. Its exit status is unchanged, and the message only gains a suffix that nothing parses.
- **D1 (does not block).** `export_held` can end the recording under `set -e` (`fuser` at `cut-record.sh:352`). There is then no second try, no `rig_error` and no `ON_RIG_ERROR`. The [P2 inline finding](https://github.com/skyzfs/skyzfs/pull/222#discussion_r4795643886) posted on this head says the same, and I agree with it. One detail differs (D1).
- **Four suggestions and three nits.** None blocks. The first: the test does not pin the narrow match. With `grep -q 'busy'`, the word the replay rig and `cut_check.py` use, every test still passes.
- **The busy export came back** in the cache rig at #220's head, [run 47268916516](https://github.com/skyzfs/skyzfs/actions/runs/47268916516) attempt 1, ubuntu-26.04, in `clkill` again. So two of the last three 26.04 jobs of that rig failed on it. At this head the cache rig passed on both images and no export was busy, so the retry has not yet run on a runner.

---

### Findings

#### B1 (defect, blocks the merge). `shellcheck` fails on the new test

- **Where:** `tests/kernel/test_cut_record.sh:823`:

  ```bash
  { export_pool 2> /dev/null; echo -n done >&3; } 3>&1
  ```

- **CI.** `ci` [run 47270701342](https://github.com/skyzfs/skyzfs/actions/runs/47270701342), job `shellcheck`, failed with exit 123: "SC1010 (warning): Use semicolon or linefeed before 'done' (or quote to make it literal)". It is the job's only finding, so this line alone fails it.
- **Locally**, shellcheck 0.9.0 reports the same warning at 823:45. The description says "no new finding beyond 26 more SC2317 notes", which misses it.
- **Fix:** `echo -n 'done' >&3`. The expected strings stay as they are. I checked that quoting clears the warning.
- **Certainty:** certain.

#### D1 (defect, low; does not block). `export_held` can end the recording under `set -e`

- **Where:** `tests/kernel/cut-record.sh:352`:

  ```bash
  users="$users$m: $(lim 30 fuser -vm "$m" 2>&1 | tail -n +2 | tr -s ' \t\n' ' ' | cut -c1-300); "
  ```

- **Why it can fail:**
  - Each recording runs under `set -euo pipefail`, in the subshell of the main loop (`cut-record.sh:2295-2299`).
  - With `pipefail`, the substitution's status is `lim`'s, which is fuser's. An assignment whose substitution fails ends the shell.
  - `fuser -vm` returns 1 for a path that no longer exists ("Specified filename … does not exist."). `lim` returns 124 when it stops fuser at 30 s. On a live mount with no users, psmisc 23.7 returns 0, because it lists the "kernel mount" entry.
- **Scenario:**
  - At a refusal, `/proc/mounts` still lists a mount of the pool. `pool_mounts` takes snapshot mounts in for this case: `skzcut@ct` on `/skzcut/.zfs/snapshot/ct`.
  - The mount is gone when fuser looks, or fuser hangs for 30 s.
  - Then `export_pool` ends with status 1 (or 124). It ends before the line in `export-busy.tsv`, without a second try, and without `rig_error`.
  - The main loop records "a command failed (status 1)" and exit 2.
  - A course's `ON_RIG_ERROR` never runs (`cache_judged`, or the judging of the agent courses). So verdicts that a course found before the export are not judged.
- **Shown.** I ran the PR's `export_pool` and `export_held` with the real `lim` and `fuser`, a `zpool` that says "pool is busy", and a `pool_mounts` that gives a path that is gone. The script ended with status 1. It left only `export.err` and no `export-busy.tsv`, and it tried once.
- **Fix:** `$( { lim 30 fuser -vm "$m" 2>&1 || true; } | tail -n +2 | …)`, and the same guard on anything else in `export_held` that can fail.
- **Certainty:** certain of the mechanism. I am unsure how often it can happen. The export unmounts the pool's file systems before its ioctl (`zpool_disable_datasets`), so at a "pool is busy" refusal `mounts` will usually be empty, and then fuser does not run at all.
- **The P2 inline at this line** found the same, and asks for the same guard and a case in the retry harness. One detail differs. It says `fuser -vm` exits 1 when it finds no user. With psmisc 23.7, a live mount with no users gives 0, because of the "kernel mount" entry. The exits that end the recording are 1 for a path that is gone and 124 at the limit. The fix is the same either way.

### Suggestions

#### S1 (suggestion). Pin the narrow match in the test

- The narrow match is what makes the retry safe, and no test holds it. With `grep -q 'busy'` or `grep -q 'is busy'` at `cut-record.sh:328`, every test passes.
- `busy` is the word `replay_check.py:1383` and `cut_check.py:253` match on. A later change that aligns the shell with them would retry the unmount's "cannot unmount '/skzcut': pool or dataset is busy" without a test noticing. That text means a writer or process with a file open in the pool: the case that must stay the rig's error at once.
- **What I suggest:** one more case in `exports`, `"1:cannot unmount '/p': pool or dataset is busy"`, expecting `rig_error … (status 1)` at once. Perhaps also `"1:cannot export 'p': pool I/O is currently suspended"`.

#### S2 (suggestion, low). `ps` runs with no limit

- **Where:** `cut-record.sh:354`.
- **Why.** `ps -eo …,args=` reads every process's `/proc/PID/cmdline`, which waits for that process's mmap lock. A process stuck in a page fault (on a suspended pool, or on a ublk device with no server) can hold that lock with a writer queued behind it. The read is killable, but it has no limit.
- **The replay rig and `cut_check.py`** run the same `ps` under a 30 s limit (`replay_check.py:1418`, `cut_check.py:255`).
- **What I suggest:** `lim 30 ps …`.

#### S3 (suggestion). Nothing reads `export-busy.tsv`

- A busy export that cleared leaves a line in the job log and a file in the artifact. No check and no summary says it happened.
- The replay rig prints "Busy exports: N" in its summary, and `cut_check.py` gives `obs_export_refusals` (#145's S3).
- **What I suggest:** a count in `cut_summary.py`, or in each course check's results. A follow-up is fine.

#### S4 (suggestion, low). Parts of the new code that no test exercises

Each of these plants passes every test:

- dropping `cat "$err" >&2`, so zpool's own words no longer reach the log;
- dropping the filter on ZFS commands in `export_held`;
- dropping the `fuser` call.

The `export_held` test uses a pool with no mounts, and it cuts the "ZFS commands" field with `sed`. A fixture `/proc/mounts` and a stand-in `ps` would cover them. This would also be the place to test D1's fix.

### Nits

- **N1.** "busy 1 times before" (`test_cut_record.sh:836-837`). "busy once before", or "busy at 1 try before", reads better.
- **N2.** The match is on translated text (`dgettext`). As far as I know no catalog ships for ZFS's text domain on these images, and the runners use C.UTF-8. `LC_ALL=C lim 120 zpool export …` would make it certain at no cost.
- **N3.** The title does not start with a work package id, as CLAUDE.md asks.

---

### What the retry can hide

**Who calls `export_pool`:**
- `cut-record.sh` at about fifty sites, `agent-record.sh` at 3, `cache-record.sh` at 3, `clone-record.sh` at 3, `restore-record.sh` at 1 and `bound-record.sh` at 2.
- They run in the cut, cut-daemon, agent, cache, node B, publish and restore rigs.
- Every caller treats a failed export as the rig's error. None expects it to fail.

**Where an export's result is itself what is recorded or judged,** the script calls `zpool export` directly, and none of these calls changes:
- `agent-record.sh:1018`, after the rig's error;
- `failed-volume-obs.sh:325-351`;
- `held-pool-obs.sh:271` and `:381`;
- `daemon-rig.sh`, the failed-volume and held-request courses among them;
- `ublk-probe.sh`.

**What each failure says** (libzfs source, tags zfs-2.2.2 and zfs-2.4.1):

| what happened | zpool says | retried? |
|---|---|---|
| the export ioctl's EBUSY: something holds the spa open after the ioctl's sync (a ZFS command inside an ioctl, a snapshot or zvol being torn down) | "cannot export 'skzcut': pool is busy". `zpool_export_common` passes errno to `zpool_standard_error_fmt`, whose EBUSY case sets that text (`libzfs_util.c:671` in 2.2.2, `:678` in 2.4.1) | yes |
| a hung writer, or a process with a file or its cwd in the pool | "cannot unmount '/skzcut': pool or dataset is busy" (`libzfs_mount.c:576` in both, with EZFS_BUSY's own text). This comes before the ioctl | no: the rig's error at once, as before |
| a suspended pool | no answer within the limit (124), or "pool I/O is currently suspended" where ZFS returns EAGAIN | no |
| a slow or dead server under the pool | a slow export, not a busy one | — |

I ran the PR's `export_pool` on each of the three texts above. The first was tried four times and then was the rig's error with "busy 4 times before". The other two were the rig's error at once.

**So:**
- The retry turns a rig error into a pass only when the holder of the spa goes away within 15 s.
- A holder that stays gives the same rig error up to 15 s later, after up to four more exports, each under its own 120 s limit. Its message gains ", busy 4 times before".
- No check, summary or workflow parses that message: `recordings.tsv` carries it as text.
- The exit stays 2 through `rig_error`, or what `ON_RIG_ERROR` makes of it, as before.

**No course pins "the pool is free at export".** The one place where a product's process could be the holder is an agent's ZFS command still running at `agent_end` or in `fail_unknown`. There, a short hold now passes, and only a line in `export-busy.tsv` records it (S3).

**The session check does not move.** A refused try can sync a group: the ioctl first logs the command to the pool's history (`zfs_ioctl.c:1597` in 2.4.1). Any such group comes after the session's end mark, and `cut_check.py`'s session check leaves the export's groups out.

**The matched text is the same on both images.** It reads the same in 2.2.2 (Ubuntu 24.04) and 2.4.x (26.04).

**On a success, the path is unchanged.** It is the same `lim 120 zpool export`, and its stderr reaches the log through `RDIR/export.err`. That file stays in the artifact, and no check lists it.

---

### The test, with plants

Each plant was made alone and restored after its run.

| plant in `cut-record.sh` | `test_cut_record.sh` |
|---|---|
| no retry (`for w in ""`) | caught, 3 FAIL |
| every failure retried (no `grep` condition) | caught, 3 FAIL |
| match widened to `busy` | **passes** (S1) |
| match widened to `is busy` | **passes** (S1) |
| no `cat "$err" >&2` | passes (S4) |
| no filter on ZFS commands | passes (S4) |
| no `fuser` | passes (S4) |

### Run locally at ae69ee0

- **Shell tests:** `test_cut_record.sh`, `test_cache_record.sh`, `test_clone_record.sh`, `test_agent_record.sh`, `test_bound_record.sh` and `test_restore_record.sh`: all passed.
- **Python tests:** `test_cut_check` 42 OK, `test_cut_plan` 12 OK, `test_cut_daemon_main` 44 OK, `test_publish_agent` 44 OK, `test_cache_check` 57 OK, `test_clone_check` 57 OK.
- **shellcheck 0.9.0** on both files: against the base, 27 and 15 more SC2317 notes (this old version does not know SC2329) and the SC1010 warning of B1.

### CI at ae69ee0

**Which workflows this change triggers:**
- `cut-record.sh` is in the path filters of the cut, cache, cut-daemon, agent, node B, publish and restore rigs.
- `tests/kernel/**` adds the daemon rig, the replay rig and the kernel probe.
- `test_cut_record.sh` runs in `ci`'s `lint`.

**What ran:**

| run | state |
|---|---|
| `ci` [47270701342](https://github.com/skyzfs/skyzfs/actions/runs/47270701342) | **`shellcheck` failed (B1)**. `lint` (which runs `test_cut_record.sh`), `test`, `unit-arm64`, `s3-backends` and `chart-lint` green |
| cache rig [47270701482](https://github.com/skyzfs/skyzfs/actions/runs/47270701482) | green on ubuntu-26.04 and ubuntu-26.04-arm, worst exit 0, every course checked exit 0. No export was refused as busy in either job. `clkill` read 55 ok and 1 INFO on each image |
| cut rig, push run [47270661105](https://github.com/skyzfs/skyzfs/actions/runs/47270661105) | the reference (no kernel) green; record and check on 26.04 in progress |
| `e2e` [47270701463](https://github.com/skyzfs/skyzfs/actions/runs/47270701463) | green |
| `coverage` [47270701544](https://github.com/skyzfs/skyzfs/actions/runs/47270701544) | in progress |

**The cancellations hold.** The author's comment lists them: the restore, publish, node B, agent and cut-daemon rigs, their push runs, the four-image cut rig, the daemon and replay rigs, the kernel probe, and the `skyzfs-ci` push run. When the export succeeds, the path is the same command under the same limit. The wording that is matched is the same on 24.04, which no run at this head reached.

**The busy export is frequent in `clkill` on 26.04.**
- `clkill` makes about nine read-only imports, each followed by a read of `.zfs/snapshot/ct` and an export.
- At #220's 557f2af, the export after the first one (`again`) was refused.
- At 8264dc2 ([run 47268916516](https://github.com/skyzfs/skyzfs/actions/runs/47268916516), attempt 1), the export after the seventh (`manifest`) was refused.
- The arm64 jobs had none.
- A dispatch of the cache rig on the fixed head has a fair chance of showing the retry and its line in `export-busy.tsv`. That would be the first sign of whether the waits clear it.

**Other reviews.** Codex had posted nothing on #222 when I wrote this. Another reviewer's [P2](https://github.com/skyzfs/skyzfs/pull/222#discussion_r4795643886) is D1 (above). Like every finding, it needs the author's answer before the merge.

---
_Generated by [Claude Code](https://claude.ai/code)_
