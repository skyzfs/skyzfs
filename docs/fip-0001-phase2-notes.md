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
| 8 | Move and prove the cut state, planted patches | coding | started 2026-12-25. The statement `state/spec.rs`: approved by the owner 2026-12-27 as at 37c80cb8; the change for version 4 after it is not yet approved |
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
- 2026-12-27: pull request 5 of the stage, "layout, begin, check": the first
  part of the cut state is proved (next section).
- 2026-12-27: **the owner approved the statement** `skyzfs-proved/src/state/spec.rs`
  as it was at 37c80cb8, as the lead reported it. **What changed in it after
  that is not yet approved**: version 4 of the region, which came with
  skyzfs/skyzfs#416 ("Version 4", below, has each change).

## The cut state, proved part by part

`src/state.rs` moved as it was (skyzfs/skyzfs#413), and each pull request
from here on takes `verifier::external` off what it proves. What is left is
in `TRUSTED.md`, "Words in the source".

| Pull request | Rules of the note, §3.1 | Spec and proof lines | Product lines | Ratio |
|---|---|---|---|---|
| 5: layout, begin, check | P1, P3, P4, P37, P42, P44, P46, P47, P49 to P51 for a begin, P63, P65 and P69 for a begin; P2 for the functions that are proved; P5 but for the order in `take_up`; P48 but for the bound in force | 774 | 383 | 2.02 |

Counted as `fip-0001-phase1-gate-lines.py` counts, on `state.rs`,
`state/maps.rs` and `state/discard.rs` between `verus! {` and its end, and on
`state/spec.rs` and `state/proof.rs`. With the constants and types counted as
product it is 774 to 468, or 1.65. The limit is 5.00.

**The boundary.** Proved: `words_for`, `words_of`, `hole_bits` and what they
use, `records_for`, the packed words (`Phase`, `Holes`, `Parts`), `begin_with`,
`begin_present`, `check`, `into_region`, `hold_present_only`, `keep_under` (the
two stores of the new start token), `over`, and what reads the header alone:
`id`, `count`, `epoch`, `whole`, `open`, `record_base`. Not proved, by who
takes it: `index` and `view` (6, with the records), the held cuts (7),
`settle`, `take_up` as a whole with its step to version 4, `bound`, and `note`
and `set_note` (8), what a cut reads and the listings (9), discards and promotion (10). `error.rs` has the texts of a
refusal and stays outside: `check` gives the reason as a value, and that is
proved.

**Version 4.** skyzfs/skyzfs#416 reached `main` after 37c80cb8. It adds three words behind the hole set, the
note of what the pool's imports read.
Proved of them now: they lie apart from every other part and inside the region
(`parts_lie_apart`), a begin leaves zeros there, which is no note
(`begun_has_no_note`), a region gets the newest version that it has room for,
and the check takes versions 2 to 4, each with the words that it needs. In
`state/spec.rs` this changed:

- `note_at` is new: where the note begins.
- `words_needed` has a case for version 4, three words more. Versions 2 and 3
  need what they did.
- `given`: a region with room for version 4 gets version 4. One of version 3's
  length gets version 3, as before.
- `refusal` takes version 4 too. The other reasons and their order are as they
  were.
- `CutState::laid_out` and `as_new` say where the state in memory has the note,
  and that it has one exactly from version 4 on.
- The comments of these, and of `begun`, name the note. `begun` itself is as it
  was: it already had zeros in every word that it does not name.

`cuts/spec.rs` is not changed.

**What the proof found.** `check` multiplied the number of records that a
header claims by two with nothing said of an overflow. A header that claims
2^63 records was taken up by a release build, and the daemon panicked at every
start when it listed the free slots. Only a damaged region has such a number.
Repaired in a commit of its own, with a test
(`a_region_that_claims_any_number_of_records_is_refused`) and the patch
`check-records-overflow`.

**What the specification says beyond the rules.** A begin leaves every word of
the region as `begun` has it, and `begun_as_the_theorem_asks` shows that such
words, read as the region of the theorem, are what it may begin with
(`theorem::begun`). So the model's first state is the code's.

**A planted defect moved.** Proved code has no branch for a planted defect.
`COUNT_UNCHECKED` was one inside `check`. It is planted around the cut state
now, in `skyzfs-local` (`inplace/state/planted.rs`): the count reads as 0
during the check, and as it is after. The two tests that plant it are as they
were. The patch `check-count-not-compared` makes the defect itself.

**`verus_tokens.py` and a name for one type of region.** `type Cuts =
CutState<Plane>; impl Cuts { ... }` was said to be missed. It is not since
23c48845, which came with skyzfs/skyzfs#413. Twelve forms were tried on the
script as it was, and each that compiles and lends a region was found. Its test
had one such plant, with the region under its own name. It has three more now,
with the region under another name, with an alias of the alias, and with no
region named. They fail when the script asks for `CutState` by its own name
alone.

**One old proof made steadier.** With the new text one solver seed of six
failed on the last assertion of `IntentMap::write_begin`, the function that
the upkeep above names too. It is asserted field by field now, three lines
more, and passes with that seed. CI runs one seed, which passed before and
after. On `main` one other seed of four runs out of its limit, on
`Maps::first_in_word`; it passed here.
