## Next look at #207 (M3.1c, the delta rule) at 5eb20f2

Head `5eb20f2` on `skyzfs-coding`. Base: `zfs-topology` at `8fdbfab`, which is its tip. Three commits since the review at `62bd25f` (comment 7383880924):

- `1e16f2f`: B1's tests (the desk, power cuts), a test of the retry path's parent condition, the eviction stop that test found, and D1 to D3;
- `14bc762`: two test hooks for the cache-volume rig;
- `5eb20f2`: a merge of the base, which brings in documents only.

I read the delta (`git diff 62bd25f 5eb20f2`, 22 files, +934 −42) before the answer (comment 7386168726), and the lead's decision on S2 (comment 7386286341) after it.

### Verdict

**Nothing blocks the merge.**

- **B1 is settled.** Every plant of B1 fails a test now, including the two that passed every test at `62bd25f`. The power cut loses what was written and not synced, and the tests show it.
- **The eviction stop in `1e16f2f` is sound.** It costs nothing with one writer. Where it fires, eviction stays stopped for the rest of the instance, and every later instance starts it stopped. That is the same outcome as a check that finds no descent, and the lead has confirmed it. It is tested, but its order is not: no test shows that the stop comes before `release` (L2).
- **The two test hooks are test hooks only.** A default build refuses both, and tests show it. A release daemon cannot reach either one.
- **D1 to D3 are fixed in the code.** D1's reason is cut short in the status, though (L1).
- **D4 is corrected in the answer but not in the description** (L3).
- **S1 is recorded as open in the notes.** S2 is placed by the lead, and nothing here changes for it.
- **Gates are green** in my own build. **CI is green** on every job at the head. That includes the daemon rig on three images, with 53 pins PASS, the one NA its table expects, and the one WAITING.
- **Codex** has posted nothing on this pull request at any head.

The findings below are all low or wording. None of them holds the merge.

### Findings, most severe first

#### L1 (low). D1's reason is cut short in the status, so the base and the pending cut never show

- **What happens.**
  - `State::NoDescent(why)` goes into the status as `out.why = Text::new(why)` (`bins/skyzfsd/src/upload.rs:1077-1079`).
  - `Text` keeps 128 bytes (`status.rs:432`; `upload_why` is the field of 128 bytes at offset 584).
  - The new reason begins "cut 1 waits: head `<64 hex digits>` does not descend from the cache volume's base ". That prefix alone is 129 bytes, and it is longer for a larger cut number.
  - So `skyzfsd status` shows head and nothing after it: neither the base nor the pending cut that D1 added.
- **Why it matters.** The uploader writes no log line, so the status is the only place an operator reads the reason. D1 is fixed in the driver and in the uploader's `State`, which the tests check, but not where it is read.
- **Nothing tests it.** The tests check the `Step` and the `State` string. No test reads the reason through the status.
- **What I suggest.** Make the reason fit, for example with the hashes cut to 16 hex digits and the facts first ("cut 1 waits: head 1a2b… not from base 3c4d…, pending cut 5 of group 50"). Then add one test that the status's `upload_why` names the base. A field of its own in the status would be a change to the status's format, which is more than this needs.

#### L2 (low). Nothing shows that eviction stops before the cut is let go

- **What the code says.** `1e16f2f`'s comment says the stop comes first: "Eviction stops before the cut is let go" (`driver.rs:958-968`). The code does it in that order.
- **What the test checks.** `a_cut_found_named_on_a_head_whose_parent_is_not_the_base_does_not_advance_it` checks only the state after `run()`. A plant that calls `release` first and stops eviction after it passes every test in `skyzfs-upload` and the store's `cache` tests.
- **Why the order matters.** Once M3.8's eviction runs beside the driver, a block of the let-go cut could be evicted in the window between `release` and the stop. It would then be read back from the old base. Nothing reads the flag today, so this is a gap in the tests, not a defect.
- **What I suggest.** A test that sees the flag at `release`. The fixture's `Local` already acts at `release` (`tests/common/mod.rs:534`, its writes `at_release`). It could also record `self.store.cache_eviction_allowed()` there, and the test would assert `Some(false)`. This can wait for M3.8 if the lead prefers. The point is to have it before anything reads the flag.

#### L3 (wording). The description still has D4's old wording, and still says CI has not run

- **D4.** The answer corrects D4, but the description's N-1 still says: "The check reads head and its parent only, through `Engine::head_parent`, and both are in head's closure." The description is the record a reader reads cold. It should say what the answer says: only head's object is read, and the parent's hash is a field of it.
- **CI.** "**CI.** No run on this head yet; it is linked here when one ends." The runs at `5eb20f2` have ended, green.

#### L4 (nit). `hex` took `retire_failed`'s documentation

- **What happened.** `fn hex` was put between `retire_failed`'s doc comment and `retire_failed` (`uploader.rs:345-359`).
- **The effect.** Rustdoc reads both paragraphs as `hex`'s documentation, and `retire_failed` is left with none. Both are private, so `cargo doc` does not complain.
- **The fix.** Move `hex` above the doc comment.

### What I checked

#### 1. B1: the desk and the power cut

**The desk.** There are three new tests in `tests/queued.rs`, at lines 300, 358 and 388. Each uses the `cache` fixture and goes through `Queued::change_base`, a desk answered on a queue thread, the way the daemon does it:

- **held:** the reply waits for the header's sync while the queue keeps turning;
- **failed:** a failed sync answers `Err`, and the store has failed;
- **closed:** a close during the sync ends with "no longer served".

They are the three tests B1 asked for.

**The power cut.** `Fixture::power_cut` (`tests/common/mod.rs:234`) does three things:

1. It drops the driver.
2. It calls `SimDisk::power_cut(LoseAll)`. `LoseAll` leaves each sector at its durable version (`Fate::Durable`), and keeps no name or length that was not synced.
3. It makes a new region, so the next start begins a new cut state.

`kill` keeps everything written; `power_cut` keeps only what was synced. The plant of the pending record with no sync shows the difference on one test. The store writes the header's page and skips only its sync. The test `the_pending_cut_is_recorded_before_the_swap_…` runs a kill, then a power cut:

- the kill run passes, because the page was written;
- the power-cut run fails, at `tests/cache.rs:127`, with "power true: durable before the swap", left `None`.

So the power cut really loses data that was written and not synced, and the test sees the loss.

The three places where the power is cut:

- after the pending record (`tests/cache.rs:89`, its power-cut run);
- after the swap landed (`:165`);
- after the advance (`:213`).

They are the ones B1 named, plus the one in the middle.

#### 2. Plants

Each plant was applied alone to a copy of the head and the tests were run:

- all of `skyzfs-upload`;
- `skyzfs-local`'s `cache` tests;
- for the two hook plants, `skyzfsd`'s tests, with and without its hooks.

Each copy was restored and compared to its backup afterwards.

| Plant | At `62bd25f` | Tests that fail at `5eb20f2` |
|---|---|---|
| the desk answers `ChangeBase` as soon as it is begun | **none** | the desk's held and closed tests |
| the desk takes the end of the base's change from the copies' sync | **none** | the desk's held test |
| the store answers the pending record with no sync (the page is written) | 1 driver test (through its sync fault), 3 store tests | `the_pending_cut_is_recorded_before_the_swap_…` (its power-cut run only), `a_power_cut_after_the_swap_landed_…` ("synced before the swap"), `a_pending_cut_that_cannot_be_recorded_…`, and the same 3 store tests |
| the store answers the advance with no sync (the page is written) | 1 store test | `a_power_cut_after_the_advance_…` ("synced when answered"), the three desk tests, and the store's `a_change_of_the_base_is_durable_once_answered` |
| no pending record before the swap | 4 tests | 6 tests in `tests/cache.rs` (the 4, the power cut after the swap landed, and the retry path's parent test) |
| the pending record made after the swap | 4 tests | the same 6 |
| the retry path advances whatever head's parent is (`let descends = commit.is_some();`) | **none** | `a_cut_found_named_on_a_head_whose_parent_is_not_the_base_…` |
| `1e16f2f`'s eviction stop undone | (new) | the same test |
| the eviction stop moved to after `release` | (new) | **none** (L2) |
| `--cache-of-head` declared as an ordinary option | (new) | `cli::tests::the_test_hooks_are_refused_in_a_default_build` |
| `pending:N` and `advance:N` fire one change late | (new) | `kill::tests::pending_n_and_advance_n_fall_once_…` |

The author's table (in the answer) matches mine for each plant it lists. It names only the tests of `skyzfs-upload`, so the store's tests that the two plants of a missing sync also fail are not in it.

#### 3. The eviction stop (`1e16f2f`, in `Driver::uploaded`, `driver.rs:958-968`)

**What it does.** In `uploaded`, a cut of a `cache` volume that is let go without advancing the base first stops eviction, through the desk, and only then calls `release`. The awaited `allow_eviction(false)` reaches the store before `release` is sent. The driver is one task, so nothing comes between the two calls.

**When it fires.** The branch is taken when the cut is on a `cache` volume and either:

- the commit is not known: `head_of` gives `None` because head moved after the commit landed, or the row names no commit; or
- the commit is known but its parent is not the base (the retry path, `driver.rs:880-881`).

With one writer, neither happens:

- the reply's path always passes `Some(commit)` with `descends` true and advances;
- the retry path finds head as the row's commit, onto the base.

So the stop costs nothing on the path a single writer takes. When eviction is already stopped, the call does nothing, because `Driver::allow_eviction` tells the store only when the value changes.

**When eviction resumes.** Only at a check that finds `Base` or `Pending`. After this branch, the present map still holds the old base, with this cut as pending:

- In the retry case, head's parent is not the base.
- In the head-moved case, the row's commit is not head.

So `descent` gives `None` at the next check: `NoDescent`, for the rest of the instance. A new instance starts with eviction false (the flag lives in memory only), and its check gives `None` again. In practice, eviction stays stopped until head is the base again or an operator acts (M3.8's way out).

That is not a stall of the driver. It is the same state a check reaches when it finds no descent, and the design treats that state as needing an operator. I agree with the conservative reading, and the lead has confirmed it (comment 7386286341).

**One point for M3.8.** On this path a cut is let go whose blocks are neither in the base nor in a commit that descends exactly from it. M3.8's eviction must not rest on "every cut let go is in the base" without this flag.

**The advance that fails in `uploaded`** returns `BaseNotSynced` without stopping eviction. That is safe:

- the cut is not let go;
- the store has failed, or the desk has closed;
- the next instance starts with eviction false.

**Is it tested?** `a_cut_found_named_on_a_head_whose_parent_is_not_the_base_does_not_advance_it` (`tests/cache.rs:307`) asserts the end state: eviction false in the driver and in the store, the base not advanced, and the cut let go. The plant that undoes the stop fails that test. The plant that moves the stop to after `release` passes every test (L2).

#### 4. The test hooks (`14bc762`)

**The parser.** Both options are declared as hooks:

- `opt("--cache-of-head", false, true)` (`cli.rs:904`);
- `opt("--kill-at-upload", true, true)` (`cli.rs:933`).

`parse()` passes `cfg!(feature = "test-hooks")`, and `parse_with` answers `UsageError::TestOnly` for a hook in a default build. The test `the_test_hooks_are_refused_in_a_default_build` has a line for `--cache-of-head`, and the plant that makes it an ordinary option fails that test. `--kill-at-upload` was already in it, and the new kinds `pending:N` and `advance:N` are values of that option.

**`create --cache-of-head`.**

- `main.rs:64` calls `head_within` only when `create.cache_of_head` is set, and only the refused option sets it.
- `head_within` and `head_of` (`upload.rs:286`, `:300`) are compiled into a default build but cannot be reached from it.
- The option needs a remote, and is refused with `--zero-fill` or `--base-pattern` (`cli.rs:1237-1247`, tested).

**`--kill-at-upload pending:N | advance:N`.**

- `kill.rs` is compiled only with `test-hooks` on Linux.
- `begin()`'s wiring is under the same `cfg`; the other branch drops the value (`upload.rs:849`, `:867`).
- `BaseLocal` forwards all eight `Local` methods. Two of them, `change_base` and `allow_eviction`, have defaults in the trait, so a wrapper that forgot one would still compile. Both are forwarded. `KillBases::changed` counts only successful changes of the named kind, so a refused change counts for nothing.
- The test `pending_n_and_advance_n_fall_once_the_nth_change_of_their_kind_is_synced` checks the Nth change of each kind, and a plant that fires one change late fails it.
- Nothing tests the forwarding of `allow_eviction`. That matters only once M3.8 reads the flag.

**Can a release daemon reach them?** No. A volume directory made by a build with hooks can be served by a release daemon. But a volume made with `--cache-of-head` is an ordinary `cache` volume whose base is a commit, which is a state the release daemon already handles.

**No rig uses either hook yet** (`git grep` over `tests/` and `.github/`). No workflow at this head serves a `cache` volume. B1 did not ask for one, and the description lists it under "not done".

#### 5. D1 to D4

- **D1: fixed in the driver and the uploader.** `Step::NoDescent` carries head, the base and the pending cut, and the reason names all three (`uploader.rs:699-720`). The driver's test checks the fields. **The status cuts the reason short (L1).**
- **D2: fixed.** `Step::BaseNotSynced`'s documentation names both causes, the failed volume and the closed desk (`driver.rs:192-199`). Leaving `why` out of the status is fine.
- **D3: fixed.** `VolumeReply.base` says what it is and that it goes stale (`skyzfs-control/src/lib.rs:482-487`).
- **D4: corrected in the answer.** The description's N-1 still has the old wording (L3).

#### 6. S1 and S2

**S1** is recorded at `docs/skyzfs-m3-notes.md:552` as "Open from #207's review (S1)", for M3.2/M3.5. Two things:

- **For the lead, not the author.** The same section (line 546) still says "The other-holder gap of the first ruling is closed by this rule and no longer named." Line 552 now records the case where it does not hold: two clones that share a cut identity. The lead may want to reword the first sentence so that the two agree.
- The eviction stop does not touch S1. In S1's case, head's parent is the base, so the retry path advances and the branch of `1e16f2f` is not taken.

**S2.** The lead's decision (comment 7386286341) puts it with S1's token in a follow-up package, "commit parent check", before M3.8. Nothing changes here.

### Gates

These ran at `5eb20f2` in a build directory of my own, with `rustc 1.100.1`, which is current stable:

| Gate | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo clippy --all-targets -- -D warnings`: `--workspace` plain; `-p skyzfsd --features test-hooks`; `-p skyzfs-local --features test-hooks`; `-p skyzfs-ublk-sys --features control-test-program`; `-p skyzfs-agent-cli --features test-hooks` | exit 0 in each |
| `cargo test --workspace` | 2332 passed, 0 failed, 16 ignored |
| `cargo test -p skyzfsd --features test-hooks` | 224 passed, 0 failed |
| `cargo test -p skyzfs-ublk-sys --features control-test-program` | 37 passed, 0 failed, 11 ignored (the kernel tests) |
| `cargo test -p skyzfs-agent-cli --features test-hooks` | 8 passed, 0 failed |
| `RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps`: plain and with `skyzfsd/test-hooks` | exit 0 in each |

These four test runs come to 2601 passed and 27 ignored, the same as CI's `test` job.

### CI at 5eb20f2, job by job

Every check run at the head has ended, and none failed. A rig's job is green when its judge finds no line off its table, so I read each job's lines too.

| Workflow | Job | Result |
|---|---|---|
| `ci` | `test` | success: 136 result lines, 2601 passed, 0 failed, 27 ignored (the same runs as my gates) |
| | `unit-arm64`, `lint`, `shellcheck`, `chart-lint`, `s3-backends`, `changes` | success |
| `coverage`, `e2e` (`e2e-tier-a`), `k3s-smoke` (install, UDS) | | success |
| `skyzfs-ci` (push) | `gate` | success; the other jobs skipped, as they should with the pull request open |
| `skyzfs-daemon-rig` | `ubuntu-24.04, daemon`, `ubuntu-26.04, daemon`, `ubuntu-26.04-arm, daemon` | success. In each: 53 pins PASS, 1 NA (`pin_c_kill_with_applied_unacknowledged`, expected with the in-place store), 1 WAITING (`pin_failed_volume_while_a_request_is_held`), and the controls as the table expects |
| | `which server`, the table and its judge | success |
| `skyzfs-control-rig` | 24.04, 26.04, 26.04-arm | success. In each: 41 PASS and the four FAIL lines that `EXPECTED` names |
| `skyzfs-replay-rig` | through skyzfsd, 24.04 and 26.04 | success, on the pull request's budget: 124 of 2222 and 122 of 2150 prefixes, every flush boundary and every mark |
| | write into a hole, 24.04 and 26.04 | success: 0 violations; 0 "on the disk, not in the file" on the images written through at create |
| | the reference jobs | skipped: the pull request touches neither the top-level `tests/` nor the workflows |
| `skyzfs-cut-daemon` | 26.04, 26.04-arm | success. In each: 160 PASS, 108 INFO, 141 CAUGHT, 69 SAME, with no control off its expectation |
| | 26.04-upload | success: 79 PASS, 40 INFO, 72 CAUGHT, 40 SAME, with no control off its expectation |
| `skyzfs-agent-rig` | b, d, a1, a2, r, rt, f, fz, bd, k | success. Only `ok`, INFO and CAUGHT lines (k: 2123 ok, 114 INFO, 1 CAUGHT) |
| `skyzfs-nodeb-rig` | 26.04, 26.04-arm | success: 60 ok, 2 PASS, 8 INFO in each |
| `skyzfs-restore-rig` | 26.04, 26.04-arm | success: 21 ok, 7 CAUGHT, 6 INFO, 3 NA in each |
| `skyzfs-publish-rig` | 26.04 | success: 254 ok, 25 INFO, 2 CAUGHT |

No job serves a `cache` volume, and none judges `upload_bases_advanced`, `upload_eviction` or `no_descent`. The daemon rig prints the first two in a status dump of a plain volume (`0` and `not_told`), and the upload course reads `upload_checked` on plain volumes only. That is as the description says, under "not done": the hooks of `14bc762` are there for the testing session's rig, which comes later.

---
_Generated by [Claude Code](https://claude.ai/code)_
