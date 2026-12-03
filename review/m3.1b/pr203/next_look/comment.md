## Next look at #203 (M3.1b, the fetcher) at f82324d

Reviewed head `f82324dbdbef9c0b315f82863d632c7a58462e7c`. My last review was at a654e44 (comment 7371208385). I read `a654e44..f82324d` first and formed a view, then read the answer (comment 7372466601) and the description.

**The base has changed.** #202 merged (5eb6958), and this pull request now targets `zfs-topology` at e9ca36b. `git diff e9ca36b...f82324d` (28 files) is M3.1b, plus 56835b0, the follow-up to #202's review that the description names (a failed fetch fails a channel read only where a block is absent; a stray answer is dropped; 24 disk seeds). I checked 56835b0 with the rest: it is what it says.

**Verdict: not ready to merge.** The one blocking item is new, and it is not a defect of this head. The lead's ruling 410feea came at 08:36, after this head (08:02). It puts the orderly stop with a held read in M3.1b, and it asks for the memory bound in the help. Everything else my last review raised is settled:

- B1, B2 and B3 are fixed.
- 4 is done as the lead chose.
- N-2 is done as the lead decided.

GATES_LINE PLANTS_LINE CI_LINE

## Blocking

### B4. The lead's ruling 410feea: the orderly stop with a held read, and the memory bound in the help

*Certainty: high that neither is at this head. Both are scope that the ruling adds; neither is a defect in the code as reviewed.*

`zfs-topology` gained 410feea after this head was pushed ("M3.1b: two points from its review"):

- **An orderly stop with a read waiting for storage.** It is ruled M3.1b's, "since it introduces the wait":
  - The stop waits for held requests up to a bound (10 s by default, a parameter).
  - Then the daemon ends as after a `kill -9`, without answering them.
  - The status records that the stop was forced and how many requests were left.

  At f82324d this is under "Not done". `crates/skyzfs-ublk/src/pump.rs:34-38` still says "For M3, not built", and a SIGTERM with a read waiting for storage that is out of reach does not end. The description asks the lead to name a package; the ruling names this one.
- **The memory bound in the daemon's help for the options.** The help of `serve` (`bins/skyzfsd/src/cli.rs:330-345`) says nothing of memory, and the bound is only in the description. The ruling wants "about 3 × queues × depth × W", with the two figures, in the help for `--depth` and `--read-ahead-kib`. It is a small change.

The branch will need 410feea merged in, as with acf12bc. The ruling's second point is text. The first needs code and a test: a held read, a SIGTERM, an end within the bound, and the status line. The daemon rig's kill courses already show the device side of an end "as after a `kill -9`".

## Settled

### B1 and B2: the read-ahead is best effort

*Certainty: high. I checked the code paths, re-ran my own scratch tests, read the author's tests and ran the plants below.*

- **The code.**
  - `wait_for_fetch` asks with `ask_fetches(true)`, and only the read that has just come is widened (`cache.rs:278`).
  - `run_reads` asks with `ask_fetches(false)`, for each read's own blocks (`cache.rs:525`).
  - `fail_reads` fails a read, kernel or channel, only when the failed span lies within the read's blocks and an absent block remains (`cache.rs:395-401`).
  - The channel's read asks for its own blocks only (`volume_read_waits`).
- **B1's scenario** (block 65 `NotFound`, then a read of 70, default window): the read returns the base's block 70. `a_failed_block_fails_only_the_reads_of_it` pins it with `asked == [(64, 64), (70, 1)]`. My scratch test from the first review now passes: B1_SCRATCH.
- **B2's storm stops.** My scratch fetcher fails the tail (101, 27) at once and never ends (64, 36). The read of 64 now asks the tail once in 200 ms, where it was asked at every turn before: B2_SCRATCH. `a_failed_read_ahead_tail_is_not_asked_again` pins `[(64, 36), (101, 27)]`.

I looked for the three things you asked about.

- **A read that waits for ever.** I found none. A read that a failed span does not fail is kept, and at the same `take_fetches` it asks for its own absent blocks, unwidened. A fetch of those lies within the read, so a second failure fails the read. A channel read that a window failed is asked again by the channel, and it asks for its own blocks only. The one wait with no end is the one the design wants: storage out of reach, where the fetcher tries again without end.
- **A read that fails for a block outside its own.** I found none. `within` requires the failed span to be a subset of the read's blocks, so every block of a failed fetch that fails a read is that read's.
- **A fetch begun with no wait after a failure.** There is one, and it is bounded: one unwidened ask per read that a window or another read's span failed. That fetch, if it fails, fails the read. There is no loop.

A cost that remains (not blocking, low): a window that holds a block that always fails (`NotFound`) is fetched whole again at each new miss in that window. Each such miss costs one window GET that fails and one GET of its own blocks. This is bounded by arrivals. It is worth a line under "Not done", or a short memory of windows that failed, if M3.T shows it.

### B3: the path filters

*Certainty: high.*

- Each rig that builds `skyzfsd` lists `crates/skyzfs-fetch/**` in its pull request paths: the agent, cut-daemon, daemon, publish, replay and restore rigs.
- The replay rig also lists it in its comment (lines 33-34) and in the `daemon=` pattern that chooses the daemon jobs (line 164).
- `tests/kernel/cut_plan.py` has it in `UPLOAD_PATHS`.
- The control rig builds only `skyzfs-ublk-sys`, and node B's rig builds only `skyzfs-nodeb`. Neither depends on `skyzfs-fetch`, so neither needs it.
- `python3 tests/kernel/test_cut_plan.py` ran locally: 12 tests, OK. `test_every_crate_under_the_uploader` is among them.
- On the head, "the check's logic (no kernel)" is green in both workflows that run it, and so is shellcheck. LINT_LINE

### 4: the emap, option (a)

*Certainty: high.*

- **Every path covered.** The fetcher opens its base in one place, `Shared::base` (`skyzfs-fetch/src/lib.rs:282-293`), with `use_emap: false` whatever its config says.
  - `load_emap` has a single caller, `load_commit_state` (`skynbd-engine/src/lib.rs:2018`), and that caller returns before it when `use_emap` is false.
  - All five open paths pass `cfg.use_emap` (lines 752, 797, 846, 892, 1143).
  - A clone base's objects come through the same resolver and are never read through an emap.
- **The relabelled-emap reproduction.** Through the fetcher it no longer reads the forged extents: it reads the base's own block. It does not fail with an error. That is the intended result of (a): the fetcher never reads the emap, so there is nothing for it to reject. With the default config, an open still takes the forged map. Authenticating it is D8's encryption package, as the answer says.
  - `a_fetch_reads_the_base_through_its_tree_and_not_its_emap` pins the fetcher's side, and has a control.
  - `an_open_that_takes_no_emap_reads_the_tree_and_not_a_forged_map` pins the engine's side.
- **Existing callers.** `use_emap` is `true` by default, and nothing but the fetcher sets it false, so existing callers do not change. `EngineConfig` has no serde derive, so no config file can lose the field. The engine's suite passes unchanged (ENGINE_COUNT).
- **Nit.** The field's doc still says "option (a), the conservative reading, until the lead decides" (`skynbd-engine/src/lib.rs:171-172`). The lead has decided, so please reword it.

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

  I wrote this as a scratch test (it is not on the branch). N2_SCRATCH Please add it.
- **The store side is unchanged.** `set_base` is called once, in `take_up_marks` (`cache.rs:668`), and the fill does not check which base a fetch read. This is harmless while the base cannot move under a running store. The package that moves it must carry the base to the fill, or drain the fetches first.

### 7: one test per hash-check site, and the plants re-run

PLANT_TABLE

### Earlier findings that were not blocking

- **5, a GET with no time limit.** Fixed. Each try of the open and of a read ends after `try_limit` (30 s) and counts as a backend try (`Shared::tried`). Cancelling a try is safe: the shard cell is a tokio `OnceCell`, and permits drop. Plant t1 (no limit) is caught.
- **6, S3.** A 416 is `BadRange` now. The live test runs in `ci.yml`'s S3 conformance step against MinIO: S3_LINE. Keeping `AccessDenied` and `NoSuchBucket` retried is a stated conservative reading, and I accept it.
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
- **Nit.** `a_cache_volume_holds_no_cuts_and_uploads_nothing_until_m3_1c` tries four of the five refused options and leaves out `--kill-at-upload`.

## How this was checked

- **Gates**, on f82324d with rustc 1.100.1 (the current stable after `rustup update stable`), in a worktree of its own:
  - GATE_DETAIL
- **Plants.** Each plant was an exact replacement, applied only if the text occurred once. Then the crate's tests ran, and the file was restored. The unplanted baseline ran first, in the same build: BASELINE.
- **Scratch tests.** These are for B1, B2 and N-2. They are not on the branch.
- **CI on the head.** CI_DETAIL
- **Codex.** I found no Codex review of this pull request at either head. The reviews and inline comments on it are Gemini's (at a654e44) and the author's answers.

---
_Generated by [Claude Code](https://claude.ai/code)_
