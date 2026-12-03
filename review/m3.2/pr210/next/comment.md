## Next look at #210 (M3.2: `skyzfsd clone`, pins) at 93eb0f4

Head 93eb0f4 (`skyzfs-coding-m3.2`), checked against the branch and the pull request. The first look was at 19edd84. Since then:

- 31b873b answers D1. The retire looks for pins, the pin records its commit, and the clone reads the ref again after the pin.
- afd076e adds `clone --kill-at`.
- 0d786bf merges `zfs-topology`.
- 93eb0f4 changes comments only in `bins/skyzfsd/src/clone.rs`, saying that a kept pin is released only by M3.7's delete.

I formed my view from the code before reading coding's answer, then checked each claim in the answer against the code and against a plant.

### Verdict

**Not ready to merge at 93eb0f4**, for one new defect, N1.

Blocks:

- **N1.** Eight snapshots held by clones stop the agent's retention. The record's docs say 64. With nothing to release a pin in this version, the publishes then stop too, about 18 hours later. The fix is small.

Does not block:

- **N2: should be fixed in this PR.** No test pins the pin row's bytes. Four format plants survive.
- **N3 and N4, low.** Two branches have no test: the release after a lost head swap to another volume, and S2's placed/refused mapping.
- **S6 to S8** are suggestions.

Settled from the first look, each checked with a plant that the tests catch:

- D1: the lead's ruling (a) without the guard key, as built.
- D2, D3, S1, S3 and S4.
- S5: recorded for M3.7 in `clone.rs`.
- S2: done, but its mapping has no test (N4).

The keep-the-pin reading (asked point 2) agrees with the code, and its comment agrees with it too, with one wording point (S8). No kept pin loses data. What a kept pin blocks is in point 2 below; L1 to L4 are for the lead.

Local gates pass, and the merge `0d786bf` only brings in `zfs-topology`. #210 merges cleanly into today's `zfs-topology` (a057245). #210 and #212 together need one hand-made line in a test (below). All 14 CI runs at the head have ended, and every job is green except agent rig `bd`, which ended exit 2 on its own premises.

### Findings, most severe first

#### N1 (defect, medium; blocks): eight pinned names take every retire step of a round

`crates/skyzfs-agent/src/engine/retain.rs:322-330` (the loop in `retain_steps`), `:394-405` (the refused arm) and `crates/skyzfs-agent/src/record.rs:108-114` (the docs of `RETIRING_MAX`).

**What happens:**

1. `mark_retiring` marks the oldest names past `--keep`, up to `RETIRING_MAX` = 64.
2. `retain_steps` walks the marked names in publish order, oldest first. Each `Retire::Ref` it asks costs one of `STEPS_MAX` = 8 steps (`_ if steps >= STEPS_MAX => {}`).
3. A name refused `pinned` stays marked and is asked again next round, which is the lead's ruling. It is older than everything marked after it, so it is asked first again.
4. Once eight marked names are held by clones, every round's eight steps go to them, and each step is refused.
5. The names behind them are never asked. `retain_given_up` shares the same count (`:632`), so given-up names that still have something to destroy wait as well.
6. The marks fill up to 64 and stop, and `published` grows until `Record::room` refuses every begin at `PUBLISHED_MAX` = 1128.
   - With `--keep 60` and a publish a minute, that is about 18 hours after the eighth pinned name passed `--keep`.
   - Nothing in this version releases a pin, so the node does not recover by itself.

**Probe (scratch only, not pushed).** I used a fake daemon that answers `refused pinned` for chosen names, with 12 names published, `--keep 1` and five rounds of `retain()`:

| names pinned (the oldest) | other names past `--keep` | retired in 5 rounds | retire asks |
|---|---|---|---|
| 7 | 4 | 4 | 39 |
| 8 | 3 | 0 | 40 (8 a round, all refused `pinned`) |

**The docs disagree with the code.** `record.rs:108-114` says "64 snapshots held by clones stop further retires". The code stops at 8. Eight clones of eight different snapshots, each made within the hour before the snapshot passes `--keep`, reach this.

How sure: high on the behaviour (probe and code). Medium on how soon a real node meets it.

**Fix options:**

- Do not count a `pinned` refusal against `STEPS_MAX`. It destroys nothing and costs one look at the refs. Bound the pinned names asked in a round on their own, as `STUCK_STEPS` bounds the stuck ones, and take them in turn.
- Or ask the pinned names after the other marked names.

Either way, correct the number in `record.rs`, and add a test in which `STEPS_MAX` pinned names do not keep a later name from being retired. What should happen at the bound itself is L1.

#### N2 (should fix in this PR; does not block): no test pins the pin row's bytes

`crates/skyzfs-upload/src/publish.rs:165-200`.

Each of these four plants changes what lands in object storage, and each survives every test of `skyzfs-upload` and `skyzfsd`:

- the version written and read big-endian;
- version 2 written and read;
- the key changed to `skyzfs/pin/<holder>/<name>`;
- `decode_pin_row` taking the first 32 bytes of a longer row.

CONTRIBUTING says formats are versioned, and that changing serialized bytes needs a version bump and a cross-version decode test. That rule can only hold if a test fixes version 1's bytes. One test is enough:

- `encode_pin_row(&c)` equals `[0x01, 0x00]` followed by `c`, as literal bytes.
- `pin_row_key("t", "clone:x")` equals `"skyzfs/pin/t/clone:x"`.
- `decode_pin_row` returns `None` for 33 and 35 bytes, for version 2 and for version 0.

How sure: high. The layout itself is sound (point 1).

#### N3 (low): the release after a lost swap to another volume has no test

`bins/skyzfsd/src/clone.rs:324`, `Err(NotFound::Another(why)) => Err(another(why).await)`.

- The plant `Err(why)` keeps the pin, and it survives.
- `a_clone_that_loses_the_head_swap_takes_the_others` covers three cases where the other command's head may be this clone (twin, served, written).
- It has no case where that head is another volume's: another size, not a clone, or a clone of another snapshot.

This is D2's rule on the Conflict path, and the code is right as I read it. One more case in that test would pin it. How sure: high that it is untested.

#### N4 (low): S2's placed/refused mapping has no test

`bins/skyzfsd/src/clone.rs:716` (`placed.store(true, …)`) and `bins/skyzfsd/src/commands.rs:567`.

- The plant `let _ = placed;` reports every failure as a refusal before the place, which drops the "kept" sentence.
- It survives.
- A test in which the label read fails after the head would pin it.

How sure: high.

### Suggestions

**S6. A timeout inside the place says "Nothing was made in DIR" and does not mention the pin.**

- When `within`'s limit (`bins/skyzfsd/src/upload.rs:356`) runs out during `place`, after the pin and before `placed` is set, the error reaches `commands.rs:567` as `NotCloned::Refused`.
- The output then reads "object storage did not answer within 30 s. Nothing was made in DIR".
- That is true of DIR. But the pin, and perhaps the superblock and the clone base, are in object storage.
- The failed re-read says that the pin is kept, and the failures after the place say that the same command takes the clone up again. This one could say both: "the pin clone:NAME may be kept; the same command takes it up again".

Wording only.

**S7. `--kill-at manifest` without `--manifest-out` never kills.**

- `commands.rs:585-593` reaches `Step::Manifest` only inside `if let Some(path) = &cloning.manifest_out`.
- A course that names `manifest` without `--manifest-out` runs the clone to the end. It reads like a pass of a kill point that was never reached.
- Refuse that pair when the command line is parsed, or say it in the usage (`cli.rs:168`). This is test hooks only.

**S8. `clone.rs:51-53` says "nothing else in this version takes a pin away". A re-run does.**

- The holder is per name, not per run. So a later `clone NAME` from the same snapshot that is refused past its pin releases `clone:<name>`, including a stray pin left by an earlier run. That happens when the ref moved where the clone was to be made, or when the name turns out to be another volume's.
- This is harmless: in each of those cases no clone of that commit is under the name.
- It is also how a stray from a failed re-read gets cleaned up (point 2).
- The sentence could read: "released by a later run of the same command that is refused past its pin, or by M3.7's delete".

### For the lead

- **L1. What should happen at the bound once N1 is fixed?**
  - With 64 snapshots past `--keep` held by clones, retention marks nothing more, as the ruling intends.
  - About 18 hours later `room()` refuses every publish, until M3.7 lets the pins go.
  - If the publishes should go on, the pinned names could leave `RETIRING_MAX` and count only against `PUBLISHED_MAX`, with their own bound.
  - This is a decision, not a defect.
- **L2. The accepted window, for M4.**
  - A pin and its re-read can both fall inside a retire's look and its transaction. The retire then lands while a clone of that commit is made.
  - Nothing is lost until M4's collection.
  - M4's collection should therefore treat the clone's `clone_base` object as the durable reference to the source commit, not the pins alone. That is worth a line in the notes for M4.
- **L3. Version skew.**
  - A source daemon from before this pull request does not read pins, and retires a pinned snapshot.
  - Nothing enforces the order of upgrade: the pin is in object storage, not in the control protocol.
  - M3 is not deployed, so a line in the notes is enough.
- **L4. A stray pin with nothing under the name.**
  - A failed re-read after the pin, where the clone was to be made, keeps the pin with no volume under the name. The same holds for a kill or a timeout between the pin and the first superblock.
  - A re-run of the same command resolves it. If the snapshot is unchanged the clone is made, and the pin becomes its own; if the snapshot moved, the pin is released.
  - If nobody runs it again, only M3.7 can release it. So M3.7's delete should accept a name with nothing under it but pins, together with S5's "every `clone:<name>` pin".

### The three points asked

#### 1. The pin row and the retire's look before each try

**Layout.**

- The key is `skyzfs/pin/<name>/<holder>`, among the meta rows of the source volume's refs object.
- Version 1 is 34 bytes: a `u16` little-endian version, then the 32-byte commit.
- A published name holds no `/`, so `skyzfs/pin/<name>/` is the prefix of that name's rows alone.

**Who writes and who reads.**

- The only writer is `clone::pin`. It writes the row in the same transaction as the `Pin` and the compare of the snapshot's row: `[MetaCas row, Pin, MetaPut pin row]`. So a pin from this code never lands without its row.
- The release is `[Unpin, MetaDelete pin row]`, also one transaction.
- The only reader is `EngineRemote::pinned_for` (`remote.rs:256-273`).

**Versioning.**

- A row that is missing or does not decode (another version or another length) holds (`is_none_or`).
- That is the safe direction: a later version's row holds for this daemon, and a misread never lets a retire through.
- The one gap is N2.

**The retire** (`remote.rs:413-450`):

- It reads the ref once. Then, for each of `RETIRE_TRIES` tries:
  - no ref gives `Gone`;
  - another commit gives `Other`;
  - a pin that holds gives `Pinned(holders)`;
  - otherwise one transaction runs: `CasRef` from the value to none, then `MetaDelete` of the snapshot's row.
- **Etag races.** `transact` retries etag races itself on fresh state, up to 16 times. The `CasRef` is checked again each time, but "no pin" is not part of the transaction. So a pin that lands during those retries is inside the window the lead accepted, and nothing new.
- **Lost CAS.** `Conflict { actual }` becomes the next try's value. The commit is compared again and the pins are looked at again. `the_pins_are_looked_at_before_each_try` covers this, and documents the window.
- **Idempotence.** A retire that landed with its reply lost reads `Gone` when asked again. A `pinned` refusal changes nothing.
- **Crash points.** There is one transaction, so a crash leaves either nothing or the whole retire.
- **Cost.** Each try loads the refs object k + 2 times for k pins: the pins, each row, then the transaction. That is fine for the few pins expected.
- **Plants.** No look, every pin holding whatever its row says, and a pin with no row not holding: the tests catch all three.

#### 2. Keeping the pin: code, comment, and what a kept pin can block

**Code against comment.** In `clone.rs:459-511`:

- A failed re-read keeps the pin and says "Nothing was made; the pin clone:NAME is kept".
- When the ref moved and the clone was to be made, `unpin_refused` releases the pin, and says so if the release itself fails.
- When the ref moved and a clone was found under the name, the pin is kept, because that clone may hold it.

The module docs (`:35-55`) and the function's docs say the same. Four plants flip each of these choices, and the tests catch all four. The comment agrees with the code, apart from S8.

**Can a kept pin leak?** It can, in the sense of a pin with no clone of its commit under the name:

- a failed re-read where the clone was to be made;
- a kill, crash or timeout between the pin and the head;
- a release that fails.

None of these loses data. Each such pin is resolved by a re-run of the same command, or else waits for M3.7 (L4).

A pin kept after the ref moved records the old commit. It holds a retire at that commit only, and that retire can no longer happen, so in practice it blocks nothing.

**What a kept pin blocks:**

- the retire of that one snapshot at that commit, as intended;
- one retire step of each agent round, plus one `NotRetired` line a round per held name; with N1, eight such names block retention altogether.

It does not block publishes of other names, or a clone of the same snapshot under another name.

#### 3. The control code `pinned` under version 4

It is consistent with the protocol's own rule:

- Version 4 is already the version on `zfs-topology`. Its "what a reader tolerates" says a refusal code added from version 4 on reads as `Unrecognized`. Version 3 peers are refused at the greeting.
- An agent of version 4 without `pinned` reads it as `Unrecognized`. That takes the same arm of `retire_ref` (the name told and kept marked) and the same arms in `plan.rs`, so it behaves the same.
- The daemon maps `Retired::Pinned` to `Code::Pinned` with the holders in the text (`control.rs:140`). `count_retire` counts no retire for it.
- The word is pinned at both ends: the plant that spells it `pin` fails three tests.
- The agent's arm is pinned too: a plant that treats `pinned` like `stopped`, ending the round's retires, fails `a_retire_refused_stopped_ends_the_round_s_retires`.
- No exit code maps it, and none needs to.

### `--kill-at` (afd076e), the tip merge, and #212

**`--kill-at`.**

- `StepStore` kills right after a put of the clone's superblock, its clone base or its first commit lands.
- `StepRefs` kills right after a committed transaction that carries the clone's `Pin`, or the swap of its `head`.
- `reached` covers the manifest, the volume and the record in the directory.
- The hook exists only with `test-hooks` on Linux; elsewhere `--kill-at` is refused.
- A step that does not land is not killed, as documented. `every_kill_step_in_object_storage_is_reached_once_as_it_lands` covers the object-storage steps.
- Sound, apart from S7.

**The tip merge `0d786bf`.** It is mechanical: no hand-resolved hunk. It brings #208 and the notes. #210 also merges cleanly into today's tip a057245, which adds #213's rig change under `tests/kernel/`.

**#210 with #212 (bfce788).** They conflict in three files:

- In `crates/skyzfs-upload/src/lib.rs` and `src/remote.rs`, the conflicts are adjacent `use` lines. The union of both sides resolves them.
- In `crates/skyzfs-upload/tests/cache.rs`, the conflict is in one hunk of `a_cut_found_named_on_a_head_whose_parent_is_not_the_base_does_not_advance_it`. Both pull requests change that test: #210's 19edd84 wraps the store in `Racing`, and #212 reads the pending cut's token.
- Taking #212's lines there does not compile, because `up.local()` is the wrapper. The line is `up.local().store.cache_pending()`.

With that one line, the merge passes:

- `cargo fmt --check`;
- clippy `-D warnings` on `skyzfs-upload`, `skyzfs-local`, `skyzfsd`, `skyzfs-control` and `skyzfs-agent`, and on `skyzfsd --features test-hooks`;
- the tests of `skyzfs-upload`, `skyzfs-local`, `skyzfsd --features test-hooks`, `skyzfs-control` and `skyzfs-agent`: 1328 passed, 0 failed.

The two also fit together in meaning:

- The clone's `create_cache_given` goes through the same `make` as `create_cache`.
- #212 draws its token when a cut is recorded as pending, not when the volume is created. So a clone's first cut carries a token like any other.
- `a_clones_first_cut_goes_up_as_a_delta_onto_its_first_commit` passes on the merge.

Whichever of the two merges second needs that line.

### Plants (25, and one probe)

I applied each plant to the tree at 93eb0f4, ran the tests named, and restored the tree.

| plant | what it breaks | result |
|---|---|---|
| `d1_retire_no_pins` | retire looks at no pins | caught (4 tests, upload and skyzfsd) |
| `d1_any_pin_holds` | every pin holds, whatever its row says | caught |
| `d1_norow_free` | a pin with no row, or an unreadable row, does not hold | caught |
| `d1_no_reread` | no read of the ref after the pin | caught (2) |
| `d1_keep_when_made` | the pin is kept after the ref moved, where the clone was to be made | caught |
| `d1_release_when_found` | the pin is released after the ref moved, where a clone was found | caught |
| `d1_failed_read_releases` | a failed re-read releases the pin | caught |
| `d1_no_pin_row` | the pin writes no row | caught (3) |
| `d1_release_keeps_row` | the release leaves the row | caught (2) |
| `d2_no_vacant` | no look at the name before the pin | caught |
| `d2_keep_on_volume_exists` | `VolumeExists` after the pin keeps the pin | caught |
| `d2_keep_on_found_another` | another volume's head after a lost swap keeps the pin | **survives** (N3) |
| `d3_create_takes_begun` | `create` takes a name where a clone was begun | caught |
| `s1_no_mib` | no MiB check before the pin | caught |
| `s2_never_placed` | every failure reported as before the place | **survives** (N4) |
| `s3_conflict_refused` | the Conflict branch refuses | caught |
| `s3_conflict_no_lease` | the Conflict branch skips the lease check | caught |
| `s3_found_no_size` | `found()` does not compare the size | caught |
| `s4_engine_overwrite_equal` | the engine rewrites an equal superblock and clone base | caught, 3 runs of 3 (it was 1 of 11 at 19edd84) |
| `control_pinned_word` | `pinned` spelt `pin` | caught (3) |
| `agent_pinned_stops_round` | `pinned` ends the round's retires, like `stopped` | caught |
| `fmt_version_be` | version big-endian, both ways | **survives** (N2) |
| `fmt_version_2` | version 2, both ways | **survives** (N2) |
| `fmt_key_order` | key `<holder>/<name>` | **survives** (N2) |
| `fmt_any_length` | decode takes the first 32 bytes of any longer row | **survives** (N2) |
| probe | `STEPS_MAX` pinned names and five rounds | nothing else retired (N1) |

### Gates at 93eb0f4

I ran `rustup update stable` first; the toolchain was rustc 1.100.1 (2026-11-25).

| gate | result |
|---|---|
| `cargo fmt --all -- --check` | pass |
| clippy `-D warnings`: workspace; `skyzfsd --features test-hooks`; `skyzfs-local --features test-hooks`; `skyzfs-ublk-sys --features control-test-program`; `skyzfs-agent-cli --features test-hooks` | pass, all five |
| tests: workspace; `skyzfsd --features test-hooks`; `skyzfs-ublk-sys --features control-test-program`; `skyzfs-agent-cli --features test-hooks` | 2664 passed, 0 failed, 27 ignored (the kernel tests) |
| `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps`, plain and with `skyzfsd/test-hooks` | pass |

### CI at 93eb0f4: the verdict lines, job by job

| run | result |
|---|---|
| [ci](https://github.com/skyzfs/skyzfs/actions/runs/47198287263) | lint, test, unit-arm64, shellcheck, chart-lint, s3-backends: success |
| [skyzfs-ci](https://github.com/skyzfs/skyzfs/actions/runs/47198276414) (push) | gate only; the rest is skipped while the pull request is open |
| [coverage](https://github.com/skyzfs/skyzfs/actions/runs/47198287368), [e2e](https://github.com/skyzfs/skyzfs/actions/runs/47198289700), [k3s-smoke](https://github.com/skyzfs/skyzfs/actions/runs/47198287291) | success |
| [control rig](https://github.com/skyzfs/skyzfs/actions/runs/47198287344) | 3 images: 41 pins PASS each; the four controls fail as `EXPECTED` says |
| [daemon rig](https://github.com/skyzfs/skyzfs/actions/runs/47198287296) | daemon on 24.04, 26.04 and 26.04-arm: 54 PASS, 1 NA (`pin_c_kill_with_applied_unacknowledged`, in-place store, in the expected table), 1 WAITING (a request held); the controls are as expected. Stand-in on 24.04 and 26.04: success (30 PASS each, and the stand-in's WAITING lines) |
| [replay rig](https://github.com/skyzfs/skyzfs/actions/runs/47198287374) | reference: whole pool, 487 of 487 flush boundaries; product layout, 130 of 130; 0 failed; controls as `EXPECTED`. Through skyzfsd, pull-request budget: 24.04, 121 of 2108 prefixes (all 27 fsync marks, 0 failed); 26.04, 120 of 2094 (0 failed); `stuck` and `withheld` caught as expected. As the summary says, this budget does not show design §9's criterion. Write into a hole, 24.04 and 26.04: 0 violations, `withheld` caught |
| [agent rig](https://github.com/skyzfs/skyzfs/actions/runs/47198287575) | worst exit 0 for k and rt (52 ok each), d (17), f and fz (14), a1 and a2 (7), b (6), r (2). **bd: worst exit 2, the rig's own error, not a verdict.** `premise_one_group` (A went in more than one group) and `premise_abandoned` (no cut abandoned before the thaw) are ERROR, so `pin_first_after` has no premise. This is bd's known flake, being fixed on the testing branch |
| [cut through skyzfsd](https://github.com/skyzfs/skyzfs/actions/runs/47198287247), [publish rig](https://github.com/skyzfs/skyzfs/actions/runs/47198287319), [node B rig](https://github.com/skyzfs/skyzfs/actions/runs/47198287330), [cache rig](https://github.com/skyzfs/skyzfs/actions/runs/47198287375), [restore rig](https://github.com/skyzfs/skyzfs/actions/runs/47198287455) | worst exit 0 on every image; every control caught; the publish rig's 100 pins all ok |

---
_Generated by [Claude Code](https://claude.ai/code)_
