## Third look at #210 (M3.2: `skyzfsd clone`, pins) at 54fbdee

Head 54fbdee (`skyzfs-coding-m3.2`). The next look was at 93eb0f4. Since then:

- bd6a087 writes the clone's record in DIR before its volume, and has the same command take its own volume again (the lead's ruling after the testing session's kill course).
- f1fef2c answers N1 to N4, S6 to S8, and L1 to L4 as the lead ruled them on `zfs-topology` (5c2a754, the M3 notes).
- 54fbdee changes docs only: two links from public docs to private items become code spans.

I formed my view from the code first, then checked coding's two answers against the code, against probes and against plants.

### Verdict

**No finding blocks the merge.** N1 to N4, S6 and S7 are closed, each checked with a plant that the tests now catch (N1 also with a probe). S8 is closed too, checked by reading.

Three new defects, all low. Each is a few lines, and I would fix them in this pull request:

- **N6.** Two clones into one directory at the same time: the one whose record won takes the other's volume as its own on its next run, and says it is done.
- **N5.** A clone into a directory that holds a stranger's file, or a log-store volume, is refused with "Nothing was done", but it leaves its record file there. This came in with bd6a087.
- **N7.** The refusal "marks full, N held by pins … until a clone's delete lets its pin go" also replaces refusals that have another cause, and the line on standard error says it with 0 held.

S9 to S13 are suggestions. L5 is a question for the lead.

Gates pass at the head. #210 merges cleanly into today's `zfs-topology` (7a5e757, after #214 and #215). #210 and #212 together need the same hand-made line as before, plus a `cargo fmt`.

CI: all 14 runs at the head have ended. Every job's table is clean except one job of the cut rig through skyzfsd (`ubuntu-26.04-upload`). That job ended exit 2 because its runner had no apt source at all: it is the rig's own error, not a verdict on the daemon (details under CI). Agent rig `bd` passed this time. The testing session's kill course at this head passes all eight kill points.

### Findings, most severe first

#### N6 (defect, low): the other clone of a race takes this one's volume

`bins/skyzfsd/src/commands.rs:766-790`, in `left_here`, the arm `(true, Some(_))`.

That arm takes a volume as "this clone's, cut off" when the record is this clone's and the volume is a `cache` volume of the right size. It does not check that this clone made the volume. The comment at `:639-642` says such a volume "is not known by its record, and is not taken". The re-read at `:643` keeps that promise for the clone that made the volume, but not for the other one.

**Scenario** (probe, scratch only, not pushed). It is the race of `a_record_written_over_as_the_volume_is_made_is_refused`:

1. Clone A (`pg-other`, first commit `08…`) writes its record into DIR.
2. Clone B (`pg-clone`, first commit `09…`) writes its record over A's.
3. A makes its volume. A's re-read finds B's record, so A is refused: "the volume was made, but the record beside it is no longer this clone's … Remove DIR and clone it again".
4. B's own command is run again, as its own refusal or a retry would have it. It is `Done`: "cloned DIR: … volume 0101…, … in object storage volume pg-clone …, its volume on this node found as the same command left it".

After step 4:

| what | value |
|---|---|
| the volume's id | `0101…`: A's id, not the one B's command chose |
| the volume's cache base | `08…`, A's first commit |
| B's record base | `09…` |
| `remote` | `pg-clone`, B's place |

So DIR is B's clone by its record and its `remote`, and A's by its volume: the labels present in it are those A read from its snapshot, and its base is A's commit. Commits are kept per volume (`as_cloned` takes a first commit only of its own volume id), so B's first commit is not the base this volume reads through.

I did not follow what a serve of DIR then does. At best a later step refuses it. At worst the fetches fail, or the upload refuses the first cut.

How sure: high that the command says `Done` (probe). Low on what serving it does.

**Fix.** Know the volume by more than its size and policy. Either:

- compare the volume's cache base with `record.base`; or
- put the local volume id that the command is about to make into the record, and compare it with `volume.id`. The record's format is not merged yet, so it can still change.

Add the race above, run again, as a test.

#### N5 (defect, low; came in with bd6a087): a refused clone leaves its record in a directory it says it did not touch

`bins/skyzfsd/src/commands.rs:609` (`left_here`), `:629` (the record written), `:637` (`make_clone`). The refusals come from `crates/skyzfs-local/src/inplace/start.rs:450-459`.

`left_here` looks only at `clone` and `volume`. The store's own checks come after the record has been written: a stranger's file, a log-store volume, the lock and the write unit. Probe (scratch only), each case run against a fresh DIR:

| DIR held before | exit | DIR holds after | says |
|---|---|---|---|
| `notes` | error | `clone`, `notes` | "DIR holds `notes`, which is not left by a create … Nothing was done" |
| `log.super` | error | `clone`, `log.super` | "… a volume created by a daemon with a log store … Nothing was done" |

At 93eb0f4 both directories were left exactly as they were.

What follows from it:

- Every such refusal says "Nothing was done", and the clone's help (`cli.rs`, "refuses (status 1) and makes nothing in DIR") promises the same. But a `clone` file is left in somebody else's directory, and no message names it.
- A `clone.new` of the stranger's own would be truncated and renamed over.
- Run again into the same DIR, the clone writes the record again and is refused again. If the stranger's file is removed, the clone goes ahead with the record already there, which is harmless.

How sure: high (probe and code).

**Fix.** In `left_here`'s `(false, _)` arms, before the manifest and the record, refuse a directory that holds any name other than `clone`, `clone.new` and the store's own leftovers, and refuse a log-store volume. The store's `stranger` and its legacy check could be shared for this. Add a test with `notes` that compares the directory before and after.

#### N7 (defect, low; diagnostics): "marks full, N held by pins" stands in for causes that are not pins

- `crates/skyzfs-agent/src/engine.rs:976-977`: `begin` returns `Error::Full(Some(held))` whenever the marks are full, whatever made `Record::room` refuse. The Display at `:487-491` then drops the base reason, which can be "8 publishes under way" or the bound on names given up.
- `crates/skyzfs-agent/src/engine/retain/tests.rs:2071-2085` shows this. Eight begins under way fill `UNDER_WAY_MAX`, and the ninth begin is refused with "marks full, 64 held by pins: … until a clone's delete lets its pin go", with 66 names published, far below `PUBLISHED_MAX` (1128). The test asserts that text. An operator told to delete a clone would be sent the wrong way: the publishes under way end by themselves.
- `crates/skyzfs-agent/src/program.rs:1913-1915`: the line on standard error is printed whenever the marks are full. That includes `held_by_pins() == 0`. Where names stopped as `other`, or retires refused `stopped` or `store` for a while, fill the marks, the line says "0 held by pins" and still ends "until a clone's delete lets its pin go", which is the wrong advice. In a new process's first rounds the advice may be right, but the count reads 0. (A plain backlog after `--keep` is lowered does not reach it: the first round retires eight, so the marks are not full at the round's end.)

How sure: high on both (code and the test).

**Fix.**

- Return `Full(Some(_))` only where the published bound is what refused, and keep `Full(None)` otherwise.
- On standard error, name the pins only when some are held. Otherwise say "marks full: N names being retired" with no clone advice.
- Change the test at `:2078` to fill the published bound rather than the bound on publishes under way.

### Suggestions

**S9. The kept sentence is appended after the newline.**

- `commands.rs:612` and `:672` append " {kept}" to an `Output` whose text already ends in "\n".
- The probe's output reads "…Nothing was done\n The clone volume pg-clone … is in object storage, and the same command takes it again". That is a second line that starts with a space, has no `skyzfsd:` prefix and no final newline.
- This was already so at 93eb0f4. bd6a087 sends every refusal of `left_here` and `finish_found` through it as well.
- Insert the sentence before the newline instead.

**S10. "Remove DIR to clone into it"** (`commands.rs:756-761`), for a volume with no record, is advice to delete a volume that may be a live `create` volume. Lead with "clone into another directory", and say that removing DIR loses that volume's data.

**S11. The module doc at `crates/skyzfs-agent/src/engine/retain.rs:107` is now stale.** It says "A round does at most `STEPS_MAX` steps (an ask of the daemon, or the destroys of one name)". A held name whose pin was let go is retired in `retire_held` with its destroys, outside `STEPS_MAX`. So a round now asks up to `STEPS_MAX + PINNED_STEPS` (16) retires, and can destroy more than eight names. The paragraph at `:122-137` says so. Make `:107` agree.

**S12. The clone's help says nothing about DIR's own cut-off** (`bins/skyzfsd/src/cli.rs:283-287`).

- It says "a clone cut off in object storage is made by the same command again".
- Since bd6a087, a clone cut off in DIR is too.
- DIR must be empty, or hold only what this command left. A record of another clone, or a volume with no record, is refused.
- One sentence would cover it.

**S13. Branches with no test.** These plants survive every test of `skyzfsd --features test-hooks` (table below):

| plant | what is untested |
|---|---|
| `m_ended_never` | `place_within` never records that its work ran to its end. Every refusal of the place (snapshot not published, another volume under the name) would then say "the pin … may be kept … the same command takes it up again". `not_cloned` is tested as a pure function; its wiring in `place_within` (`clone.rs:683-715`) is not. |
| `m_begun_never` | The same wiring, the other way: a limit that runs out during the place says nothing of the pin (S6 undone). |
| `m_found_no_policy` | A found volume of the right size but not `cache` is taken. Coding's R4 drops both checks at once and is caught, but the size alone carries the test. |
| `m_found_no_lock` | `finish_found` writes `remote` without the lock. This is hard to test; a comment is enough. |

Two more plants survive and change nothing that can be seen:

- `m_beside_no_new`: `BESIDE` without `clone.new`. In a run of one command, the record's write consumes `clone.new` before the store looks.
- `m_restart_keeps_held`: `forget` no longer prunes `pinned`. `retire_ref` already takes a name out of `pinned` before it asks, and `held_by_pins` counts only names in the record.

A minor point: the record re-read at `commands.rs:643-653` maps an I/O error to "another clone was made into DIR at the same time". A read error could say what it is.

### For the lead

**L5. "A pinned snapshot still counts toward `--keep`"** (the ruling on N1). The code reads it one way and the words allow another.

- In `mark_retiring`, `--keep` counts the names not marked. A pinned name past `--keep` is already marked, so it is kept on top of the `--keep` newest. With `--keep 60` and five clones of older snapshots, the pool holds 65 snapshots.
- A pinned snapshot among the `--keep` newest counts like any other.
- If the ruling meant that the five held ones should take places within the 60, the code does not do that.

I read the ruling as describing the code. Please confirm.

**Nothing new for M3.7 beyond L4.** A clone refused at the store in a foreign directory (N5) leaves no pin of its own: the pin is the clone's, which is in object storage and is taken up again by the same command.

### The three points asked

#### 1. N1's fix: held names asked last, in turn, with their own budget

What I read in `crates/skyzfs-agent/src/engine/retain.rs`:

- `retain_steps` (`:373-418`) defers a name known to be held to the end of the round.
- A name not yet known to be held is asked in its place. A `pinned` answer counts against `PINNED_STEPS` (8), not `STEPS_MAX`, and past `PINNED_STEPS` such answers in a round, no more unknown names are asked.
- `retire_held` (`:429-455`) asks the known-held names after the others: sorted by name, from the one after `pinned_last`, at most `PINNED_STEPS` less those already answered `pinned` in the round. It stops on `silent`, `refusing` or a halt.

**Probe** (scratch only, not pushed). A fake daemon answers `pinned` for the oldest names, with `--keep 1`. "Asks" are retire asks to the daemon.

| held (oldest) | others past `--keep` | others retired | max asks in a round | note |
|---|---|---|---|---|
| 7 | 4 | all 4 by round 1 | 11 | each held name asked 5 times in 5 rounds |
| 8 | 3 | all 3 by round 2 | 11 | round 1's eight `pinned` answers use its budget for names not yet known held |
| 16 | 8 | all 8 by round 3 | 16 | each held name asked 4 times in 8 rounds |
| 32, interleaved with the others | 16 | all 16 by round 5 | 12 | each held name asked 2 or 3 times in 10 rounds |
| 60 | 10 | all 10 by round 10 | 12 | – |
| 63, and one more name as the 64th mark | 1 | by round 8 | – | the process finds the held names, eight a round |
| the same, a new process at round 10 | 1 | by round 8 | – | `held_by_pins` falls to 8 in the new process and is back to 63 by round 18; 126 reports in all, one per held name per process |
| 64 | 4 | none: the marks are full and the four are never marked | 8 | `held_by_pins` rises by 8 a round, to 64 by round 8 |

The questions put, one by one:

- **Bounded rounds.** A round never asked more than `STEPS_MAX + PINNED_STEPS` (16) retires in any case.
- **Fairness.** The turn goes round the held names by name, so each is asked once in at most `RETIRING_MAX / PINNED_STEPS` (8) rounds. The two plants that break the turn (`c_n1c_no_turn`, `m_turn_not_advanced`) are caught.
- **The round's budget.** Unpinned names are no longer starved, up to the 64th mark.
- **At 64 marks.** With 64 held, nothing more is marked, which is L1 as ruled. The round line says `pinned=64 marks=full`, and standard error says so too.
- **Names given up.** They keep `STEPS_MAX` (`retain_given_up` shares `steps`), and `pinned` answers do not take from it.
- **A new process.** It does not know which names are held. It finds them again, eight a round, and the names behind unknown held ones wait up to eight rounds. That is as documented.
- **Log lines.** There is no line per held name per round. `say` reports each held name once per process: 126 reports across a restart for 63 held names. The round line carries `pinned=N`. That is the right amount.
- **The record's docs.** `record.rs` now says what happens at 64 places held by pins, and that publishes stop at `PUBLISHED_MAX` through `Record::room`. That is correct.

#### 2. L1's round line and `Error::Full(Option<usize>)`

- **The round line.** `pinned=<n>` is written only when `n > 0`, and `marks=full` only when the marks are full (`program.rs:1550-1590`). So a node with no clones has the line it had before.
- **Older readers.** Both rigs' `ROUND_LINE` (`agent_check.py:351`, `agent_fail_check.py:128`) take any trailing ` name=value` fields, and `agent-record.sh`'s awk splits on fields, so they read the new line unchanged.
- **`Error::Full`.**
  - It is not serialized and does not cross the control protocol.
  - Every caller matches `Full(_)`: the exit code (`program.rs:1221`), "a refusal changed nothing" (`:1505`) and the restart path (`:1854`). So `Some` changes only the text, and the exit status is unchanged.
  - The one defect is which text, N7.

#### 3. The `left_here` table, crash points, and the re-run rule

What each cut-off leaves, and what the same command does when run again:

| cut off at | object storage | DIR | the same command again |
|---|---|---|---|
| before or during the manifest | the clone, pinned | nothing, or no DIR | makes DIR (place `Found`) |
| after `mkdir` | the same | empty | `(false, None)`: made |
| while writing `clone.new` | the same | part of `clone.new` | `(false, None)`: the write truncates and renames it; made |
| after the rename, before the directory's sync | the same | `clone`, or not | `(false, Some(this))` or `(false, None)`: made |
| inside the store's make | the same | `clone` and the store's leftovers | `(false, Some(this))`: the store clears its leftovers; made |
| after the volume file (`--kill-at volume`) | the same | `clone`, the volume | `(true, Some(this))`: `finish_found` writes `remote` under the lock; "found" |
| after `remote` | the same | complete | `(true, Some(this))`, `remote` equal: done, nothing written |

- **Refused, with nothing written:**
  - a record that does not read;
  - another clone's record, with or without a volume;
  - a volume with no record, named by DIR and the `clone` path, with the "kept in object storage" sentence;
  - this clone's record beside a volume of another size or policy.
- **Pins.** The pin and its row land in one source transaction before anything local. None of the local cut-offs adds a pin or leaves one stray: each is taken up again by the same command. The retire's look at the pins is unchanged since the last look, with the window the lead accepted (L2).
- **New crash points.** They are all local and all appear in the table. None is in object storage.
- **Can a volume be taken that is not this clone's?**
  - A live or served clone: no. The place refuses a clone that was served or written before `left_here` runs. A finished clone's `remote` is equal, so nothing is written.
  - A `create` volume: no. It has no record and is refused.
  - Another clone's volume: yes, in the race of N6.
- **The re-run rule.** "The same command" means the same NAME, SOURCE, T and DIR. Another DIR builds the clone afresh and leaves the first DIR's record and volume behind. They do no harm, and the first DIR then refuses any other clone, by name. Another NAME into the same DIR is refused with "Run its own command again, or remove `clone`".
- **Kernel check.** The testing session's updated kill course was dispatched on `skyzfs-testing-m32` against this head ([run 47220345735](https://github.com/skyzfs/skyzfs/actions/runs/47220345735), cache volume on `ubuntu-26.04`). Killed at each of `pin`, `superblock`, `clone-base`, `commit`, `head`, `manifest`, `record` and `volume`, the same command ended 0 every time, with the clone's shape and its 12 files as the manifest has them. `record` and `volume` say "found", and `volume` says "the volume on this node found". The worst exit was 0, with no FAIL.

### Plants (21: 15 of mine, and 6 of coding's)

I applied each plant to the tree at 54fbdee, ran the tests named, restored the tree and checked the restore byte for byte.

| plant | what it breaks | result |
|---|---|---|
| `n2_version_be` | pin row version big-endian, both ways | caught: `a_pin_row_of_version_1_is_these_bytes` |
| `n2_version_2` | version 2, both ways | caught: the same |
| `n2_key_order` | key `skyzfs/pin/<holder>/<name>` | caught: the same |
| `n2_any_length` | decode takes the first 32 bytes of a longer row | caught: the same |
| `n3_keep_on_found_another` | a lost swap to another volume keeps the pin | caught: `a_clone_that_loses_the_head_swap_to_another_volume_releases_its_pin` |
| `n4_never_placed` | `placed` never set | caught: `a_failure_past_the_place_is_told_apart_from_one_before_it` |
| `s7` | `--kill-at manifest` without `--manifest-out` taken | caught: `clone_kill_at_takes_each_step_by_its_name` |
| `m_marks_gt` | marks full only past 64 | caught (2) |
| `m_turn_not_advanced` | the turn among held names never moves | caught: `names_held_by_clones_do_not_keep_the_others_from_being_retired` |
| `m_ended_never`, `m_begun_never`, `m_found_no_policy`, `m_found_no_lock` | see S13 | **survive** |
| `m_beside_no_new`, `m_restart_keeps_held` | no effect that can be seen (S13) | survive |

I also spot-checked six of coding's twenty plants (N1b, N1c, N1d, N4b, S6, L1c). Each is caught by the test coding names. N1d is also caught by `run_tells_the_names_held_by_pins_at_each_round`.

S8 is a wording change, and I checked it by reading `clone.rs:51-55`: it now says that a later run of the same command releases a pin.

### Merges

- **#210 into `zfs-topology` 7a5e757** (after #215 and #214): clean. #214 changes how node B and the cut watcher read the row `skyzfs/cut`. Node B reads named rows only and scans no prefix, so pin rows do not reach it. #215 is in the agent rig only.
- **#212 (bfce788) into 7a5e757**: clean.
- **#210 and #212 together**: the same three files as at the last look.
  - The `use` lines in `crates/skyzfs-upload/src/lib.rs` and `src/remote.rs`: take the union of both sides.
  - In `crates/skyzfs-upload/tests/cache.rs`, two hunks:
    1. Take #212's lines, with `up.local().store.cache_pending()`.
    2. Keep both sides' new tests.
  - The hand-made line then needs `cargo fmt` (rustfmt splits it).
  - With that, clippy `-D warnings` passes on `skyzfs-upload`, `skyzfs-local`, `skyzfsd`, `skyzfs-agent` and `skyzfs-control`, and on `skyzfsd --features test-hooks`. Their tests and `skyzfsd --features test-hooks` pass: 1339 passed, 0 failed.
  - `create_cache_given`'s new `beside` argument does not reach #212, which does not call it.

### Gates at 54fbdee

I ran `rustup update stable` first; the toolchain was rustc 1.100.1.

| gate | result |
|---|---|
| `cargo fmt --all -- --check` | pass |
| clippy `-D warnings`: workspace; `skyzfsd --features test-hooks`; `skyzfs-local --features test-hooks`; `skyzfs-ublk-sys --features control-test-program`; `skyzfs-agent-cli --features test-hooks`; `skyzfs-agent` alone | pass, all six |
| tests: workspace; `skyzfsd --features test-hooks`; `skyzfs-ublk-sys --features control-test-program`; `skyzfs-agent-cli --features test-hooks`; `skyzfs-agent` | 3070 passed, 0 failed, 27 ignored (the kernel tests), summed over the five runs |
| `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps`, plain and with `skyzfsd/test-hooks` | pass |

### CI at 54fbdee, job by job

The rigs built the pull request merged with 5c2a754, its base when it was pushed, so before #215 and #214.

| run | result |
|---|---|
| [ci](https://github.com/skyzfs/skyzfs/actions/runs/47219769182) | lint (fmt and the four clippy sets), test (2687 passed, 0 failed), unit-arm64 (2687 passed, 0 failed), shellcheck, chart-lint, s3-backends: success |
| [skyzfs-ci](https://github.com/skyzfs/skyzfs/actions/runs/47219759367) (push) | gate only, while the pull request is open |
| [coverage](https://github.com/skyzfs/skyzfs/actions/runs/47219769150), [e2e](https://github.com/skyzfs/skyzfs/actions/runs/47219769174), [k3s-smoke](https://github.com/skyzfs/skyzfs/actions/runs/47219769196) | success |
| [control rig](https://github.com/skyzfs/skyzfs/actions/runs/47219769289) | 3 images: 41 PASS each; the four controls fail as `EXPECTED` says |
| [daemon rig](https://github.com/skyzfs/skyzfs/actions/runs/47219769207) | The daemon on 24.04, 26.04 and 26.04-arm: 55 PASS each, 1 NA (`pin_c_kill_with_applied_unacknowledged`, the in-place store, in the expected table), 1 WAITING (a failure with a request held); the six controls fail and `ctl_delay_before_apply` is NA, as expected; the judge exits 0. The stand-in also ran on 24.04 and 26.04, because the merge with 5c2a754 touches `tests/kernel/`: 30 PASS each, with the stand-in's WAITING lines; judge exit 0 |
| [replay rig](https://github.com/skyzfs/skyzfs/actions/runs/47219769647) | Reference server (the merge with 5c2a754 touches `tests/kernel/`): whole pool, 493 of 493 flush boundaries; product layout, 150 of 150; 0 failed; every control as `EXPECTED` says. Through skyzfsd, pull-request budget: 26.04, 124 of 2275 prefixes (all 27 fsync marks, 0 failed); 24.04, 120 of 2155 (all 26 fsync marks, 0 failed); `stuck` and `withheld` caught as expected. As the summary says, this budget does not show design §9's criterion. Write into a hole, 24.04 and 26.04: 0 violations; on the zero-filled images, 0 blocks on the disk but not in the file; `withheld` caught |
| [agent rig](https://github.com/skyzfs/skyzfs/actions/runs/47219769197) | a1, a2, b, bd, d, f, fz, k, r and rt: worst exit 0 each, with no FAIL, ERROR or MISSED line, and every control caught. **bd passed this time**: `premise_one_group`, `premise_abandoned` and `pin_first_after` are ok. Its flake did not recur; its fix (#215) merged after these runs began |
| [cut rig through skyzfsd](https://github.com/skyzfs/skyzfs/actions/runs/47219769208) | 26.04 and 26.04-arm: success (160 PASS, 141 CAUGHT, 108 INFO). **26.04-upload: exit 2, the rig's own error, not a verdict.** apt found none of its packages in three tries, and `apt-get update` fetched nothing, so the runner had no apt source. `apt-fallback.sh` said "no fallback on this image": the image named no mirror list. The other 26.04 job had the same image version (20261129.15.1) and resolved its mirrors. I read this as a runner outage. That one job needs a rerun before the merge, or the lead's word that it is not needed |
| [publish rig](https://github.com/skyzfs/skyzfs/actions/runs/47219769327), [node B rig](https://github.com/skyzfs/skyzfs/actions/runs/47219769228), [cache rig](https://github.com/skyzfs/skyzfs/actions/runs/47219769283), [restore rig](https://github.com/skyzfs/skyzfs/actions/runs/47219769337) | worst exit 0 on every image; every control caught (cache rig: CAUGHT 5, INFO 8 on 26.04 and 26.04-arm; node B: PASS 2, INFO 8) |

---
_Generated by [Claude Code](https://claude.ai/code)_
