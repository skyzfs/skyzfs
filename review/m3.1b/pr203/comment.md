## Review of #203 (M3.1b, the fetcher) at a654e44

Reviewed head `a654e44affae34257e6cc3320068d28a7e747999` against its base `skyzfs-coding` at 120c505, so the diff is M3.1b alone (`git diff origin/skyzfs-coding...a654e44`). I formed a view from the diff, design §4.1, §5 and D8, the M3 notes and the vet on 0e61f21 before reading the description.

**Verdict: not ready to merge.** Three findings block:

- **B1**, a read of a good block fails because another block of its read-ahead window fails.
- **B2**, a failed read-ahead tail is asked again with no wait while the head of its window is pending.
- **B3**, CI is red on the head: `crates/skyzfs-fetch` is in no rig's path filter.

B1 and B2 have one cause and probably one fix. Finding 4 (the emap) needs a decision from the lead; until then it is not blocking.

What holds up:

- The base comes from the present map's header at `take_up_marks`, and a map with no base refuses the start.
- `open_at_commit` reads no refs.
- The queue's thread only begins and collects fetches.
- The GET cap is shared.
- `Drop` is prompt.
- The retry classification is right for the memory store.
- Both plants that "survive by construction" are truly equivalent:
  - `Engine::read` allocates exactly `len` and fails a short ranged read as `Corrupt`.
  - `PresentMap::runs` clips to the volume (present.rs:577).

## Blocking

### B1. A read of a good block fails because another block of its read-ahead window fails

*cache.rs:258-290 (`ask_fetches`) and cache.rs:380-410 (`fail_reads`). Certainty: high, reproduced.*

**What happens.** `ask_fetches` widens a read to its aligned window and begins the absent runs of the window as fetches. When such a fetch fails, `take_fetches` calls `fail_reads(first, count, kind)` with the whole fetched span. `fail_reads` fails every waiting read whose own blocks meet that span and are absent. The channel's `awaited` reads are marked failed by the same overlap test (cache.rs:360-369).

So a block the read never asked for, if it fails, fails the read. The next read of the same block asks for the same window again and fails again. One bad block can make every block of its window unreadable, 64 blocks at the default W of 256 KiB. That holds for:

- a missing segment, `NotFound`, where the window reaches into another segment;
- a short or bad range, `InvalidData`;
- a window that crosses the base's end, `InvalidInput`, see finding 9.

Every good block among them reads correctly when asked for alone. ZFS on a pool without redundancy returns such an EIO to the application and records a permanent error in a file whose data is intact. The description's rule, "every other answer is final", is meant for the blocks whose answer it is.

**Scenario, run as a scratch test in `tests/cache.rs`:**

1. A `cache` volume. The fake fetch fails block 65 with `NotFound`.
2. With `read_ahead = Some(BLOCK)`, a read of block 70 returns the base's block 70.
3. With the default window, the same read fails with `Io(NotFound)`, and fails again when asked a second time. `asked()` shows `[(64, 64), (64, 64)]`.

```rust
control.fail(65, Some(io::ErrorKind::NotFound));
let first = content(&mut store, 70);   // Err(Io(NotFound)) with the default window
let again = content(&mut store, 70);   // Err(Io(NotFound)) again; asked [(64, 64), (64, 64)]
// with start_cache (one-block window): Ok(base_of(70))
```

No test of the PR has a failure inside a widened window. `a_miss_fetches_the_window_around_it` covers only success.

### B2. A failed read-ahead tail is asked again with no wait while the head of its window is pending

*cache.rs:258-290 (`ask_fetches`, called from `run_reads` after every `take_fetches`). Certainty: high, reproduced. Gemini found the same, at cache.rs:274; this adds a measurement.*

**What happens.** A present or busy block splits a window into a head and a tail. When the tail fails final while the head is pending:

- the read is not failed, because its own blocks are in the head;
- the next collect widens the read again and finds the tail absent and not being fetched;
- so it begins the tail again.

**Scenario, run as a scratch test:**

1. A fake fetch fails at once any fetch from block 101 on and never ends the others.
2. Write block 100, then read block 64. This begins `(64, 36)` and `(101, 27)`.
3. Poll `store.wait` for 200 ms.

The result was 158,955 fetches begun, 158,954 of them `(101, 27)`.

**With the real fetcher**, each re-ask is one spawned task. For `NotFound` or a corrupt node it is one GET per round trip. It lasts as long as the head is pending, and that has no limit while the head retries a `Backend` error (finding 6 makes more answers `Backend`). For a tail past the base's end, `check_io` fails before any GET, and the loop runs at CPU speed.

**The fix.** Gemini's suggestion, widen only once when a read arrives, fixes B2 but not B1. One rule fixes both: a block brought by read-ahead is best effort.

- Widen once, when a read arrives.
- When a fetch fails, re-ask the waiting reads' own absent blocks without widening.
- Fail a read only when a fetch within its own blocks fails.

Please add the two scenarios above as tests, each with a plant.

### B3. CI is red on the head: `crates/skyzfs-fetch` is in no rig's path filter

*`tests/kernel/cut_plan.py:33-68` (`UPLOAD_PATHS`) and the `pull_request.paths` of six workflows. Certainty: certain.*

`skyzfsd` now depends on `skyzfs-fetch` (bins/skyzfsd/Cargo.toml:31). `test_every_crate_under_the_uploader` exists to catch a new crate in the daemon's closure that is not in the plan, and it fails on this head:

```
FAIL: test_every_crate_under_the_uploader (__main__.Plan.test_every_crate_under_the_uploader) [crates/skyzfs-fetch]
AssertionError: False is not true : crates/skyzfs-fetch
```

It fails in two check runs:

- "the check's logic (no kernel)" of `skyzfs-cut-daemon`: https://github.com/skyzfs/skyzfs/actions/runs/47051627376/job/144064727704
- `lint` of `ci`: https://github.com/skyzfs/skyzfs/actions/runs/47051627362/job/144066418953

In `lint`, step 23 fails, so everything after it was skipped: the remaining Python tests, `cargo fmt`, the four clippy runs and `cargo doc`. CI has not run those on this head.

The same path is missing from every workflow that lists `bins/skyzfsd/**`:

- `skyzfs-agent-rig.yml`
- `skyzfs-cut-daemon.yml`
- `skyzfs-daemon-rig.yml`
- `skyzfs-publish-rig.yml`
- `skyzfs-replay-rig.yml`, both its `paths` and the `daemon=` pattern at line 162
- `skyzfs-restore-rig.yml`

As things stand, a later change to the fetcher alone starts none of the rigs that drive `skyzfsd`. The fix is to add `crates/skyzfs-fetch/` to `UPLOAD_PATHS` and `crates/skyzfs-fetch/**` to those filters. CLAUDE.md's lists are the lead's to update.

## Needs a decision from the lead

### 4. An emap is served without the node hash checks

*lib.rs:1971-2017 (`load_commit_state`, `load_emap`) and index.rs:593-603 (`materialize`). Certainty: high, reproduced. Gemini found the same, at lib.rs:1966.*

**What happens.** `load_commit_state` checks the commit and the shard index. It then attaches `emap/<commit>` when there is one, and `materialize` takes each shard's extents from the emap before it reads any node. `load_emap` checks only `header.commit` and `header.shard_bytes`, and nothing ties a shard's extents in the emap to that shard's root hash.

`snapshot_create` writes an emap, and the base of a `cache` volume made by M3.2's clone is a snapshot's commit. So for the case M3 serves, the node checks this PR adds are not reached below the shard index. A shard's nodes are checked only when its commit has no emap.

**Scenario, as a scratch engine test:**

1. Commit A with block 0 = 1, then `write_emap`. Commit B with block 0 = 2.
2. Decode A's emap and re-encode it with `encode_emap(B, …)`. Put it at `emap/B`.
3. `open_at_commit(B).read(0, 4096)` returns 1s, with no error and no warning.

D8 already lists the emap among the objects the encryption package authenticates, so this does not break the letter of M3.1b. It does contradict the description ("Every read of a commit or a tree node … now goes through `get_commit` and `get_node`"), and it makes the D8 item hollow for M3's real base.

**Two cheap ways out.**

- (a) An `EngineConfig` switch that the fetcher sets so that emaps are not used. A base's open then walks the tree: one GET per node, as before D-M7.
- (b) Keep the emap, and say so in the description, the HELP text and D8's list.

My preference is (a). The lead decides.

## Not blocking

### 5. A GET has no time limit, so a hung GET is never tried again

*`crates/skynbd-store/src/s3.rs:27-75` sets no timeouts, and fetch/src/lib.rs:296-313 waits on `base.read` with no limit. Certainty: medium; this rests on the SDK's defaults.*

**What happens.** With `BehaviorVersion::latest()` the S3 client has a connect timeout of 3.1 s and no read or operation timeout. Stalled-stream protection covers bodies, not a response that never starts.

Suppose the network drops packets after a GET was sent. That GET hangs until TCP gives up, about 15 minutes on Linux defaults while the request is unacknowledged. Once the request has been acknowledged and only the answer is lost, it hangs for ever unless TCP keep-alive is on. All the while it holds one of the 16 `read_gets` permits. Sixteen such GETs stop every fetch until they end.

That works against N1 and the exit criterion: "a read waits while storage is out of reach", with ten minutes out of reach, and work resumes when storage returns.

**Suggested fix:**

- a `tokio::time::timeout` around each `base.read` and each open, counted as a `Backend` try;
- or an operation-attempt timeout on the client.

A test of this needs a store that accepts a GET and never answers. A fake store can do that.

### 6. On S3, some answers that cannot change are retried for ever

*s3.rs:118-147. Certainty: high for the mapping; its effect is the read below.*

**What happens.** Every service error other than `NoSuchKey` becomes `StoreError::Backend`, and the fetcher retries `Backend` for ever. That covers:

- a range past a truncated object's end (416 `InvalidRange`);
- `AccessDenied`;
- `NoSuchBucket`.

`MemoryStore` answers a bad range with `BadRange`, which the fetcher makes final. So a truncated segment fails the read on the memory store and holds the read for ever on S3.

The description's conservative reading 1 covers the opposite direction only. Map 416 to `BadRange` in `s3.rs`, or state the difference.

### 7. Six of the seven hash-check sites have no test, and the backoff has none

*Certainty: high, each plant run as below.*

The description lists the sites as covered:

- `fetch_nodes`;
- the clone base;
- `commit_group`;
- `commit_inner`;
- `commit_extents`.

`read_hashes.rs` tests three cases: a commit, a shard root that is a leaf, and a shard index. Each site's check was removed in turn. Then the tests of `skynbd-engine` ran, and those of `skyzfs-fetch` for the sites on its path:

| Plant (that site calls `Resolver::get` instead of the checked one) | Caught |
|---|---|
| `fetch_nodes` (lib.rs:449), which reads the leaves under an `Internal` shard root | no (engine and fetch tests pass) |
| the clone base's commit (lib.rs:682) | no |
| `commit_group` (lib.rs:910) | no |
| `commit_inner`'s old shard index (lib.rs:1746) | no |
| `commit_extents`' commit (maintenance.rs:574) | no |
| `commit_extents`' leaves under an internal node (maintenance.rs:588) | no |
| `materialize`'s shard root (index.rs:619) | yes, `a_node_whose_bytes_are_another_nodes_is_refused` |

`fetch_nodes` is the one that matters to the fetcher. It reads the leaves under an `Internal` shard root (index.rs:625), which is the shape of every shard that is not tiny. `read_hashes.rs` builds only shards whose root is a leaf. A test with an `Internal` root whose leaf holds another leaf's bytes would cover it.

The fetcher's own rules, planted:

- **No wait between tries** (`yield_now` for the sleep): this survives all of `skyzfs-fetch`. The retry tests check only lower bounds on time, never how many tries were made.
- **`begin` waits for its fetch:** this is caught. `the_fetches_keep_no_more_data_gets_in_flight_than_the_cap` fails, and three tests hang, `served.rs`'s `a_read_waits_while_storage_is_out_of_reach_and_present_blocks_go_on` among them.

### 8. An orderly stop hangs while a read waits for storage that is out of reach

*crates/skyzfs-ublk/src/pump.rs:34-38. Certainty: high; the pump's own documentation says so.*

The pump documents this as "For M3, not built": a stopping pump waits for its target to drain. Before this PR the store completed everything it accepted, so a stop always ended. With this PR a read can be held for as long as storage is away, and an orderly stop of `skyzfsd` then does not end until storage returns.

This is the design's own deferral, but the PR makes it reachable and "Not done" does not list it. Please list it, with the package that builds the stop with held requests.

### 9. The base's size is never compared with the volume's

*serve.rs:873-908, fetch/src/lib.rs:254-286. Certainty: high that there is no check; whether a clone can be larger than its base is M3.2's.*

Blocks past the base's end end with `InvalidInput`. Together with B1, any window that crosses the base's end fails reads of good blocks below it. Together with B2, it gives the loop at CPU speed. Comparing `Engine::size()` with the volume's at the open, and refusing or clipping, would close both.

### 10. The vet's M3.1b items are not answered

*Certainty: high.*

- **N-2.** The vet asked that a fetch carry its base, or that eviction count it as a request. `Fetched` has no base, and the `OnceCell` in `Shared::base` (fetch/src/lib.rs:254) keeps the first base for the fetcher's life and ignores a later `set_base`. This is harmless while the base cannot move under a running store, but the description should say that N-2 is left to the eviction package.
- **The fill's direct write on the queue's thread.** It is unchanged (cache.rs:412-468). With W at 256 KiB by default and 1 MiB at most, each fill is a direct write of up to 1 MiB on the queue's thread, so no request is taken in meanwhile. The vet said fills of that size would make it visible.
  - The description's claim, "no GET ever runs on, or is waited for on, a thread that serves other requests", is true.
  - A disk write of the size of the read-ahead now does run on that thread.
  - Please state it, or move the fill to the pool.

### 11. Smaller points

- **The HELP text.** It says a block that "fails its hash check" fails (cli.rs:336-337). There is no hash check of a block: segment bytes are checked by nothing until the frame layer. "A commit or tree node that fails its hash check" is what is built.
- **F.** The M3.1b item was "F chosen from the fetcher's measurements". The PR neither chooses F nor says why not. `FetchCounters` has no GET or byte counts, which are what F would be chosen from.
- **Memory.** It is bounded by queues × depth × W, about 2 to 3 times, since each fetch holds the engine's output vector and its `Buf`. That is 16 MiB × 3 per queue at the defaults, but 4 GiB × 3 per queue at `--depth 4096 --read-ahead-kib 1024`. Worth one line in the HELP or the notes.
- **Uploads on a cache volume.** `skyzfsd serve` starts the uploader on a cache volume (serve.rs:1049), and `skyzfs-upload` knows nothing of the policy. What a cut of a cache volume uploads is M3.3's question, not this package's. Nothing refuses it, and the PR does not say it runs. Low certainty that anything goes wrong.
- **The backoff has no jitter** (`Backoff::between`, doubling from 100 ms to 10 s). Fetches that began in the same outage try again at the same moments. The 16-GET cap limits each burst, so this is minor. A random part of the wait would spread the tries.
- **Gemini's refactor and ordering points** (the duplicated retry loop, and `remote` read twice with `Uploads` built before `fetch_of` refuses) are fair and not blocking.

## How this was checked

- **Gates.** These ran locally on a654e44 with rustc 1.100.1, the current stable after `rustup update stable`:
  - `cargo fmt --all -- --check`: clean.
  - `cargo clippy --workspace --all-targets -- -D warnings`, plain and with each of `skyzfsd/test-hooks,skyzfs-local/test-hooks`, `skyzfs-ublk-sys/control-test-program` and `skyzfs-agent-cli/test-hooks`: exit 0, all four.
  - `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps` (plain): exit 0.
  - `cargo test`: not completed locally. The container's disk filled, which is no fault of the branch. The workspace tests rest on CI below, and on the engine's and the fetcher's suites as they ran under each plant: every test not aimed at the planted site passed.
- **Scratch tests.** These were for B1, B2 and finding 4. They are not on the branch, and they were removed after they ran.
- **Plants.** Each one was an exact replacement, then its crates' tests ran, then the file was restored. The table is in finding 7.
- **CI on the head.** Check runs of a654e44 as last read: 23 succeeded, 5 skipped, 1 failed (`ci`'s `lint`, which is B3) and 1 still running. `ci`'s `test` and `unit-arm64` passed (`cargo test --workspace` and the three feature runs; on arm64 also the four clippy runs). The cut rig on the daemon's no-kernel check failed on the same test as `lint` (B3).

---
_Generated by [Claude Code](https://claude.ai/code)_
