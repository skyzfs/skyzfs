# FIP-0001 stage 2: the cut state

State of the stage, kept so that a new session or sandbox can continue.
Rules and limits: `fip-0001-verus.md` §4 to §6, "What is not proved"
among them. Stage 1: `fip-0001-phase1-notes.md`.

## Dates

Stage 2 started 2026-12-25. The FIP leaves its time limits to be set now.
These are the lead's proposal, used until the owner says otherwise. A date
missed with its work open goes to the owner; it does not by itself fail gate 2.

| By | What |
|---|---|
| 2027-01-01 | Write model and the three lists reviewed, then approved by the owner |
| 2027-01-09 | Upkeep: one change to a proved module of stage 1, one pin upgrade |
| 2027-01-19 | Gate 2: the criteria of gate 1, and the model |

## Tasks

| # | Task | Who | State |
|---|---|---|---|
| 1 | CI check for T17 and the `TRUSTED.md` row | testing | done: #389 merged 2026-12-25 |
| 2 | Upkeep change and pin upgrade | testing | change: proved 2026-12-25, measured below. Pin upgrade: not started |
| 3 | `verify` made a required check on `main` | owner (ruleset, admin only) | done 2026-12-25 |
| 4 | Delete the seven tests of §6, with the table of §5.1; after task 3 | coding | done: #393 merged 2026-12-25 |
| 5 | Design note: the model of image and copy writes, the theorem, and the three lists | coding | done: `fip-0001-stage2-model.md`, #391 merged 2026-12-25 |
| 6 | List of defects for the cut state (§4.6.2) | reviewer, not the author | done: `fip-0001-stage2-defects.md`, 311 defects, planted on `319ce00f`; 68 caught by no test, 16 of them harmful, each with a test in `fip-0001-stage2-defects-tests.rs` |
| 7 | Review of 5 with 6, then the owner's approval | reviewer, owner | done: approved by the owner 2026-12-25 |
| 8 | Move and prove the cut state, planted patches | coding | started 2026-12-25 |
| 8a | The rig check of A5 (note §7, question 5) | testing | before 11 |
| 8b | Defects for the four functions of #392 (note §7, question 12) | reviewer, not the author | done: CS312 to CS372 in `fip-0001-stage2-defects.md`; 14 caught by no test, 7 of them harmful, with three tests there for coding to add |
| 9 | Throughput measurement, as §6 | testing | after 8 |
| 10 | Upkeep of the cut state: one change to it and one pin upgrade, as gate 1 | testing | after 8 |
| 11 | Gate 2 table | lead | after 9 and 10 |

## Upkeep, measured

**The change** (2026-12-25). `IntentMap::named_count` returns a number that
the map keeps, and no longer walks the regions at each call. `new`, `found`,
`set` and `clear` keep it, and the invariant (`IntentMap::wf`) says that it
is what the walk gave. The public contracts, `State` and the theorems are
as they were, and nothing new is assumed.

| Lines, without blanks and comments | New | Replaced | Only moved |
|---|---|---|---|
| Spec and proof | 47 | 3 | 5 |
| Product | 11 | 0 | 17 |

The moved lines are the walk, which `found` now calls once. Counted from
the diff, with the classes of `fip-0001-phase1-gate-lines.py`, and the new
field as product.

| Time, by an agent | |
|---|---|
| From the start to the first version proved, tests included | 3 min |
| To the version proposed for merging, proved with twelve solver seeds | 37 min |

- **One failure on the way:** the new sum in `set` needed the fact that a
  volume has no more regions than blocks.
- **Most of the time went to one old proof.** `tally_word` was not
  changed, but with the new text one solver seed of twelve ran out of its
  limit on it. Before, all twelve passed, one at a fifth of the limit. CI
  runs one seed, so it was green either way. Its arithmetic is now a lemma
  of its own (9 of the 47 lines) and passes with all twelve.
- **Known and left:** with a defect planted in `set`, `write_begin` failed
  as well under one seed of twelve. `verus.sh defects` asks that the named
  function alone fails, so a new patch for `set` may meet this. The patch
  that is there passes.
- One planted patch, `set-unwritten`, did not apply any more and was
  written again for the new lines around it. The defect is the same.

## Stage 3, after gate 2

One module per work package, each with its three lists first. A module is
proved only where the proof says more than its tests; otherwise it is left
tested, and that is recorded here. The present map is first. The second
group of §5.3 needs a refactoring and a proposal of its own.

## Log

- 2026-12-25: gate 1 approved by the owner, who asked that the next stages
  be planned knowing that some rules cannot be easily proved.
- 2026-12-25: the owner made `verify` a required check on `main` (task 3).
- 2026-12-25: task 4 waits for task 3 alone, no longer for 1 and 2 (the
  lead's decision).
- 2026-12-25: task 4 in review. What stays of
  `a_bit_covers_a_write_only_once_its_write_is_synced` is now two tests:
  `a_file_written_again_names_what_the_map_named_last` and
  `the_defect_lets_a_write_begin_that_no_bit_covers`.
- 2026-12-25: #389 merged. The upkeep change is proved: the intent map
  keeps the number of the regions it names (above).
- 2026-12-25: **the owner approved the model** ("Approve the model"), with
  the proposed answers of its §7: the 19 defects of §3.6 accepted by name,
  the change to stage 1's `Region` trait approved (§4.6.1), and the cut
  that is lost without need on a full disk left as it is. The proof may
  start.
- 2026-12-26: **the owner approved the statement** `skyzfs-proved/src/cuts/spec.rs`
  of the model proof (skyzfs/skyzfs#408, §4.6.1) and the change to the model
  note that skyzfs/skyzfs#409 makes: rule P70, P66 and P67 in every state,
  18 accepted defects ("Approve all three").
- 2026-12-26: the dates stand, and the size limit stays 5.00 lines a line; it
  goes back to the owner if the move shows it will be passed. Task 8a is
  in skyzfs/skyzfs#402, in the merge queue.
