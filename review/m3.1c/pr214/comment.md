## Review of #214 (F1 of #212's review: node B and the watcher read row version 3) at ac3a050

Head `ac3a050` on `skyzfs-testing`, two commits (`350d06d`, `ac3a050`) on `a057245`. Base `zfs-topology` is at `5c2a754` now (a notes commit only); the branch merges into it with no conflict. Before I read the description, I read `git diff origin/zfs-topology...ac3a050` (4 files, +276 −52) and #212's codec, `crates/skyzfs-upload/src/row.rs` at `bfce788`.

### Verdict

**I found no defect. Nothing here blocks the merge.**

- Node B's `decode_row`, `encode_row`, `row_line`, `row_spec` and `row_holds` read and write version 3 as #212's `row.rs` does: version 2's 66 bytes, then the 16-byte token at 66..82, 82 bytes in all, little-endian version, no checksum.
- I merged this branch with #212's head in scratch and ran a v3 cross-test against the uploader's own codec (S-1): the two agree, both ways and at every length I tried.
- Each of the plants I made in the version table and the token's offset is caught by a test named for it. Two plants survive, and neither is a defect (S-2, N-1).
- Gates are green. CI at the head is complete, and every rig that reads node B's row ended with worst exit 0. None of it drives a version-3 row.

**Not this PR's to block, but say it to the lead:** a version-3 row has still not met node B on a kernel. Under the ruling (a), that run is the cache rig on #212 once #212 takes `zfs-topology` in with this branch. It gates #212's merge, not this one. It can also run today, by dispatch, without waiting for either merge (see "A rig run on version 3").

### Suggestions (none blocks the merge)

**S-1 (low; the timing needs a word from the lead). The cross-test with the uploader does not reach version 3.**

`the_row_codec_is_the_uploaders` (`bins/skyzfs-nodeb/src/main.rs:1411`) does two things:

- it round-trips only versions 1 and 2;
- its comparison of refusals stops at 80 bytes (`for len in 0..=80usize`, `:1470`), two short of version 3.

That is right on this branch: the base's uploader refuses version 3, so the loop could not go past 81 here. The description says the version-3 cross-test "goes with the next change to node B".

I would tie it to #212 instead. That cross-test is the one place that keeps the two codecs from drifting (the review of #134, G3), and version 3 is where they can drift now. Until it is extended, the test's doc (`:1404-1409`, "rows of both versions … up to 80") holds for versions 1 and 2 only.

**It passes today, so it is a test to add, not a fix.** In a scratch merge of `ac3a050`, `zfs-topology` and `bfce788`, I added a test that:

- takes `row::encode_with(cut, commit, Some(token))` through `decode_row` (cut, commit and token as written), and node B's `encode_row` of the same back to the same bytes and through `row::decode`;
- compares `decode_row(b).is_some()` with `row::decode(b).is_ok()` at every length from 0 to 120 for the versions 0 to 5, 0x0103, 0x0301 and 0xffff.

It passed (40 tests).

Two ways to place it:

- in #212's merge of `zfs-topology`, the first tree where both codecs read version 3;
- in a testing pull request straight after #212 merges.

Which one is the lead's call. "The next change to node B" leaves no date.

**S-2 (low). The watcher's handling of a token that changes after a fetch is not pinned by any test.**

My plant w3 survives all 15 tests in `test_cut_watch.py`. It makes the "fetched before" comparison (`tests/kernel/cut_watch.py:177`, `key == self.last`) ignore the token, and leaves the under-the-read comparison (`:185`) as it is.

As written, the comparison does not ignore the token. Take a row whose token alone changes after a fetch: same head, cut and commit.

1. The watcher fetches it again.
2. `uploaded.tsv` gets a second line equal to the first except for its times. The token is not among the eight fields, rightly, since `read_uploaded` takes 7 or 8.
3. `daemons_fetches` puts that number in `twice` (`cut_daemon_check.py:1787`). The course fails with "cuts [n] were at head under two commits", which is not what happened. It does not fail if the course recorded that write in `others.tsv`.

Nothing makes such a change today:

- the daemon writes a token only in a head swap, so head moves with it;
- no course uses `set-row`'s new five-field form.

So this is theoretical. I would keep the fetch again: a row rewritten under the same head should not pass silently. I would pin that behaviour with a test, and say in the module doc that such a change shows up as the same cut fetched twice.

**N-1 (nit). A token on `v1:` is not tested, although the test's comment says it is.**

`a_row_of_version_3_is_named_with_its_token` says "a token on v1:, is refused" (`main.rs:1836`). The case it lists, `v1:{state}:1:1007:{commit}` (`:1839`), has no token.

My plant r14 drops `if !v1` from the five-field arm of `row_spec` (`:523`), and every test still passes. Under that plant, `v1:S:N:G:C:T` writes a row of version 3 under a `v1:` spec. One more case in that list closes it: `format!("v1:{state}:1:1007:{commit}:{token}")`.

**N-2 (nit). Wording that still counts two versions, or misses the token form.**

- Module doc `main.rs:121`: `STATE:NUMBER:GROUP` "holds for a row of either version". It is now any of three. The test comment at `:1880` says the same.
- `move-head`'s doc (`:74-75`), `move_head_row`'s doc (`:849-851`) and its error (`:861`) name only `STATE:NUMBER:GROUP:COMMIT`. The five-field form is a `WithCommit` too, so `move-head --row` takes it and writes version 3.
- The cross-test's doc (`:1404-1409`): see S-1.

**N-3 (nit, description).** "the cache rig's row, nodesc and end-row steps would fail on it" overstates it. As far as I can see, only `cnodesc` fails:

- it fails at `rowcut` (`cache-record.sh:297`), then at its guard;
- `kill-row.txt` and `end-row.txt` are read only for head (`cache_check.read_head`);
- `end_row` settles on the whole text, and an unreadable row prints the same text twice.

This matches #212's review.

### The three points asked

**1. The version before the length; short input.**

`decode_row` (`main.rs:411`) matches the length and the first two bytes together, as one pair: (34, `[1, 0]`), (66, `[2, 0]`) or (82, `[3, 0]`), and `None` for anything else. There is no order between the two checks, but the effect is `row.rs`'s:

- a version is read only at its own length;
- an unknown version is read at no length.

`row.rs` returns two different errors: `Version(v)` for an unknown version, and `Length(n)` for a known version of the wrong length. Node B prints both as `row unreadable HEX`. For its readers that is enough: they want a cut or no cut, and the hex carries both the version and the length.

There is no panic on short input. `b.get(..2)` is `None` below two bytes, and the slices come only after an exact length has matched. My plant r12 (`b[..2]`) panics at lengths 0 and 1, and the cross-test catches it.

**2. The per-version tests and version 4.**

There is a test for each version and one for version 4, and every plant in the version table or in the token's offset is caught:

| Plant | Caught by |
|---|---|
| r1: version 4 read at version 3's length | `a_row_of_version_4_is_refused` |
| r2: version 4 read at any length from 82 | `a_row_of_version_4_is_refused` |
| r3: any version read at 82 bytes (the description's plant) | the tests of versions 1, 2 and 4 |
| r4: token read at 65..81 | both version-3 tests |
| r5: token read at 50..66 | both version-3 tests |
| r6: version 3 read at 66 bytes | the version-3 test and the cross-test |
| r7: version 2 read at 82 bytes | the version-2 test |
| r8: `encode_row` tags a commit and token as version 2 | both version-3 tests |
| r9: `encode_row` drops the token | both version-3 tests |
| r10: `--expect-row STATE:N:G` does not hold on a version-3 row (the F1 guard) | `a_row_of_version_3_is_named_with_its_token` |
| r11: six fields accepted | the version-3 test and the version-4 test |
| r12: `b[..2]` | the cross-test |
| r13: `row_token` always `none` | `a_row_of_version_3_names_its_commit_and_token` |
| r14: a token on `v1:` | nothing (N-1) |

**I do not want the version named in `row unreadable`, not in the `row` line.** `rowcut` (`cut-record.sh:1208`) takes any `row` line with four fields and a numeric third field. I checked with its own awk: `row unreadable 4 HEX` comes out as a cut of state `unreadable`, number 4, group HEX.

The hex already starts with the version (`0400…`). If the version is ever wanted, it belongs on a line of its own (`row_version N`). Every reader of node B's `row` I found picks lines by their first field and passes over the others.

**3. The watcher.**

- **What it compares.** It compares the tuple (head line, row line, `row_commit`, `row_token`) in two places:
  - with the last cut fetched, to decide whether to fetch at all;
  - after `get`, with the same tuple read again, to decide whether the image is the cut the row names.
- **What "dropping a fetch" means.** The step returns `False` after `get`. It writes nothing to `uploaded.tsv` or `uploaded-blocks.tsv`, logs "head moved under the read", and leaves `last` and `settled` as they were. The next look, half a second later, reads the new tuple and fetches it, so nothing is lost. `finish` tries three times.
- **A token that changes with the same commit and the same head.**
  - Under the read: the fetch is dropped, and the next look fetches it (one line).
  - After a fetch: a second line (S-2).
  - Either way, it is never recorded as a new head: the head field in `uploaded.tsv` stays the same.
- **A real head change at the same time as a token change.** Head comes first in both comparisons, so the change is seen in both. My plant w7 (head out of the tuple) is caught by `test_head_or_the_row_alone_moved`.
- **The other plants on the watcher.** Each is caught:
  - w1 (no token in the tuple) and w2 (no token after the read), by `test_a_rows_token_that_moved_drops_the_fetch`;
  - w4 (`row_token` not read), by that test and by `test_rows`;
  - w5 (`row_token` required, which breaks a node B from before), by 11 tests;
  - w6 (an unreadable row fetched), by `test_a_row_of_a_version_node_b_does_not_read_is_not_fetched`.
- **The watcher runs only beside `complete` volumes.** `begin_daemon` starts it whenever there are uploads (`cut-record.sh:616`): in the cut rig's upload job, and in the publish and agent rigs. The cache rig starts it with the seed and stops it in `cache_seed` (`cache-record.sh:138`), before C exists. So no rig watches a cache volume yet. The watcher's version-3 path is ready, but nothing drives it.

**The other readers of node B's row.** I grepped `tests/`, `bins/` and `.github/` for `decode_row`, `row unreadable`, `row_commit` and the readers of `nodeb row`. Each one picks lines by key, and none counts lines:

- `rowcut`, `end_row` and `guarded` (`cut-record.sh`);
- `cnodesc` (`cache-record.sh:296-308`);
- `cut_daemon_check.read_row`, also used by `publish_check` and `agent_bound_check`;
- `cache_check.read_head` and `nodesc_facts`;
- `cut_watch.parse_row`.

`read_row` passing over `row_token` is pinned by the new case in `test_cut_daemon_main.py`. The only other decoder of the row's bytes is the uploader's `row.rs`.

**The F1 path on #212, read through.** `cnodesc` takes these steps once C writes version 3:

1. `nbrow`, then `rowcut`, now reads the cut.
2. `guarded … "$st:$n:$g" move-head` goes through `row_holds`' `Cut` arm. That arm now decodes version 3, so the guard holds and the commit keeps the row's bytes.
3. `set-row --row FOREIGN:1:G` under the same guard then writes a row of version 2 that names node B's commit. `rowset.txt`'s `row_commit` is what `nodesc_facts` reads.

I see nothing else in that path that reads the token.

### Gates (at ac3a050, stable 1.100.1 after `rustup update stable`)

- `cargo fmt --all -- --check`: clean.
- `cargo test -p skyzfs-nodeb`: 39 passed.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean in each of the four sets:
  - plain;
  - `skyzfsd/test-hooks,skyzfs-local/test-hooks`;
  - `skyzfs-ublk-sys/control-test-program`;
  - `skyzfs-agent-cli/test-hooks`.

  `skyzfs-nodeb` has no features of its own.
- `RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps`: clean in the same four sets.
- Python, with bytecode caches cleared before and after:
  - `test_cut_watch` 15 OK;
  - `test_cut_daemon_main` 42 OK;
  - `test_cut_daemon_check` 104 OK;
  - `test_cache_check` 44 OK;
  - `test_nodeb_check` 46 OK;
  - `test_publish_check` 48 OK;
  - `test_publish_check_main` 73 OK;
  - `test_agent_bound_check` 79 OK.
- Shell: `test_cut_record.sh` and `test_cache_record.sh` all passed.

### CI at ac3a050, read job by job (tables from the job logs)

All 13 `pull_request` runs are complete.

**The rigs that read node B's row ran, and each ended with worst exit 0.**

- **Cache rig, `ubuntu-26.04` and `ubuntu-26.04-arm`:** all six courses ran.
  - `cput`, `cpend`, `cswap` and `cadv`: 16 ok each.
  - `ckill`: 14 ok.
  - `cnodesc`: `nodesc_moved`, `nodesc_state` and `nodesc_no_commit` ok. So the guarded `move-head` and `set-row` work through the new `row_holds`, on version-2 rows.
  - Each CAUGHT line is a control.
- **Cut rig on the daemon (`record through skyzfsd`), `ubuntu-26.04`, `ubuntu-26.04-arm` and `ubuntu-26.04-upload`.** The upload job runs the watcher, and all eight courses pass every `upload_*` line: life, umoved, urow, ukill, ulease, ulost, uv1 and uv1moved.
- **Publish rig, `ubuntu-26.04`:** `pin_watcher_reads` ok.
- **Agent rig:** all ten courses on `ubuntu-26.04`, `bd` included. `k` took 43 minutes against 28 on #212's run; it is the only slow one, and runner noise as far as I can tell.
- **Restore rig, both images.** Its NA lines are the ones the rig expects (M3.1, N4).
- **Node B rig, both images.** Its CAUGHT lines are its controls.

**The rest:** `ci` (lint, test, unit-arm64, shellcheck, s3-backends, chart-lint), `coverage` and `e2e` are all green.

**What the author cancelled, and why that is right.** The comment on the pull request lists them. Of these:

- The kernel probe, the daemon rig and the replay rig use none of the four files this pull request changes.
- The cut rig on the reference server runs without uploads, so it starts neither node B nor the watcher. It is triggered by `tests/kernel/cut*`, which also matches `cut_watch.py`, and not only by `test_cut*` as the comment says.
- The `push` runs are replaced by the `pull_request` runs.

**Codex** had posted nothing when I last read the pull request.

### A rig run on version 3

**None of the runs above drives a version-3 row.** This branch's base has no version-3 writer, so the cache rig here serves C with rows of version 2. These runs show that the readers still read versions 1 and 2 on a kernel, through every course that reads the row, and that the watcher still works with the new line. That is what this pull request can show, and it is enough to merge it.

**The first end-to-end run of version 3 is needed before #212 merges, not before this does.** Two places can run it:

1. **As the lead ruled.** #212 takes `zfs-topology` in once this has merged. Its next push runs the cache rig, since #212 touches `crates/skyzfs-upload/**`. That run covers both images and all six courses, built against the base as it then is.
2. **Today, without waiting for either merge.** Dispatch `skyzfs-cache-rig.yml` on `skyzfs-testing` with `daemon_ref` = `bfce78827a7284f9b395e33ffea2569356807444`. The rig and node B come from this branch, and `skyzfsd` from #212's head. Since #212's base `240de57`, `zfs-topology` has changed only node B and `skyzfs-blkcheck` among the crates and binaries, nothing `skyzfsd` is built from. So that daemon is the one #212 would merge. Leave `recordings` empty for all six courses, or give `cnodesc` alone.

   If node B is wrong on a kernel, this run finds it while the fix can still go on this pull request. It does not replace (1), which the lead reads before merging #212.

---
_Generated by [Claude Code](https://claude.ai/code)_
