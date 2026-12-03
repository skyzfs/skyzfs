## Review of #216 at ad4eedd987f6567d3550c803937f935bb4bfe5df

**Verdict: nothing blocks the merge.** I found no defect. There are two suggestions (S1, S2) and four nits, and none of them blocks.

- **The premise of the new turn is true of OpenZFS 2.4.1, and `bd` at this head shows it.** `zpool sync POOL` syncs the open group and the two after it. On an idle pool those groups write nothing and make no cut. The group open after the sync waits on 600 s. In `bd`, the turn reads `42 45`. Group 42 closed after 1.04 s, not on the old 5.12 s timer, with nothing written; 43 and 44 also wrote nothing. A and the kept files are in 45, and cut 19, the cut right after K0 (cut 18), is of group 45.
- **The sync cannot hide a split of A.** `premise_one_group` still takes C1's map from the request log alone (`handover_blocks`, unchanged). The sync comes before the kept files and A. If it ever wrote something, its cut would become C1 and fail both the new group check and the size check.
- **"C1 must be of `g1`" is the right check, and a mismatch is the rig's ERROR (exit 2), never FAILED.** In a correct run C1 is of `g1`. A run where it is not has lost the set-up the course is built on. A C1 below `g1` is pinned by a test; a C1 above `g1` is not (S2).
- **#215's S1, S2, N2 and N3, and #214's S-2 and N-1, are done.** Every plant of the new checks fails a test, except a C1 above `g1` (S2) and a commit-only change in the watcher (N1).
- **The pinned watcher behaviour is the right one.** A row whose token alone changes is fetched again. The check then reports that second line as "at head under two commits", which names the wrong cause (S1).

**How I formed this view.**
- Base `zfs-topology` at 7a5e757 (the merge base). The diff is two commits across 7 files: 6 in `tests/kernel/` and one test-only hunk in `bins/skyzfs-nodeb/src/main.rs`.
- I read the diff and formed my view of it before I read the description. I then checked that view against the OpenZFS 2.4.1 sources the runners use (`zfs-2.4.1-1ubuntu5.1`), ran the suites and the plants, and read `bd`'s job log and its artifact.

---

### Findings

**Defects:** none.

#### S1 (suggestion, low). The check names a token-only re-fetch "at head under two commits"

- **Where:**
  - `tests/kernel/cut_daemon_check.py:1786-1787` puts in `twice` any cut number fetched more than once.
  - `:2124-2125` fails `upload_content` with "cuts [n] were at head under two commits".
  - The docstring at `:1750-1751` says the same.
- **What this pull request pins.** `test_cut_watch.py:204-214` and the module doc at `cut_watch.py:17-21` pin that a row rewritten under the same head with another token alone is fetched again, "and shows as the same cut fetched twice".
- **The failing scenario.** Through `test_cut_daemon_main.recording()`, I gave the last cut a second `uploaded.tsv` line with the **same** head: rc 1, `upload_content: FAIL … cuts [26] were at head under two commits`. There was one commit. `uploaded.tsv` carries no token (`read_uploaded` takes 7 or 8 fields), so the check cannot tell the two causes apart.
- **The pinned behaviour is still the right one.**
  - The daemon writes a token only in a head swap, together with head. A token rewritten under the same head is therefore either a daemon that wrote its row outside a swap or another writer.
    - For the daemon, a FAIL is the right verdict; only its reason is wrong.
    - Another writer is skipped once the course records it in `others.tsv`.
  - Not fetching again would hide both cases.
- **What I suggest.** Name both causes in the check's text and its doc, for example "fetched more than once: at head under two commits, or its row rewritten under the same head". Or write the token as a ninth field of `uploaded.tsv` so the check can say which. Nothing makes such a change today, so this is about reading a future FAIL right.
- **Certainty:** certain of the text and the verdict (run). No rig produces this today.

#### S2 (suggestion, low). Only a C1 below `g1` is pinned

- **Where:** `tests/kernel/agent_bound_check.py:698`, and the test at `test_agent_bound_check.py:813-820`. The test uses turn `11 12`, so cut 2 (group 11) is one group below `g1`.
- **Plants that pass all 84 tests:**
  - `int(c1['txg']) < g1`, which catches only a C1 below `g1`;
  - `!= g1 and != g1 + 1`.
  
  Under either, a C1 one group above `g1` reads `premise_one_group: ok`. The text then also says "of group {g1}", which is not C1's group: the ok text prints `g1` and not `c1['txg']`.
- **When that happens:** a group turns between the read of `g1` and the kept files, and A lands whole in `g1 + 1`. Only a sync from elsewhere would do it.
- **Suggestion:** one more case with turn `9 10` (C1 of group 11 is then `g1 + 1`). I ran it on the fixture: rc 2, `premise_one_group: ERROR … cut 2 is of group 11, not 10, the one the sync left open for A (open at the raise: 9)`. The check is right; only the test is missing.
- **Certainty:** certain, from the plants.

#### Nits

- **N1.** The watcher's doc now says that the commit and the token both count in "changed since the last cut fetched" (`cut_watch.py:17-18`). Only the token is pinned there. My plant that leaves the commit out of that comparison (`:180`) and keeps head, row and token passes all 16 tests. A commit change under the read is pinned (`test_the_rows_commit_is_written_with_its_cut`). The same test as S-2's with `commit=` changed would close it.
- **N2.** `bound-record.sh:182-185` and the premise's text (`agent_bound_check.py:700`) call `g0` the group "open when `zfs_txg_timeout` was raised" or "open at the raise".
  - `g0` is read after the three `zfs_tune`. In the window #215's S1 described, it is the group after the one open at the raise. That is harmless, since `g1 > g0` is all that is needed, but "open before the sync" would be exact.
  - Two small layout points: the header still has a lone short line (`:184`, "txgs-held.txt, the pool's"), and the reworded docstring at `test_agent_bound_check.py:719` was not re-wrapped (113 characters, then 67).
- **N3 (description).** It gives `cargo clippy -p skyzfs-nodeb -- -D warnings` as the gate. Without `--all-targets` that does not lint `#[cfg(test)]` code, and this pull request's only Rust change is test code. With `--all-targets` it is clean here, and CI's `lint` uses `--all-targets`.
- **N4 (description).** Under "What was done" it says "`cut_watch.py` fetches again a row rewritten …". That reads as a change of behaviour, but the code is unchanged: this pull request adds the doc and a test. Also, the `bd` run's link and its two groups are not in the description yet: run 47221944647, job `bd`, turn `42 45`.

---

### The questions I was asked to judge

#### (1) Does `zpool sync` right after the raise turn the open group, so that `g1` is A's and waits on 600 s?

**Yes.** In the OpenZFS 2.4.1 sources:

- **What `zpool sync POOL` does.** It is `lzc_sync` with `force` false (`zpool_sync_one`), and so `zfs_ioc_pool_sync` → `txg_wait_synced(dp, 0)` (`zfs_ioctl.c:7213`).
  - With 0, the group waited for is `tx_open_txg + TXG_DEFER_SIZE` (`txg.c:715`), and it waits until that one is synced (`:726`).
  - So it syncs the open group and the two after it. It does not stop at the open group.
  - `-f` would also dirty the vdev configuration and write labels. The rig does not use it, and my plant of `-f` is caught by the order test.
- **Why the group after it waits on the new timer.**
  - The sync thread reads `zfs_txg_timeout` at the top of each pass (`txg.c:533`).
  - The quiesce thread opens the next group only when asked, one group at a time (`:639`, `:575`).
  - Once `g0 + 2` is synced, no one is waiting. The sync thread then reads 600 s and waits on the open group, `g0 + 3`.
  - A new group shows in state O as soon as the one before it is quiesced (`txg.c:416`, `spa_stats.c:329`), so the read after the sync returns it.
  - A single forced group would already do. So `[ "$g1" -gt "$g0" ]` is the right test: normally `g1 = g0 + 3`, or `g0 + 4` if the old timer closes `g0` between the read and the sync.
  - The window of #215's S1 is gone: a turn before the read of `g0` only shifts both numbers.
- **Why the forced groups make no cut.**
  - A pass 1 with nothing dirty breaks before the deferred frees, "so that we can keep this TXG as a no-op" (`spa.c:10710-10722`).
  - No uberblock or label is written for it (`vdev_label.c:2070-2076`, no multihost here).
  - The txg-time database is flushed only for a dirty group (`spa.c:2180`).
  - So no write and no flush reach the device, and the daemon makes no cut.
- **On the kernel, from `bd`'s artifact** (run 47221944647, the one `bd` run at this head):

| group | open for | bytes written | what closed it |
|---|---|---|---|
| 38 to 41 | 5.120 s each | 0 | the old timer (idle) |
| 42 (`g0`) | 1.044 s | 0 | the sync |
| 43 | 90 µs | 0 | the sync |
| 44 | 57 µs | 0 | the sync |
| 45 (`g1`) | 1.346 s | 441147392 (3403 writes) | A's `zpool sync` |
| 46, 47 | 1.783 s, 97 µs | 0 | the same sync's two extra groups |

  In the request log, cut 18 (K0) is of group 24 and cut 19 of group 45, so no cut came from 25 to 44. Cut 19's map holds 107672 blocks against A's 106496.

- **What happens on each failure of the premise.** Each case ends 2 and none ends FAILED, since a premise ERROR sets `premise_failed` and rc 2, unless a course pin or a free pin fails on its own.

| failure | where | outcome |
|---|---|---|
| no open group before the sync | `bound-record.sh:285` | `rig_error`, exit 2 |
| no open group after the sync | `:287` | `rig_error`, exit 2 |
| the sync fails or hangs | `z 60` | `rig_error`, exit 2 |
| the same group still open after the sync | `:288` | `rig_error`, exit 2 |
| a forced group wrote and made a cut, which is then C1 | `premise_one_group` | ERROR: "cut 2 is of group 8, not 11; cut 2 names 1 blocks, fewer than A's 256", rc 2. The gated pins print FAILED under it, as designed |
| A lands in `g1 + 1` | `premise_one_group` | ERROR, rc 2 (no test: S2) |
| `txg-turn.txt` missing or unreadable | the check | `rig_error`, rc 2. Five malformed texts are tested |

  I ran the "a forced group wrote" row on the fixture. A `rig_error` here runs the check on what was done (`agent_judged`), and the check then stops on the course's files that were never written: exit 2, unless a verdict was already recorded, such as a daemon that ended under the sync, which rightly ends 1.

- **Can the sync hide a split?** No.
  - The map is `changed(records, cuts[k0]['prefix'], c1['prefix'])`, from the request log, and this pull request does not change it.
  - A split after the sync still leaves C1 short of A's blocks: ERROR, as before.
  - The new group check only adds ways to fail.
  - One more thing the check now relies on: C1's group is the daemon's own label on its cut line. A daemon that mislabelled it would read as the rig's ERROR here, where before nothing in the agent rig looked at it. The cut rig compares those labels with its reference.

#### (2) Is "C1 must equal `g1`" right or too strict?

It is right.

- **When a correct run could still have C1 ≠ `g1`.** Only when the pool writes between the base and A, or when a group turns after `g1` is read. In both, C1 is no longer A's cut, and the rest of the course (C1 abandoned at the bound, its map handed over) is built on C1 being A's. So the premise should fail. An empty group in between makes no cut, so it cannot cause a mismatch.
- **A cut of another volume** cannot be C1: the course's daemon serves one device (`/dev/ublkb0` in the job log), and the request log, with its cut numbers, is that device's. `read_log` also refuses a log with more than one instance of the daemon.
- **Scenarios run on the test's fixture:**

| scenario | rc | `premise_one_group` |
|---|---|---|
| C1 = `g1 + 1` (turn `9 10`) | 2 | ERROR, "cut 2 is of group 11, not 10" |
| C1 = `g1 − 1` (turn `11 12`, the pull request's test) | 2 | ERROR, "cut 2 is of group 11, not 12" |
| C1 of `g1` with an empty map, A in the next cut | 2 | ERROR, "cut 2 names no block" |
| a forced group wrote one block: turn `8 11`, cut 2 of group 8, A's cut of 11 | 2 | ERROR, "cut 2 is of group 8, not 11", and the size check |
| no `txg-turn.txt` | 2 | `rig_error`, "no b/txg-turn.txt" |

- **The turn is now in the results:** `premise_one_group: ok: [rig] cut 19 after the freeze, of group 45 (the sync after the raise turned group 42 to 45), 107672 blocks in its map (A 106496)`.

#### (3) #215's S2, N2, N3

- **S2.** An empty map is refused once C1 exists, with its own cause. Taking the empty-map branch out, or putting back the old `if m1 and …`, fails `test_an_empty_c1_is_the_rigs_error`.
- **N2.** The docstring now says write-zeroes, and that a discard (trim) changes nothing.
- **N3.** The sentence about C1 is re-wrapped. See N2 above for the line that is left.

#### (4) #214's S-2 and N-1

- **S-2.** The test pins "a token-only change after a fetch fetches again".
  - My earlier plant (the token left out of the "fetched before" comparison) now fails the new test.
  - The other way, a fetch on every look, fails it and two older tests.
  - Why that is the right behaviour, and the one gap in the check's text: S1.
- **N-1.** Dropping `if !v1` from the five-field arm of `row_spec` (`main.rs:523`) fails `a_row_of_version_3_is_named_with_its_token` at the new case (`:1840`). With that case removed, the same plant passes all 39 tests, so the new case is what catches it.

---

### CI on ad4eedd, job by job

70 check runs: 29 success, 1 skipped, 40 cancelled. I read the job logs, as the summaries are not served by the API.

**Agent rig 47221944647 (pull request), every part on ubuntu-26.04:**

| part | lines | FAILED / ERROR / MISSED / NA | worst exit |
|---|---|---|---|
| a1 | ok 150, INFO 39, the control caught | 0 | 0 |
| a2 | ok 148, INFO 38, the control caught | 0 | 0 |
| b | ok 10, INFO 3 | 0 | 0 |
| bd | ok 14, INFO 4 | 0 | 0 |
| d | ok 96, INFO 15, the control caught | 0 | 0 |
| f | ok 21, INFO 8 | 0 | 0 |
| fz | ok 21, INFO 8 | 0 | 0 |
| k | ok 1093, INFO 116, the control caught | 0 | 0 |
| r | ok 99, INFO 10, the control caught | 0 | 0 |
| rt | ok 131, INFO 3, CAUGHT 3 | 0 | 0 |

- **In `bd`** (one run): `premise_one_group` held, with the turn `42 → 45` and cut 19 of group 45; the kstat is in the table under (1).
  - `pin_delta`: 2 commits in the first read, both deltas.
  - `pin_carried`: 135251 blocks put against 131530 changed.
  - `pin_handover`: 42732 of 42732.
  - `ctl_handover`: caught at copies.
  - `bd` is green.
- **The logic job** ran `test_agent_bound_check.py` (84), `test_agent_record.sh`, `test_bound_record.sh` and `test_cut_record.sh`, all green.

**The other runs:**
- **Cache rig** 47221944527, which sources `bound-record.sh`: both images ok 83, INFO 8, CAUGHT 5 (its controls), worst exit 0.
- **`ci`:**
  - `lint` ran `test_cut_watch.py` (16 tests, the new one among them) and `test_agent_bound_check.py` (84), and clippy with `--all-targets`;
  - `test` ran the node B tests, `a_row_of_version_3_is_named_with_its_token` ok;
  - `shellcheck` and `unit-arm64` are green.
- **`coverage` and `e2e-tier-a`** are green.

**What was cancelled, and why that is harmless.** The author's comment lists the cancellations.
- The five push runs are replaced by the pull request's runs.
- The daemon, replay, cut, cut-daemon, node B, publish and restore rigs and the kernel probe were cancelled on the pull request. None of them runs a line this pull request changes:
  - `cut_watch.py` changes only in its doc;
  - node B changes only in test code, which `ci`'s `test` runs;
  - the watcher's test runs in `ci`'s `lint`.

**On GitHub:** #216 has no review and no Codex finding yet.

---

### Run locally on ad4eedd

- **Rust**, stable 1.100.1 after `rustup update stable`:
  - `cargo fmt --all -- --check`: clean;
  - `cargo clippy -p skyzfs-nodeb --all-targets -- -D warnings`: clean;
  - `cargo test -p skyzfs-nodeb`: 39 passed.
- **Python**, with bytecode caches cleared:
  - `test_agent_bound_check.py`: 84 OK;
  - `test_cut_watch.py`: 16 OK;
  - `test_cut_daemon_main.py`: 42 OK;
  - `test_cut_daemon_check.py`: 104 OK;
  - `test_cache_check.py` and `test_publish_check.py`: OK.
- **Shell:**
  - `test_bound_record.sh`, `test_cut_record.sh` and `test_cache_record.sh`: all passed.
  - `test_daemon_forced.sh` once: all passed, 75 lines, 214 s.
  - `test_agent_record.sh` fails here for reasons of this machine: files under a shared temporary directory vanished while it ran, and with a private one, one control socket's path was past the 108-byte limit. Its other 283 lines passed. CI's logic job ran it green.
- **shellcheck 0.9** on `bound-record.sh` and `test_bound_record.sh`: clean.

### Plants

Each plant was applied alone and restored, with bytecode caches cleared, and the tree was clean after each.

| # | plant | result |
|---|---|---|
| 1 | the C1 group check removed | caught: `test_c1_not_of_the_group…` |
| 2 | only a C1 above `g1` caught (`>`) | caught: the same test |
| 3 | only a C1 below `g1` caught (`<`) | **passes** (S2) |
| 4 | `g1 + 1` let through | **passes** (S2) |
| 5 | C1 compared with `g0` | caught: 12 tests |
| 6 | the empty-map branch removed | caught: `test_an_empty_c1_is_the_rigs_error` |
| 7 | `read_turn` takes `g1 <= g0` | caught: the unreadable-turn test |
| 8 | `read_turn` takes three fields | caught: the same |
| 9 | `read_turn` returns the two swapped | caught: 12 tests |
| 10 | `-ge` for `-gt` after the sync | caught: the order test |
| 11 | `sleep 1` for the sync | caught: the order test |
| 12 | `zpool sync -f` | caught: the order test |
| 13 | `zpool sync` of every pool (no name) | caught: the order test |
| 14 | `echo "$g1 $g0"` | caught: the order test |
| 15 | `g1` read before the sync | caught: the order test |
| 16 | `\|\| log` for `\|\| rig_error` on the turn's check | caught: the order test |
| 17 | `open_txg` reads state C | caught: the `open_txg` test |
| 18 | `open_txg` without its guard | caught: the `open_txg` test |
| 19 | the sync's limit 60 → 1 | caught: the order test |
| 20 | `zfs_untune` removed | caught: two tests |
| 21 | `zfs_untune` before the `dmu_tx` read after A | caught: the order test |
| 22 | the watcher ignores the token in "fetched before" (my w3 on #214) | caught: the new test |
| 23 | the watcher fetches on every look | caught: the new test and two others |
| 24 | the token left out of the watcher's key and its read-after | caught: 9 tests |
| 25 | the commit left out of "fetched before" | **passes** (N1) |
| 26 | the commit left out of the read-after | caught: `test_the_rows_commit_is_written_with_its_cut` |
| 27 | node B takes a token on `v1:` (my r14 on #214) | caught: the new case |
| 28 | as 27, with the new case removed | passes: the case is what catches it |

---
_Generated by [Claude Code](https://claude.ai/code)_
