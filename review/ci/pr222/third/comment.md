## Third look: #222's last commit, which now rides on #220 (head bc024c0b65e525008761bce3edd430556b132225)

**A late note on a merged pull request.** #222 merged at 28ab67c at 06:22 UTC. Its last commit, 10affa8, reached this branch five minutes later, so it is not in `zfs-topology` through #222. It rides on #220 instead, as bc024c0, the head of #220. `cut-record.sh` and `test_cut_record.sh` are byte for byte the same at 10affa8 and at bc024c0, and the merge commit before it (54d853f) adds nothing beyond #222's own diff. This look is at that code. It merges, or not, with #220.

**Verdict: nothing blocks.**

- **The commit does what the [answers](https://github.com/skyzfs/skyzfs/pull/222#issuecomment-7403477295) say.** S2, S4, N1, N2, N4 and N5 are fixed, and N3 (the title) too. Each of the author's five plants fails one test, and each of the seven I added is caught as well.
- **`LC_ALL=C` breaks nothing.** The match still fits zpool's real message, and no other output changes.
- **The `gone` record is right as far as it goes.** It cannot be mistaken for anything fuser prints.
- **One new defect, low.** Under the real `lim`, the record of `fuser` loses every PID (D2; numbered after the first look's D1). It came in with 28ab67c, when `fuser` went under `lim`.
- **The automatic review's [P2 on #220](https://github.com/skyzfs/skyzfs/pull/220#discussion_r4796356097) is right.** `[ -e "$m" ]` is a stat with no limit, in the recorder's own shell. It is low here, for the reason under S5 below, which also says how to fix it.
- **S3 is deferred to the next rig package.** That is fine: nothing judges the record yet.

- **CI on this code is #220's, at bc024c0.** By 07:13 UTC every run that was kept had ended green, and nothing is still running (below). So nothing stops it from merging with #220.

---

### D2 (defect, low; does not block). Under the real `lim`, fuser's record has no PIDs

- **Where:** `cut-record.sh:367`, `{ lim 30 fuser -vm "$m" 2>&1 || true; } | tail -n +2`.
- **Why.**
  - `fuser -v` writes the PIDs alone to stdout, with no newline at the end. The header, the path and each USER, ACCESS and COMMAND go to stderr.
  - `lim` keeps the two streams in two files and passes stdout on first (`tests/lib/lim.sh:13-15`). So the PIDs end up at the head of the header line.
  - `tail -n +2` then drops that whole line, PIDs and all.
- **Shown** with psmisc 23.7, the real `lim.sh` and the head's `export_held`. A `sleep`, PID 20857, held a file open on `/dev/shm`, and a stand-in `pool_mounts` named that mount.

| how `fuser` runs | what `export-busy.tsv` records |
|---|---|
| as at the head | `/dev/shm: /dev/shm: root mount /dev/shm root f.... sleep ;` |
| one stream: `lim 30 bash -c 'exec fuser -vm "$1" 2>&1' _ "$m"` | `/dev/shm: root kernel mount /dev/shm root 20857 f.... sleep` |

- **The tests cannot see it.** The new test (`test_cut_record.sh:893-912`) stands in for `lim` with a pass-through, and its `fuser` prints the PID on the same line as its user.
- **Why it does not block.**
  - Nothing reads the record yet (S3).
  - For a ZFS command, the `ps` field still has the PID.
  - What is lost is the PID of any other holder, which is the one fuser is there to name.
- **Fix:** run `fuser` in one stream inside `lim`, as in the table. A test with the real `lim.sh`, and a stand-in `fuser` that writes its PIDs to stdout and the rest to stderr, would hold it.
- **Certainty:** certain. I ran it.

### S5 (suggestion, low). Ask `mountpoint`, under `lim`, rather than `[ -e ]`

- **The P2's point.** `[ -e "$m" ]` at `cut-record.sh:366` stats the path in the recorder's shell, with no limit. Before this commit, that stat was made by `fuser`, inside `lim`.
- **Why it is low.**
  - `export_held` runs only after "cannot export 'POOL': pool is busy".
  - zpool prints that after it has unmounted the pool's datasets: `zpool export` calls `zpool_disable_datasets` before the export ioctl.
  - So a mount listed there is rare, and a stat that hangs on one is rarer.
- **A second reason to change the check.** `[ -e ]` says whether the path is there, not whether it is still a mount.
  - A mount point that was unmounted but whose directory stays is handed to `fuser -vm`.
  - `fuser -vm` then lists every process on the filesystem below it.
  - In this container, a plain directory on `/` gave `root kernel mount /`, then kthreadd and every other process on `/`. All of that would be recorded as holding the pool.
- **What I suggest:** `lim 30 mountpoint -q "$m"`, with three outcomes:
  - 0: run `fuser`;
  - 124: record `limit`;
  - anything else: record `not mounted`. util-linux gives 32 for a path that is no mount point and 1 for one that is gone.

### Nit

- **N6.** When `ps` or `fuser` reaches its limit, `lim` hands back what it had by then, and the record cannot say why it is short.
  - The field then reads `none`, or `/path: ;`. A stuck `ps` reads "ZFS commands: none", in the very case that S2's comment names: a process stuck on a suspended pool.
  - Writing `limit` on status 124 would say why.

---

### `LC_ALL=C` on the export

- **Where:** `cut-record.sh:327`, `lim 120 env LC_ALL=C zpool export "$POOL"`.
- **The match still fits.**
  - libzfs builds the line from two message ids: "cannot export '%s'" (`zpool_export_common`) and EZFS_BUSY's "pool is busy". Its quotes are plain ASCII.
  - In the C locale, gettext returns the ids untranslated. `LANGUAGE` is ignored there.
  - So the line is the one the cache rig logged in [run 47268916516](https://github.com/skyzfs/skyzfs/actions/runs/47268916516): `cannot export 'skzcut': pool is busy`. `grep -qxF` matches it whole.
- **Nothing else changes.**
  - Only the export's own process gets the locale.
  - `env` execs zpool, so `lim` watches and kills the same PID as before.
  - Nothing parses `export.err` or the rig error's wording. A grep for the old "times before" finds no reader.
  - No recorder stands in a shell function for `zpool` around `export_pool`, and `env` would bypass one. The six recorder tests pass.

### The `gone` record

- **It is right and unambiguous as a label.** What `fuser` gives always starts with the path, so its records read `PATH: PATH: …`. A gone path reads `PATH: gone;`. Each is told apart from the other.
- **I ran it** with the real `lim`, `fuser` and `ps`, under `set -euo pipefail`:
  - a path that is not there gave `gone`;
  - `/proc` gave its users;
  - the function returned.
- **Its two limits** are D2 and S5 above.

### Plants

Each was made alone in `cut-record.sh` and restored after its run (`bash tests/kernel/test_cut_record.sh`).

| plant | result |
|---|---|
| the author's: no `cat "$err" >&2` | caught, 1 FAIL ("zpool's refusal is in the log") |
| the author's: no filter on ZFS commands | caught, 1 FAIL ("users, a gone mount, the ZFS commands, each under lim") |
| the author's: no `fuser` | caught, 1 FAIL (the same test) |
| the author's: no gone check (`fuser` on every path) | caught, 1 FAIL (the same test) |
| the author's: `ps` without `lim` | caught, 1 FAIL (the same test) |
| `LC_ALL=C` dropped | caught, 8 FAIL (every `export_pool` case) |
| `LC_ALL=en_US.UTF-8` | caught, 8 FAIL |
| `gone` never recorded (`PATH: ;`) | caught, 1 FAIL |
| `gone` for every path | caught, 2 FAIL |
| `fuser` without `lim` | caught, 1 FAIL |
| the match widened to `grep -q 'busy'` | caught, 2 FAIL (an unmount's busy, another pool's busy) |
| "after 1 busy refusals" for one | caught, 1 FAIL |

- **The `LC_ALL` plants are caught** by the command line the stand-in `lim` echoes. No test can show the locale's effect without a translated zpool, and none is needed.

### Run locally at bc024c0

- **Shell tests:** `test_cut_record.sh`, `test_cache_record.sh`, `test_clone_record.sh`, `test_agent_record.sh`, `test_bound_record.sh` and `test_restore_record.sh` all passed.
- **shellcheck 0.9.0, `-S warning`:** both touched files are clean. Against 28ab67c the only change is 13 more SC2317 notes, which CI's newer shellcheck does not report.
- **Python tests,** run with `python3 -B -I` and with bytecode caches cleared:
  - `test_cut_check`: 42 OK;
  - `test_cut_plan`: 12 OK;
  - `test_cut_daemon_main`: 44 OK;
  - `test_publish_agent`: 44 OK;
  - `test_cache_check`: 70 OK;
  - `test_clone_check`: 57 OK.

### CI at bc024c0 (#220's head)

Read at 07:14 UTC. Every run had ended; nothing is still running.

| run | state |
|---|---|
| cut rig [47282117348](https://github.com/skyzfs/skyzfs/actions/runs/47282117348) | green on ubuntu-24.04, ubuntu-24.04-arm, ubuntu-26.04 and ubuntu-26.04-arm. Each image's ten recordings were checked with exit 0, and none has an `export-busy.tsv` |
| cache rig [47282117215](https://github.com/skyzfs/skyzfs/actions/runs/47282117215) | green on ubuntu-26.04 and ubuntu-26.04-arm: all nine courses were checked with exit 0, with no `export-busy.tsv` |
| node B's rig [47282117293](https://github.com/skyzfs/skyzfs/actions/runs/47282117293) | green on ubuntu-26.04 and ubuntu-26.04-arm. It records `life` and `slog` through `cut-record.sh` |
| `ci` [47282117379](https://github.com/skyzfs/skyzfs/actions/runs/47282117379) | green: `shellcheck` (`git ls-files '*.sh' \| xargs -r shellcheck`), `lint` (which runs `test_cut_record.sh`), `test`, `unit-arm64`, `s3-backends` and `chart-lint` |
| `coverage` [47282117377](https://github.com/skyzfs/skyzfs/actions/runs/47282117377) and `e2e` [47282117337](https://github.com/skyzfs/skyzfs/actions/runs/47282117337) | green |

- **What these runs show.** Every export in them, under `env LC_ALL=C`, succeeded: 40 cut recordings with zpool 2.2.2 (24.04) and 2.4.1 (26.04), both over the 2.4.1 module, on both architectures, plus the cache rig and node B's rig.
- **What they do not show.** No export was refused, so the retry and `export_held` have still not run on a runner. A busy export in a later run will be the first to show them, and D2 with them.
- **The cancellations are fair.** The author cancelled the agent, cut-daemon, publish and restore rigs, which call the same `export_pool`, and the daemon rig, the replay rig and the kernel probe's image jobs, which do not use the recorder.

---
_Generated by [Claude Code](https://claude.ai/code)_
