## Review of #202 (M3.1a-2) at 120c505

**Verdict: can merge. Nothing blocks.**

- Head: `120c50570512a5b0ebad7df4e17c0a753ede8409`.
- Base: `zfs-topology` at a833837, which has not moved since the pull request was pushed.
- Method: I read the diff `a833837...120c505` before coding's account on #198. I ran the gates and planted defects one at a time, restoring the tree after each, in a separate worktree. I also ran seed probes of the start family, then read CI on the head.

### Findings, most severe first

None blocks the merge. Finding 1 should be fixed here, because the fix is small. The others can be answered here or carried to M3.1b.

**1 (low; fix here). A failed fetch marks a waiting channel read even when the blocks they share are already present.** This is Gemini's first point on this pull request, and a probe confirms it.

- **The code.** At `cache.rs:332-341`, `take_fetches` marks every awaited range that overlaps the failed span. It does not check whether a block in the overlap is still absent. `fail_reads` makes that check for the kernel's reads (`lo < hi && !cache.map.all_present(lo, hi - lo)`, `cache.rs:362-364`). Answer (4) in my next look asked for exactly that symmetry: "as `fail_reads` does for the kernel's reads".
- **The probe** (my test module, not committed), on disk 59:
  1. With fetches held, a channel read of block 300 begins a fetch of `(300, 1)`.
  2. A kernel write to 300 makes that block present.
  3. The fetch of 300 is set to fail and released. The fetches are held again.
  4. A channel read of `300..302` waits only for 301, and begins `(301, 1)`. The fetches asked are `[(300, 1), (301, 1)]`.
  5. After a poll, that read asked again answers `Err(TimedOut)` while 301 is still being fetched.
  6. The read of 300 alone answers `Ok(true)`. Once 301's fetch ends, the read of `300..302` answers `Ok(true)`.
- **Effect.** A kernel read in the same place is not failed. The channel read gets an error once, from a fetch it did not need, and never wrong data.
- **Not reachable today.** The daemon never serves a `cache` volume (see answer (b)).
- **Fix.** Gemini's fix is right: move the marking into `fail_reads`, with the same presence check on the read's overlap.

**2 (nit). Three changes have no test that fails without them.** Each plant below passes all 374 lib tests of `skyzfs-local`:

- **A undone.** I took the header's `write_begin` before the slots' sync. Coding's answer to Gemini says why no test can see it, and I agree. A test in `present/tests.rs` could pin it: `sync_begin` must cover only the pages that were handed out.
- **A stray answer taken.** I processed an answer for no fetch under way as if one were under way. `FakeFetch` always answers the `first` it was asked, so nothing exercises the drop at `cache.rs:318-324`.
- **The tail of the span.** This is Gemini's second point. `a_fetch_that_answers_for_another_count_fails_its_whole_span` reads `(40, 2)`, which overlaps block 40. A version that called `fail_reads(first, fetched.count, ..)` would still pass. A read of 41 alone, submitted while `(40, 2)` is held, would pin the tail.

**3 (nit). The "waited for ever" claim for D is not what the defect did.** The claim appears in:

- the doc comment of `a_fetch_that_answers_for_another_count_fails_its_whole_span` ("would fill block 40 and leave the read of 41 waiting for ever");
- the description's D paragraph;
- 79bc2e7's message;
- coding's answer to Gemini on #198.

With the answer's own count trusted (plant "D count trusted"), the test fails at `tests/cache.rs:479` because the read returned `Ok(())`. `run_reads` → `ask_fetches` fetched block 41 again, and the read completed with the base's content. The case that does wait without limit is an answer with another `first`. That was the second bullet of my D, and it is still so:

- the stray answer is now dropped;
- the span begun stays under way until the fetch answers it.

I accept that. `Fetch` promises one answer per begun fetch, a fetch that never answers is a hold (§4.1), and the channel's answer limit bounds the channel's read. The doc comment and the description should say so rather than "for ever".

**4 (nit). The description's paragraph A mixes A with R6.**

- **"So a header could say 'synced' for slots that were not."** On disk, the order was already right. What was wrong is the map's own record: between the two syncs, it held the header's new copy as synced. Coding's answer to Gemini says this correctly.
- **"Mutant `PRESENT_SLOTS_HEADER_ONE_SYNC` … The start family catches it."** That mutant is R6, the on-disk order. Placed under A, it suggests that A is pinned, and it is not (finding 2).

**5 (nit). `Cache.awaited`'s doc comment says "which coding takes as the conservative reading".** Product documentation should not name a session. Write "the store takes" or similar.

**6 (suggestion). Margin on the disk seeds.** See answer (a). The family catches R1 and R6 on every window of 12 seeds I tried, but R1 is caught on only 29% of seeds. `DISK_SEEDS = 24` would cost about two seconds.

### (a) The start family's failed-sync deaths

**The clean code passes.**

- `a_start_cut_short_at_any_step_leaves_what_was_promised` passes in the gates and in every plant run except those of the three start mutants.
- My probe ran only the failed-sync deaths: each of the four kinds, flushed or not, every `k` until the start is not cut short, and both next boots. Over disks 61 to 180, it finds no failure: 0 of 120 seeds.

**R1 and R6 do not fail on every seed. They fail reliably.** The family's seeds are fixed, so its verdict is deterministic for this code. The probe counts the seeds on which the deaths alone catch each mutant. A "window" is a run of 12 consecutive seeds, as many as the family uses.

| Mutant | Family's seeds (disks 61 to 72) | Disks 61 to 180 | Windows of 12 seeds with no catch |
|---|---|---|---|
| none (clean) | 0 of 12 | 0 of 120 | n/a |
| `CACHE_DISTRUST_UNSYNCED` (R1) | 5 of 12: 62, 66, 69, 71, 72 | 35 of 120 | 0 of 109 (largest gap between catching seeds: 9) |
| `PRESENT_SLOTS_HEADER_ONE_SYNC` (R6) | 4 of 12: 61, 67, 71, 72 | 56 of 120 | 0 of 109 |
| `CACHE_DISTRUST_IF_MARKED` (R3) | 12 of 12 | 120 of 120 | 0 of 109 |

- **R3** needs no failed sync. The family catches it at "AcknowledgingUnmarked, flushed false, Halt at 0, disk 61, then None".
- **The risk** is a later change to the start's writes, which would move the random draws. Take the measured per-seed rates, and assume that seeds are independent. Then the chance that all 12 seeds miss is about 0.71^12 ≈ 1.6% for R1 and 0.53^12 ≈ 0.05% for R6. With 24 seeds, R1's chance would be about 0.03%. That is finding 6, a suggestion only.
- **The other four mutants**, under the deaths alone on the family's seeds:
  - `CACHE_ACKNOWLEDGED_TRUSTED`: 12 of 12;
  - `CACHE_FIRM_BEFORE_START_SYNC`: 12 of 12;
  - `PRESENT_HEADER_WITH_SLOTS`: 4 of 12;
  - `PRESENT_READ_UNSYNCED`: 0 of 12.

  The halts and power cuts catch the last two in any case.

Where the whole family first fails for each mutant, from the probe (every message ends "block 3 reads 0x00, neither the base nor its write" unless shown):

| Mutant | First failure |
|---|---|
| `CACHE_ACKNOWLEDGED_TRUSTED` | SameBoot, flushed false, FailedSync at 2, disk 61, then None |
| `PRESENT_READ_UNSYNCED` | SameBoot, flushed false, Halt at 4, disk 61, then Some(1): the next start is refused: no copy of page 1 of the present map is whole |
| `PRESENT_HEADER_WITH_SLOTS` | OtherBoot, flushed false, Halt at 7, disk 61, then None |
| `CACHE_FIRM_BEFORE_START_SYNC` | SameBoot, flushed false, Halt at 5, disk 61, then Some(2) |
| `CACHE_DISTRUST_UNSYNCED` (R1) | Acknowledging, flushed false, FailedSync at 4, disk 62, then None |
| `PRESENT_SLOTS_HEADER_ONE_SYNC` (R6) | OtherBoot, flushed false, FailedSync at 3, disk 61, then None |
| `CACHE_DISTRUST_IF_MARKED` (R3) | AcknowledgingUnmarked, flushed false, Halt at 0, disk 61, then None |

I also made each of the three new mutants unconditional in the code. Each fails exactly one test, `a_start_cut_short_at_any_step_leaves_what_was_promised` (373 passed, 1 failed), with the same first case as in the table.

**C's model.** I read it against the lifecycle: the note is removed once an open has returned, and an open that returns has synced its distrust. On that model, the next start acknowledges when it finds a marker or when the cut-short open did not return (`noted`). That is right.

### (b) The awaited ranges and the bound of 64

**The rule matches answer (4), with two exceptions.**

- It records a failure only for the channel reads that are waiting.
- A read that comes later begins its own fetch.
- No list of failures is kept.

The exceptions are finding 1 (the presence check) and the abandoned read.

**The abandoned read is real in the product's shape.**

- The handler bounds a channel read by `ANSWER_LIMIT` (30 s).
- The desk drops a read whose asker stopped waiting (`queued.rs:232`, `if reply.is_closed() { continue; }`), and nothing tells the store.
- So when a client retries the same range after a time-out, the store finds the old entry. If that entry is marked, the client gets the old fetch's error once, with no new fetch.

This is written in the field's documentation, and I accept it as the conservative choice. A cheap way to close it later, in M3.1b or M3.3: when the desk drops a closed read, it tells the store to forget that range. The bound then becomes only a safety net.

**Can a read wait for ever?** No.

- Every time the desk asks again, `volume_read_waits` calls `begin_fetches` on what is still absent.
- If the range's entry was pushed out of the 64, the read registers again and begins a new fetch. It does not wait on nothing.
- A read waits only on a fetch that is under way, which is §4.1's hold, and the answer limit bounds the channel's wait.
- One edge: with more than 64 distinct ranges waiting at once while the fetches keep failing, a read can keep re-fetching without ever answering until its asker gives up. That is still bounded, and far from today's use.

**Can a read get a wrong answer?** It never gets wrong data. `read_volume` reads the image only when no block of the range is absent and no write overlaps it. The wrong answers are an error given once, in two cases:

- the stale entry of an abandoned read (documented);
- finding 1.

**Two identical reads waiting together share one entry.** The first to be asked again gets the error and removes the entry; the second then fetches. This is harmless.

**Plants on the rule:**

| Plant | What it changes | Result |
|---|---|---|
| The entry matched by overlap instead of the exact range | `volume_read_waits` | caught by `a_failed_fetch_answers_only_the_channels_read_that_waited` |
| The failure not recorded in the awaited ranges | `take_fetches` | caught by 3 tests: that one, `a_failed_fetch_answers_the_channels_read`, `a_short_fetch_fills_nothing` |
| An entry kept after it answered its error | `volume_read_waits` | caught by 2 tests: `a_failed_fetch_answers_the_channels_read`, `a_short_fetch_fills_nothing` |
| An entry kept once its blocks are present | `volume_read_waits` | survives |

The survivor makes no difference that a test could see. Blocks that are present stay present within an instance, so such an entry can only take a place in the 64.

**Reachable?** Not yet.

- The daemon never calls `serve_cache`.
- A `cache` volume started without a fetch is refused.
- `create_cache` is called only from the test harness (`inplace/harness.rs:371`).

### (c) A and D

- **A is fixed.** `write_present` takes the header's pages only after the slots' `write_and_sync` has returned (`cache.rs:683-686`, and the same in the mutant's path at `cache.rs:676-681`). Nothing can observe it (finding 2), and the description overstates it (finding 4).
- **D is fixed for the count and the length.**
  - `take_fetches` takes the count from `fetching.remove(&first)` and checks the answer's count and length against it (`cache.rs:318-331`).
  - A mismatch, or an error answer of any count, fails the whole span begun.
  - The plant that trusts the answer's own count is caught (finding 3 says how).
  - An answer for no fetch under way is dropped, but no test exercises it (finding 2).

### (d) Gemini's three points on #198 at 3ec215c

1. **`cache.rs:648`, the eager `write_begin`.** Fixed as A.
2. **`cache.rs:311`, the count taken from the answer.** Fixed as D, including "an `Err` with a shorter `count`": an error fails `count` blocks taken from `fetching`. Gemini proposed failing a stray answer with `expected.unwrap_or(count)`. The pull request drops the stray answer instead, which I prefer: the fetch begun still owes its own answer.
3. **`cache.rs:703`, `rfind` and the awaited ranges.** Taken in the form Gemini suggested. With no list of failures, `find` and `rfind` no longer arise.

Coding answered each on its thread on #198.

**Gemini also reviewed this head with two points.** The first is finding 1, which I confirmed with the probe. The second is the third bullet of finding 2. Codex had posted nothing on #202 when I read it, after CI had finished.

### E and vet finding 4, left for M3.1c

**Consistent with 149fdbe.** The ruling withdraws "an absent block in a map is a defect; abandon the cut": an absent block means the base's content, and it is left out of the delta. It also says the review's points are taken "with the package they touch". It does not name M3.1c, and no document on `zfs-topology` at a833837 does. The placement is the lead's, as the brief says.

**The code at 120c505 still has the withdrawn rule:**

- `Copies` refuses an absent block (`inplace.rs:2459-2463`, mutant `CACHE_COPIES_READ_ABSENT`, test `the_copies_refuse_an_absent_block`);
- `read_cut_from` maps `Read::Image` to the image with no presence check (`inplace.rs:3307`).

Under D7, the first loops for ever. The second would upload an absent block as whatever the image holds there, which is wrong data in a commit.

**Is it safe in the meantime? Yes,** but only because no `cache` volume can be served (answer (b), "Reachable?"). That makes E, the take-up's deallocation, only a matter of space for now.

**For the lead:** M3.1c has to land before, or together with, the first package that lets the daemon serve a `cache` volume with cuts held or uploads running. M3.1b is built on this branch. If M3.1b wires `serve_cache` into the daemon, either M3.1c lands first, or M3.1b keeps cuts and uploads off for `cache` volumes until it does.

### Gates, on a clean worktree at 120c505

The toolchain is rustc 1.100.1 (20ddd0171 2026-11-25), after `rustup update stable`.

- `cargo fmt --all -- --check`: clean.
- `cargo clippy --all-targets -- -D warnings`: exit 0 for the workspace, `-p skyzfsd --features test-hooks`, `-p skyzfs-ublk-sys --features control-test-program` and `-p skyzfs-agent-cli --features test-hooks`.
- `RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps`: exit 0. I ran it plain only.
- Tests:

  | `cargo test` | Passed | Failed | Ignored |
  |---|---|---|---|
  | `-p skyzfs-local` | 385 | 0 | 1 |
  | `-p skyzfsd --features test-hooks` | 214 | 0 | 0 |
  | `-p skyzfs-ublk` | 164 | 0 | 0 |
  | `--workspace` | 2243 | 0 | 16 |

The workspace figure is the description's. The diff adds no `unwrap()`.

### Plants

Each plant was applied alone, then `cargo test -p skyzfs-local --lib` was run with the probes skipped, then the files were restored. Without plants, 374 tests pass and none fails.

| Plant | Result |
|---|---|
| `CACHE_DISTRUST_UNSYNCED` made unconditional (R1) | caught: `a_start_cut_short_at_any_step_leaves_what_was_promised` |
| `PRESENT_SLOTS_HEADER_ONE_SYNC` made unconditional (R6) | caught: the same test |
| `CACHE_DISTRUST_IF_MARKED` made unconditional (R3) | caught: the same test |
| A undone: the header's `write_begin` before the slots' sync | survives (finding 2) |
| D: the answer's own count trusted | caught: `a_fetch_that_answers_for_another_count_fails_its_whole_span`, with the read `Ok(())` (finding 3) |
| D: an answer for no fetch under way taken | survives (finding 2) |
| The four plants on the failed-fetch rule | see answer (b) |

### CI on 120c505

The check runs on the head number 56: 51 succeeded, 5 were skipped, and none failed. The base has not moved, so the rigs drove the code that would merge. The product change is in code the daemon cannot reach, so the rigs are evidence of no regression here.

| Workflow | What I read in the job logs |
|---|---|
| `ci` | `test` (amd64) and `unit-arm64`, the same counts on both: `--workspace` 2243/0/16, `skyzfs-ublk-sys --features control-test-program` 37/0/11, `skyzfsd --features test-hooks` 214/0/0, `skyzfs-agent-cli --features test-hooks` 8/0/0. `lint`, `shellcheck`, `chart-lint`, `s3-backends`: success |
| daemon rig, daemon with the in-place store, checks a b c d e g | ubuntu-24.04, 26.04 and 26.04-arm: 53 PASS, 1 NA (`pin_c_kill_with_applied_unacknowledged`), 1 WAITING (`pin_failed_volume_while_a_request_is_held`) each; the judge exited 0 |
| replay rig through skyzfsd, pull-request budget | 26.04: 122 of 2068 prefixes checked, 0 failed (fsync marks 27/27, sync marks 9/9, sampled flush boundaries 83 of 84). 24.04: 123 of 2213, 0 failed (28/28, 9/9, 81 of 82). Both controls caught as expected. Design §9's criterion is not shown by this budget, as expected |
| replay rig, write into a hole | 24.04 and 26.04: six courses each, 0 violations, control `withheld` caught in each |
| control rig | 24.04, 26.04, 26.04-arm: kernel tests 11 passed, `pin_kernel_tests_end` PASS |
| cut daemon, publish, agent (8 courses), restore, e2e, coverage, k3s | success; the cut-daemon jobs say "worst exit 0" |

I could not read the job summaries, because REST does not serve them. The figures above come from the pin lines and tables in the job logs.

---
_Generated by [Claude Code](https://claude.ai/code)_
