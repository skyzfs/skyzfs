## Review of #221 (M3.2f) at 48d06c9

This review covers 389a975, the answer to [the review at 6c6a297](https://github.com/skyzfs/skyzfs/pull/221#issuecomment-7402482738), and 48d06c9, which merges the tip of `zfs-topology` (#222). I read `git diff 6c6a297 48d06c9`.

**Verdict: nothing blocks.** F1 to F6 are fixed as the lead ruled. Each of the author's 14 plants is caught. So are 24 of my 27 new ones, and the 8 earlier plants I ran again (table below).

**It can merge.** CI is green on 48d06c9: every check run is complete at 07:17 UTC, none failed, and the five skipped ones are skipped by design (CI section below).

There are two low defects that do not block:
- D1: the winner of a race of two clones can be refused as well.
- D2: the base's leftover `clone.new` is now refused, as the other reviewer found.

Six suggestions follow them. The two I would take first:
- S1: the path from the command to `place_as` is untested, and a plant there survives.
- S2: my reading of the other reviewer's point on the pin's row.

The merge of the tip is mechanical: `git diff 389a975 48d06c9` is the same as `git diff 22fe7f6 1715548`, and touches only `tests/kernel/cut-record.sh` and its test.

### Defects (neither blocks)

**D1 (low; sure, from the code and probe H). Of two clones into one directory at once, the one whose record landed can be refused too, and its refusal says "Nothing was done".**

Code: `beside_in` at `bins/skyzfsd/src/commands.rs:1545`, `make_clone` at `:1352-1356`, and `refusal`'s `NotEmpty` arm at `:1570`.

`beside_in` lists DIR once, for the names the store may find there. The store lists DIR again before its lock and once more under it. Another run's staging file can be created between those listings. The store then counts it as a stranger, returns `NotEmpty`, and refuses the volume of the run that won the put.

Probe H (scratch, not pushed) ran the author's two-clone barrier test 400 times, with the second run delayed 0 to 3 ms after the barrier:
- 394 rounds ended with one run done.
- 6 rounds ended with neither done. In the first of them, the winner A said:
  > DIR holds `clone.new.0202…`, which is not left by a create: create makes a volume only in a directory that holds nothing else. Nothing was done. The clone volume pg-clone (…) … is in object storage, and the same command takes it again

  and B got the race refusal.

What holds, and what does not:
- **Held in every round:** the record and the volume always matched, and no staging file was left. So F6 itself is fixed.
- **The advice is right:** probe G showed that the same command again ends Done, taking the record A left.
- **"Nothing was done" is false:** A's record is in DIR, and so is its `--manifest-out` if one was asked.
- **The file is misnamed:** "not left by a create" is said of a clone's own staging name.
- **Two claims do not match the test:**
  - The answer says "In each round: one is Done and the other refused", and the description says "one is done, one refused".
  - `two_clones_into_one_directory_at_once_leave_a_record_and_its_volume` asserts `done.len() <= 1` (`commands/tests.rs:2435`), so it allows neither.
  - The reading "a race of two clones into one directory, which is refused either way" is true of the loser only.

A fix is one of:
- Let the store take a test for the caller's names rather than a list, so that any staging name passes.
- In `make_clone`, on `NotEmpty`, list DIR again and retry once when every stranger is a staging name.
- At the least, word this refusal for a clone: this clone's record is in DIR; another clone was writing its record there at the same time; the same command takes it.

Whichever you choose, correct the description's sentence.

**D2 (low; sure, probe L). A `clone.new` left by the base's build is refused. This is the other reviewer's [r4796371992](https://github.com/skyzfs/skyzfs/pull/221#discussion_r4796371992).**

Code: `beside` at `commands.rs:1536`, and `not_for_a_volume` at `:1258`.

`zfs-topology` stages the record under `clone.new`. A run of that build killed between its staging write and its rename leaves a directory that holds only `clone.new`. Given that directory, this head says:
> DIR holds clone.new, which neither a clone nor a create leaves there. Clone into an empty directory. Nothing was done

The base took that directory.

This is low:
- the base was never released;
- the window is one write and one fsync;
- the message names the file, and the file is never read as a record.

The fix is one name in `beside`, and in `beside_in`'s list. That costs nothing, because no writer of this version stages under the bare name.

### Suggestions (none blocks)

**S1. The F2 path from the command to `place_as` is not tested. My plant Q8 survives.**

Code: `place_and_label` at `bins/skyzfsd/src/clone.rs:848`.

Q8 has `place_and_label` call `place_as(…, Placing::MakeOrFind)` and ignore its `placing`. That is the path `main.rs` takes through `place_within`. All 270 tests pass with it.

Nothing sees it:
- The command's tests give a closure in place of `place_within`.
- `a_place_that_only_finds_pins_and_makes_nothing` calls `place_as` directly.
- The rig cannot see it. clkill's re-runs at `record` and `volume` find the clone with or without the pin being taken again, and a repeated pin of the same holder changes nothing it reads.

So a regression in the wiring would undo F2 unnoticed. `a_failure_past_the_place_is_told_apart_from_one_before_it` (`clone/tests.rs:620`) already calls `place_and_label`. One more case there, `FindOnly` with no clone under the name, would catch Q8: refused, no head, no pin.

**S2. The other reviewer's [r4796371775](https://github.com/skyzfs/skyzfs/pull/221#discussion_r4796371775) (the pin's row). As I read it, no command of this version reaches that state. The check is still cheap.**

Code: `pinned` at `clone.rs:565` checks only that `clone:NAME` is among the holders. `pinned_for` in `crates/skyzfs-upload/src/remote.rs:270`, which `retire` uses, also reads the holder's row, and counts the pin only where the row is missing or names the current commit.

Why I could not reach the state with this version's commands:
- A pin and its row land in one transaction, `pin`, which compares the snapshot's current row. So the row names the commit current at that moment.
- A clone base at commit C is written only after such a pin, with row C.
- `found` takes a clone only where its base names the snapshot's current commit.
- On the `MakeOrFind` path, `found` runs before the pin.

So for `FindOnly` to find a clone at the current commit while its holder's row names another, a later pin would have had to land while the snapshot named that other commit, and `found` would have refused it first. The other reviewer built the state by writing the row by hand.

Even so, applying `pinned_for`'s rule in `pinned` costs one `meta_get`. It would make `FindOnly` and `retire` agree on what "pinned" means.

**S3. The two `FindOnly` refusals say nothing about what to do.**

Code: `clone.rs:319-325` and `:576-582`, as `placed` wraps them at `commands.rs:745-748`. The first reads:
> DIR: not cloned: volume N (…) in bucket B at E: the volume N in object storage is not there, where the record of this clone in the directory says it was placed: it is in another endpoint or bucket, or was removed. Nothing was pinned or made. Nothing was made in DIR

The look's refusals each say what to do (#210's N8), and these could too. For example:
- with no head: "Run the command with the endpoint and bucket of the run that wrote DIR/clone, or clone into another directory".
- with no pin: "The same clone into another directory pins it again". That is what `MakeOrFind` does on the found path, and the same command into DIR then succeeds.

**S4. Two refusal sentences that no test pins. My plants Q20 and Q21 survive.**
- Q20: `finish_found`'s race refusal (`commands.rs:1313`) given the same-command sentence.
- Q21: the read-back's "cannot be read back" refusal (`:925`) given the same-command sentence.

Both texts are right now. Only concurrency or a broken file can reach them, so this is a note, not a request.

**S5. The description, the answer, and one comment have gone stale.**
- **The description's N8 bullet** still quotes the old race text, "… Clone into another directory. … followed by the usual sentence that the same command takes the clone again". Since F3 and F4, that refusal ends with the elsewhere sentence, and the same-clone case has its own text.
- **The description and the answer:** "one is done, one refused" (see D1).
- **The answer, under F6,** says that on every error the run removes its staging file "and syncs the directory". `write_with` does not sync on that path (`clone/record.rs:341-344`). That is harmless: a removal lost to a crash leaves a staging name the look accepts.
- **The read-back's comment** (`commands.rs:916-919`), "Another clone … could have written its record over this one's", now describes only a hand edit, since no clone command puts a record over another.

**S6. Leftover staging files are never removed.** Each kill in the window between `create_new` and the put leaves one. The look accepts them, the store keeps them, and nothing reads them. That is fine, but the help or the module doc could say so, since an operator who lists DIR will see `clone.new.<hex>` names.

### The points asked

**(1) F2: can `FindOnly` pin or make a clone?**

No path I can find pins or makes a clone where the look found this clone's record.
- **Which `Placing` is asked.** `clone_with_blocks` asks `FindOnly` for `Looked::Volume` (`commands.rs:655`) and `Looked::Record` (`:676`). It asks `MakeOrFind` only for `Looked::Nothing`.
- **What `FindOnly` does in `place_as`.**
  - It reads: the lease row, the snapshot's ref and row, the manifest, the source's superblock, head, then `found`, which reads.
  - Then it reads the pins. With no head, it returns at `:319`, before `vacant`, the pin and `clone_volume_new`.
  - So it writes nothing, and `unpin_refused` is not reachable from it.
  - After it, `labels` opens the clone at its first commit and reads four labels.
- **The record's bucket or endpoint differs.** The look cannot tell, since the record names neither. The place then asked:
  - holds no clone under the name: refused at `:319`, nothing written;
  - holds a clone of the snapshot with its pin: found, and `same_as_placed` refuses it, because its first commit differs (it carries `created_at_ms`). That refusal adds nothing, and says the same clone into another directory takes it;
  - is the same storage under another name: found, and the run finishes. That is right.
- **The clone is gone:** refused, nothing written.
- **The pin is gone:** refused by `pinned` (`clone.rs:565`), nothing written.
- **A retry after a kill.** A kill at `record` or `volume` is re-run with `FindOnly`, and the re-run finds the clone. The cache rig's clkill at this head (26.04-arm) shows `said_record: ok: found`, `kept_record: ok`, `said_volume: ok: found, its volume on this node found` and `kept_volume: ok … taken back`. Under `FindOnly`, `--kill-at pin` to `head` never fires, since none of those steps is taken. No rig does that.
- **The put race.** A run whose look found nothing asks `MakeOrFind`. If this clone's record lands after its look, it pins the same holder again and finds or makes the same clone, so it adds nothing new. It is then told, by `raced`, that the same command is running into DIR. If the record that landed is another clone's, this run keeps the pin and the clone it placed. That is the race refusal the lead allowed.
- **What a `FindOnly` refusal leaves.** It is a `NotCloned::Refused`, since `placed` is set only after `place_as` returns. It leaves:
  - nothing new in the bucket and no pin;
  - DIR as it was;
  - no `--manifest-out`, which is written after `placed`.

  It says "… Nothing was pinned or made. Nothing was made in DIR" (S3). Plants Q5, Q6 and Q7 (no-head makes, the found path pins, any pin accepted) fail `a_place_that_only_finds_pins_and_makes_nothing`. Q3 and Q4 (`MakeOrFind` asked from a record or a volume) fail the command's tests. Q8 survives (S1).

**(2) F6: the staging name.**
- **Unique per writer.** The name is `clone.new.` and the 32 hex digits of the run's local id. `main.rs:89-95` reads that id from `/dev/urandom` for each run, so two processes in different pid namespaces, or on two hosts sharing the file system, do not collide.
  - A run that adopts a cut-off record takes that record's id, but it does not stage at all: `make_here` syncs DIR instead.
  - A leftover from a crashed run keeps its own id, and a later run draws a new one.
  - `create_new` (`clone/record.rs:326`) refuses an existing name, and the run then neither writes nor removes it. In this case alone the error's `AlreadyExists` is read as the race. That needs a repeat of a 128-bit random id, so I leave it.
- **Cleanup on each path.**
  - `create_new` fails: nothing to remove, and nothing removed (Q13 caught).
  - Write, sync or put fails: the run's own file is removed (`:341-344`; Q12 and the author's P11 caught).
  - Put succeeds by rename: the name is gone.
  - Put succeeds by link: the name is unlinked, and a failed unlink is ignored (Q27 caught).
  - A crash leaves the file, which the look accepts (Q14 and Q15 caught).
- **What another run sees in DIR while a record is staged:**
  - no `clone`, and a name that `beside` accepts. Its look gives `Nothing`, it places, and it stages its own;
  - one put wins. The loser gets `AlreadyExists` and the race refusal, and removes its staging file;
  - only the winner makes a volume, or a run of the same clone that adopts the winner's record, with the winner's id;
  - so two different clones cannot end with a record and a volume that do not match. Probe H held this in 400 rounds, and the read-back is still there behind it.
- **The claim "a listing race leads to a refusal"** is sound, but the refused run can be the winner (D1).

**(3) F1: the place, read at the look.**
- `other_place` (`commands.rs:1271`) runs in the look's `Volume` arm (`:1218`), after the volume's id and policy are checked and before `place` and `--manifest-out`.
  - It refuses a `remote` that names another endpoint, bucket or name.
  - It refuses one that cannot be read ("Remove DIR/remote to have the same command write it").
  - Each refusal is one line, ends "Nothing was done", and has no kept sentence.
- A `remote` with no volume is a stranger to `not_for_a_volume`, so it too is refused at the look.
- **The test fails if the order is wrong.** `a_finished_clone_run_again_is_done_and_another_place_is_refused` now passes `not_placed` and asserts that no manifest is written. Q1 (`other_place` dropped from the look) and Q2 (any `remote` accepted) each fail it.

**F3 and F4: what the refusals after `place` say.** I went through each one.

The same-command sentence follows:
- `NotCloned::Placed`;
- a failure to write the manifest, the record (other than `AlreadyExists`), the volume, or `remote`;
- the store's refusals;
- the size mismatch, with "Remove DIR and clone it again";
- the same-clone race.

In each of those, the same command into DIR does take the clone. (The store's `NotEmpty` says "Nothing was done" wrongly; see D1.)

The elsewhere sentence follows:
- `same_as_placed`;
- the race with another clone;
- both read-back refusals;
- `finish_found`'s race.

In each of those, the same command into DIR would be refused again.

All of them are true now. Q17, Q18, Q19, Q22 and Q26 are caught; Q20 and Q21 survive (S4).

**F5: `rustix` only on Linux.**
- `rename_noreplace` and the errno test in `refuses_the_flag` are `#[cfg(target_os = "linux")]`. Off Linux, the stub returns `Unsupported`, which `refuses_the_flag` takes as the flag refused.
- `bins/skyzfsd/Cargo.toml` still lists `rustix` under `cfg(target_os = "linux")` only. No other new use is ungated: the Linux-only test is gated, and `control/tests.rs` is unchanged.
- **What I could compile.** A full build of `skyzfsd` for `x86_64-apple-darwin` is not possible here: `aws-lc-sys` and `ring` need the SDK. So I compiled `record.rs`'s write path (`write` to `refuses_the_flag`, lines 271-369) alone with `rustc --target x86_64-apple-darwin --emit=metadata` and no `rustix` crate. It compiles. The same file for `x86_64-unknown-linux-gnu` fails only on the three unresolved `rustix` paths, as it should.
- Q24 (`Unsupported` not taken as the flag refused) fails `with_no_renameat2_a_hard_link_puts_the_record_or_refuses`.

**Earlier items are intact.**
- I ran the earlier plants again at this head. Each is caught:
  - P1, a plain rename;
  - P6, the read-back comparing the clone only (S14);
  - P8, a cut-off record written again;
  - P13, `names` always true;
  - P16, `same_as_placed` always taking;
  - P17, the manifest before the compare;
  - P18, the race silent on the pin;
  - M18, no flag.
- My M14 and M6 now have tests: Q25 (no write-unit check before `place` when the look found a record) fails `a_write_unit_refusal_leaves_no_record`, and Q12 and the author's P11 cover the cleanup.
- `crates/skyzfs-upload` is untouched since 6c6a297, so S15, S-1, S-2 and N-1 stand as reviewed.
- S16:
  - `status.rs` now gives both reasons for state 9;
  - `status_prints_the_uploader` passes;
  - `skyzfs-ublk`'s 168 tests pass.
- N8 and N9 are as the plants above show.

**My earlier suggestions.**

Taken:
- the missing parent (`parent_there`, Q23 caught);
- the manifest's hash in `same_as_placed`;
- the fallback's ignored unlink;
- the stale docs, `status.rs` included.

Also done: suggestion 6, since the description now says that the clone courses run on this pull request. Suggestion 7 has gone to the testing session, as it should.

**The rig side.** No refusal text the rig matches has changed:
- `clone_check.py`'s `REFUSED_WHY` patterns are all in `clone.rs`'s `place` refusals, which are unchanged;
- `FOUND_HERE` is unchanged;
- `KILL_LEFT`'s re-run words, made or found, are what `FindOnly` gives at `record` and `volume`.

The cache rig on ubuntu-26.04-arm at this head passed with "worst exit 0". Every clplain, clkill and clrefuse line was ok, apart from the expected CAUGHT controls and INFO times. That includes `left_record: ok: directory clone`, so no staging file is left at a kill at `record`.

### Plants at 48d06c9

Each plant was applied alone. Then `cargo test -p skyzfsd --features test-hooks --lib` (270 tests) was run, and the file was restored. The worktree was clean afterwards.

| plant | result | caught by |
|---|---|---|
| Q1 the look does not read `remote` (F1) | caught | `a_finished_clone_run_again_is_done_and_another_place_is_refused` |
| Q2 `other_place` accepts any `remote` | caught | the same |
| Q3 a found volume asks `MakeOrFind` | caught | the same, `a_record_of_this_clone_that_object_storage_does_not_hold_is_refused`, `the_same_clone_twice_into_one_directory_is_told_to_run_again` |
| Q4 a found record asks `MakeOrFind` | caught | `a_record_of_this_clone_that_object_storage_does_not_hold_is_refused` |
| Q5 `FindOnly` with no head goes on to make | caught | `a_place_that_only_finds_pins_and_makes_nothing` |
| Q6 `FindOnly`'s found path pins | caught | the same |
| Q7 `pinned` always true | caught | the same |
| Q8 `place_and_label` ignores `placing` | **survives** | (S1) |
| Q9 one staging name for all, created exclusively | caught | `two_writes_that_overlap_each_put_their_own_record_or_none`, `a_refused_put_removes_only_its_own_staging_file` |
| Q10 one staging name for all, truncated | caught | the same two and `two_clones_into_one_directory_at_once_leave_a_record_and_its_volume` |
| Q11 the run's own name opened with truncation, not `create_new` | caught | `a_refused_put_removes_only_its_own_staging_file` |
| Q12 the staging file kept on an error | caught | that test, `with_no_renameat2_…`, `a_record_is_not_put_over_another_clones` and more |
| Q13 a `create_new` failure removes the file there | caught | `a_refused_put_removes_only_its_own_staging_file` |
| Q14 `beside_in` gives no staging names | caught | `a_directory_of_somebody_else_is_refused_before_the_record` |
| Q15 `beside` takes no staging names | caught | the same |
| Q16 `is_staging` takes upper case | caught | `a_staging_name_is_the_prefix_and_the_local_id` |
| Q17 the race always said as the same clone's | caught | `a_second_clone_into_the_directory_keeps_its_record` |
| Q18 the race never said as the same clone's | caught | `the_same_clone_twice_into_one_directory_is_told_to_run_again` |
| Q19 `same_as_placed` with the same-command sentence | caught | `a_record_of_this_clone_that_object_storage_does_not_hold_is_refused` |
| Q20 `finish_found`'s race with the same-command sentence | **survives** | (S4) |
| Q21 the read-back's unreadable record with the same-command sentence | **survives** | (S4) |
| Q22 the read-back's mismatch with the same-command sentence | caught | `a_record_written_over_as_the_volume_is_made_is_refused` |
| Q23 no check of the parent | caught | `a_write_unit_refusal_leaves_no_record` |
| Q24 `Unsupported` not taken as the flag refused | caught | `with_no_renameat2_a_hard_link_puts_the_record_or_refuses` |
| Q25 (M14) no write-unit check before `place` when the look found a record | caught | `a_write_unit_refusal_leaves_no_record` |
| Q26 the elsewhere sentence says the same command | caught | three tests |
| Q27 the link fallback keeps its staging name | caught | `without_the_flag_…`, `with_no_renameat2_…` |
| the author's P11: the cleanup only where the file holds this run's bytes | caught | `a_refused_put_removes_only_its_own_staging_file` |
| P1, P6, P8, P13, P16, P17, P18, M18 (earlier, again) | caught | as in the earlier review |

Each of the author's 14 plants (P1 to P14 in the answer) has an equivalent above, and every one is caught:

| author's | mine |
|---|---|
| P1 | Q10 |
| P2 | Q9 |
| P3 | Q5 |
| P4 | Q6 |
| P5 | Q7 |
| P6 | Q1 |
| P7 | Q4 |
| P8 | Q3 |
| P9 | Q18 |
| P10 | Q26 |
| P11 | P11 itself |
| P12 | Q15 |
| P13 | Q23 |
| P14 | Q27 |

The probes were scratch tests in the commands' test module, not pushed:
- **G:** a thread creates and removes a staging file while the winner makes its volume. The winner was refused 3 times in 4 rounds, and the same command then ended Done each time.
- **H:** described under D1.
- **L:** described under D2.

### Gates (rustc and clippy 1.100.1, current stable)

At 48d06c9:
- `cargo fmt --all -- --check`: clean.
- `cargo clippy -p skyzfsd --all-targets -- -D warnings`: clean, plain and with `test-hooks`.
- `cargo clippy -p skyzfs-ublk --all-targets -- -D warnings`: clean.
- `cargo test -p skyzfsd`: 214 passed, 0 failed. With `test-hooks`: 273 passed, 0 failed.
- `cargo test -p skyzfs-ublk`: 168 passed, 0 failed.
- `RUSTDOCFLAGS='-D warnings' cargo doc --no-deps`: clean for `skyzfsd` (plain and with `test-hooks`) and for `skyzfs-ublk`.
- `tests/kernel/test_cut_record.sh` (from #222): all passed. CI's shellcheck job is green.

### CI at 48d06c9

Read at 07:17 UTC, from the check runs of 48d06c9 and the jobs of their workflow runs. Of 62 check runs, all are complete: 57 succeeded, 5 were skipped by design, and none failed or was cancelled.

- **Cache rig, the clone courses** ([run](https://github.com/skyzfs/skyzfs/actions/runs/47282046904)). Both jobs are green: `cache volume, ubuntu-26.04-arm` (06:34 to 06:42) and `cache volume, ubuntu-26.04` (06:42 to 06:46). In each, the 75 lines of clplain, clkill and clrefuse are ok, the two controls read CAUGHT, three lines are INFO, and the worst exit is 0.
- **Daemon rig**, on `skyzfsd` with its test hooks and the in-place store ([run](https://github.com/skyzfs/skyzfs/actions/runs/47282046925)).
  - `ubuntu-26.04, daemon` (06:36 to 07:09) and `ubuntu-26.04-arm, daemon` (06:37 to 07:09) are green. The judge's table matches `EXPECTED` (its step exits 0). The pins read PASS, apart from two the table expects: `pin_c_kill_with_applied_unacknowledged` reads NA with the in-place store, and `pin_failed_volume_while_a_request_is_held` is WAITING. The controls read FAIL, as they should.
  - `ubuntu-24.04, daemon` (06:44 to 07:17) is green the same way: the judge exits 0, with the same NA and WAITING lines.
- **Cut-daemon, "record through skyzfsd and check"** ([run](https://github.com/skyzfs/skyzfs/actions/runs/47282046984)): ubuntu-26.04, ubuntu-26.04-arm and ubuntu-26.04-upload are green (06:38 to 06:48).
- **Replay rig** ([run](https://github.com/skyzfs/skyzfs/actions/runs/47282046910)): "through skyzfsd" and "write into a hole, through skyzfsd" are green on ubuntu-24.04 and ubuntu-26.04.
- **Also green:** `ci` (lint, test, unit-arm64, shellcheck, chart-lint, s3-backends), coverage, e2e, the control rig, the publish rig, the restore rig, the agent rig's ten jobs through skyzfsd, and the two k3s smokes.
- **Skipped by design:**
  - `skyzfs-ci`'s lint, test and unit-arm64 on the push, since a pull request is open;
  - the replay rig's reference jobs (one check run), which a change to the daemon's code alone does not run;
  - coverage's "Publish badges", which does not run on a pull request.

---
_Generated by [Claude Code](https://claude.ai/code)_
