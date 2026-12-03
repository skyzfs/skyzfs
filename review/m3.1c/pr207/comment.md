## Review of #207 (M3.1c, the delta rule) at 62bd25f

Head `62bd25f` on `skyzfs-coding`. Base: `zfs-topology` at `f6d8454`, which is still its tip. Before I read the description, I read two things: `git diff origin/zfs-topology...origin/skyzfs-coding` (29 files, +3065 −337) and the lead's section "the review's vet of the rulings above" in `docs/skyzfs-m3-notes.md` (144ffe76).

### Verdict

**One finding blocks the merge: B1.**

The code does what the lead's ruling asks, in the order it asks:

- the pending cut is recorded and synced before the swap;
- the base is advanced and synced after the swap;
- exact descent is checked before the judge.

With one writer, I found no way for a foreign history, or a different history of this volume's own, to pass the descent check.

B1 is about the sync, which is shown on the store's direct path only:

- The path the daemon runs, the desk, has no test.
- The driver's tests stand for a crash with a process kill that loses nothing.
- No rig serves a `cache` volume.

A desk that answers a change of the base before its sync passes every test I ran against it:

- all of `skyzfs-upload`'s tests;
- the store's `cache` tests;
- `skyzfsd`'s tests, built with its test hooks.

So does a desk that takes the end of the base's change from the copies' sync. An advance answered with no sync is caught by one store test only. The fix is tests only.

Nothing else holds the merge. The other findings are suggestions, or low defects in wording and diagnostics.

### Findings, most severe first

#### B1 (blocks the merge). The sync of a change of the base is not shown on the path the daemon runs

1. **The desk path has no test.** In `skyzfsd`, the uploader's store is a `Queued` behind the desk. `Call::ChangeBase` begins the change. The desk then parks the reply on `Syncing::Base` until `base_changed(false)` reports the end of the sync (`queued.rs:365-372` and `:135`). No test sends a `ChangeBase` through a desk. `tests/queued.rs` has four tests of the copies' sync through the desk: answered, failed, under way at a close, and closing as it begins. It has none of the base's.
2. **The driver's tests skip the desk.** The tests in `tests/cache.rs` call the store directly (`tests/common/mod.rs:541`). That is `Local::change_base` on `InPlace`, which waits with `wait = true`. The desk's two-turn answer never runs in them.
3. **The driver's tests do not cut power.**
   - Their crash is `Fixture::died`, which calls `SimDisk::kill`. Its own documentation says "nothing written is lost". So the assertion "durable before the swap" (`tests/cache.rs:115`) shows only that the pending cut was **written** before the swap. It does not show that it was **synced**.
   - The description says that test shows "the pending cut is durable across a death". It does not.
   - The pending cut's sync is still shown indirectly: `a_pending_cut_that_cannot_be_recorded_stops_the_driver_before_the_swap` fails its sync, so a store that asks no sync fails that test. The advance's sync is not shown that way: its test fails a **write**.
   - Only the store's test `a_change_of_the_base_is_durable_once_answered` cuts power (`power_cut(LoseAll)`), and it is the only test that catches an unsynced advance.
4. **No rig serves a `cache` volume.** The description lists this under "not done".

The plants below confirm it:

| Plant | Result |
|---|---|
| the desk answers the change as soon as it is begun | **no test fails** |
| the desk takes the end of the base's change from the copies' sync | **no test fails** |
| the store answers the advance with no sync | the store's `a_change_of_the_base_is_durable_once_answered` only; no test of the driver |
| the store answers the pending cut with no sync | the driver's `a_pending_cut_that_cannot_be_recorded_…` (through its sync fault) and three store tests |

The order is the lead's ruling on blocking finding 2 of the vet. As things stand, it rests on reading the code. The code is right as I read it, so the fix is two tests:

1. **A test of the desk.** It goes in `tests/queued.rs`, with the base's sync held the way `a_sync_of_the_copies_through_the_desk_leaves_the_queue_turning` holds the copies' sync. That means the `cache` fixture with `disk.hold_syncs_of(PRESENT_NAME)` and the timed queue thread. The test checks that:
   - the reply waits for the sync to end;
   - a failed sync answers `Err`;
   - a close while the sync is under way ends as failed.
2. **A power cut in `tests/cache.rs`, where those tests now use a kill.** It goes in two places:
   - in `the_pending_cut_is_recorded_before_the_swap_and_a_swap_that_never_landed_leaves_the_base`, after the pending cut is answered and the swap has failed;
   - after the advance.

   The fixture's `SimDisk` already has `power_cut`.

#### S1 (suggestion, low). Two live instances with the same cut identity can each take the other's commit for their own

The pending record names a cut by its identity: state, number and group. It does not name the commit. Two instances can share an identity when two clones of one host's virtual machine run at once, memory included. The `tmpfs` region, the volume's directory, and the lease's holder and epoch are then all the same.

In that case, both instances take a cut with the same identity, and A commits it first onto base X. B's swap then fails with a conflict. B's retry path finds:

- that the row names "its" cut;
- that head is the row's commit;
- that head's parent is X, B's base.

So B advances onto A's commit and lets its own cut go, and head is left a merge of two images.

- This is low:
  - M2's retry path already matches a cut by identity, so the gap is not new.
  - `serve` already calls a cloned machine unsafe.
  - M3.2's clone makes a new volume id.
- **What would close it:** a random token drawn for each pending record, written into the row by the swap and required by both `descent` and the retry path. Recording the commit's hash would also work, but the engine would have to build the commit before the swap and record it first.

This is not for this pull request unless the lead wants it. The lead's notes say "the other-holder gap of the first ruling is closed by this rule". That holds for distinct identities only.

**A related gap in the tests.** The retry path's own parent condition (`driver.rs:865-866`) has no test. With one writer it cannot be false, short of S2. The plant that drops it, `let descends = commit.is_some();`, passes every test. `descent`'s parent condition is tested (`check::tests`). The retry path's could be tested the same way, with a second writer's row that names the cut on a commit whose parent is not the base.

#### S2 (suggestion, low). Where the commit's reply arrives, descent is taken for granted

- **Where.** `commit()` calls `uploaded(.., true)` on `Ok(commit)` (`driver.rs:899-902`). That is right only while the engine's swap goes onto the head the check found.
- **How it could go wrong.** One path makes it false, and it is pre-existing and practically out of reach. It needs all of these:
  - an empty cut, whose engine is clean;
  - a first commit that failed with an error other than a conflict;
  - a writer that moved head and left the row as it was.

  `observe` then opens the engine again at the moved head with `current` true, and the cut is committed onto it. The base would then advance onto a commit whose parent is not the base.
- **What I suggest.** Compute `descends` from the landed commit's recorded parent, as the retry path does (`driver.rs:865`). That needs the remote to hand back the parent it committed onto, and then one comparison.

#### D1 (low). The reason given for a `NoDescent` stop names neither head nor the base

- **What it says now.** "cut N waits: head does not descend from the cache volume's base as its present map records it" (`uploader.rs:691`).
- **What it lacks.** The operator's way out is M3.8's, but an operator reading the status today cannot tell which commits disagree.
- **What I suggest.** Carry head, the base and the pending cut (if any) in `Step::NoDescent`, and print them in the reason.

#### D2 (low). `BaseNotSynced` at an orderly stop says the volume has failed

- **What happens.** A desk that closes while a change is parked answers `Err(gone())` (`queued.rs:559-563`). The driver takes that as `Step::BaseNotSynced`, whose documentation says "the volume has failed". At a stop it has not.
- **Why it is only wording.** The outcome is safe:
  - before the swap, nothing is committed;
  - after it, the next instance advances the base by `Descent::Pending`.
- **Two smaller points.**
  - The reason `e.to_string()` is dropped. The uploader shows only `Stopped`.
  - Either the documentation should name the closed desk, or the step should carry the reason to the status.

#### D3 (low). The channel's `VolumeReply.base` describes what it no longer is

- **The mismatch.** The documentation (`skyzfs-control/src/lib.rs:482`) says "the commit the volume was made from". `serve` fills it at the start from `cache_base()` (`serve.rs:1235`). After M3.1c, that is the base as last advanced, and the value is stale after this instance's first commit.
- **Who reads it.** Nothing but the channel's text reads it today.
- **What I suggest.** Change the documentation to "the present map's base at this instance's start", or keep the value current.

#### D4 (wording). N-1's answer says head and its parent "are both in head's closure"

- **What the code reads.** `Engine::head_parent` is a field of head's own object (`skynbd-engine/src/lib.rs:942`), and `commit_parent` reads only head's object (`:949`). The parent's object is never read.
- **Why it matters.** The conclusion holds, and it holds better than the wording says: a parent that GC has collected changes nothing. The sentence should say that.

### What I checked, and what holds

#### 1. The descent check

**What it returns.** `check::descent` (`check.rs:173`) returns:

| Result | When |
|---|---|
| `Base` | head is the base |
| `Pending(head)` | all four hold: the map names a pending cut; the row names that cut; the row names head as that cut's commit; head's own object records the base as its parent |
| `None` | anything else |

**How the driver uses it.** The driver calls it before `judge` (`driver.rs:642`):

- On `Pending`, it advances the base first and only then goes on.
- On `None`, it stops uploads, publishing and eviction for the rest of the instance.

**What I tried against it:**

- **A rollback of the host's disk.** The image and the map go back together, and the reboot loses the region, so the next start begins a state with a new random state id.
  - The restored header's pending cut passes only where head is exactly its commit onto the restored base. That commit holds the cut as it was frozen before the record, so the image is that commit plus later writes, and the new state's whole cut of present blocks goes up onto it (rule 2).
  - Where head has moved further, the check gives `None`.
- **A rollback with memory.** The old instance is gone before the restored one checks.
  - If head is the one commit made after the snapshot, and that commit is of the pending cut, it holds exactly the cut the restored instance holds: the advance is right.
  - Anything later gives `None`.
- **A clone or a copy.**
  - M3.2's clone has its own volume id.
  - A volume directory copied to another host has no region there, so it begins a new state. (Two live copies of the same state are S1.)
- **Parents collected by GC.** Nothing older than head is read (D4).
- **A swap retried, or whose reply was lost.**
  - The retry path advances only where three things hold:
    - the row names the cut;
    - the row names head as its commit;
    - head's parent is the base (`driver.rs:860-867`).
  - That is the same test as `descent`.
  - It is tested with and without a death.
- **The row names the pending cut, but head's parent is not the base:** `None`. This is tested in `check::tests::head_descends_from_the_base_only_as_its_pending_cut_says`.
- **Another writer's commit onto the base:** `None`. This is tested by `a_head_that_does_not_descend_from_the_base_stops_uploads_and_eviction`.

#### 2. The order of the syncs, point by point

- The two changes, the pending record and the advance, each write the header page alone (`write_begin_header`).
- If a flush's map sync is under way, the header's sync waits for it, and the reverse also holds (`flush_waits`).
- The change is answered only at the end of its sync (`cache.rs:719`, `:816`).
- A failed write or sync fails the volume.
- Each page has three copies, and a write never overwrites the synced copy or the one the current sync covers. A torn header therefore reads as the copy before.

In the table, B is the base, P the pending cut and C the cut's commit.

| Where it stops | The map on disk | Head | What the next check believes |
|---|---|---|---|
| before the pending record | B (any older pending) | B | `Base`; the cut goes up again |
| pending written, not synced: a death or a power cut | B, with or without P | B | `Base` |
| pending synced, the swap not made or lost | B + P | B | `Base`; P is overwritten by the next record |
| the swap landed, its reply lost, the instance alive | B + P | C (row names P and C, parent B) | the retry path advances to C, then lets the cut go |
| the swap landed, then a death before the advance | B + P | C | `Pending(C)`: advance first. A state taken up then finds its cut committed. A new state uploads its whole present cut onto C |
| advance written, not synced | B + P, or C | C | `Pending(C)`, or `Base` |
| advance synced, the cut not yet let go | C | C | `Base`; the judge finds the cut committed |
| the pending record's write or sync fails | the volume fails (exit 3) | B | after the acknowledged start: `Base` |
| the advance's write or sync fails | the volume fails, the cut held | C | after the acknowledged start: `Pending(C)`, and the base advances (tested) |
| another writer's commit after P | B + P | M | `None`: the stop |

**The fetcher.** It keeps the base it opened at the start. That is safe for now: until eviction exists, an absent block holds the same content in every commit of this image's own history.

**What the tests show.**

- The order itself, as opposed to its sync, is shown by the driver's tests: reversing it or dropping the record fails four of them (plants below).
- The sync is shown only on the store's direct path (B1): the pending record's sync by a sync fault, and the advance's by the store's power-cut test.

#### 3. Absent blocks in a cut of a `cache` volume

**What a cut holds.** A cut holds present blocks only:

- Where an intent map is trusted, a cut holds the present blocks written since the cut before it.
- After a mismatch, or at a start with no intent map to trust, a cut holds every present block. That is a delta onto the map's base.

An absent block is never in a cut:

- **The cut state counts present blocks only.** That is the field `present_only`, with `counts_every_block = !present_only && is_whole`. It holds both:
  - at `begin_present` (`state.rs:1071`);
  - in `abandon_all_present` and `abandon_all_with` (`state.rs:1998`).
- **A write into an absent block under a held cut** copies nothing. The block was not in the held cut's map, and it goes into the open one.
- **`read_cut_from`** filters by `all_present` (`inplace.rs:3451`).
- **The copies** still refuse an absent block, as a guard.

**One test changed on purpose:** `no_cut_is_abandoned_over_an_absent_block`.

**Finding 4 of the #198 vet** (M3.1c's deferred item) is answered.

**A fill** is present but no change, so it stays out of a delta. It is uploaded only in the "every present block" cut (N-4).

#### 4. The answers to N-1 to N-5 (comment 213052078)

| Point | Status | What I checked |
|---|---|---|
| N-1 | Answered | There is no walk, and only head's object is read (D4 corrects the wording) |
| N-2 | Answered | Checked: the fetcher's base is set only at the start, in `take_up_marks`, and a restart opens it at the advanced base. A note for later: the fetcher reads from the start's base for the whole instance, so M4's pinning must cover that base, not only the map's current base, and M3.8 must move the fetcher before it evicts |
| N-3 | Answered | Checked: `eviction_allowed` is false at each start (`cache.rs:226`), is kept in memory only, and is told only by a check |
| N-4 | Accepted | The cost is accepted, as ruled |
| N-5 | M3.8's | The stop shows in the status (`upload_state no_descent`, `upload_checked no_descent`, `upload_eviction stopped`). D1 would make its reason useful |

#### 5. The cap, the header's sync, the status, the stop and the exit codes

- **The cap and the walk.**
  - No `4096`, walk or flush sequence remains in `crates/skyzfs-upload/src`.
  - The header is written and synced for both the pending record and the advance, at every commit.
- **Status version 23.** It is 1472 bytes:
  - `upload_bases_advanced` is at byte 1456 and `upload_eviction` at 1464 (`not_told`, `allowed`, `stopped`);
  - `no_descent` is 11 in the uploader's states and 7 in the checks;
  - version 22 is still read.
- **The `NoDescent` stop.**
  - `serve` goes on serving, and the uploader rests (`AT_REST`) for the rest of the instance.
  - Publishing stops, the cut stays held, and eviction is stopped.
  - There is no new exit code.
- **`BaseNotSynced`.** It follows the volume's failure: `serve` exits 3, and the next start needs `--acknowledge-failure` (exit 4 without it).

#### 6. The lead's notes section (144ffe76)

The section is faithful to both blocking findings of my vet:

- exact descent, with the pending cut recorded and synced before the swap, and M2's behaviour as the fallback;
- the header synced at each commit, with the cap gone and the order stated.

It is consistent with the code, with one nuance. The section says "the pending cut (the commit about to be made)". The code records the cut's identity, and the row binds that identity to a commit. With one writer the two are equal; S1 is where they differ.

#### 7. The two follow-ups to #203 (5f5bddb, 72954b6)

- **5f5bddb.** `run()` and the forced-stop test now build the pump and wait for the stop through the same functions, and the test's wait is bounded.
- **72954b6.** `--hold-read-in-store` exists only in a build with test hooks.
- **The forced-stop run.** The testing session's run of it (https://github.com/skyzfs/skyzfs/actions/runs/47110153088, a daemon built from 72954b6) shows:
  - `pin_forced_stop_ends_11` PASS: exit 11, 2283 ms after the TERM;
  - its control `ctl_forced_stop_with_a_queue_hold` FAIL, with exit 0 and no line of a forced stop, which is what a control must show;
  - the judge passed.

### Gates

I ran these on 62bd25f, in a build directory of my own, after `rustup update stable` (rustc 1.100.1). Every one ended with exit 0.

| Gate | Features | Result |
|---|---|---|
| `cargo fmt --all -- --check` | | clean |
| `cargo clippy --all-targets -- -D warnings` | workspace; `-p skyzfsd --features test-hooks`; `-p skyzfs-ublk-sys --features control-test-program`; `-p skyzfs-local --features test-hooks`; `-p skyzfs-agent-cli --features test-hooks` | clean in each |
| `cargo test --workspace` | none | 126 suites, 2323 passed, 0 failed, 16 ignored (as the description says) |
| `cargo test` | `-p skyzfsd --features test-hooks`; `-p skyzfs-ublk-sys --features control-test-program`; `-p skyzfs-agent-cli --features test-hooks` | 0 failed in each |
| `RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps` | none; `skyzfsd/test-hooks` | clean |

### Plants

Each plant was applied alone to a copy of 62bd25f. With it in place I ran:

- `cargo test -p skyzfs-upload`;
- the store's tests named `cache` (`cargo test -p skyzfs-local --lib cache`);
- for the desk's plants, `cargo test -p skyzfsd --features test-hooks` as well.

Then the plant was reverted, and the files were compared with the originals.

| Plant | What it changes | Tests that fail |
|---|---|---|
| `pending_after_swap` | the pending cut is recorded after the swap, not before | 4 in `tests/cache.rs`: `the_pending_cut_is_recorded_before_the_swap_…`, `a_swap_whose_reply_was_lost_…`, `a_pending_cut_that_cannot_be_recorded_…`, `a_base_that_cannot_be_advanced_…` |
| `no_pending` | no pending cut is recorded | the same 4 |
| `pending_wrong_cut` | the pending record names another cut number | 3: `the_pending_cut_is_recorded_before_the_swap_…`, `a_swap_whose_reply_was_lost_…`, `a_base_that_cannot_be_advanced_…` |
| `pending_unsynced` | the store answers the pending record with no sync | `a_pending_cut_that_cannot_be_recorded_…`; store: `a_change_of_the_base_is_durable_once_answered`, `…_and_a_flush_take_the_maps_sync_in_turn`, `…_is_refused_or_fails_the_volume` |
| `advance_unsynced` | the store answers the advance with no sync | store: `a_change_of_the_base_is_durable_once_answered` only |
| `desk_answers_before_sync` | the desk answers `ChangeBase` as soon as it is begun | **none** (`skyzfs-upload`, the store's `cache` tests, `skyzfsd` with test hooks) |
| `desk_base_end_from_copies` | the desk takes the base's end from the copies' sync | **none** (the same three) |
| `release_before_advance` | the cut is let go before the base is advanced | 1: `a_base_that_cannot_be_advanced_…` |
| `no_advance` | no advance after a commit | 4: `a_cache_volumes_cuts_go_up_onto_its_base_and_advance_it`, `the_pending_cut_is_recorded_before_the_swap_…`, `a_swap_whose_reply_was_lost_…`, `a_base_that_cannot_be_advanced_…` |
| `retry_no_advance` | a retried commit found landed never advances | 2: `a_swap_whose_reply_was_lost_…`, `a_base_that_cannot_be_advanced_…` |
| `retry_parent_unchecked` | a retried commit found landed advances whatever head's parent is | **none** (S1) |
| `descent_row_commit_unchecked` | `descent` does not compare the row's commit with head | `check::tests::head_descends_from_the_base_only_as_its_pending_cut_says` |
| `descent_row_cut_unchecked` | `descent` does not compare the row's cut with the pending cut | the same |
| `descent_any_head` | with no pending cut, any head is taken as descending | 3: `a_head_that_does_not_descend_…`, `a_cache_volume_whose_head_does_not_descend_stops_the_uploader_which_rests`, `check::tests::…` |

No plant failed to compile, and the tree was the same as 62bd25f after each one. The description's own table agrees where the two overlap. Its table has no plant of the desk and none of an unsynced advance.

### CI on 62bd25f

I read each job's table, not its colour.

- **`skyzfs-ci` (push):** success, including `test` and `unit-arm64`.
- **`ci`:**
  - `test`: 136 suites, 2588 passed, 0 failed, 27 ignored;
  - `lint`, `unit-arm64`, `shellcheck`, `chart-lint` and `s3-backends`: success.
- **`coverage` and `e2e`:** success.
- **The replay rig, "through skyzfsd"** (the pull-request budget, so design §9's criterion is not shown):
  - 26.04: 120 of 2122 prefixes, 0 failed;
  - 24.04: 123 of 2271, 0 failed;
  - the controls as `EXPECTED`;
  - `zdb` exit 0;
  - "write into a hole": 0 violations on both images, and the withheld control was caught.
- **The daemon rig (`skyzfsd`, in-place store), on 24.04, 26.04 and 26.04-arm alike:**
  - 53 pins PASS;
  - `pin_c_kill_with_applied_unacknowledged` NA, as the in-place store's table expects;
  - `pin_failed_volume_while_a_request_is_held` WAITING, as before;
  - the judge passed.
- **The cut rig through skyzfsd:**
  - 26.04 and 26.04-arm: the takeover and failed courses; every line PASS, INFO, or CAUGHT or SAME as each control expects; worst exit 0;
  - 26.04-upload: courses `life ukill ulease ulost umoved urow uv1 uv1moved`; every pin PASS, the controls as expected; worst exit 0.
- **The agent rig:** ten jobs, each with worst exit 0. Every line reads ok or INFO, or is a control caught. There is no FAIL. Course k alone has 1111 ok lines, 120 INFO and three controls caught.
- **The control rig:** three images success; 11 kernel tests passed, 125 PASS lines, 0 FAIL.
- **The node B, publish and restore rigs:** worst exit 0 and no FAIL. The restore rig's three NA lines say what is not built yet: no daemon under the clone, no cache policy, and the stand-in's GUID.
- **k3s:** success.

None of these serves a `cache` volume, and none reads `no_descent`, `upload_bases_advanced` or `upload_eviction`. CI says nothing yet about the path M3.1c adds (B1).

There are no Codex comments or other reviews on the pull request at the time of writing.

---
_Generated by [Claude Code](https://claude.ai/code)_
