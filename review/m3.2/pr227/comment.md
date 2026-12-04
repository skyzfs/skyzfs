## Review of #227 at c3234aaf40d9267c0f68787e401d6a7085d09515

This review covers the one commit c3234aa, on `zfs-topology` at 15300fd (`git diff 15300fd...c3234aa`). The pull request answers [my review of #221 at 48d06c9](https://github.com/skyzfs/skyzfs/pull/221#issuecomment-7404522474) and the other reviewer's two inline findings on #221. I formed my view from the code before reading the description.

**Verdict: nothing blocks. It can merge.** CI is green on c3234aa: all 62 check runs were complete at 09:31 UTC, none failed, and the five skipped ones are skipped by design (CI section below).

- D1, D2, S1, S2 (with [r4796371775](https://github.com/skyzfs/skyzfs/pull/221#discussion_r4796371775)), S3, S5 and S6 are done, and D2 also answers [r4796371992](https://github.com/skyzfs/skyzfs/pull/221#discussion_r4796371992). S4 is left out, as the description says.
- **D1's second cause.** Looking before the lock in `unmake` fixes it, and adds no race of its own (below). I reproduced the numbers. With the look taken out, the race test failed in 34 of 40 runs under the same load (8 processes at once, 5 times), and in 2 of 20 runs alone. At the head it failed in 0 of 40 and 0 of 20.
- **Plants.** Of my 16 plants, 13 are caught, one of them (C) only by chance. The 3 that survive (B, F, G2) lead to two suggestions on tests, S-a and S-b, and a nit. I found no defect in the code.
- **The other reviewer's two findings on this head** both describe the code correctly. In my view each is low and neither blocks. My reading of each is below.

### Defects

None.

### D1's second cause: the look before the lock (`commands.rs:1474-1502`)

**The cause.** With the look taken out (plant A below), the failing rounds show the winner refused with "this clone's record is in it, and another instance holds its lock: the same command is running into DIR too", and the loser with the race refusal. So the lock that the winner met was the loser's `unmake`. This was the cause, and the fix removes it.

**No race of its own.** I went through each case.
- **A loser that looks and sees nothing, then locks while the winner makes its volume.** In the race this cannot happen.
  - A clone's run that loses is refused only on `AlreadyExists` at its put. So the winner's `clone` is in DIR before the loser's `unmake` starts.
  - No code of this version removes `clone`. The only files `skyzfsd` removes in a volume's directory are a run's own staging name (`clone/record.rs:350`, `:356`), `unmake`'s leftovers, and the store's leftovers. None of them is `clone`, and no record is put over another.
  - So the loser's look always sees `clone`, and it returns before the lock.
- **A directory that holds only a create's leftovers** is locked and emptied as before. Such a directory is left by a create that failed, or by a clone that failed before its record with an error other than `AlreadyExists`.
  - A clone whose record lands and reaches the store's lock within the few calls between that look and the `flock` would still meet the lock. It would need a staging write, an fsync and a rename inside that window.
  - The window is not new. Before this change every `unmake` locked, so the window was there in every case, and wider. It is now narrower.
- **A winner's directory, part made, removed by a loser.** This cannot happen.
  - The store makes its files (`home.new`, `home`, `present`, `volume.new`) only while it holds the lock.
  - `unmake` removes files only under the lock, and only where there is no volume.
  - A record and a staging name are not leftovers, so `unmake` never removes them.
  - `remove_dir` fails on a directory that is not empty.
- **A crash between the look and the lock.** Nothing is written between them. What a crash leaves is what the next create, or the same clone, removes under the lock.
- **A listing that fails** makes `unmake` leave the directory. That is the safe side.

**A change of behaviour, and it is fine.** A clone that made DIR, put its record, and was then refused by the store now leaves the lock file and the store's leftovers beside its record. Before this change they were removed.
- The same command takes the record, and the store removes them under its lock, as it already does for a run killed after its record.
- `a_stranger_after_the_record_is_told_and_the_same_command_takes_the_clone` covers the first half: `unmake` leaves DIR with the record, and the same command then ends Done. The store refuses there before its lock, so no leftovers are made in that test.
- Two doc comments now say a little more than holds (N1).

### Suggestions (none blocks)

**S-a. The second cause is caught only by chance, and so is the first cause on the command's side.**

For the second cause:
- `a_failed_create_leaves_no_directory_it_made` checks that the files are left whole. It does not check that the lock is not taken, and the lock was the cause.
- My plant B has `unmake` take the lock first, then look, and remove nothing where another file is there. That is the second cause with the files left whole.
  - It passed all 212 tests in one run of the suite.
  - The race test caught it in 2 of 20 runs alone, and in 31 of 40 under load.
- One line in that test fixes this. After the `left` case (`commands/tests.rs:941-944`), add `assert!(!left.join(skyzfs_local::fs::LOCK_NAME).exists())`, since `try_lock` creates the file.
  - I ran it: it passes at the head and fails under plant B.

For the first cause on the command's side:
- Plant C has the command list DIR once and give the store a test of that list (the description's R1).
- Only the race test caught it: in 1 of 1 runs of the suite, 7 of 20 runs alone, and 4 of 40 under load.
- The store's side has its own test, which does not depend on timing (`a_file_of_the_callers_kind_…`, plant D). I see no cheap test for the command's side that does not depend on timing either, so I leave this as a note.

**S-b. Two of `clone_refusal`'s three texts are not pinned.**
- Plant F gives the `Exists` arm (`commands.rs:1374`) and the `Locked` arm (`:1379`) create's texts back, "… Nothing was done". All 212 tests pass with it.
- Both arms can be reached without timing, through `clone_with`'s `reached` at `Step::Record`:
  - take `inplace::lock` on DIR there, and keep it: the clone is refused `Locked`, exit 5;
  - or write a file `volume` into DIR there: the clone is refused `Exists`.
- I ran such a probe at the head. Each refusal has the new text and the kept sentence, and no "Nothing was done". Once the lock was dropped, the same command ended Done.
- The description's R3 is caught by `a_stranger_after_the_record_…`, which covers the `NotEmpty` arm only.

### Nits

**N1. Two doc comments.**
- `in_directory` (`commands.rs:1418-1425`) still says that if the work fails in a directory it made, the leftovers are removed and "a create that fails leaves nothing of a directory it made". That now holds only for a directory that holds nothing else.
- `unmake`'s new paragraph (`:1459-1465`) says a directory with another file "is not this run's to clean". For a clone that made DIR and put its own record, the record and the leftovers are this run's. Leaving them is right, since the same command takes them, but the reason given is not.

**N2. The description's plant table credits `two_clones_into_one_directory_at_once_leave_a_record_and_its_volume` with catching R3, R5 and R6. It cannot see R5 or R6.**
- The test gives `place` as a closure, so it never reaches `place_and_label` (R5) or the pin refusals (R6).
- The loser's text it checks comes from `raced`, not from `clone_refusal` (R3).
- Under my plants Q8 (R5) and S3a (R6) it passed.
- Those failures were most likely the race itself, in runs made before the `unmake` change. The table should not count them.
- At the head it did not fail once: 0 of 20 runs alone, 0 of 40 under load, and 0 in 13 runs of the whole suite (5 one after another, 8 as 4 at once, twice).

**N3. The plural of the advice line is not tested.** A plant that always says "FIRST was", for any number of staging files, passes. This is trivial.

**N4. One sentence of #221's description is stale.** Under "Readings of mine (389a975)", it still says "a staging file that appears after the store listed the directory makes the store refuse the volume (a race of two clones, refused either way)". After this pull request that is no longer so. A note pointing here, like the two other corrections there, would do.

**N5. What is left of S1.**
- `place_within` passes `placing` on to `place_and_label` at three call sites (`clone.rs:804`, `:806`, `:811`), and `main.rs:59-60` passes it to `place_within`.
- No test reaches them, since they need a real endpoint.
- They are plain hand-offs. I do not ask for a test.

### The other reviewer's findings on this head

**[r4797406293](https://github.com/skyzfs/skyzfs/pull/227#discussion_r4797406293): the holder and its row read from one view (`clone.rs:582-596`).** The two reads are indeed separate. I do not think it should block.
- **Retire reads them the same way.** `pinned_for` (`crates/skyzfs-upload/src/remote.rs:270-288`), which `retire` uses, reads `pins()` and then `meta_get()` per holder, in the same order. So `FindOnly` and `retire` still apply one rule, which was the point of S2.
- **One view would not protect the clone afterwards.**
  - A pin removed just after a consistent read leaves the clone as unprotected as one removed between the two reads.
  - Nothing keeps the pin in place after the check either way.
  - `RefStore` has no read of pins and metadata at one revision.
- **I found no ordinary path to that state with this version's commands.**
  - The only code in `skyzfsd` that removes `clone:NAME` and its row is `unpin_refused` (`clone.rs:438`).
  - It runs where the name is another volume's, or where this call was to make the clone and the snapshot moved as it was pinned.
  - A pin row that records another commit is itself out of reach of this version's commands (S2 in my review of #221).
- The author can answer it with these reasons, or read the row before and after the pins and refuse where the two reads differ. That narrows the window, but cannot close it.

**[r4797406592](https://github.com/skyzfs/skyzfs/pull/227#discussion_r4797406592): a directory named `clone.new`.** I confirm it by reading the code.
- `beside`, `not_for_a_volume`, the store's listings and `staging_left` all go by name only.
- So a directory `clone.new` passes the look, and the clone ends Done saying the directory "may be removed". The same was already true of `clone.new.<32 hex>` since #221, without the advice line.
- This is low:
  - the store never touches the directory;
  - the clone loses nothing;
  - only the advice is wrong, and only for a directory an operator put under that name.
- A check of `file_type().is_file()` in `staging_left` is cheap. So is counting an entry that is not a file as a stranger in the look. It does not block.

### Each answer checked

| item | done | test that fails when it breaks |
|---|---|---|
| D1, first cause (the store asks a test at each listing) | yes | store: `a_file_of_the_callers_kind_that_appears_while_the_volume_is_made_is_kept` (plant D). Command: the race test, by chance (S-a) |
| D1, second cause (`unmake` looks before it locks) | yes | `a_failed_create_leaves_no_directory_it_made` for the files (plant A); the lock only by chance (S-a) |
| D1, the texts after the record | yes | `NotEmpty`: `a_stranger_after_the_record_…` (plant E); `Exists` and `Locked`: none (S-b) |
| D1, "exactly one done", and the loser told of the race | yes | the race test, now `assert_eq!(done.len(), 1)` |
| D2, `clone.new` kept, and the advice line | yes | `a_directory_of_somebody_else_is_refused_before_the_record` (plants G, H, H2), `a_staging_name_is_the_prefix_and_the_local_id` (Q5) |
| S1, `place_and_label` passes `placing` on | yes | `a_failure_past_the_place_is_told_apart_from_one_before_it` (Q8, my plant from #221, now caught) |
| S2 and r4796371775, the pin's row by the retire's rule | yes | `a_place_that_only_finds_pins_and_makes_nothing` (I1, I2) |
| S3, what to do after a `FindOnly` refusal | yes | the same test (S3a, S3b) |
| S5, stale words | yes | the read-back's comment is reworded; #221's description has two notes (N4 is one more) |
| S6, staging files left | yes | the help text, and the advice line under D2 |

The claims I checked against the code all hold:
- the cause and the fix of D1;
- "A loser is refused at its record because the winner's record is already in DIR, so its `unmake` always stops there";
- the `Cache` struct, which is only a refactor;
- `beside_in` is gone;
- `AGAIN`'s reason;
- the sentence of S5 about the staging file's removal without a sync;
- that the cache rig's judge reads a done clone only by its exit and its stdout (`judge_run`), so the new advice line on stderr changes no verdict.

### Plants at c3234aa

Each plant was applied alone. Then `cargo test -p skyzfsd --lib` was run (212 tests; for D, `-p skyzfs-local --lib`, 411 tests), and the tree was restored. The tree was clean at the end. Where the race test is named, the counts are its own runs of the test binary built with the plant: alone, and 8 processes at once 5 times.

| plant | result | caught by |
|---|---|---|
| A: `unmake` locks without looking (the code before this PR) | caught | `a_failed_create_leaves_no_directory_it_made`; the race test 2 of 20 alone, 34 of 40 under load |
| B: `unmake` locks first, then looks, and removes nothing where another file is there | **survives** the suite | the race test only: 2 of 20 alone, 31 of 40 under load (S-a) |
| C: the command lists DIR once and gives the store a test of that list (R1) | caught by chance | the race test: 1 of 1 run of the suite, 7 of 20 alone, 4 of 40 under load |
| D: the store refuses a name of the caller's that appears after its first listing (R2) | caught | `a_file_of_the_callers_kind_that_appears_while_the_volume_is_made_is_kept` |
| E: `NotEmpty` after the record said as create's | caught | `a_stranger_after_the_record_is_told_and_the_same_command_takes_the_clone` |
| F: `Exists` and `Locked` after the record said as create's | **survives** | (S-b) |
| G: no advice line for one staging file | caught | `a_directory_of_somebody_else_is_refused_before_the_record` |
| G2: the advice line names one file whatever the number | **survives** | (N3) |
| H: `beside` without `clone.new` | caught | `a_directory_of_somebody_else_is_refused_before_the_record` |
| H2: the store given a test without `clone.new` | caught | the same |
| Q5: `is_left_staging` without `clone.new` | caught | the same, and `a_staging_name_is_the_prefix_and_the_local_id` |
| I1: `pinned` ignores the row's commit | caught | `a_place_that_only_finds_pins_and_makes_nothing` |
| I2: a row that cannot be decoded refused | caught | the same |
| Q8: `place_and_label` ignores `placing` | caught | `a_failure_past_the_place_is_told_apart_from_one_before_it` |
| S3a: the pin refusals without `AGAIN` | caught | `a_place_that_only_finds_pins_and_makes_nothing` |
| S3b: the refusal with no clone without what to do | caught | the same |
| probe for S-a: the lock file's assertion, at the head and under B | passes at the head, fails under B | (S-a) |

### Gates at c3234aa (rustc and clippy 1.100.1, the current stable)

- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean in three configurations: plain, with `skyzfsd/test-hooks,skyzfs-local/test-hooks`, and with `skyzfs-ublk-sys/control-test-program`.
- Tests:
  - `cargo test -p skyzfsd`: 212 passed, plus 3 in the other targets, 0 failed.
  - With `test-hooks`: 271 passed, plus 3, 0 failed.
  - `cargo test -p skyzfs-local`: 411 passed and 1 ignored, plus 11, 0 failed.
  - With `test-hooks`: 411 passed and 1 ignored, plus 16, 0 failed.
- `RUSTDOCFLAGS='-D warnings' cargo doc --no-deps` for `skyzfsd` and `skyzfs-local`: clean.
- I did not run the whole workspace's tests here, for lack of disk. CI's `test` and `unit-arm64` did run them (below).

### What I could not verify

- **The race on other machines and file systems.** My counts come from one 4-core container, with its temporary directory as the file system. Load on a CI runner is different.
- **A build off Linux.** The diff adds no use of a Linux-only crate. `clone.rs`'s new `hex` and the `Cache` struct are plain Rust.

### CI at c3234aa

Read at 09:31 UTC, from the check runs of c3234aa and the logs of their jobs. Of 62 check runs, all are complete: 57 succeeded, 5 were skipped by design, and none failed or was cancelled. The head did not move while I worked.

- **Cache rig, the clone courses** ([run](https://github.com/skyzfs/skyzfs/actions/runs/47297649779)). Both jobs are green: `cache volume, ubuntu-26.04-arm` (08:53 to 08:58) and `cache volume, ubuntu-26.04` (08:58 to 09:03). In each:
  - 69 lines of clplain, clkill and clrefuse read ok;
  - the two clone controls read CAUGHT;
  - three lines are INFO;
  - over all the courses, no line reads FAILED.
- **Daemon rig**, on `skyzfsd` with its test hooks and the in-place store ([run](https://github.com/skyzfs/skyzfs/actions/runs/47297649833)). `ubuntu-24.04, daemon` (08:45 to 09:16), `ubuntu-26.04-arm, daemon` (08:52 to 09:25) and `ubuntu-26.04, daemon` (08:55 to 09:29) are green. In each, 49 pins read PASS. The other two are the ones the table expects: `pin_c_kill_with_applied_unacknowledged` reads NA with the in-place store, and `pin_failed_volume_while_a_request_is_held` is WAITING.
- **Replay rig** ([run](https://github.com/skyzfs/skyzfs/actions/runs/47297649788)): "through skyzfsd" and "write into a hole, through skyzfsd" are green on ubuntu-24.04 and ubuntu-26.04 (08:34 to 09:03).
- **Cut-daemon**, "record through skyzfsd and check" ([run](https://github.com/skyzfs/skyzfs/actions/runs/47297649776)): ubuntu-26.04, ubuntu-26.04-arm and ubuntu-26.04-upload are green (08:43 to 08:51).
- **Also green:**
  - `ci` ([run](https://github.com/skyzfs/skyzfs/actions/runs/47297649846)): lint, test (08:32 to 08:53), unit-arm64 (08:31 to 08:43), shellcheck, chart-lint and s3-backends;
  - coverage (08:43 to 09:09) and e2e-tier-a (09:02 to 09:06);
  - the control rig on three images (08:27 to 08:32);
  - the publish rig, and the restore rig on two images;
  - the agent rig's ten jobs through skyzfsd (08:32 to 09:17);
  - the two k3s smokes.
- **Skipped by design:**
  - `skyzfs-ci`'s lint, test and unit-arm64 on the push, since a pull request is open;
  - the replay rig's reference jobs (one check run), which a change to the daemon's code alone does not run;
  - coverage's "Publish badges", which does not run on a pull request.

---
_Generated by [Claude Code](https://claude.ai/code)_
