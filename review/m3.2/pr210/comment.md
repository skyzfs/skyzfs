## Review of #210 (M3.2: `skyzfsd clone`) at 19edd84

Head 19edd84 (`skyzfs-coding-m3.2`). The base is `zfs-topology` at 9a53614, which is #208's merge. The merge-base is 240de57, #207's merge. #208 changes only `bins/skyzfs-blkcheck/src/device.rs`, so nothing reviewed here depends on it. I formed my view from the code, design §5 and the M3 notes before I read the description, then checked the description's claims against what I had found.

### Verdict

**Not ready to merge at 19edd84.**

What blocks:

- **D1 needs the lead's decision before merge.** I propose it blocks unless the lead places the retire check in a named later package and the description says so.
- **D2 blocks.** It is a defect against the PR's own stated contract, it leaves a pin that nothing will release, and the fix is small.

What does not block:

- **D3 is low.** It can be fixed here or recorded as open.
- **S1 to S5** are suggestions.

What is sound: the order inside `place`, the pin's compare-and-swap, the base B4 and the labels. 38370ee is a correction and not a weakening. #207's L1, L2 and L4 are done.

The local gates pass. CI is green on all 13 runs at the head, and I read each job's verdict lines (table at the end). The description still says "CI: linked here when the runs on this head end".

### Findings, most severe first

#### D1 (needs the lead; proposed blocking): the first pin makes #175's D2 condition due, and nothing checks it

**The ruling.** The lead's decision on #175's D2 (impl notes, M2.7b-1): "`retire` ignores pins (nothing pins a ref today); M3/M4's retention must check pins before it retires." `Remote::retire`'s docs, unchanged here, say: "a clone or a browse that will (M3, M4) needs a check here first".

**What changes with this PR.** `skyzfsd clone` pins `snap/T` with holder `clone:<name>`. The agent's retention (M2.7: a snapshot a minute, `--keep`) retires every snapshot it no longer keeps through `Remote::retire`. Neither reads pins. The PR does not change that, the description does not mention it, and neither the M3 notes nor the design name a package for it.

**A probe (scratch only).** I made retire's own transaction (`CasRef` to none, then `MetaDelete` of the row) on the world of `clone::tests`, after a clone of `t`:

- The retire of the pinned `snap/t` lands (`Committed`).
- The pin `clone:pg-clone` stays, on a ref name that no longer exists.
- The same `skyzfsd clone` command is then refused: "the snapshot t of pg-data is not published: there is no ref". `place` looks the snapshot up before it looks at the name.
  - So once the agent has retired the snapshot, a clone cut off after its head and before its local volume cannot be finished.
  - The sentence `clone_with` adds to every later failure ("The clone ... is in object storage, and the same command takes it again") is then false.
- A later publish of the same name at another commit inherits the pin. Pins are keyed by ref name, not by commit: `snap/t` then names another commit and still carries `clone:pg-clone`.

**What is lost today:** nothing. A retire leaves the blocks and the manifests for M4's collection, and there is no collection yet.

**Why it matters anyway:**

- The pin is meant as the guard that keeps a clone's blocks, but nothing enforces it.
- The re-run rule breaks under the agent's ordinary retention.
- A pin can come to sit on a snapshot other than the one the clone reads.

**For the lead to choose:**

- **(a) In this PR:** `Remote::retire` reads the pins of `snap/T` and refuses where any is held. The agent would list such a snapshot as stuck, as M2.7 lists others.
  - A pin that lands between that read and the retire's transaction still gets through. There is no op that compares pins inside a transaction.
  - Closing that window needs something both transactions touch. For example, the pin's transaction could also write a meta key that the retire compares.
- **(b) Record it as open for a named package** (M3.7 with delete, or M4 with collection), in the notes and the description. The "kept" sentence should then stop promising a re-run when the snapshot may have been retired.

#### D2 (defect, low to medium; blocks): a clone refused after its pin leaves the pin

Where the name has no head, `place` pins first and then calls `Engine::clone_volume_new`. The engine refuses with `VolumeExists` where the name's superblock or clone base belongs to another volume. That happens for:

- a name that holds a clone of another snapshot, another source or another size, cut off before its head;
- a create of another size cut off before its head.

`place` returns the refusal and leaves the pin. The Conflict branch leaves it too when `found()` refuses, which is D3's race with create.

**A probe (scratch only):**

1. Under the name `cut-u`, make a clone of `u` cut off before its head: `clone_volume_new` with throwaway refs, as `a_clone_cut_off_part_way_is_made_by_the_same_command` does.
2. Run `clone cut-u` of `t`. It is refused: "... base names base volume ... at another commit, or another volume. The name is another volume's".
3. `pins(snap/t)` is then `["clone:cut-u"]`.

**This contradicts the PR's own text:**

- Module docs, step 3: "one that is another volume's is refused before anything is pinned".
- Module docs, further on: "anything else under the name is another volume's, and is refused with nothing written".
- The description's test list: "refused with nothing written and no pin left".

`a_clone_refuses_a_name_that_is_another_volumes` checks the pin only for names that have a head (`created`, `of-u`). The cut-off case is not in it.

**Consequence:**

- The snapshot carries a pin `clone:<name>` for a clone that does not read it.
- M3.7's delete will release the pin of the snapshot the clone's record names, not this one.
- Once retention honours pins (D1), the snapshot is kept forever.

**Fix, either or both:**

- On the no-head path, before the pin, read the name's superblock and clone base if they exist. Refuse where they belong to another clone, as `found()` does. The engine's conditional writes stay the guard against a race.
- After a refusal that follows the pin, release it with `Unpin` in a transaction. This is safe because a refusal there means the name is not a clone of this snapshot, so the pin is only this attempt's.

Either way, add the cut-off case of another snapshot to the test, with the pins checked.

#### D3 (defect, low): `create` takes a name where a clone was cut off before its head, and then neither command takes the name again

**The cause.** On a name with no head, `upload::place` (create's) reserves the superblock. Where one of its size and shards is already there, it goes on to `Engine::create_volume` without looking for a clone base. A clone cut off before its head leaves exactly that: a superblock of the source's size in skyzfsd's shards, and a clone base.

**A probe (scratch only):**

1. Make the objects of a clone of `t` under the name `raced`, with throwaway refs.
2. `create raced` of the same size: `Ok(Made)`.
3. `create raced` again: refused, "is a clone of another volume".
4. `clone raced --snapshot t`: refused, "holds data: its head is not the first commit a clone makes".

**The result.** The name is now a plain volume with a stray clone base. A create cut off after this point, before its local volume, cannot be taken again by its own command.

**Why it is new here.** Before this PR nothing wrote a clone base under a skyzfsd name without a head. Now a cut-off clone does. The live race (a create and a clone of one name at once) ends the same way when create's head lands after the clone's clone base, and the clone's pin is left too (D2).

**Fix.** In create's `place`, refuse where a clone base is there before `create_volume`, with a message such as "a clone was begun under the name", and add a test.

It is low because it needs an operator to reuse a name.

### Suggestions

**S1. Refuse a size that is not a whole MiB before the pin.** `clone_with` refuses such a source size after `place`, when the clone is already made and pinned in the bucket. `place` reads the size before it pins, so refusing there leaves nothing behind. The description lists this as a conservative reading. No skyzfsd-made source has such a size, but as written the refusal costs a pin and a clone that no node can serve.

**S2. A failure after the head that comes back from `place_within` says only "Nothing was made in DIR".** `place_within` runs `place` and then `labels` within one limit of 30 s. A failed read of a label, or the limit running out after the head's swap, reaches `clone_with` as a refusal of the place: "not cloned: REMOTE: reading the pool's label ...: ... Nothing was made in DIR". That is true of DIR, but the clone is in object storage and pinned. Every later failure says so ("The clone ... is in object storage, and the same command takes it again"); this one does not. Return the labels' error marked as after the place, so that `clone_with` adds the same sentence. It is wording only.

**S3. The Conflict branch and `found()`'s size compare are not run by any test.** Three plants survive: the branch refusing outright, the branch without its lease check, and `found()` without its size compare (table below).

- The branch is what two clones of one name at once rely on.
- A test can reach it without hooks: wrap the refs store so that the first read of the clone's head answers none. `place` then goes to the engine, whose swap from none conflicts with the head already there, and the branch takes the head with `Placed::Found`. The same wrapper with a lease row set exercises its lease check.
- For the size compare: a clone base that names the snapshot under a superblock of another size.

**S4. The engine test's "taken as it was" holds only across milliseconds.** After 38370ee the test asserts that a re-run leaves the superblock and the clone base byte for byte. Both are written with `created_at_ms: now_ms()`, and the two runs of the test usually fall in the same millisecond. A plant that rewrites both where they are equal (but for their time) was caught in 1 of 11 runs.

This is not a weakening: the assertion it replaced never looked at those objects. To make it bite every time, put the cut-off clone's superblock and clone base with an old `created_at_ms` (decode, set 1, encode, put under the name), then assert that they are unchanged.

**S5. A pin taken before a cut-off, followed by a clone of the name from another snapshot, stays on the first snapshot.** This is the crash form of D2 (the table under point 1). It is inherent to pinning before making. M3.7's delete should therefore release every `clone:<name>` pin it finds on the source, not only the one on the snapshot in the record. Worth a line in the notes for M3.7.

### The four points asked

#### 1. `clone::place`'s order and its re-run rule

**The order.** `place` goes:

1. The lease row (`unserved`).
2. The lookup of `snap/T`: its ref and its row.
3. The manifest, against the row's length and BLAKE3 hash.
4. The refusal of an empty manifest, unless `--without-manifest` is given.
5. The source's superblock, for the size.
6. The clone's head.
   - **With a head:** `found()`, then the pin. The result is `Found` with the head.
   - **Without a head:** the pin, then `clone_volume_new`.

`clone_volume_new` writes, in order:

1. The superblock where none is, comparing vol id, size, format and shards otherwise.
2. The clone base where none is, comparing base volume and commit otherwise.
3. The first commit, unconditionally.
4. The head, by a compare-and-swap from none.

Then come `labels` (at the first commit, by hash) and the local volume. Every cut point, with what the bucket holds, what the same command does next, and what a clone of the same name from another snapshot does:

| Cut after | In the bucket | The same command again | Another snapshot under the name |
|---|---|---|---|
| lookup, manifest, source's superblock | nothing | as new | as new |
| the pin | the pin | pins again (a set insert: one pin), then makes | made as a clone of the other snapshot; the first pin stays (S5) |
| the superblock | pin, superblock | the engine finds its own superblock equal and goes on | the superblock is equal (same source and size), the clone base is written: made as the other's; the first pin stays (S5) |
| the clone base | pin, superblock, clone base | equal; goes on | `VolumeExists`, refused **with its pin left (D2)** |
| the first commit | the same, and a commit that no ref names | a new first commit (another `created_at_ms`), head swapped; the earlier commit is a stray object | as above (D2) |
| the head | the clone | `Found`: `found()` checks size, clone base and `as_cloned(head)`, then pins again; the labels are read | `found()` refuses before the pin: nothing written (tested) |
| the labels, or the 30 s limit | the clone | `Found` | as above |
| the manifest file | the clone, perhaps `PATH.new` | `Found`; `.new` truncated and written again | |
| inside `create_cache_given`, before the volume file | the clone; create's leftovers in DIR | `Found`; the leftovers removed, the volume made | |
| the volume file, before `clone` or `remote` | DIR holds a volume, with no `remote` | refused (`Exists`); the operator removes DIR and runs it again. Same as `create`; where it was an error and not a crash, the message says to remove DIR | |

**What the plants show about the order.**

- The pin comes after `found()` on the head path; a plant that swaps them is caught.
- The lease check comes first; dropping it is caught.
- `found()` is the re-run rule; without it, or with `as_cloned` always true, the plants are caught.

**Races.**

- **Two clones of one name and one snapshot.** Both pin; the holder is the same, so there is one pin. Both pass the conditional writes, each finding the other's equal. Each writes its own first commit, and one wins the head. The loser's Conflict branch checks the lease row, reads the head, and `found()` takes it as `Found` with the winner's head. Correct, but untested (S3).
- **Two clones of one name and two snapshots.** Whichever writes the clone base first wins. The other gets `VolumeExists` and leaves its pin (D2).
- **A name held by a non-clone:**
  - With a head: `found()` says "is not a clone" before the pin (tested).
  - Without a head, a create cut off at the same size: the clone is made over it, since create's superblock is equal but for its time. Create's re-run then refuses "a clone of another volume". That is acceptable: the name is now a clone.
  - Without a head, at another size: `VolumeExists`, pin left (D2).
- **A name held by a clone of another snapshot:** refused before the pin with a head (tested), after it without one (D2).
- **A partly made clone:** the table above.
- **A create and a clone of one name at once:** D3.

**A small window, not a finding.** On the head path, a lease taken between the lease check and `found()` would let a served clone through as `Found` while it has no commit of its own yet. Its first serve then fails to take the lease. Nothing is harmed.

#### 2. The pin's transaction

**It is a real compare-and-swap.** `ObjectRefStore::transact` reads the volume's refs object and checks every compare (`MetaCas`) against what it read. It then applies the ops and writes the object back with a conditional put on the etag it read. A concurrent write fails the put, and the transaction runs again on a fresh read. So the row's compare and the `Pin` land together or not at all.

**The compare is on the stored bytes.** `SnapRow` is a fixed 118 bytes, and decode then encode is the identity. So `row.encode()` is exactly what `look` read, and the compare is not of a re-encoding that could differ.

**The row changed between lookup and pin:**

- **A publish again:** a new `SnapId`, so the row differs. The result is `Conflict`: refused, nothing pinned. Tested; the plant without the compare is caught by `a_snapshot_published_again_since_it_was_read_is_not_pinned`.
- **A retire:** the row is deleted. The compare against `Some` fails, and the clone is refused.

**ABA:** the row deleted and written again with the same bytes needs the same `SnapId`, which only the very same publish has. A pin then sits on the same snapshot, so it is harmless.

**What it does not compare is the ref itself.** That is the right tool: there is no op that compares a ref without moving it, since a `CasRef` to the same commit bumps its generation. Every SkyZFS path moves the ref and the row together (publish, retire). Only SkyNBD's own snapshot delete moves the ref without the row, and `look` would see that as `Unreadable` before the pin.

**`Pin` does not check that the ref exists.** The row's compare stands in for that, and that is why D1's retire leaves a pin on a name with no ref.

**One more fact for the lead.** The pin is a write into the source's refs object by a client that does not hold the source's lease (`connect` builds an unfenced `ObjectRefStore`). That is what N1 asks for, and the source daemon's next transaction reads it and keeps it.

#### 3. The local volume's base is the clone's first commit (B4); the labels are given to `create_cache_given`

This is consistent with M3.1c:

- **The first serve.** The local volume's base is `cloned.base`: the head that was made, or the head that `found()` took. Either way it is the clone's own Import commit, not the snapshot's commit. At the first serve the head has no row, so the check answers `Rule::Whole`. On a `cache` volume that is a delta of the present blocks onto the base. Head equals the base, which is the exact descent of length zero, so the commit swaps head from C0 and the base advances to the new commit.
- **The test.** `a_clones_first_cut_goes_up_as_a_delta_onto_its_first_commit` shows this on the fixture's clone. That fixture uses `clone_volume`, whose first commit has the same shape as `clone_volume_new`'s.
- **The plant.** A plant that sets the base to the snapshot's commit is caught by `commands::tests`. With it, head would not descend from the base, and the volume would stop with a reason in its status.
- **The labels.** They are read at the first commit by hash, not at the head. They are written into the home image before its sync and marked present and firm before the volume file. Their content is C0's, so a delta that carries them uploads bytes equal to the base's: about 1 MiB of no harm.
- **The pending-cut and base-advance rules** (my vet of M3.1c) are not touched. A new volume has no pending cut, and its first base advance goes through the same synced order.

#### 4. 38370ee: a correction, not a weakening

**What the old assertion did.** It compared the re-run's first commit with a first commit made separately into throwaway refs. Each first commit records `created_at_ms`, so equal hashes were never what a re-run promises. The test could fail on a correct engine.

**What the new test asserts:**

- the superblock and the clone base unchanged;
- the head in the refs equal to the re-run's own commit;
- the snapshot's data reading the same through both, at 0 and 4096.

**Does it still fail when the behaviour is broken?** I planted a re-run that, where it found the superblock there, made its first commit on the source's head's index rather than the snapshot's. The old assertion would have caught that by the hash. The new one catches it by the data: "the snapshot's data at 0", 9 against 1. The plants for unconditional writes and for no compare of the clone base are caught too, by the refused cases.

**What it catches only sometimes:** a rewrite of equal objects. That is S4, and the old assertion did not look at those objects at all.

#### #207's L1, L2 and L4 (19edd84)

- **L1: done.**
  - `no_descent_why` puts the facts first and names head and the base by 16 hex digits each.
  - With every number at ten digits it is 115 bytes, under the status's 128.
  - The new status test reads it whole through `shown_of`, and the uploader's test asserts the exact text.
  - The old text's "so nothing is uploaded or evicted" is gone. The state `no-descent` says that, so nothing is lost.
- **L2: done.**
  - `Racing` records `cache_eviction_allowed()` at each release, and the test asserts `[Some(false)]`, with an empty record before the release.
  - Planted (eviction stopped after the let-go release): caught at the new assertion, `cache.rs:347`, which got `[Some(true)]`.
- **L4: done.** `hex` now sits above `retire_failed`'s doc comment, which is whole again.

### Plants

Each plant was put into a copy of 19edd84 on its own, run against the tests named, and taken out, with the copy compared to the head afterwards.

| Plant | Tests run | Result |
|---|---|---|
| the pin before `found()` on a name with a head | skyzfsd | caught: `a_clone_refuses_a_name_that_is_another_volumes` (`created`'s pin) |
| no `found()` on a name with a head | skyzfsd | caught: the same (`created` taken as `Found`) |
| no lease check at the top | skyzfsd | caught: the same (`served` taken) |
| `as_cloned` always true | skyzfsd | caught: the same (`written` taken) |
| no compare of the clone base in `found()` | skyzfsd | caught, by the message only: `as_cloned` refuses `of-u` anyway (its index is `u`'s), as "holds data" |
| no size compare in `found()` | skyzfsd | **survives** (S3) |
| no lease check in the Conflict branch | skyzfsd | **survives** (S3) |
| the Conflict branch refuses | skyzfsd | **survives**: no test runs the branch (S3) |
| the pin without the row's compare | skyzfsd | caught: `a_snapshot_published_again_since_it_was_read_is_not_pinned` |
| the local volume's base set to the snapshot's commit | skyzfsd | caught: `clone_makes_it_in_object_storage_first_then_a_cache_volume_with_its_labels` |
| engine: superblock and clone base written unconditionally | engine, skyzfsd's clone tests | caught: the engine test, the refused case |
| engine: no compare of the clone base | the same | caught: the engine test, another base |
| engine: a re-run that found the superblock makes its first commit on the source head's index | the same | caught: the corrected assertion, "the snapshot's data at 0" |
| engine: superblock and clone base written again where equal but for their time | the same | caught in 1 of 11 runs (S4) |
| #207 L2: eviction stopped after the let-go release | skyzfs-upload | caught: `cache.rs:347` |

The probes behind D1, D2 and D3 were three tests appended to `clone::tests` in the scratch copy only. All three failed on their assertion, and each printed what is quoted in its finding.

### Gates

rustc and clippy 1.100.1, with `rustup` reporting stable up to date. The build was in a directory of my own, which was removed afterwards.

| Gate | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| the same, `-p skyzfsd --features test-hooks` | clean |
| the same, `-p skyzfs-local --features test-hooks` | clean |
| the same, `-p skyzfs-ublk-sys --features control-test-program` | clean |
| the same, `-p skyzfs-agent-cli --features test-hooks` | clean |
| `cargo test --workspace` | 2351 passed, 0 failed, 16 ignored (as the description says) |
| `cargo test -p skyzfsd --features test-hooks` | 239 passed, 0 failed |
| `cargo test -p skyzfs-ublk-sys --features control-test-program` | 37 passed, 0 failed, 11 ignored (the kernel tests) |
| `cargo test -p skyzfs-agent-cli --features test-hooks` | 8 passed, 0 failed |
| `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps`, plain and with `skyzfsd/test-hooks` | clean |

### CI at 19edd84

All 13 runs on the head ended green. I read each job's log and its own verdict lines, not the colour. The daemon jobs built the head merged with the base, 9a53614.

| Run | Job | What it says |
|---|---|---|
| [daemon rig](https://github.com/skyzfs/skyzfs/actions/runs/47174678807) | `skyzfsd`, in-place store, on 24.04, 26.04 and 26.04-arm | 53 PASS, 1 NA (`pin_c_kill_with_applied_unacknowledged`), 1 WAITING (`pin_failed_volume_while_a_request_is_held`) on each image, as expected; the controls are judged as the table expects (5 shown failing, 1 NA, on each) |
| [replay rig](https://github.com/skyzfs/skyzfs/actions/runs/47174678910) | through skyzfsd, 24.04 and 26.04 | the pull-request budget: 121 of 2152 and 124 of 2159 prefixes (marks and flush boundaries), none failed, every group's first and last checked prefix deep-checked; controls `withheld` and `stuck` caught as expected. Design §9's criterion is not shown by this budget, as the summary says |
| | write into a hole, 24.04 and 26.04 | every checked prefix as design §4.1 allows |
| [control rig](https://github.com/skyzfs/skyzfs/actions/runs/47174678802) | 24.04, 26.04, 26.04-arm | 41 PASS each; the four control lines as the judge's table expects |
| [cut-daemon](https://github.com/skyzfs/skyzfs/actions/runs/47174679162) | 26.04, 26.04-arm, upload | 160 PASS and 142 controls caught (26.04 and 26.04-arm); 79 PASS and 72 caught (upload); no FAIL; worst exit 0 |
| [node B rig](https://github.com/skyzfs/skyzfs/actions/runs/47174678808) | 26.04, 26.04-arm | `nodeb_cut` PASS for `life` and `slog`; worst exit 0 |
| [restore rig](https://github.com/skyzfs/skyzfs/actions/runs/47174678965) | 26.04, 26.04-arm | 7 controls caught; 3 NA for what is not built yet (among them "no daemon under the clone yet: nothing to overlay", which `skyzfsd clone` now makes possible, for the testing session's extension); worst exit 0 |
| [publish rig](https://github.com/skyzfs/skyzfs/actions/runs/47174678752) | 26.04 | worst exit 0; its two controls caught |
| [agent rig](https://github.com/skyzfs/skyzfs/actions/runs/47174679144) | a1, a2, b, bd, d, f, fz, k, r, rt | worst exit 0 in each |
| [ci](https://github.com/skyzfs/skyzfs/actions/runs/47174679076) | test, unit-arm64 | 2635 passed, 0 failed, 27 ignored in each; lint, shellcheck, s3-backends and chart-lint green |
| [coverage](https://github.com/skyzfs/skyzfs/actions/runs/47174678978), [e2e](https://github.com/skyzfs/skyzfs/actions/runs/47174679128), [k3s-smoke](https://github.com/skyzfs/skyzfs/actions/runs/47174679310), [skyzfs-ci](https://github.com/skyzfs/skyzfs/actions/runs/47174666641) | | green; line coverage 89.98% |

No kernel rig drives `skyzfsd clone` yet. The description says the node B rig's extension (a clone through ublk and ZFS, its import, and reads of the source's data) is the testing session's. Until that runs, the clone's first serve and first upload are shown only on fakes.

Codex had posted nothing on the pull request when I wrote this, and there were no other comments or reviews.

---
_Generated by [Claude Code](https://claude.ai/code)_
