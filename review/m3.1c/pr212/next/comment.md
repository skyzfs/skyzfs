## Next look at #212 (commit parent check, S1 and S2 of #207's review) at 09c2938

Head `09c2938` on `skyzfs-coding`, base `zfs-topology`. Since my look at `bfce788` there are two commits:

- `5d6fba5`: S-3 and S-4 (1);
- `09c2938`: a merge of `zfs-topology` at `7a5e757` (#214's merge).

**The merge brings in only the merge.**

- The merge commit's tree is the tree `git merge-tree 5d6fba5 7a5e757` writes, with no conflict.
- The diff against the base, `git diff 7a5e757 09c2938`, has the same patch id as `240de57..5d6fba5`, the pull request's own changes.
- `zfs-topology` has since moved to `e87ee11` (#216: rig tests, `cut_watch.py`'s docs and one line of a node B test). This head merges into it with no conflict.

I read `git diff bfce788..09c2938` and the cache rig's run before I read the answer.

### Verdict

**I found no defect, and nothing blocks the merge.**

- **F1 is closed.** The cache rig ran on this head on `ubuntu-26.04` and `ubuntu-26.04-arm`.
  - The cache volume wrote rows of version 3, and node B read every one of them. No file says `unreadable`.
  - Every course passed on both images, `cnodesc` among them. The worst exit is 0.
  - `cswap` shows the token working end to end on a kernel.
- **S-3 and S-4 (1) are done.** My plants fail the new assertion by name.
- **S-4 (2)'s reason holds.** The property it was meant to guard is already pinned elsewhere (below).
- **Moving S-1 and S-2 to #210 is fine.** They are suggestions, and S-2 needs this pull request's token.
- **The gates are green** in all four feature sets.
- **CI is green on every job.** I read the tables, not the colour. Agent rig part `bd` passed here.

Two nits and one follow-up are below. None of them blocks the merge.

### F1: closed. The cache rig on this head

Run [47226240994](https://github.com/skyzfs/skyzfs/actions/runs/47226240994) has two jobs: [amd64](https://github.com/skyzfs/skyzfs/actions/runs/47226240994/job/144684050798) and [arm64](https://github.com/skyzfs/skyzfs/actions/runs/47226240994/job/144684050875). Both built `c4c7525`, which is "Merge 09c2938 into 7a5e757", the same tree as this head.

**Every course passed on both images.**

- Courses `cput`, `cpend`, `cswap` and `cadv`: every line is `ok`, or `CAUGHT` for the control `ctl_whole_base`.
- Course `ckill`: the same, except `head_at_kill` and `start_found`, which are INFO as designed.
- Course `cnodesc`: `nodesc_moved`, `nodesc_state` and `nodesc_no_commit` are all `ok`.
- Each job ends `done: worst exit 0`.
- No line is NA or WAITING on either image.

**The premise holds: a version 3 row was written, and node B read it.** I took this from the artifacts, which hold node B's `row` output.

| File (each course, both images) | What node B printed |
|---|---|
| `c/seed-row.txt`, the `complete` seed volume S | a row (4 fields), `row_commit` HEX, **`row_token none`**: version 2 |
| `c/kill-row.txt` (5 courses) and `c/end-row.txt` (5 courses), the cache volume C | a row (4 fields), `row_commit` HEX, **`row_token` 32 hex digits**: version 3. The token differs in every file. |
| `cnodesc`: `c/nodesc-row.txt`, C's row that the course reads with `rowcut` before node B's commit | **version 3 with its token, read**: the step that F1 said would end at `rig_error` |
| `cnodesc`: `c/row-after.txt`, node B's own row after its commit | version 2, `row_token none` |

So on each image node B read 11 of C's version 3 rows, and the 6 rows of the `complete` seed were still version 2 on a kernel. `grep unreadable` finds nothing in either artifact.

**`cswap` shows the token's round trip.**

| Image | `start_found` |
|---|---|
| amd64 | `bases_advanced 46, uploaded 45, found_committed 1` |
| arm64 | `bases_advanced 59, uploaded 58, found_committed 1` |

What happened in this course:

1. Serve 2 died after its swap and before the advance.
2. Serve 3 read the pending record from the present map, which is version 3 and carries the token.
3. Serve 3 found head named in the row (version 3) under the same token, and advanced the base.

If the token had been lost or garbled on either side, this line would read `found 0`, and `at_rest` would read `no_descent`. In `cpend` and `cput`, found 0 is the expected result, and that is what the runs show.

**Limits.**

- The run covers the two images a pull request runs. `ubuntu-24.04` runs by dispatch only.
- The rig judges the token by what the daemon does. No line compares the token's bytes in the row with those in the map.

### S-3 and S-4 (1): done, and caught by plants

The new assertion is at `crates/skyzfs-upload/tests/driver.rs:85-93`. It uses the fixture's `row_bytes` (`tests/common/mod.rs:317-324`). I planted each change below by hand, one at a time, ran the tests and reverted it. The tree was clean after each.

| Plant | Result |
|---|---|
| q1 (my p10): `EngineRemote::commit` writes a token for every volume | 11 tests fail, among them `the_first_cut_goes_up_whole_and_the_next_as_a_delta_onto_it` at `driver.rs:89`, "a complete volume writes version 2", left `(82, [3, 0])` |
| q2: the version written and read big-endian, so a complete volume writes `[0, 2]` | 11 tests fail, among them the new assertion by name, left `(66, [0, 2])` |
| q2c: a complete volume writes version 3 in 66 bytes | 92 tests fail. The new test fails before its assertion, at the fixture's decode (`common/mod.rs:335`, `Length(66)`). |
| q3: in version 3 the token at 34..50 and the commit at 50..82, written and read alike | 1 test fails: `row::tests::a_row_of_version_3_is_laid_out_as_documented`. Node B's 39 tests pass. |
| q4: version 3 renumbered 4, written and read alike | 4 tests fail, all in `row::tests`. Node B's tests pass. |
| q5: the present map's header written as version 2 | 4 tests fail, among them `present::tests::the_pending_cuts_token_is_laid_out_as_documented` |

The new assertion cannot see the token's offset or version 3's number, since a complete volume has neither. It does not need to: `row.rs:303-308` pins version 3's layout byte by byte (q3, q4).

S-3: the doc now describes the body, apart from the count in N-1 below.

### S-4 (2) not done: the reason holds

I agree with the answer, and I add one thing. A pinned copy of M3.1c's reader would guard two properties:

1. **Every header that is written carries version 3.** This is already pinned by `present/tests.rs:552`, in `the_pending_cuts_token_is_laid_out_as_documented`. q5 fails it and 3 other tests.
2. **M3.1c's reader refuses version 3.** It checks for versions 1 and 2 only, before the checksum and before reading anything else (`present.rs:410` at `240de57`). That code is history and cannot change, so a copy would only restate it.

A downgrade therefore stops at the daemon's start with `Unreadable::Version(3)`, loudly.

### S-1 and S-2 moved to #210: acceptable

- **Why it is fine.**
  - Both are suggestions.
  - S-2 needs the row's token in `Step::NoDescent`, and that token exists only once this merges.
  - #210 owns the reason's text (`no_descent_why`, in `uploader.rs`).

  Please list both in #210's description, so that they are tracked where they will be done.
- **The two pull requests still merge in either order, mechanically.** I checked with `git merge-tree` against #210's current head `54fbdee`, which has moved since `93eb0f4` at my last look.
  - **This first, then #210:** three files conflict.
    - `crates/skyzfs-upload/src/lib.rs`: the re-exports;
    - `crates/skyzfs-upload/src/remote.rs`: the imports;
    - `crates/skyzfs-upload/tests/cache.rs`: the moved-head test's body, and the tests both add at the end.
  - **#210 first, then this:** #210 merges into `zfs-topology` with no conflict, and this then conflicts in the same three files.
  - **Either way,** `uploader.rs` merges cleanly, and S-3's doc change merges without a conflict.

### Follow-up (not blocking; coding's answer already plans it): node B's cross-test with the uploader's row

`the_row_codec_is_the_uploaders` (`bins/skyzfs-nodeb/src/main.rs:1411`) still builds rows only with `row::encode` (version 2). Its loop of bytes that both sides refuse stops at 80 bytes (`main.rs:1470`).

So under q3 and q4, where the uploader's version 3 differs from node B's, all 39 node B tests pass. Each drift is caught only by the uploader's own layout test.

Today each side pins the same offsets in its own literal test, so a drift on one side alone is caught on that side. Now that both codecs are in one tree, the planned extension would tie them together:

- version 3 through `row::encode_with`, read by `decode_row`;
- lengths up to at least 83.

### Nits (none blocks)

**N-1. The parent test's doc counts three commits where the body makes two** (`crates/skyzfs-upload/tests/cache.rs:298-305`, and the inline comment at `:324-325`).

- The doc says "another writer's two commits moved head, and this instance's own commit then landed onto the moved head".
- The body calls `fx.move_head()` twice (`:321-322`), then `put_row_on_head_with` (`:327`). That helper names head as the row's commit and commits nothing (`common/mod.rs:406-410`).
- So the second of the "two" commits stands in for this instance's own commit, and its parent, the first, is not the base.

A wording that matches: "another writer's commit moved head, and a second commit onto it stands for this instance's own, landed with its reply lost: the row names it under this instance's token". I am sure of this.

**N-2. The description has three stale lines.**

1. It says node B and `cut_watch.py` "read versions 1 and 2, see no change on the volumes they watch today". Since #214 they read version 3 too.
2. The conflict with #210 is described as "the same reason text in `uploader.rs` … and the driver test fixture". The conflicts are in `lib.rs`, `remote.rs` and `tests/cache.rs`, and `uploader.rs` merges cleanly.
3. "CI: linked here when the runs on this head end": they have ended.

For the lead: the M3 notes' "S1 and S2 as built" still say that node B's `decode_row` and `cut_watch.py` "do not read v3 yet". That stopped being true with #214.

### Gates on 09c2938

rustc 1.100.1, after `rustup update stable`.

- `cargo fmt --all -- --check`: clean.
- `clippy --all-targets -D warnings`: clean in four sets: the workspace; `skyzfs-ublk-sys --features control-test-program`; `skyzfsd --features test-hooks`; `skyzfs-agent-cli --features test-hooks`.
- `cargo test --workspace`: 2354 passed, 0 failed, 16 ignored, as the answer says.
- `skyzfsd --features test-hooks`: 224 passed, 0 failed.
- `skyzfs-agent-cli --features test-hooks`: 8 passed, 0 failed.
- `skyzfs-ublk-sys --features control-test-program`: 37 passed, 0 failed, 11 ignored.
- `RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps`: clean.
- The tests and docs were built without debug info.

### CI on 09c2938, read job by job

There are 14 workflow runs, and every one is green.

- **Cache rig:** above.
- **Agent rig:** all 10 parts end worst exit 0.
  - **`bd` is not red here.** Both premises are `ok`:
    - `premise_one_group`: cut 19 has 107670 blocks in its map, and A has 106496;
    - `premise_abandoned`: 2 cuts were abandoned at the bound, 1 of them before the freeze.
  - Every pin of `bd` is `ok`.
  - #215's change (in the base since `04d081e`) held in this run. That is one run. #216 has since merged and changes `bd` again.
- **Replay rig:**
  - "Log reader and planning (no kernel)" passed this time. The timing test `test_group_left_counts_a_live_group_and_not_zombies` (`tests/kernel/test_replay.py:1317-1324`) is unchanged, so it can still flake.
  - "Through skyzfsd": "Every record prefix: 120 of 2117" on 26.04 and "121 of 2169" on 24.04. That is the pull-request budget, which does not show §9's criterion. `zdb -bcc` exited 0 at the end of the log.
  - "Write into a hole", both images: every checked prefix is as §4.1 allows.
- **Daemon rig on `skyzfsd`**, on ubuntu-24.04, 26.04 and 26.04-arm. Each image has:
  - 55 PASS;
  - 6 FAIL, all of them controls (`ctl_*`) caught;
  - 2 NA, of the in-place store;
  - 1 WAITING, `pin_failed_volume_while_a_request_is_held`, as the guide says.
- **Cut rig on the daemon** (26.04, 26.04-upload, 26.04-arm): worst exit 0.
- **Node B rig** (2 images): worst exit 0. Its FAILED lines are its controls, each caught.
- **Publish rig:** worst exit 0.
- **Restore rig** (2 images): worst exit 0. Its `rlater` NA lines are the existing ones.
- **Control rig:** the three images are green against `EXPECTED`.
- **`ci`** (with `unit-arm64`), **`skyzfs-ci`**, **`coverage`**, **`e2e`**, **`k3s-smoke`**: green.
- **Codex** had posted nothing on the pull request. I looked before CI and again after it ended.

### Can it merge?

Yes, as far as this review goes:

- there is no defect;
- F1 is settled by the cache rig's run on this head;
- every job of CI is green.

The lead reads the cache rig's table before the merge (the run above). The nits are optional. The node B cross-test and S-1/S-2 in #210 are follow-ups that coding's answer already names.

---
_Generated by [Claude Code](https://claude.ai/code)_
