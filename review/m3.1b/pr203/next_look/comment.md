## Next look at #203 (M3.1b, the fetcher) at f82324d

Reviewed head `f82324dbdbef9c0b315f82863d632c7a58462e7c`. My last review was at a654e44 (comment 7371208385). I read `a654e44..f82324d` first and formed a view, then read the answer (comment 7372466601) and the description.

**The base has changed.** #202 merged (5eb6958), and this pull request now targets `zfs-topology` at e9ca36b. `git diff e9ca36b...f82324d` (28 files) is M3.1b, plus 56835b0, the follow-up to #202's review that the description names (a failed fetch fails a channel read only where a block is absent; a stray answer is dropped; 24 disk seeds). I checked 56835b0 with the rest: it is what it says.

**Verdict: not ready to merge.** The one blocking item is new, and it is not a defect of this head. The lead's ruling 410feea came at 08:36 UTC, after this head (08:02). It puts the orderly stop with a held read in M3.1b, and it asks for the memory bound in the help. Everything else my last review raised is settled:

- B1, B2 and B3 are fixed.
- 4 is done as the lead chose.
- N-2 is done as the lead decided.

What this look ran:

- **Plants.** 18 of 20 are caught by the branch's own tests. Of the two that survive, a scratch test catches one (N-2, below), and the other is a test gap (N1, below). All nine hash-check sites are caught.
- **Gates.** fmt, clippy in the four feature sets and `cargo doc` with `-D warnings` are clean. The tests of the changed crates pass, plain and with the test hooks. The whole workspace's tests could not finish here for lack of disk; CI ran them green on amd64 and arm64.
- **CI.** Every check run on the head ended: 66 succeeded, 4 were skipped and none failed. The daemon rig's judge exited 0 on all three daemon jobs.

## Blocking

### B4. The lead's ruling 410feea: the orderly stop with a held read, and the memory bound in the help

*Certainty: high that neither is at this head. Both are scope that the ruling adds; neither is a defect in the code as reviewed.*

`zfs-topology` gained 410feea after this head was pushed. Its new section of the M3 notes is "M3.1b: two points from its review":

- **An orderly stop with a read waiting for storage.** It is ruled M3.1b's, "since it introduces the wait":
  - The stop waits for held requests up to a bound (10 s by default, a parameter).
  - Then the daemon ends as after a `kill -9`, without answering them.
  - The status records that the stop was forced and how many requests were left.

  At f82324d this is under "Not done". `crates/skyzfs-ublk/src/pump.rs:34-38` still says "For M3, not built", and a SIGTERM with a read waiting for storage that is out of reach does not end. The description asks the lead to name a package; the ruling names this one.
- **The memory bound in the daemon's help for the options.** The help of `serve` (`bins/skyzfsd/src/cli.rs:330-345`) says nothing of memory, and the bound is only in the description. The ruling wants "about 3 × queues × depth × W", with the two figures, "said in the daemon's help for the options". I read that as the help of `--depth` and `--read-ahead-kib`. It is a small change.

The branch will need 410feea merged in, as with acf12bc. The ruling's second point is text. The first needs code and a test: a held read, a SIGTERM, an end within the bound, and the status line. The daemon rig's kill courses already show the device side of an end "as after a `kill -9`".

## Settled

### B1 and B2: the read-ahead is best effort

*Certainty: high. I checked the code paths, re-ran my own scratch tests, read the author's tests and ran the plants below.*

- **The code.**
  - `wait_for_fetch` asks with `ask_fetches(true)`, and only the read that has just come is widened (`cache.rs:278`).
  - `run_reads` asks with `ask_fetches(false)`, for each read's own blocks (`cache.rs:525`).
  - `fail_reads` fails a read, kernel or channel, only when the failed span lies within the read's blocks and an absent block remains (`cache.rs:395-401`).
  - The channel's read asks for its own blocks only (`volume_read_waits`).
- **B1's scenario** (block 65 `NotFound`, then a read of 70, default window): the read returns the base's block 70. `a_failed_block_fails_only_the_reads_of_it` pins it with `asked == [(64, 64), (70, 1)]`. My scratch test from the first review now passes: block 70 is read whole, where at a654e44 it failed with block 65's `NotFound`.
- **B2's storm stops.** My scratch fetcher fails the tail (101, 27) at once and never ends (64, 36). The read of 64 now asks the tail once in 200 ms, where it was asked at every turn before: the scratch test that asserts at most one ask passes. `a_failed_read_ahead_tail_is_not_asked_again` pins `[(64, 36), (101, 27)]`.

I looked for the three things you asked about.

- **A read that waits for ever.** I found none. A read that a failed span does not fail is kept, and at the same `take_fetches` it asks for its own absent blocks, unwidened. A fetch of those lies within the read, so a second failure fails the read. A channel read that a window failed is asked again by the channel, and it asks for its own blocks only. The one wait with no end is the one the design wants: storage out of reach, where the fetcher tries again without end.
- **A read that fails for a block outside its own.** I found none. `within` requires the failed span to be a subset of the read's blocks, so every block of a failed fetch that fails a read is that read's.
- **A fetch begun with no wait after a failure.** There is one, and it is bounded: one unwidened ask per read that a window or another read's span failed. That fetch, if it fails, fails the read. There is no loop.

Two points remain, both not blocking: a test gap (N1) and a cost (N5).

### B3: the path filters

*Certainty: high.*

- Each rig that builds `skyzfsd` lists `crates/skyzfs-fetch/**` in its pull request paths: the agent, cut-daemon, daemon, publish, replay and restore rigs.
- The replay rig also lists it in its comment (lines 33-34) and in the `daemon=` pattern that chooses the daemon jobs (line 164).
- `tests/kernel/cut_plan.py` has it in `UPLOAD_PATHS`.
- The control rig builds only `skyzfs-ublk-sys`, and node B's rig builds only `skyzfs-nodeb`. Neither depends on `skyzfs-fetch`, so neither needs it.
- `python3 tests/kernel/test_cut_plan.py` ran locally: 12 tests, OK. `test_every_crate_under_the_uploader` is among them.
- On the head, "the check's logic (no kernel)" is green in both workflows that run it, and so are `lint` and shellcheck. Those were the two red jobs at a654e44.

### 4: the emap, option (a)

*Certainty: high.*

- **Every path covered.** The fetcher opens its base in one place, `Shared::base` (`skyzfs-fetch/src/lib.rs:282-293`), with `use_emap: false` whatever its config says.
  - `load_emap` has a single caller, `load_commit_state` (`skynbd-engine/src/lib.rs:2018`), and that caller returns before it when `use_emap` is false.
  - All five open paths pass `cfg.use_emap` (lines 752, 797, 846, 892, 1143).
  - A clone base's objects come through the same resolver and are never read through an emap.
- **The relabelled-emap reproduction.** Through the fetcher it no longer reads the forged extents: it reads the base's own block. It does not fail with an error. That is the intended result of (a): the fetcher never reads the emap, so there is nothing for it to reject. With the default config, an open still takes the forged map. Authenticating it is D8's encryption package, as the answer says.
  - `a_fetch_reads_the_base_through_its_tree_and_not_its_emap` pins the fetcher's side, and has a control.
  - `an_open_that_takes_no_emap_reads_the_tree_and_not_a_forged_map` pins the engine's side.
- **Existing callers.** `use_emap` is `true` by default, and nothing but the fetcher sets it false, so existing callers do not change. `EngineConfig` has no serde derive, so no config file can lose the field. The engine's suite passes unchanged (`cargo test -p skynbd-engine`: 107 passed).
- One wording nit is N3, below.

### N-2: a fetch reads the base named when it began

*Certainty: high for the fetcher. The store side is as before.*

- **The base is taken at the call.** `begin` clones `(commit, cell)` at the call (`lib.rs:391`) and moves that clone into the task.
  - `fetch` opens that commit in that cell.
  - The open's tries all use that commit, and the read's tries all use that `Arc<Base>` (`Shared::tried`).
  - `set_base` with the same commit keeps the cell. With another commit it puts in a new cell, and fetches under way keep the old engine alive through their `Arc`.
  - Nothing else is keyed by the base: each base is its own engine.

  A later `set_base` does not reach a running fetch.
- **The surviving plant can be caught.** The description says no test can hold a `set_base` between `begin` and the task's first run. One can:
  - Use `threads: 1`, with a wake that blocks the only worker inside the first fetch's `end`.
  - While the worker is held: `begin(2, 1)`, then `set_base(second)`, then let the wake go.
  - Block 2 must then be the first commit's.

  I wrote this as a scratch test (it is not on the branch). It passes on the head, and it fails under the plant "base taken when the task first runs", which the branch's tests let through. Please add it (N2, below).
- **The store side is unchanged.** `set_base` is called once, in `take_up_marks` (`cache.rs:668`), and the fill does not check which base a fetch read. This is harmless while the base cannot move under a running store. The package that moves it must carry the base to the fill, or drain the fetches first.

### 7: one test per hash-check site, and the plants re-run

*Certainty: high.*

The answer says all eight plants are caught. I made my own plants, one at a time. Each was an exact replacement of a check with an unchecked read, or of the new code with the old behaviour. The crate's tests ran, and the file was restored. Nine of the plants are hash sites, since I also planted `materialize`'s root, which b775900 already tested.

| Plant | What it does | Result |
|---|---|---|
| h1 | `fetch_nodes` reads a leaf under an internal root unchecked | caught: `a_leaf_under_an_internal_root_whose_bytes_are_another_leafs_is_refused` |
| h2 | the clone's base commit unchecked | caught: `a_clone_of_a_commit_whose_bytes_are_another_commits_is_refused` |
| h3 | `commit_group`'s commit unchecked | caught: `the_group_of_a_commit_whose_bytes_are_another_commits_is_refused` |
| h4 | `commit_inner`'s read of the shard index before it, unchecked | caught: `a_commit_over_a_shard_index_whose_bytes_are_another_is_refused` |
| h5–h8 | `commit_extents`: the commit, the shard index, a shard root, a leaf, each unchecked in turn | each caught: `the_walk_of_a_commits_extents_checks_what_it_reads` |
| h9 | `materialize`'s shard root unchecked | caught: `a_node_whose_bytes_are_another_nodes_is_refused` |
| e1 | the fetcher opens its base with `use_emap: true` | caught: `a_fetch_reads_the_base_through_its_tree_and_not_its_emap` |
| e2 | `load_commit_state` ignores `use_emap` | caught: `an_open_that_takes_no_emap_reads_the_tree_and_not_a_forged_map`, and the fetcher's test above |
| t1 | no try limit | caught: `a_get_that_is_never_answered_is_given_up_and_tried_again` |
| t2 | `yield_now` for the backoff's sleep | caught: `a_fetch_waits_while_storage_is_out_of_reach_and_ends_when_it_returns` (the 3..=30 bound) |
| n1 | `set_base` keeps the first base | caught: `a_base_named_during_a_slow_fetch_reaches_only_the_fetches_begun_after_it` |
| n2 | the base taken when the task first runs, not in `begin` | **survives** the branch's tests; my scratch test catches it (N2) |
| n3 | a new base keeps the old base's cell | caught: `a_base_named_during_a_slow_fetch_...` |
| b1 | `within` only when the span begins in the read | caught: `a_fetch_that_answers_for_another_count_is_judged_by_the_span_begun` |
| b2 | `within` only when the span ends in the read | caught: the same test |
| b3 | at each arrival every waiting read is widened, not only the new one | **survives** (N1) |
| b4 | `run_reads` asks widened | caught: `a_failed_read_ahead_tail_is_not_asked_again` and my B2 scratch test. Four more tests ran past 60 s, and then the test process was killed (SIGKILL, out of memory), which is the storm's own effect |

The author's two mutants, `CACHE_WIDEN_EVERY_ASK` and `CACHE_FAIL_ON_WINDOW`, have controls in the plain suite. Both controls pass on the head, so each mutant is caught by its test.

### Earlier findings that were not blocking

- **5, a GET with no time limit.** Fixed. Each try of the open and of a read ends after `try_limit` (30 s) and counts as a backend try (`Shared::tried`). Cancelling a try is safe: the shard cell is a tokio `OnceCell`, and permits drop. Plant t1 (no limit) is caught.
- **6, S3.** A 416 is `BadRange` now. The live test runs in `ci.yml`'s S3 conformance step against MinIO, and on this head it passes there (`s3::tests::s3_range_past_the_end_is_a_bad_range ... ok` in the `s3-backends` job). Keeping `AccessDenied` and `NoSuchBucket` retried is a stated conservative reading, and I accept it.
- **8, the orderly stop.** Now B4, by the lead's ruling.
- **9, the base's size.** Answered. B1 and B2 remove both effects I named, and whether a clone can be larger than its base is M3.2's. It is listed.
- **10, the vet's items.** N-2 is above. The fill's direct write on the queue's thread is stated under "Not done".
- **11, smaller points.**
  - The HELP text is fixed.
  - F is not chosen, and that is stated.
  - The memory bound is in the description; B4 asks for it in the help.
  - Uploads on a cache volume are refused.
  - The lack of jitter is stated.
  - Both of Gemini's points are done (4dc4219, 86effc6).

### The lead's rule until M3.1c: cuts and uploads on a cache volume

*Certainty: high.*

- **The refusals are complete.** `uploads_for` (`serve.rs:889-912`) refuses `--hold-cuts`, `--holder`, `--lease-ttl-s`, `--serve-without-upload` and `--kill-at-upload` for a cache volume, before anything is built (`run()` orders it first for a cache volume, `serve.rs:1107-1112`).
  - `--intent-region-mib` and `--no-intent-header-sync` are refused at the parse without `--hold-cuts` (`cli.rs:1172`, `1188`), so they cannot reach a cache volume either.
  - With no uploads, `hold_cuts_of` gives no held cuts.
  - The other hooks (`--commit-delay-ms`, `--refuse-one-commit`, `--fail-log-after`) act on nothing without an uploader or a log.
- **The channel's answer.** `answers` stays `Err(no_upload_reason(true, ..))`, which is `CACHE_TAKES_NO_CUTS`. The `no_upload` handler answers `read` and `volume` (with `uploads: false`) and refuses every other request `no-upload` with that reason.
- One test nit is N4, below.

## Not blocking, new

### N1. "Widened once, when it comes" holds in the code, but no test pins it with two reads

*`cache.rs:278`. Certainty: high that the plant survives; low that it matters soon.*

Plant b3 widens every waiting read again whenever a new read comes. Every cache test passes under it, because each read-ahead test has one read waiting. The effect it would let in is B2's, bounded by arrivals: a failed tail is asked again at each new read anywhere on the volume.

A test that catches it:

- Take the B2 setup: write 100; the fetch of (64, 36) never ends; (101, 27) fails at once.
- Then a read of 300, in another window.
- Assert that (101, 27) was asked once.

I wrote this as a scratch test. It passes on the head. Under b3 it fails, with the fetches asked being `[(64, 36), (101, 27), (101, 27), (256, 64), (300, 1)]`: the tail is asked a second time when the read of 300 comes.

### N2. The N-2 plant that survives can be caught

See N-2 above: one worker, held inside the first fetch's wake, deterministically keeps the second fetch's task from running until after `set_base`. The description's "no test can hold a `set_base` between them" can be dropped once the test is in.

### N3. `use_emap`'s doc predates the decision

`skynbd-engine/src/lib.rs:171-172` says "option (a), the conservative reading, until the lead decides". The lead has decided.

### N4. The refusal test leaves out one option

`a_cache_volume_holds_no_cuts_and_uploads_nothing_until_m3_1c` tries four of the five options that `uploads_for` refuses. `--kill-at-upload` is not among them.

### N5. A block that always fails costs a window GET at each miss near it

*Certainty: high; cost only.*

A window that holds a block that always fails (`NotFound`) is fetched whole again at each new miss in that window: one window GET that fails, then the read's own GET. This is bounded by arrivals, and it is correct. It is worth a line under "Not done", or a short memory of windows that failed, if M3.T shows it.

## How this was checked

- **Gates**, on f82324d with rustc 1.100.1 (the current stable after `rustup update stable`), in a worktree of its own:
  - `cargo fmt --all -- --check`: clean.
  - `cargo clippy --workspace --all-targets -- -D warnings`: exit 0 in all four feature sets, plain and with each of `skyzfsd/test-hooks,skyzfs-local/test-hooks`, `skyzfs-ublk-sys/control-test-program` and `skyzfs-agent-cli/test-hooks`.
  - `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`: exit 0 plain, and exit 0 with `skyzfsd/test-hooks,skyzfs-local/test-hooks`.
  - Tests of the five crates this pull request changes (`skynbd-engine`, `skynbd-store`, `skyzfs-fetch`, `skyzfs-local`, `skyzfsd`): 699 passed, 0 failed, 5 ignored (kernel tests).
  - The same tests with the test hooks (`-p skyzfs-local -p skyzfsd --features skyzfsd/test-hooks,skyzfs-local/test-hooks`): 620 passed, 0 failed, 1 ignored.
  - `cargo test --workspace` did not complete locally, three times. The container's disk is shared with other builds, and each time my guard stopped the build when less than 2.5 GB was left, before any test ran. This is no fault of the branch. The whole workspace's tests rest on CI: `ci.yml`'s `test` and `unit-arm64` passed on this head.
- **Plants.** Each plant was an exact replacement, applied only if the text occurred once. Then the crate's tests ran, and the file was restored. The unplanted baseline ran first, in the same build, and every test passed, the scratch tests included:
  - `skynbd-engine`: 107 passed.
  - `skyzfs-fetch`: 16 passed (15 and the N-2 scratch test).
  - `skyzfs-local --lib cache`: 53 passed (51 and two scratch tests).
- **Scratch tests.** These are for B1, B2, N-2 and N1. They are not on the branch, and the worktree was restored after they ran.
- **CI on the head.** I read the check runs of f82324d through the REST API until every one had ended (70 runs: 66 succeeded, 4 skipped, 0 failed).
  - Of the 4 skipped runs, 3 are `skyzfs-ci.yml`'s jobs on the push, which do not run while a pull request is open. The fourth is coverage's "Publish badges".
  - `ci.yml`'s `test` and `unit-arm64` both passed. Each runs `cargo test --workspace` and then the tests of the three feature packages, so the feature tests are green on amd64 and arm64.
  - **The daemon rig.** I read the logs of its three daemon jobs (ubuntu-24.04, 26.04 and 26.04-arm). In each, `daemon_check.py` ended with rc 0, so every line matched the table `EXPECTED`. `pin_failed_volume_while_a_request_is_held` reads WAITING, as documented. The control `ctl_volume_that_does_not_fail` reads FAIL, which the judge accepted.
  - **Not read.** I did not read the job summaries, which the REST API does not serve. So I did not read the replay rig's tables, nor the stand-in jobs' tables, beyond their success.
  - No rig serves a cache volume; the description says so. The rigs show only that a `complete` volume is unchanged by this pull request.
- **Codex.** I found no Codex review of this pull request at either head. The reviews and inline comments on it are Gemini's (at a654e44) and the author's answers.

---
_Generated by [Claude Code](https://claude.ai/code)_
