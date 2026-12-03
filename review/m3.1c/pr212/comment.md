## Review of #212 (commit parent check, S1 and S2 of #207's review) at bfce788

Head `bfce788` on `skyzfs-coding`, two commits on 240de57 (`7acc202`, the change; `bfce788`, a doc link). Base `zfs-topology`, now at `a057245` (#211 and #213 have merged since this branch was pushed); this branch merges into it with no conflict. Before I read the description, I read `git diff origin/zfs-topology...bfce788` (20 files, +812 −111) and the M3.1c sections of `docs/skyzfs-m3-notes.md`: "rulings on the coding session's three questions" and "the review's vet of the rulings above".

### Verdict

**I found no defect in the code.**

- S1 and S2 are closed as the lead ruled. I planted each fix out, one at a time, and a test named for it failed each time.
- Both format changes are consistent across every writer and reader I found. Each is versioned, and each older reader refuses the new version by its version number.
- The untokened pending record that M3.1c writes is read correctly, and it is tested in both directions.
- The gates are green in all four feature sets.

**One finding needs the lead's decision before the merge: F1.** It is about the rigs, not about this code. As this pull request stands, merging it breaks course `cnodesc` of the cache rig on `zfs-topology`. Also, no rig has yet run this code on a kernel.

Everything else is a suggestion or a nit, and none of it blocks the merge.

### F1 (needs the lead's decision before the merge; not a defect of the code). The cache rig cannot read the row this change writes, and has not run on it

1. **This pull request's CI did not run the cache rig.** The runs at `bfce788` started at 19:24. They were built against the base as it was then, `9a53614`, which has no `skyzfs-cache-rig.yml`. The rig reached `zfs-topology` with #211 (`826491b`, merged at 20:23). Its path filter takes `crates/skyzfs-upload/**` and `crates/skyzfs-local/**`, so the next push to this branch runs it. None of the rigs that did run serves a `cache` volume with uploads. So the token, row version 3 and the present map's version 3 have not yet been driven on a kernel.
2. **Course `cnodesc` will end with the rig's own error (exit 2), every run, once the cache volume writes version 3.** The steps:
   1. The course uploads one cut of the cache volume C, so C's row becomes version 3 (82 bytes, `[3, 0]`).
   2. It then reads that row with node B (`tests/kernel/cache-record.sh:296-298` on `zfs-topology`).
   3. Node B's `decode_row` matches only the (length, version) pairs (34, 1) and (66, 2) (`bins/skyzfs-nodeb/src/main.rs:399-404`). For C's row it returns `None`, so `row_line` prints `row	unreadable	HEX`, a line of three fields.
   4. `rowcut` (`tests/kernel/cut-record.sh:1208`) prints only lines `row STATE NUMBER GROUP` with `NF == 4`. It prints nothing.
   5. The course ends at `rig_error "no cut in the row before node B's commit"`.

   The guard that follows has the same problem. `guarded … --expect-row STATE:N:G` goes through `row_holds` (`main.rs:537`), which also decodes with `decode_row`, so it would read the row as moved.

   On #211's head this course passed: run 47184130795 shows `nodesc_moved`, `nodesc_state` and `nodesc_no_commit` ok. The other five courses read only head out of node B's row (`read_head`), so as far as I can see they are not affected. I am sure of the cause; I have not run the rig.
3. **The description is out of date on this point.** It says "No rig reads a `cache` volume's row today". That was true at 240de57 and stopped being true with #211. The M3 notes' "S1 and S2 as built" already give node B's v3 read to testing. What they do not record is that a merged rig now depends on it.

**The lead's choice.** Either:

- (a) testing teaches node B version 3 first (`decode_row`, `row_holds`, and `row_line`'s output). `cut_watch.py` needs it too if it is to watch a `cache` volume. Then this branch takes `zfs-topology` in, so that the cache rig runs here, and the lead reads its table before the merge; or
- (b) this merges first, with `cnodesc` known to fail until (a), and the rig is dispatched on `zfs-topology` once node B reads version 3.

Under either, the first run of the cache rig on this code is the first time any of it runs on a kernel.

### Suggestions (none blocks the merge)

**S-1 (low). A failure of `getrandom` stops uploads, and no operator can read why.**

- The failure becomes `Step::BaseNotSynced { why }` (`crates/skyzfs-upload/src/driver.rs:936-944`).
- The uploader turns that step into `State::Stopped` and drops `why` (`crates/skyzfs-upload/src/uploader.rs:694`).
- So the status shows `stopped` with an empty `why` (`bins/skyzfsd/src/upload.rs:1076`). That reads the same as a cut the store kept, or as a failed volume, but here the volume has not failed.

The description's "the driver stops with `BaseNotSynced` ("no randomness for the cut's token")" is true of the step only. The same loss predates this change: the other reasons of `BaseNotSynced`, among them D2's "no longer served" from #207, are dropped the same way.

On Linux this is practically unreachable, since `getrandom(2)` waits until the pool is seeded and then does not fail. Hence low. A fix would carry `why` into `State::Stopped`; the status already has a `why` field.

**S-2 (low). The reason that `NoDescent` gives does not say what differs in S1's case.**

When another instance's swap is on head, the status says that head does not descend from the base, "with cut N of group G of state S recorded as pending onto it". The row, read with any tool, names that same cut, with head as its commit and the base as head's parent. The token is the only difference, and nothing shows it: not the status, and not node B. `Step::NoDescent` drops it (`driver.rs:702`).

It would help to say it in the reason, for example "the row names that cut on head under another token: another instance's swap". #210's `no_descent_why` is the place for it.

**S-3 (nit). One test's doc comment still describes the old scenario.**

`tests/cache.rs:298-306`, the doc of `a_cut_found_named_on_a_head_whose_parent_is_not_the_base_does_not_advance_it`, says "another writer's two commits onto the base, the second of which its row binds to this cut's identity". The body now plants the row with this instance's own token, as "this instance's own commit, landed onto the moved head with its reply lost" (`:322-325`). The doc should say what the body does. That case is one the engine's own swap cannot make, the same point the description makes about `Reparented`.

**S-4 (optional). Two properties hold by construction, and no test names them.**

1. **A `complete` volume's swap writes version 2.** Node B, `cut_watch.py` and every rig on a `complete` volume depend on it. My plant p10 below (`EngineRemote::commit` writes a token for every volume) is caught by 10 tests, but only indirectly, through the retry's comparison of tokens; none of them says "version 2". One assertion on the row's bytes in a driver test (`[2, 0]`, 66 bytes long) would pin it by name.
2. **M3.1c's reader of the present map refuses a version-3 header by its version.** It does: its check is `version != 2 && version != 1`. The row has a pinned copy of its pre-change decoder, and the present map could have one too, for symmetry.

### CI at `bfce788`, read job by job (none of it is a verdict on this pull request)

- **13 workflow runs; 2 jobs failed.**
- **Replay rig, "log reader and planning (no kernel)": failed.** The failing test is `test_group_left_counts_a_live_group_and_not_zombies` (`tests/kernel/test_replay.py`). It checks that a `sleep` it has just killed is a zombie, straight after `p.kill()` and with no wait, so the result depends on timing. The test is testing's, and this diff touches no Python; the job passed on #210's head.

  The kernel jobs of that run passed: "through skyzfsd" on 24.04 and 26.04 ("Every record prefix: 123 of 2192" and "124 of 2192", the pull-request budget, which does not show §9's criterion), and both hole jobs.
- **Agent rig, `bd`: exit 2, the rig's own error.** Two premises are ERROR:
  - `premise_one_group`: cut 19 names 29013 blocks of A's 106496, so A went in more than one group.
  - `premise_abandoned`: no cut was abandoned before the thaw.

  `pin_first_after` FAILED follows from the second: with no abandonment, there is no first cut after one. `bd` is a course on a `complete` volume, and this change does not change what a `complete` volume writes. It passed on #210's head. Testing's branch `skyzfs-testing-bd` (`abb23bd`, "A's group waits on the raised timer") changes the rig for this very premise, and its dispatches since have passed; that branch does not contain this change. A rerun of `bd` here before the merge would settle it.
- **Daemon rig on `skyzfsd`, three images:** every pin passed except `pin_failed_volume_while_a_request_is_held`, which is WAITING, as the guide says it is.
- **The rest:**
  - cut rig on the daemon, including `ubuntu-26.04-upload`: worst exit 0;
  - publish rig: worst exit 0;
  - restore rig: worst exit 0;
  - node B rig: worst exit 0; its FAILED lines are its controls, each caught;
  - control rig: green against its `EXPECTED` table;
  - `ci`, `coverage`, `e2e`, `k3s-smoke`: green.
- **No cache rig run** (F1).
- **Codex** had posted nothing when I read the pull request.

### What I checked, and found to hold

**The row, version 3** (`crates/skyzfs-upload/src/row.rs`).

- **Layout.** The version is a little-endian u16 at 0..2, bytes 2..66 are as in version 2, and the token is at 66..82.
- **Writing.** `encode_with` writes version 3 only when there is a token.
- **Reading.** `decode` reads the version first, then checks the length against that version (82 bytes for 3), then reads the token from 66..82. No version has a checksum, so none is missing here.
- **Lengths.** A version-3 length under version 2, and a version-2 length under version 3, are each refused by their length.
- **The reader before this change.** I diffed the test's copy of that decoder against 240de57, and it is exact. My plant p4 writes version 3's bytes under version 2, which is the "by luck" case: `a_reader_of_versions_1_and_2_refuses_a_row_of_version_3_by_its_version` fails, along with 13 others.
- **A downgrade.**
  - The uploader of a daemon before this change refuses version 3 as `RowError::Version(3)`. For a `cache` volume that is moot, because that daemon refuses the present map at its start (below).
  - For a `complete` volume that shares the remote volume (the cache rig's seed), it is an `Unreadable` mismatch, and the row is never overwritten.
  - Node B returns `None` (F1).
- **Forward.** This daemon reads version 1 and 2 rows as before, with `token: None`.

**The present map's header, version 3** (`crates/skyzfs-local/src/inplace/present.rs`).

- **Writing.**
  - The flag is at byte 82 and the token at 152..168, written only with a pending cut and only with a token.
  - Each header write starts from a zeroed page (`write_pages` uses `Buf::zeroed`), so no token outlives a cleared pending cut or a cleared token.
  - Every write carries version 3.
- **Reading.**
  - The token flag is accepted only in version 3, and only with a pending cut.
  - Bytes 152..168 must be zero where there is no token, as must 83..88 and 168..`SUM_AT`.
  - Every copy's version is checked against {1, 2, 3} before anything else. So M3.1c's reader refuses version 3 by its number, and a downgrade stops at the start.
- **Versions 2 and 1** are read. A version-2 header is written again as version 3 with its flag at 0 at the next write, and its untokened pending cut survives that.
- **Plants.** p8 (a token flag accepted in version 2) and p9 (stray token bytes accepted) are both caught.

**The token.**

- **Its source.** `getrandom::fill`, the operating system's random source, 16 bytes.
- **When it is drawn.** Once per `Upload`, at its first commit (`driver.rs:933-946`), and kept for each retry of that commit. A complete volume never draws one, so it writes version 2.
- **The order.** The token is recorded with the pending cut through `change_base(Pending)`, which ends only once the header is synced. Only after that does `Remote::commit` run, and it writes the same 16 bytes into the row (`remote.rs:327`).
- **Where it is compared.**
  - At descent (`check.rs:194`), where a mismatch is `NoDescent`: uploads and eviction stop, and the base is kept.
  - On the retry after a failed commit (`driver.rs:904-906`), where a mismatch is `GaveUp`, and then `NoDescent` at the next check.

  Nowhere does a mismatch advance the base silently.

**S1 is closed.** Take two instances that do not share a token.

- Whichever swaps second gets a conflict.
- Its retry finds the row under the other's token and gives up.
- Its next check finds its own pending token differs from the row's, and stops.
- The base never moves onto the other's commit.

Plant p1 (descent compares no token) is caught by the descent unit test and by three `cache.rs` tests, among them both `another_instances_…`. Plant p2 (the retry compares no token) is caught by `…_not_taken_on_the_retry`.

Beyond the residue the description names (the same 16 bytes drawn twice), one more case is safe: a copy of the directory made after the pending record was synced holds the same token on disk. It advances onto the original's commit only if that commit was made under that token, that is, of the same cut, with the same blocks as the copy holds. Any new upload draws a new token.

**S2 is closed.** The commit's Ok arm advances the base only where `Landed.parent` is the base (`driver.rs:971-973`). `EngineRemote` takes that parent from `head_parent()` after the swap (`remote.rs:335`): the head that the engine's compare-and-swap expected.

With the real engine, that parent is always the head the check judged. `observe` reports the engine's own head, and the swap expects it. So the condition is defence in depth, and that is why the test needs `Reparented`.

The one path I found where the engine commits onto a head the check did not judge is a commit's retry with a clean engine. There, `observe` opens the engine again at a head that has moved, reports it as current, and the commit is made again (`remote.rs:276-286`). That needs a cut that wrote no block, and every ZFS group writes its labels, so I found no way to reach it. Even there, the new condition keeps the base where it was.

Plant p3 (`descends = true`) is caught by `a_commit_onto_a_parent_that_is_not_the_base_does_not_advance_it`.

**The untokened pending record, both ways.** M3.1c's pending record has no token.

- It matches a row with no token: p7 (it matches none) is caught by the descent unit test and `a_pending_cut_with_no_token_is_found_landed_under_a_row_with_none`.
- It does not match a row with any token: p6 (it matches any) is caught by the unit test and `…_is_not_found_under_a_row_with_one`.

**The crash points.** At each one, the next check does the right thing:

| Where the crash falls | What the next check finds |
|---|---|
| after the token is drawn, before it is recorded | head is the base |
| the record written but not synced | either header copy; no swap happened; head is the base, and the next upload draws again |
| the record synced, the swap not landed | head is the base; the next record overwrites this one |
| the swap landed, its reply lost | the retry finds its own token; after a death, descent finds `Pending`, matched by the token |
| the advance written but not synced | as the row above |
| the advance synced | head is the base, and the judge finds the cut committed |

The existing power-cut tests pin these. They also catch the token being dropped on one side:

- p5, the pending record written with no token, is caught by 5 tests;
- p11, the swap's row written with no token, is caught by 3 tests.

**The status, exit codes and test hooks.**

- The status version is unchanged, and so is the set of states. `Step::NoDescent` still carries a `CommittedCut`.
- The test hooks `pending:N` and `swap:N` count as before.
- No exit code changes.

**The conflict with #210 (head `93eb0f4`).**

- `git merge-tree` finds conflicts in three files, not in `uploader.rs`:
  - `crates/skyzfs-upload/src/lib.rs`, the re-exports: #210 adds `no_descent_why`, and this change adds `Landed`, `Token` and `ROW_VERSION_TOKEN`;
  - `crates/skyzfs-upload/src/remote.rs`, the imports only: #210 adds `decode_pin_row` and `pin_row_key`, and this change adds `Token`;
  - `crates/skyzfs-upload/tests/cache.rs`, in the moved-head test: #210 wraps the store in `Racing` and asserts `eviction_at_release` before the row is put, and this change puts the row with the pending cut's token. Both also add tests at the end of the file.
- `uploader.rs` merges cleanly. This change does not touch it, and `Step::NoDescent`'s `pending` is still a `CommittedCut`, so what `no_descent_why` takes is unchanged. #210 does not touch the present map's header or the row's layout, so the two format changes do not collide with it.
- I resolved it as the union of both sides on `zfs-topology` (`a057245`) and built it. The results:
  - `cargo fmt --check` is clean;
  - `clippy --all-targets -D warnings` of `skyzfs-upload`, `skyzfs-local` and `skyzfsd` is clean, both plain and with `test-hooks`;
  - the tests of `skyzfs-upload` and `skyzfs-local`: 659 passed, 0 failed, 1 ignored. They include the tests the resolution touched: the moved-head test, both `another_instances_…`, and #210's `a_clones_first_cut_goes_up_as_a_delta_onto_its_first_commit`;
  - `skyzfsd --features test-hooks`: 252 passed, 0 failed, #210's `clone` tests among them.

  So the conflict is only mechanical.

**Gates** on `bfce788`, rustc 1.100.1 after `rustup update stable`:

- `cargo fmt --check`: clean.
- `clippy --all-targets -D warnings`: clean in the four feature sets (the workspace; `skyzfs-ublk-sys/control-test-program`; `skyzfsd/test-hooks`; `skyzfs-agent-cli/test-hooks`).
- `cargo test --workspace`: 2343 passed, 0 failed, 16 ignored, as the description says.
- `skyzfsd --features test-hooks`: 224 passed.
- `skyzfs-agent-cli --features test-hooks`: 8 passed.
- `skyzfs-ublk-sys --features control-test-program`: 37 passed, 11 ignored.
- `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps`: clean.

Every plant was reverted after its run, and the tree was clean again.

---
_Generated by [Claude Code](https://claude.ai/code)_
