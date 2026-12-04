## Next look at #222: 28ab67cead4eaf34a715ba4c0fa0966bb1276604

**Verdict: B1, D1 and S1 are fixed. Each new test fails when its fix is taken out. Nothing blocks the merge. CI_VERDICT_PLACEHOLDER**

- **What changed since ae69ee0.** One commit, 28ab67c: `cut-record.sh` (+8 −3) and `test_cut_record.sh` (+26 −1). I read `git diff ae69ee0 28ab67c` before the [answers](https://github.com/skyzfs/skyzfs/pull/222#issuecomment-7402485761).
- **B1: fixed.** CI's `shellcheck` is green at this head. Taking the quotes out again brings SC1010 back.
- **D1: fixed.** I ran it with the real `lim` and `fuser`. When `fuser` fails, with status 1 or 124, the export is still tried again and still ends in `rig_error`.
- **S1: fixed.** The match is exact, and it still matches what zpool really prints on the runner.
- **Still to answer:** S2, S3, S4 and N1–N3 from my first look, and the [P2 inline thread](https://github.com/skyzfs/skyzfs/pull/222#discussion_r4795643886), which has no reply on its thread and is not resolved. CLAUDE.md asks for an answer to every finding: a fix, or a line on why not. None of them blocks.
- **No new defect.** Two nits are below.

---

### B1: `shellcheck`

- `tests/kernel/test_cut_record.sh:823` now reads `echo -n 'done' >&3`.
- **CI.** `ci` [run 47274508255](https://github.com/skyzfs/skyzfs/actions/runs/47274508255), job `shellcheck`, is green. It ran `git ls-files '*.sh' | xargs -r shellcheck` on the merge commit, on the ubuntu-26.04 image.
- **Locally**, with shellcheck 0.9.0 at `-S warning`, both touched files are clean. Without the quotes, SC1010 comes back at 823:45. The only other change in the counts is more SC2317 notes: +4 in `cut-record.sh` and +7 in the test. CI's newer shellcheck does not report those, and the new test block disables SC2329.

### D1: with the real `lim` and `fuser`

- **The fix.** `fuser` now runs as `{ lim 30 fuser -vm "$m" 2>&1 || true; }` (`cut-record.sh:357`), and `ps` as `{ ps … || true; }` (`:359`).
- **How I ran it.** I took the head's `export_pool` and `export_held` and ran them under `set -euo pipefail`, with:
  - `tests/lib/lim.sh` as it is;
  - a `zpool` that says "cannot export 'skzcut': pool is busy";
  - a `pool_mounts` that names a snapshot mount that is gone;
  - two waits.

| `fuser` | ae69ee0 | 28ab67c |
|---|---|---|
| real psmisc 23.7 on a path that is gone (status 1) | exit 1 after one try. Only `export.err` is left: no line in `export-busy.tsv`, no `rig_error` | three tries, two lines in `export-busy.tsv`, then `rig_error … (status 1, busy 2 times before)`, exit 2 |
| a stand-in that hangs, stopped by `lim 30` (124) | — | the same, 30 s later per try |

- **The new test fails** when either guard is taken out (table below).
- **The test stands in for `lim`** (`lim() { shift; "$@"; }`). The run above is what shows the real `lim` under `set -e`.

### S1: the match

- `cut-record.sh:330` is `grep -qxF "cannot export '$POOL': pool is busy" "$err"`: a whole line, fixed text, this pool's name.
- **It matches the real message.** In the cache rig's busy export ([run 47268916516](https://github.com/skyzfs/skyzfs/actions/runs/47268916516), attempt 1, ubuntu-26.04), zpool's stderr line is exactly `cannot export 'skzcut': pool is busy`, with nothing before or after it.
- **Each text, through the head's code with the real `lim`:**
  - "cannot export 'skzcut': pool is busy" was tried again;
  - "cannot unmount '/skzcut': pool or dataset is busy" was the rig's error at once;
  - "cannot export 'skzcut': pool I/O is currently suspended" was the rig's error at once.

### Plants

Each was made alone, then restored. The shell test is `bash tests/kernel/test_cut_record.sh`.

| plant | result |
|---|---|
| S1 reverted: `grep -q 'pool is busy'` | caught, 1 FAIL ("another pool's busy") |
| match widened to `busy` | caught, 2 FAIL |
| match on any pool's name: `grep -qx "cannot export '.*': pool is busy"` | caught, 1 FAIL |
| `-x` dropped (`grep -qF`) | passes |
| `fuser` unguarded (ae69ee0's line) | caught, 1 FAIL ("fuser and ps that fail do not end it") |
| `ps` unguarded | caught, 1 FAIL (the same test) |
| B1 reverted (`echo -n done`) | `shellcheck` SC1010 at 823:45 |

`-x` is not pinned. It only matters for a longer line that contains the message, and zpool prints none, so no test is needed for it.

### Nits

- **N4.** The comment at `cut-record.sh:353-355` says fuser "ends 1 where nothing has the mount open".
  - With psmisc 23.7, a live mount with no users gives 0, because fuser lists its "kernel mount" entry. I checked this on 26 mounts in a container with psmisc 23.7.
  - Status 1 comes when the path is gone. 124 comes from `lim` at its limit.
  - The guard covers every status, so only the comment's reason is off.
- **N5.** When fuser fails on a path that is gone, its one line ("Specified filename … does not exist.") is the line that `tail -n +2` drops. The record then reads `/path: ;`, and the reason is lost. Keeping that line, or writing "gone" where `[ -e "$m" ]` fails, would say why.
- **The description** still gives the commit range as `22fe7f6..ae69ee0 (one commit)`. Its shellcheck line ("no new finding beyond 26 more SC2317 notes") missed B1. It is the record a cold reader reads, so the new commit, its three tests and the plants above belong in it.

### Run locally at 28ab67c

- **Shell tests:** `test_cut_record.sh`, `test_cache_record.sh`, `test_clone_record.sh`, `test_agent_record.sh`, `test_bound_record.sh` and `test_restore_record.sh`: all passed.
- **Python tests**, run with `python3 -B -I` and with bytecode caches cleared:
  - `test_cut_check`: 42 OK;
  - `test_cut_plan`: 12 OK;
  - `test_cut_daemon_main`: 44 OK;
  - `test_publish_agent`: 44 OK;
  - `test_cache_check`: 57 OK;
  - `test_clone_check`: 57 OK.

### CI at 28ab67c

CI_TABLE_PLACEHOLDER

---
_Generated by [Claude Code](https://claude.ai/code)_
