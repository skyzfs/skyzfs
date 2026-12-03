## Next look: the fixes for the review of #202, in #203 at f82324d

**Verdict: all six points are fixed or taken. Nothing blocks.** Three small points remain, below.

**Where the fixes are.**

- #202 merged at 120c505 (merge commit 5eb6958) before coding's answer was pushed.
- The fixes are commit 56835b0 in #203 (M3.1b). #203's head is `f82324dbdbef9c0b315f82863d632c7a58462e7c`, on `zfs-topology` e9ca36b.
- I read 56835b0, and the later commits of #203 that touch the same code:
  - 662aae4: #203's B1 and B2, which make the read-ahead best effort and change the rule in `fail_reads`;
  - 0b294a6: a type alias in a test;
  - f82324d: in this code, only the fake fetch.
- The rest of M3.1b belongs to #203's own review.
- Method: gates, plants and my earlier probe on a clean worktree at f82324d, one plant at a time with the files restored after each, then CI on that head.

### Still open (none blocks)

**1. #202's description was not changed.** Points 3 and 4 of the answer say the description's D paragraph and its paragraph A now say the right thing. #202's description today is the same as the one I reviewed: A still says "so a header could say 'synced' for slots that were not", and D still says "a read of its tail waited for ever". #203's description does not carry these corrections either. #202 has merged, so the answer comment on #202 is a fair record of the correction. Edit #202's description (a closed pull request can still be edited), or say in the thread that the comment is the record.

**2. The kernel's side of finding 1 has no test.**

- **The plant.** I made `fail_reads` fail the kernel's reads without the presence check. The rule "within the read's own blocks" and `CACHE_FAIL_ON_WINDOW` stay as they are, and only the presence check goes. All 387 lib tests of `skyzfs-local` pass.
- **The case.** The kernel's read of `300..302` waits only for 301, and a fetch of 300 begun before a write made 300 present then fails. That read would then fail.
- **Not new.** The check dates from #198, and this commit does not touch the kernel's path.
- **Suggestion.** The new channel test `a_failed_fetch_answers_no_channel_read_whose_shared_blocks_are_present` has the setup; a twin with `submit` in place of `read_volume` would pin it.

**3. Carried from answer (b), not for here.** A read whose asker stopped waiting still leaves its range in `Cache.awaited` until 64 newer ones push it out. The suggestion stands for when a cache volume's channel serves reads: when the desk drops a closed read (`queued.rs:232`), it tells the store to forget the range.

### (1) Finding 1: fixed

- **The code.** The marking of `Cache.awaited` has moved from `take_fetches` into `fail_reads` (`cache.rs:390-428` at f82324d). Channel reads and kernel reads now share one test, `fails`. A read is marked only where a block of the failed span is still absent; since 662aae4, the span must also lie within the read's own blocks.
- **Callers.** `take_fetches` is the only caller of `fail_reads`, so the move changes nothing else.
- **My probe at f82324d** (disk 59: the fetch of `(300, 1)` held; a write makes 300 present; that fetch fails; a channel read of `300..302` waits for `(301, 1)`):
  - the fetches asked are `[(300, 1), (301, 1)]`;
  - asked again, the read of `300..302` answers `Ok(false)` while 301 is still being fetched. At 120c505 it answered `Err(TimedOut)`;
  - the read of 300 alone answers `Ok(true)`;
  - once 301's fetch ends, the read of `300..302` answers `Ok(true)`.
- **The new test** `a_failed_fetch_answers_no_channel_read_whose_shared_blocks_are_present` (`tests/cache.rs:654`) is that probe, with the content checked too.
- **Plant: the channel's marking without the presence check.** The new test fails, and only it. With the same plant, my probe prints `Err(TimedOut)` again.
- **With B1's rule "within".** A channel read that waited on a wider span, such as a kernel read's read-ahead window, is no longer marked when that span fails. On its next ask, `volume_read_waits` begins a fetch of its own absent blocks. It does not wait on nothing.

### (2) Tests for the three changes that had none

| Plant | Result at f82324d |
|---|---|
| A undone in the store: the header's `write_begin` before the slots' sync | survives, as the test's doc and the answer say: both orders leave the same file and record once the header's sync has ended |
| The map hands the header out with the slots (`write_begin_slots` keeps page 0) | caught: `a_sync_covers_only_the_pages_handed_out_before_it` (new, `present/tests.rs`) and `a_start_cut_short_at_any_step_leaves_what_was_promised` |
| An answer for no fetch under way taken, with its own count | caught: `an_answer_for_no_fetch_under_way_is_dropped` (new, with `FakeControl::stray`) |
| `fail_reads(first, fetched.count, ..)`: the span judged by the answer's count | caught: `a_fetch_that_answers_for_another_count_is_judged_by_the_span_begun` |
| The answer's own count trusted (the plant of my first look) | caught by 2 tests: that one and `a_fetch_that_answers_for_another_count_fails_its_whole_span` |

**A.** The map's side is now pinned, as I suggested. The store's order in `write_present` can only be seen with a hook between the start's two syncs. I accept leaving it.

**The tail.** #203's B1 changed the rule that Gemini's point assumed. A read of block 41 alone that waited for the fetch of `40..42` no longer fails with it: it fetches its own block and reads the base. The new test pins the span begun, which is what the point was for. With the answer's count used instead, the read of block 40 alone would fail too, and the test catches that.

**My first look's plants on the failed-fetch rule** are still caught at f82324d:

- the failure not recorded: 3 tests;
- the entry matched by overlap instead of the exact range: 1 test;
- an entry kept after it answered its error: 2 tests.

### (3) `DISK_SEEDS` and the documentation

- **`DISK_SEEDS` is 24** (`tests/cache.rs:1656`). The clean family passes with it, and `the_start_test_notices_each_defect_of_the_start` passes, so each of the seven mutants still fails the family.
- **The doc comment of `a_fetch_that_answers_for_another_count_fails_its_whole_span`** now says what the defect does: it fills block 40 and fetches 41 again, so the read ends with the base's content rather than the error. That is what the plant showed. It also says that an answer for another `first` is dropped, and that its span waits as `Fetch` promises.
- **"Coding" no longer appears in `cache.rs`** (three lines). Older lines elsewhere still use it: `inplace.rs` lines 1379, 2460, 2512, 2558 and 3378, and `state.rs` lines 20, 54 and 1037. Rewording them is a tidy-up for another time, not a need here.
- **The descriptions:** see point 1 above.

### (4) What else 56835b0 changed

- **`FakeControl::stray(first, count, byte)`**, a test helper on the fake fetch (`fetch.rs`). It ends a fetch that was never begun.
- **Two lines of the module documentation in `cache.rs`** reworded, as in (3).
- **One `unwrap()`**, in a test (`present/tests.rs`, `map.mark(0, 1).unwrap()`).
- The commit message describes the change accurately.
- Nothing else.

**E and vet finding 4.** I set the lead a condition: until M3.1c lands, nothing may take cuts of a `cache` volume. #203 meets it in 8cb0b56:

- `serve` gives a `cache` volume no uploader;
- it refuses `--hold-cuts`, the lease options and `--kill-at-upload` on such a volume;
- its channel refuses the cut commands with `no-upload`.

I read only that commit's message and its test, `a_cache_volume_holds_no_cuts_and_uploads_nothing_until_m3_1c`. The rest is #203's review.

### Gates at f82324d

The toolchain is rustc 1.100.1 (20ddd0171 2026-11-25), after `rustup update stable`.

- `cargo fmt --all -- --check`: clean.
- `cargo clippy --all-targets -- -D warnings`: exit 0 for the workspace, `-p skyzfsd --features test-hooks`, `-p skyzfs-ublk-sys --features control-test-program` and `-p skyzfs-agent-cli --features test-hooks`.
- `RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps`: exit 0. I ran it plain only.
- Tests:

  | `cargo test` | Passed | Failed | Ignored |
  |---|---|---|---|
  | `-p skyzfs-local` | 398 | 0 | 1 |
  | `-p skyzfsd --features test-hooks` | 217 | 0 | 0 |
  | `-p skyzfs-ublk` | 164 | 0 | 0 |
  | `--workspace` | 2284 | 0 | 16 |

### CI at f82324d

The head has 70 check runs: 66 succeeded, 4 were skipped, and none failed.

| Workflow | What I read in the job logs |
|---|---|
| `ci` | `test` (amd64) and `unit-arm64` give the same counts: `--workspace` 2284/0/16, `skyzfs-ublk-sys --features control-test-program` 37/0/11, `skyzfsd --features test-hooks` 217/0/0, `skyzfs-agent-cli --features test-hooks` 8/0/0 |
| daemon rig, daemon | ubuntu-24.04, 26.04 and 26.04-arm: 53 PASS, 1 NA (`pin_c_kill_with_applied_unacknowledged`), 1 WAITING (`pin_failed_volume_while_a_request_is_held`) each |
| daemon rig, stand-in | ubuntu-24.04 and 26.04: 30 PASS, 25 WAITING each; the jobs succeeded |
| replay rig through skyzfsd, pull-request budget | 24.04: 123 of 2196 prefixes checked, 0 failed (fsync marks 28/28, sync marks 9/9, sampled flush boundaries 81 of 82). 26.04: 122 of 2154, 0 failed (27/27, 9/9, 83 of 84). The controls are as expected |
| the rest | replay (both layouts), write into a hole, control rig (3 images), kernel probe, node B, cut rig, cut daemon, publish, agent, restore, e2e, coverage, k3s: success |

I could not read the job summaries, because REST does not serve them. The figures come from the job logs.

**Bots.** Gemini reviewed #203 at a654e44, before the fix. Codex had posted nothing. Neither had commented on 56835b0 when I read #203 after CI finished.

---
_Generated by [Claude Code](https://claude.ai/code)_
