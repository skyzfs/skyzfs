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
| 2 | Upkeep change and pin upgrade | testing | done: the change proved 2026-12-25, the pin upgraded 2027-01-01 (skyzfs/skyzfs#431), both measured below |
| 3 | `verify` made a required check on `main` | owner (ruleset, admin only) | done 2026-12-25 |
| 4 | Delete the seven tests of §6, with the table of §5.1; after task 3 | coding | done: #393 merged 2026-12-25 |
| 5 | Design note: the model of image and copy writes, the theorem, and the three lists | coding | done: `fip-0001-stage2-model.md`, #391 merged 2026-12-25 |
| 6 | List of defects for the cut state (§4.6.2) | reviewer, not the author | done: `fip-0001-stage2-defects.md`, 311 defects, planted on `319ce00f`; 68 caught by no test, 16 of them harmful, each with a test in `fip-0001-stage2-defects-tests.rs` |
| 7 | Review of 5 with 6, then the owner's approval | reviewer, owner | done: approved by the owner 2026-12-25 |
| 8 | Move and prove the cut state, planted patches | coding | started 2026-12-25. The statement `state/spec.rs`: approved by the owner 2026-12-27, for version 4 as at 1acd3152, and 2026-12-28 with what pull request 6 adds, as at f52c18b3. And 2026-12-29 with what pull request 7 adds, as at f0296758. And 2026-12-30 with what pull request 8 adds and changes, as merged at 006da5aa. And 2026-12-31 with what pull request 9 adds, as merged at b82c0197. What pull request 10 adds and changes is not yet approved ("Pull request 10", below) |
| 8a | The rig check of A5 (note §7, question 5) | testing | before 11 |
| 8b | Defects for the four functions of #392 (note §7, question 12) | reviewer, not the author | done: CS312 to CS372 in `fip-0001-stage2-defects.md`; 14 caught by no test, 7 of them harmful, with three tests there for coding to add |
| 9 | Throughput measurement, as §6 | testing | after 8 |
| 10 | Upkeep of the cut state: one change to it and one pin upgrade, as gate 1 | testing | pin upgrade: done with that of task 2, over the parts of the cut state proved by then (measured before pull request 11, at 1090 functions). Change: after 8 |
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

**The pin upgrade** (2027-01-01, skyzfs/skyzfs#431). One release, from
0.2026.12.20.7c69201 to 0.2026.12.27.fb52791, the latest stable one on that
day, with `vstd` from 0.0.0-2026-12-20-0236 to 0.0.0-2026-12-27-0304. Z3
(4.16.0) and the Rust that Verus brings (1.100.1) are the same in both.

**Nothing broke.** No line of a proof, a statement, the code, a planted patch
or a check changed, and nothing new is assumed. What changed is the pin, the
version in `Cargo.toml`, and `vstd` and `verus_builtin_macros` in
`Cargo.lock`.

| `verus.sh verify`, on one machine with four cores | Before | After |
|---|---|---|
| Functions proved, with no error | 1090 | 1090 |
| Solver time, two runs | 71.8 s, 69.3 s | 70.6 s, 66.8 s |
| Slowest function of the two runs, of its 10 s | 4.16 s (`finish`) | 4.55 s (`finish`) |
| Solver seeds 1 to 8 | all pass, 60.8 to 67.0 s | all pass, 62.1 to 69.9 s |

All 106 planted defects are noticed as before: in CI the proofs and the tests
that each patch names fail, and no other proof. The 14 jobs took 10 to 28
minutes each, 236 in all (one run). With the old pin they took 244 and 238 in
all (two runs). The longest, job 8, had 2 minutes left of its 30; its patches
took 20 and 23 minutes there before.

| Time, by an agent | |
|---|---|
| From the start to the crate proved on the new pin | 7 min, 3 of them for two runs on the old pin |
| To the crate proved with eight seeds on each pin | 34 min, nearly all of it the solver's |
| Changes to proofs | none |

- **A small step.** `vstd` itself differs by one contract, for
  `bool::then_some`, which the proved crate does not call; the macros differ in
  the name of one attribute of theirs. So this shows what the procedure costs,
  and not what an upgrade costs that breaks a proof.
- **Finding the release** took a guess at a URL: the commit that `vstd` on
  crates.io was published from is not the one in the release's name.
  `https://github.com/verus-lang/verus/releases/latest/download/` with any
  file's name after it redirects to the latest release, and that has the name.
- A change of `Cargo.lock` starts the kernel rigs as well, so CI takes longer
  than the proofs need.
- **With skyzfs/skyzfs#430**, which was open then (at 960726af): the two merge
  with no conflict, its 1129 functions are proved on the new pin, and the 24
  patches that it adds or changes fail as they must.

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
  as it was at 37c80cb8, as the lead reported it. Version 4 of the region
  came after that with skyzfs/skyzfs#416 ("Version 4", below, has each
  change). **The owner approved the statement for version 4 as well**, as it
  was at 1acd3152, on the same day, as the lead reported it.
- 2026-12-28: pull request 6 of the stage, "records and change" ("Pull
  request 6", below). It adds statements to `state/spec.rs` and changes one
  line of an approved one. **The owner approved both**, as they were at
  f52c18b3, on the same day, as the lead reported it. It merged as aff4aa0e
  (skyzfs/skyzfs#425).
- 2026-12-28: pull request 7 of the stage, "cuts" ("Pull request 7", below).
  It adds statements to `state/spec.rs` and changes no approved one. It merged
  as 7632f152 (skyzfs/skyzfs#427).
- 2026-12-29: **the owner approved** `skyzfs-proved/src/state/spec.rs` as pull
  request 7 left it, and the row of `TRUSTED.md` on what the callers in the
  store give, both as they were at f0296758, as the lead reported it.
- 2026-12-30: pull request 8 of the stage, "bound and repair" ("Pull request
  8", below). By itself it has 6.48 lines a line, and the total is 4.23. The lead
  reads the limit of 5.00 as one on the total of the cut state (model note §5),
  and decided to go on. **The total may pass 5.00 with the pull requests that
  are left** ("The size, ahead", below), which goes to the owner.
- 2026-12-30: **the owner approved** what pull request 8 adds and changes in
  `skyzfs-proved/src/state/spec.rs`, as the lead reported it. It merged as
  006da5aa (skyzfs/skyzfs#428).
- 2026-12-31: pull request 9 of the stage, "reading" ("Pull request 9", below).
  It adds statements to `state/spec.rs` and changes no approved one. The total is
  3.91, and the forecast is below 5.00 in each of its rows.
- 2026-12-31: **the owner approved** what pull request 9 adds to
  `skyzfs-proved/src/state/spec.rs`, as merged at b82c0197 (skyzfs/skyzfs#429),
  as the lead reported it.
- 2026-12-31: pull request 10 of the stage, "discards and promotion" ("Pull
  request 10", below). It adds statements to `state/spec.rs` and changes three
  approved ones. The total is 4.10, and the forecast stays below 5.00 in each of its
  rows.

## The cut state, proved part by part

`src/state.rs` moved as it was (skyzfs/skyzfs#413), and each pull request
from here on takes `verifier::external` off what it proves. What is left is
in `TRUSTED.md`, "Words in the source".

| Pull request | Rules of the note, §3.1 | Spec and proof lines | Product lines | Ratio |
|---|---|---|---|---|
| 5: layout, begin, check | P1, P3, P4, P37, P42, P44, P46, P47, P49 to P51 for a begin, P63, P65 and P69 for a begin; P2 for the functions that are proved; P5 but for the order in `take_up`; P48 but for the bound in force | 774 | 383 | 2.02 |
| 6: records and change, with what 5 has | P7 to P10, P12, P15 and P38; P6, P11, P45, P56, P57 and P58 for a part of a change or a pass over the records; P48 in force there | 2780 | 801 | 3.47 |
| 7: cuts, with what 5 and 6 have | P16, P17 and P20 to P23; P18, P19, P29, P52 to P56, P59 and P63 for the operations of 7; P40 for the count of replaced cuts; P41 and P49 for `is_whole_cut` | 4646 | 1255 | 3.70 |
| 8: bound and repair, with what 5 to 7 have | P5, P11, P13, P14, P24 to P29, P40, P45 and P57; P52 to P56 and P63 for these operations and a start; P44's step to version 4 | 6539 | 1547 | 4.23 |
| 9: reading, with what 5 to 8 have | P30 to P33, P43, P60 to P62 and P64 for a read; P40, P48 and P65 for the figures and a slice | 7461 | 1909 | 3.91 |
| 10: discards and promotion, with what 5 to 9 have | P34 to P36, P64 and P66 to P70; P51 for a discard. P68 for the moment of the change, and P69 but for its last part (below) | 8164 | 1991 | 4.10 |

Counted as `fip-0001-phase1-gate-lines.py` counts, on the files of the state
between `verus! {` and its end (`state.rs`, `state/maps.rs`,
`state/discard.rs`, from 6 on `state/records.rs` and `state/index.rs`, and
from 7 on `state/cuts.rs`, `state/held.rs` and `state/planted.rs`, and from 8
on `state/bound.rs` and `state/repair.rs`, from 9 on `state/reads.rs`, and from 10 on `state/promote.rs`), and on `state/spec.rs`, `state/proof.rs`, from 6 on `state/steps.rs` and from
7 on `state/stores.rs` whole, from 8 on `state/lemmas.rs` and
`state/starts.rs`, from 9 on `state/lists.rs`, and from 10 on `state/plane.rs`. With the constants and types counted as product it is 774 to 468, or
1.65, for 5, and 2780 to 953, or 2.92, for 6. The limit is 5.00. What 6 alone
adds is 2006 lines to 418, or 4.80. The 121 lines that it adds to the proof of
the model, `cuts/proof.rs`, are not in these: that proof is counted apart.
What 7
alone adds is 1869 to 457, or 4.09. (From 7 on the line `verus! {` itself is not
counted; without it 6 is 2777 to 798.) **What 8 alone adds is 1893 to 292, or
6.48.** Of these 1893 lines, 60 are the four lemmas that say a rule in its own words
("The patches" of 8). What 9 alone adds is 922 to 362, or 2.55. (The review of 9 changed it to 7514 to
1930, or 3.89.) What 10 alone adds to that is 650 to 61.

## Pull request 5: layout, begin, check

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

## Pull request 6: records and change

**The boundary.** Proved, in `state/records.rs` but for the index
(`state/index.rs`) and with the steps' proofs in `state/steps.rs`: the list of
the held cuts as the state goes by it (`held_at`, `holds`, `hold`), which
blocks a cut counts and which it reads as holes, the records (`record`,
`needed`, `free_unneeded`, `free_record`, `record_for`), the index in memory
at a start (`index`, called by `over_found`), and **a part of a change**, of
256 blocks at most (`change_part`): the plan, the copies, the records, and the
bits. A part ends in one of three ways: done; at the bound, with nothing done;
or at a block whose copy failed, with everything below it done.

Not proved: what goes around a part, since cuts go there. That is
`CutState::change` itself (the range, the loop over the parts), `abandon` and
`abandon_needing` (8, with P11's and P45's choice of the cut, P13 and P14),
and `clear_written` (10). They meet the proved functions at `ready` in
`state/spec.rs`, and `TRUSTED.md` has a row for that.

**What is said.** `changing` in `state/spec.rs` is what may lie in the region
and in the two files between any two steps of a part, a torn write among them,
and `went_on` is what the part leaves. Both are in the model's words
(`planned`, `wanted`, `recording`, `setting`), so the code has the model's
steps, store by store. `a_change_keeps_the_rule` and `a_pass_keeps_the_rule`
in `state/proof.rs` tie them to the theorem: where the state kept the rule of
the model before, it does at every step.

**Why a part stops, and its calls.** `went_on` takes the calls that the part
made of the two files as well. A part that ends at a block whose copy failed
shows that call: the read or the write of the run that begins there, or a slot
past the 32 bits that the copies file has for one. A part that ends at the
bound names a block at least that needs a copy. So no cut goes for less (P13,
P45), as far as a part decides it. The copies get their slots in the order of
their blocks, and each run is as long as it can be. The calls are the read and
the write of each run up to where the part stopped, in order, none left out and
no other (P38, P58); after them comes at most the attempt that failed. That a
part has 256 blocks at most is in `change`, which is not proved.

The first version of the statement allowed all three: a failure with no call
that failed, the bound with nothing to copy (where a start gave a smaller bound
than the copies take), and slots in any order. The review of
skyzfs/skyzfs#425 found them, by defects that were still proved. The code had
none of them. P38 alone would allow runs of one block, since it does not say
what a run is; P58 does.

The second version still said of each call only that it is right, and not that
none is missing. A second review found that: an empty list of calls would do,
or a read with no write. While that was put right, two more came up: a read
made before the part stops at a slot past the reach of the file, and a part
that takes slots where more are in use already than the bound has. All are
refused now. `state/proof.rs` has the traces that must be refused
(`a_run_left_out_is_refused`, `a_read_with_no_write_is_refused`) and those that
must not (`every_run_copied_is_right`), and two patches weaken the statement
itself. They ask for no test, since `state/spec.rs` has no code that runs, and
`verus.sh` takes that for this file too.

**Names.** The model note's "by" column has the code's names before this:
`Plan::copy` is `make_copies`, `record_plan` is `record_copies`, `Plan::runs`
is `run`, and `new` for the index is `index`. `unplan` is gone (below).

**New statements for the owner**, all in `state/spec.rs`:

- `region_in`, `seen`: the theorem's region and state for the words.
- `indexed`, `are_free`, `ready`, `as_it_was`, `beside_same`, `framed`: what
  the state has in memory, and what a function leaves alone.
- `Held::is_cut`, `lists_cuts`: the list of the held cuts.
- `freeing`: a pass that frees records.
- `unset`, `setting`: the bits.
- `is_of_image`, `elsewhere_same`, `copies_made`: the copies.
- `changing`, `changed`, `went_on`, `files`: a part of a change.
- `Call`, `more`, `called`, `in_order`, `is_whole_run`, `is_copy`,
  `is_in_copy`, `is_copied`, `copied_up_to`, `stopped_at`: its calls of the
  files.
- `room`, `crowded`: the bound.

**One line of an approved statement changed**: `as_new` said that the index
after a begin is an empty `Map<u64, Vec<usize>>`, and says now that it is one
of no record for any slot. The type of the index changed. `cuts/spec.rs` and
`cuts/rule.rs` are as they were.

**One new assumption**: `Medium` in `state.rs`, the region with the image and
the copies file beside it. It says of one read of the image and one write of
the copies file what the note's A1 to A4 and A15 say, which was not written
down for the verifier before, since the code that uses it was not proved. It
also says that each of the two adds itself, and whether it went well, to a list
of calls that is there for the proofs alone.

**The index.** It was a `BTreeMap<u64, Vec<usize>>` changed through `entry`,
of which the pinned `vstd` has no contract. It is a hash table of our own now,
with chains by slot, and proved: nothing about it is assumed. Measured with a
program of its own and no kernel, a release build on one machine, five runs,
the median in ns, on a volume of 1 TiB with a bound of 4 GiB and about a
million copies; the read and the write of a copy cost nothing there:

| | `BTreeMap` | The hash table |
|---|---|---|
| A first write of 4 KiB, no cut held | 188 | 177 |
| The same block again | 76 | 67 |
| A first write of 4 KiB, a cut held | 935 | 453 |
| The same block again | 188 | 99 |
| A first write of 4 blocks after it, a cut held | 2198 | 793 |
| The release of a cut, for each record | 174 | 20 |

It takes 16 bytes and a bit for each slot, whether the slot has a record or
not: 16 MiB for a bound of 4 GiB, of which memory is taken as slots are used.
The old one took more for a slot in use and nothing for the others. A pass
over the records looks at a bit for each slot and no longer at each slot's
record: with none, a freeze, a flush and a release take 100 us where they took
490 us. This is no measurement of the throughput; that is task 9.

**What else changed in the code**, none of it on disk:

- At the bound the plan was kept, the oldest cut was let go, and what only it
  needed was taken out of the plan (`unplan`). Now the part is planned again.
  The same cuts go.
- The free slots that a part takes are put in order, at most 256 of them, by
  an insertion sort: they are in order but for a few. A pass frees the
  highest slot first, so the lowest is taken first, as before.
- An error of a copy no longer comes out of the proved code with its cause.
  Nothing used it but the planted defect that fails the change.

**What the proof found.** No defect of the code. One of the first index, by a
test and not by the proof: its multiplier was the state's name as it is. A
name with a pattern, as the tests have, sent most blocks to seventeen buckets,
and a first write took 69 us. The name is mixed now. That a chain is short is
**not proved**: no contract speaks of time.

**What is not said.** Which free slots a part takes, beyond that they are free
and in order: that they are the lowest, so that runs are long, is only tested.
No rule of the note asks for it.

**Planted defects.** `COPY_FAILURE_FAILS`, `DISCARD_COPY_SKIPPED`,
`REPLACED_COPIES_FREED` and `ABANDONED_COPIES_FREED` were branches in what is
proved now. They are around it, in `state.rs`: the change returns an error, a
block's bit is set before the change plans it, and the records of the cut are
freed one by one. Their tests are as they were. ("Pull request 7" has what
became of the third since.)

**The solver.** `verus.sh verify` proves 741 functions in 27 s on four cores
(596 in 27 s before), and the slowest takes 2.2 s of its 10. Of the solver
seeds 1 to 8, seed 4 fails, on one function that this did not change:
`IntentMap::write_begin` of stage 1, which the sections above name too. It is
left as it is, since a change to it belongs in a commit of its own. CI runs
the default seed, which passes.

**The time of the defects.** There are 52 patches, seventeen of them new.
They took 64 minutes on the four cores that this was made on (one run). In CI
46 of them took 61 minutes in one job (2026-12-28). Since skyzfs/skyzfs#426 the
job runs in four parts.

**A patch may name more than one proof now.** Four of the older patches made a
second proof fail once the code was proved against the model: three of the
model's, and the one that moves a cut's `lo` in its word. `verus.sh defects`
asked that one proof fail and no other. A head may have a line `Proof: ` for
each function now, and exactly those must fail. The patches and their defects
are as they were.

**A comparison that no test needs.** `hole_of` asks that a cut's `lo` is 0. The
proof needs it, since the model says so, but with it left out every test of
`skyzfs-local` passes. A second whole cut held while the hole set holds would
show it. Whether there can be one is not settled here, so there is no patch
for it.

## Pull request 7: cuts

**The boundary.** Proved, in `state/cuts.rs` with the proofs in
`state/stores.rs`: a freeze (`freeze`), the end of a flush (`flushed`,
`flush_failed`), a release (`release`), and what they are made of: a map that
changes hands (`give`, `finish`), a cut that goes or changes its phase, a map
that is cleared once nothing names it, the hole set that is dropped once no
cut can read by it; the mark and the newest cut's state (`mark`, `set_mark`,
`newest`, `newest_cut`); and the list of the held cuts for the store (`held`),
with `is_whole_cut`. `Maps::weight` is proved too.

Not proved: `settle` and `take_up` as a whole, `abandon` and what calls it, and
`note` and `set_note` (8). They call the proved parts with a theorem's state
that is made up (`unproved`), so nothing is proved of those calls yet;
`TRUSTED.md` has the row. The discards are 10's: of the bits that move or go
with a map it is proved only that nothing else changes. That a map given on or
let go takes them with it is left to the tests, and leaving out either call
is still proved here.

**What is said.** Each operation leaves what the model's leaves: `after_freeze`,
`after_flushed`, `after_failed` and `after_release` in `state/spec.rs` are the
model's own functions, applied to what the region has. So the approved theorem
is about the code's cuts and no longer about the model's alone, for these
operations. Every store on the way leaves words that keep the rule of the
theorem (`keeps`), which is what a start after a death needs. The model has
neither the mark nor the newest cut's state, so what a freeze leaves of them,
and may leave between two stores, is said beside it: `frozen` from the store
of the count on (P52, P53), and before it they are as they were.
`went_from` says that nothing else changed: no other word of the region, in
memory only the index, the free slots, the discards and the count of replaced
cuts, and not the rule that the region is held to.

An operation that does nothing says so by the reason: the number is of no held
cut, or of one in another phase (P55). `release` says no in exactly that case.

**It is of every state at once.** An operation asks that there is a state of
the theorem that has this region and is at rest, and proves its result for
every such state. The region does not say what the image holds or what the past
was, so there is more than one. That there is one to begin with:
`a_begun_state_rests` in `state/stores.rs`.

**At rest nothing is left over** (`rests` with `nothing_left` and
`newest_known`). Each slot in use has a record that a held cut reads by (P56), a
cut waits only while one is being uploaded (P54), the hole set is there exactly
while a cut may read by it (P63), and the newest state is that of the last cut
made, while it is held (P53). A begin leaves that and each operation of 7 leaves
it again. In the first version it was missing: the operations were proved to do
the right thing, but to a state that could hold a copy nobody needed, or a cut
that waited for no one (review of skyzfs/skyzfs#427). Between two steps, and
before a start's repair, there is only `stands`. **8 has to prove that a start's
repair and a change leave the same.** `a_state_at_rest` in `state/stores.rs` has
it in the words of the rules.

**A failed flush.** `flush_failed` asks that the cut is in its flush, or held no
more (`may_fail`). The code does not look at the phase. Told that the flush of a
cut had failed after it had completed, it would let that cut go, and the next
one would wait with none being uploaded; the model does nothing there. The store
cannot do that (`TRUSTED.md` says why), so this is asked of it, and the code is as
it was. With a check in the code, a cut would stay whose flush had both completed
and failed, and which of the two is true nothing here can say. `flushed` and
`release` look at the phase themselves, and are proved to change nothing for a
cut in another one.

**What a death leaves** is said once more, for a reader of the statement and to
hold it: `a_death_among_the_cuts` and `a_death_in_a_freeze` in
`state/stores.rs`. The second has P52 in so many words: a mark of another state
stays, and the mark of the new cut's state is there or the newest cut has it.
A first version of the statement could be weakened with every proof still
passing, since a proof that asks less of the region is no harder. Two patches
do that now, and these two fail on them.

**Names.** `set_parts` of the model note's "by" column is `name` (a cut) and a
part of `finish` (the open map), and `owned` is `is_named`.

**New statements for the owner**, all in `state/spec.rs`, from "cuts come and
go" on:

- `alive`, `on`: the model's process at a moment.
- `weight_to`, `weight_of`, `stays`, `heir_stays`: which part of a map is kept
  (P59).
- `summed`, `plane_fits`, `tells`, `beside`, `keeps`, `held_to`, `stands`,
  `rests`, `like`, `went_from`: what lies in the region, at rest and between
  two stores, and what stays.
- `is_of_entry`, `entry_of`, `is_numbered`, `entry_has`: the entries of the
  held cuts.
- `state_words`, `words_in`, `words_of_state`, `double`, `mark_of`,
  `newest_of`, `newest_is`, `beside_double`, `chosen`, `doubling`: the mark and
  the newest cut's state.
- `rests` has `newest_known`, `in_use`, `holes_needed` and `nothing_left`: what
  there is between two operations.
- `next_after`, `uploaded`, `after_freeze`, `after_flushed`, `after_failed`,
  `after_release`, `is_in`, `frozen`: the operations.
- `HeldCut::tells`, `tells_all`: the list for the store.
- `can_count`, `may_go`, `may_fail`, `may_release`, `may_freeze`: what the operations ask.

No approved line changed: `cuts/spec.rs`, `cuts/rule.rs`, `cuts/model.rs`, and
what `state/spec.rs` had, but for its head text and its list of imports. In the
proofs of the model (`cuts/proof.rs`,
`cuts/stores.rs`, `cuts/takings.rs`) the lemmas are visible in the crate now,
and two of them say two things more that they had proved.

**New rows in `TRUSTED.md`.** What the callers in the store give (`may_go`,
`may_fail`, `may_release`, `may_freeze`), A6 among it, and the type of a pool's state,
which is of `skyzfs-uberblock` (`PoolState`).

**What else changed in the code**, none of it on disk: the functions name a held
cut by its entry and no longer look it up by its number at every step, and a
few loops are spelled out where the pinned `vstd` has no contract for an
iterator. The stores and their order are as they were: the
unit tests of `inplace::state` make 9.5 million stores into regions in memory,
deaths at every store among them, and word, value and order are the same before
and after (2026-12-28, one run of each). They differ only in the test that
plants the defects, where some of the defects go in another order now.

**Planted defects.** Six were branches in what is proved now. `FREEZE_SPLIT` and
`MAP_NOT_CLEARED` are planted in the region now, which gets the stores
(`inplace/state/planted.rs` in `skyzfs-local`: the count first, or a map's
zeros left out). `REPLACED_AT_INSTANT`, `DISCARD_NOT_FROZEN`,
`REPLACED_MAP_DROPPED` and `REPLACED_COPIES_FREED` go before or after the proved
function (`state/planted.rs`), under the feature alone. Their tests are as they
were, and pass. `GIVE_NO_MASK`, `D_BY_C_SUMMARY` and `D_NOT_CLEARED_AT_LET_GO`
are still branches in `state/discard.rs`, whose functions are proved only not to
touch anything else; 10 moves them out.

**Mutations.** Eighty-two edits of the code and of the statement were tried, one
at a time, the patches' own among them. All but three make a proof
fail. Two of the three leave out the call that moves the discards of a map or
the one that clears them, which 10 is to prove. The third leaves out a `finish`
of the heir before it takes a map: there is nothing to finish, by the shape of
the region, and the code was so before.

**Two that CI does not keep.** A failed flush with a newer cut held (P22): the
contract rules it out now, so no proof looks at what the code does with it. And
which part of a map is moved (P59, CS311): the proof fails on the wrong one, but
no test does, and a patch has to name a test. A form of patch for a defect that
only the proof notices would keep the second. That is for a pull request of its
own.

**For 8:** that no abandoning is half done in a state at rest (P40) is carried
to pull request 8. `TRUSTED.md` names what else is not proved to leave `rests`:
`abandon_uploading`, `abandon_all` and `abandon_all_present`, and
`hold_present_only(true)` after `take_up` (model note §3.1).

**For 10:** patches that leave out `take_discards` and `let_go_discards`. Both
are proved today, as said above; once the discards are, both must fail.

**The patches.** Sixteen are new, 68 in all: twelve defects of the code, each
noticed by a proof and a test, and four of the statement. Five of the older
patches make one to three more proofs fail now, since the code proved here rests
on the same constants or the same step of the model. Their heads name these;
the defects and their tests are as they were.

**The solver.** `verus.sh verify` proves 881 functions in about 70 s of solver time
(741 in 27 s before), and the slowest takes 5 to 6 s of its 10, on a runner
too. The solver seeds 1 to 8 pass, seed 4 among them, which failed in stage 1's
`write_begin` before this. Twelve functions of `state/cuts.rs`, `begin_marked`
and `release_leaves` have a solver of their own (`spinoff_prover`). Without it
an edit of one function made others run out of their limit, and
`verus.sh defects` would have named them too.

**The time of the defects.** Each patch proves the whole crate, so each takes
longer now: 65 patches took 111 minutes on the four cores that this was made
on (one run), the longest 2 min 13 s. Four jobs would come close to their limit
of 30 minutes or pass it, so the list in `ci.yml` has eight now. With 65 patches
the slowest of them took 18 minutes for its 9 on a runner (at add7f8c3,
2026-12-29). Three patches came after that.

## Pull request 8: bound and repair

**The boundary.** Proved, in `state/bound.rs` with the proofs in
`state/lemmas.rs`: `change` as a whole, the giving up of a cut (`abandon`), of
the one being uploaded (`abandon_uploading`) and of all (`abandon_all`,
`abandon_all_present`). In `state/repair.rs` with the proofs in
`state/starts.rs`: `take_up` as a whole, its step to version 4 among it, and
`note` and `set_note`. Not proved: what a cut reads and the listings (9), and
the discards and the promotion (10).

**What is said.** `after_abandon` and `after_start` are the model's own
functions, as for the operations of 7. A change is a list of steps
(`Turn::goes_to`, `leads`), and there is no other: the oldest cut goes only
where a part does not fit under the bound, and the newest only where a copy
failed that a held cut reads. A copy fails only in a part that fits (`fits`), so
the newest never goes where the oldest has to. (The review of skyzfs/skyzfs#428
found that the statement did not say so; the code did it already.) So P45 is said by what the steps are. A start
leaves the model's start for every state that it may have found (`taken_up`),
and between any two of its stores the words are as `starting` says.

**What holds at rest, and where it is said.** `rests` has all of these. A begin
and a start leave them, and each proved operation leaves them again.

| Rules | Said by |
|---|---|
| P1, P37, P48 | `laid_out`, in `ready` |
| P10, P15 | `indexed`, in `ready` |
| P7 to P9, P16, P17, P20, P30, and P54's order by age | the rule of the theorem, in `stands` |
| P18, P19: no map in two parts, and one that nothing names is clean | `rest` in `cuts/rule.rs` |
| P27, P40: no cut half given up, and the count | `tallied`, new in 8 |
| P44: the version | `versioned`, new in 8 |
| P51, P64 for what is noted | `noted_right` |
| P53 | `newest_known` |
| P54's last sentence, P56, P63 | `nothing_left` |

Three are no part of it. The slots in use may be more than a bound that a later
start is given, so P11 is said of each step of a change (`crowded`, and
`went_on`). The mark may be the newest cut's state, if the store sets it so:
that a freeze and a start clear it is said of these two (P29, P52). P42 and
P69 are of words that `went_from` says no operation changes.

**The order of a start's stores** is now: the token; the note's zeros and the
version; the newest cut's state, and then the mark; the entries that were not
counted; the taking, and the parts it left; the count of a cut half given up;
the flush that the start's sync completes; the next upload; the maps, the
records and the holes. Three things moved.

- *The newest cut's state* went before the entries that were not counted, which
  came first. It is of a counted cut that is held, and those entries are neither.
- *The mark* is cleared right after it, and no longer after the next upload.
  Nothing in between reads either.
- *The count of a cut half given up* comes after the parts of each map are one,
  and no longer before. That joins maps and lets no cut go, so whether the cut is
  gone is the same before and after. It still comes before the flush: a cut that
  is replaced there was not given up, and must not count.

The proof has every one of these stores: what lies in the region after it keeps
the rule of the theorem, by which each held cut reads right, and what the last one
leaves is the model's start. The loops of `settle` over takings and over waiting
cuts are gone: the shape of the region allows one of each. Tested by
`a_start_lost_at_any_store_leaves_the_next_one_to_finish_the_same`, new, with a
death at every store of seven operations and then at every store of the start.

**The store tells the state first whose it is.** `take_up_cut_state` called
`hold_present_only` after `take_up`, and calls it before now. It makes no store:
it says in memory whether the volume is a `cache` one, and by that the repair
decides which copies a held cut needs. So the repair of such a volume's state
may free a copy that it kept before, and that a later pass over the records
freed. It is one that no cut reads: a whole cut of a `cache` volume holds the
blocks of its map and no other (P51). A start after a death says it again before
its own repair. This settles model note §3.1's `hold_present_only(true)` after
`take_up`. Tested by
`a_cache_volumes_start_frees_only_the_copies_that_no_cut_needs`, new, which starts
by the same function as the store (`take_up_of`), on a state made by hand: I know of no way for the store to make a copy that only the older
order kept.

**What is assumed of a start** has a row of its own in `TRUSTED.md`: `found`. That
the next start finds a state as `found` says after a death at any store is not
proved in one piece. In particular, `starting` does not say which cuts are held
between two stores of a start, as `keeps` does not for the operations. **A cut
that was half given up when a start died**: proved is that a start which ends
counts it once if it is gone and not if it is held (`given_up`), for whatever it
finds; and that at each store in between the word has the old count with the
entry, or the new one without. Not proved is that the next start, after a death
in between, comes to the same number: that a cut found gone there was gone for
having been given up. The new test above shows it for a death at every store of
the start, after one at every store of a giving up. Pull request 11 gives the
region one rule for all.

**Statements for the owner**, in `state/spec.rs`, approved 2026-12-30 (the log).
Changed: `rests` has `tallied`,
which every operation has to leave now. New: `versioned`, `tallied`,
`abandoned_in`, `after_abandon`, `is_held_as`; from "a cut is given up" to the
end of the file `but`, `abandoning`, `abandons`, `may_abandon`, `went_without`,
`fits`, `Turn` with `goes_to`, `now`, `gave_up`, `may_change`, `open_to`, `rule_beside`,
`starting_over`, `may_start_over`, `started_over`, `gives_up_all`,
`gives_up_next`, `part_to`, `end_of`, `is_read`, `follows`, `leads`, `found`,
`has_room`, `renewed`, `own_stays`, `after_takings`, `after_start`, `given_up`,
`newest_due`, `mark_due`, `settling`, `starting`, `may_take_up`, `taken_up`,
`starts_with`, `has_note`, `notes`, `keeps_note` and `noted`. In the model
(`cuts/model.rs`) `settle` is in two parts and `give_up` has a name; what they
do is the same. `cuts/spec.rs` is as it was.

**The size, ahead.** The cut state is at 6539 lines to 1547, or 4.23. A forecast
for the end of 11, not a measurement: about 430 lines of product are left to
prove, 300 of them for 9 (what a cut reads, the listings, what `state/maps.rs`
passes on) and 130 for 10. 11 proves no product, only one rule for the region
and that a start finds what `found` says.

| | 9, a line | 10, a line | 11, lines | Total |
|---|---|---|---|---|
| Low | 3 | 4 | 500 | 4.28 |
| Middle | 4 | 5 | 850 | 4.67 |
| High | 5 | 6.4 | 1200 | 5.09 |

The parts so far had 2.02 (5), 4.80 (6), 4.09 (7) and 6.48 (8). 9 changes
nothing in the region, so it has no states between two stores, and I take it to
be cheaper than 6 to 8; 10 has them again. The lines of 11 are a guess with no
part to compare. **So the total probably stays below 5.00, but may pass it.**
There is room for about 3,350 more lines. If 9 and 10 cost as much a line as 8,
and 11 as in the middle row, it is 5.15. My first estimate of 8 was 4.6 a line,
and it was 6.48. The figure is to be counted again after 9.

**The patches.** Nineteen are new, 87 in all: sixteen defects of the code, each
noticed by a proof and a test, and three of the statement. The three are noticed by
three of four lemmas that say what is proved in the words of the rules: why a cut
goes in a change, where a copy fails, and what a start leaves. `waits-with-none-uploading.patch` is
written anew, since its line moved to `flush_done`. Five of the older patches
make one to six more proofs fail now, and their heads name these. One of the
five, the mark's selector over the count of the cuts given up, has another test:
a start clears the mark before it counts now, so the older test does not see it.

**Mutations that no test notices.** Twenty-four edits of the code of 8 were tried,
one at a time, the patches' own among them, and each makes a proof fail. Seven of
them fail no test of `inplace::state`, so they are no patches: the note's zeros
after the version; the repair before the token; the note's first word last; the
count of a cut half given up after the flush; the mark left as it is at a start;
the last map not cleared at a start; and, for a failed copy, a cut that reads the
block let go in place of the newest.

**The time.** On a runner `verus.sh verify` proved 1002 functions in 80 s of
solver time, the slowest in 4.4 s of its 10 (one run, at 31b3aee8). A development
machine that was slower took 107 to 135 s for them, and 6 to 9 s for the slowest.
The list of the planted defects in `ci.yml` has twelve jobs now, not eight: with
85 patches they took 12 to 21 minutes of their 30 in the same run, with seven or
eight patches each. Eight jobs would have up to eleven.

**What the gates missed.** A build of the whole workspace always has the feature
`planted-defects` of the proved crate, through the tests of `skyzfs-local`. So a
field that only a planted defect reads is no warning there, and is one where CI
builds `skyzfs-ublk-sys` by itself. The gates run here are now the commands of the
jobs `lint`, `test` and `unit-arm64`, word by word.

**A proof that was not steady**, `first_in_word` of the maps (stage 1), ran out of
its limit after an edit in another file, and here with one solver seed of twelve.
It hides what it does not need now, and passes with seeds 1 to 14.

## Pull request 9: reading

**The boundary.** Proved, in `state/reads.rs` with the proofs in
`state/lists.rs`: `read`, `map`, `map_from`, `slice_from`, `changed_after`,
`figures`, and what they use. In `state/discard.rs`: `discarded`,
`discarded_in` and `with_discarded`. All of `state/maps.rs`: what it passes on to
the maps of stage 1, and the listings. In `state.rs` `read_from`, which is `view`
but for the words of a refusal. Not proved: what a discard notes (`discard`), what
the operations do with the discards, and the promotion (`whole_held`,
`hold_every_block_if_whole`, `whole_cuts_vouched`, `vouch_whole_cuts`), all of
them for 10.

**What is said.**

- `read` answers what the theorem allows (`answers` in `cuts/spec.rs`) for the
  state as it `looks`: the region, the kind of volume, and the discards that are
  noted in memory. It says `None` exactly where no such cut is held.
- A list has each block of a set once and in order (`lists`), and a part of a list
  as many as the limit allows and the one after them (`lists_first`).
- A slice (`slices`, `is_slice`) names each block that is read, each run of
  zeros and each run of discards, up to where the next one begins. It is full if
  there is a next one, and that one begins later. A run of zeros ends only where
  P61 lets it.
- `changed_after` names exactly the words that have a block of the open map or of
  a newer held cut's (`changed_since`, `lists_words`). It says "anything" where
  the whole volume counts as changed since, or a map's number is out of range,
  which the shape of a sound region rules out.
- The figures (`figures_of`).

**The rules in their own words.** The contracts speak of maps and lists, so four
lemmas in `state/proof.rs` say what follows from them, and fail if a contract is
made to say less:

| Lemma | Rules | It says |
|---|---|---|
| `a_read_is_right` | P30, P32, P64 | Between two operations each answer of `read` is right, as the table of the model note §2.1 has it |
| `a_slice_says_what_a_read_answers` | P31 | A block is listed to be read exactly where `read` says `Image` or `Copy`, and lies in a run exactly where it says `Zero` |
| `slices_of_two_turns_are_of_one_cut` | P43 | Whether zeros, or "as before", is right for a block depends on the cut's entry, its instant, the base and whether it is whole alone. That these are the same at a later turn is assumed, not proved |
| `a_word_not_named_did_not_change` | P33, P62 | A block in no word that `changed_after` names holds what it held at the cut's instant. The store asks this of the cut that was just uploaded, while it is held, and then clears the bits of the intent map |

**What is not proved in one piece, and who takes it.** Rows in `TRUSTED.md`.

- *The discards in memory are the theorem's*, and their summary names every word
  of theirs that is not zero (`plane_summed`). `a_read_is_right` and the lists ask
  for that. 10 carries both through the operations.
- *No record lies in a slot past 32 bits* (`in_reach`). `read` gives a slot in 32
  bits. A change never records a copy past that, which is proved of the part that
  copies, and no statement on the region says it. It belongs in the one rule of 11.
- *P43 in its strong form*: that what the uploading cut's map holds does not change
  while it is held, and so that slices read in different turns add up to the cut.
  Proved is that each slice is right when it is read, and that the next begins
  where it ended. The third lemma assumes that the cut, its instant and the base
  are as they were.
- *P39*, that slices go over the map and the hole set once, is a count of loads.
  No contract speaks of cost, and its tests stay.

**What else changed in the code.** Every answer and every list is what it was. Nothing on disk is touched.

- The listings go by one look per word (`first_in` of stage 1, and
  `Maps::rest_of_word` beside it). Before, they made a list of words of each map,
  sorted it and took out what was there twice. One run each on a development
  machine: the words of a map of 2^26 blocks with a block in every word took 70 ms,
  and 66 before. A list of blocks: "The cost of the lists", below.
- The figures of the copies and of the bound stop at the largest number, and did
  overflow. Neither can come near it.
- The debug assertion that the region holds the maps was in every call of
  `state/maps.rs`. The proved callers do not need it. It is now in the two that
  are not proved, `discard` and `hold_every_block_if_whole`.
- `SLICE_DISCARDS_UNCOUNTED` was a branch in `slice_from`, and is planted around it
  now (`slice_from_planted`).

**The cost of the lists** (the review of #429). As first pushed, the lists took one
look a block, and that cost in two ways that no test noticed:

- A cut of its own changes that has many discards and few writes: each slice looked
  for the next changed block up to the volume's end. Over a volume discarded whole,
  in slices of 64 blocks, those looks alone made 2.1 million loads at 4 GiB and 33.6
  million at 16 GiB. `with_discarded` looks in both over the same `RUN_LOOK` blocks
  now, and goes on only when neither has more there. That bounds the discards' side
  too, where the writes are many. All loads of the slices at 16 GiB: 9.2 million, and
  42.6 before; at 4 GiB a quarter of that. What is left is two loads for each block
  that a slice names.
- A dense map: 257 blocks in five words took 514 loads, and take 15 now, three a
  word. The code before pull request 9 took six, by the reviewer's count. A list of 256 blocks next to
  each other took 10.4 us and takes 0.7; with one block a word it took 15 us and
  takes 17 (the best of 200, one run).

No contract speaks of cost (P39), so a test counts the loads of each:
`the_slices_of_a_discarded_volume_read_the_map_once_over` and
`a_list_of_a_dense_map_reads_its_words_and_not_its_blocks`. Both failed on the code as
it was. The loads of the discards' side are not counted: they are not in the region.

**New statements for the owner**, in `state/spec.rs` from "what a held cut reads,
and the lists of it" on: `lists`, `at_most`, `lists_first`, `in_runs`, `are_runs`,
`blocks_in`, `to_read`, `saved`, `found_in`, `has_one_of`, `lists_words`,
`newer_has`, `changed_since`, `least`, `Parts::maps`, `Read::it`, `slices`; of the
state `is_read_from`, `noted_discards`, `looks`, `plane_summed`, `listable`,
`in_reach`, `volume`, `holds_blocks`, `discarded_blocks`, `carried`, `either_found`,
`is_slice`, `is_whole_run_of_zeros`; and `maps_of_plane` and `figures_of`. **No
approved statement is changed**, and `cuts/spec.rs` is as it was. In `TRUSTED.md` one
row is new (what reads the cut state from outside), and one place that the verifier did
not look at is gone (`impl Maps`).

**The size, ahead.** The cut state is at 7514 lines to 1930, or 3.89. 9 alone
is 975 to 383, or 2.55: it has no states between two stores, as I took
it to, and it cost less than the 3 a line of the low row. What is left, a forecast
and not a measurement: about 75 lines of product, all for 10, which also has to
say what the operations do with the discards. That product is counted already. So
the lines of 10 are given as a sum, not by the line.

| | 10, lines | 11, lines | Total |
|---|---|---|---|
| Low | 300 | 500 | 4.15 |
| Middle | 600 | 850 | 4.47 |
| High | 1000 | 1200 | 4.84 |

**So the total should stay below 5.00.** There is room for about 2,500 more lines.
The lines of 11 are still a guess with no part to compare.

**The patches.** Nineteen are new, 106 in all: sixteen defects of the code, each
noticed by a proof and a test, and three of the statement, each noticed by one of
the four lemmas. Of the older ones, the 22 that change a constant of the
layout, a statement or the model were run again. In each the named proofs fail and
no other, so no head changes. The review's change to the lists took one patch to be
written again (`merge-loses-a-discard`) and added two
(`look-goes-on-past-a-discard`, `block-past-the-end-listed`). `ci.yml` runs them in
fourteen jobs now, not twelve, so each has 7 or 8 as before.

**Mutations that no test notices.** Thirty-four edits of the code of 9 were tried, one
at a time, the patches' own among them, before the last changes to the lemmas. One
did not compile. One verifies, and changes no answer: a test in the merge of two
lists that the rest of the condition makes needless. Each of the others makes a proof
fail. Two of those fail no
test: `discarded` and `discarded_in` that look at the first part of a map alone.
A map with discards is in two parts only inside an operation, and a death takes the
discards, so no test can see it there. Of the lists as they are since the review six
edits were tried. Tests notice each. One, a look up to the volume's end, verifies: it
costs loads and changes no answer.

**The tests.** Three defects that no test noticed (the reviewer's list) have one:
CS272 (`the_words_changed_after_a_cut_are_of_every_newer_map`, with a death at every
store of a giving up), CS187 (`the_bound_in_force_is_no_more_than_the_room_for_records`),
and CS305 (a limit of 0, in `a_slice_counts_the_discarded_blocks_in_its_limit`).
Two more tests ask for more, for mutations that they let pass: words next to each
other in `the_words_set_in_several_maps_are_those_not_zero_in_order`, and runs of
discards that are joined in `slices_over_a_long_discard`.

**The time.** On a development machine with four cores `verus.sh verify` proves 1090
functions in 89 s of solver time, the slowest (`twin_release`, of 7) in 5.4 s of its
10, and none of 9 is among the five slowest. Before the review of #429 one run gave
1081 functions and 64 s, with 4.8 s for `twin_release`, which has not changed since,
so part of the difference is the machine. Of the new proofs, those of
`state/lists.rs` pass with 12 solver seeds at a fifth of the resource limit, and those of
`state/reads.rs`, `state/discard.rs`, `state/maps.rs` and `state/proof.rs` with eight
seeds at two fifths. The lists as they are since the review pass with eight seeds at two
fifths, with all of `state/lists.rs` and `maps.rs`.

**A proof that was not steady.** `same_now`, that a block that did not change after a
cut is as it was then, passed with ten seeds and failed under a patch that has
nothing to do with it. It is in two parts now. The planted defects found it: the patch's
named proofs failed and one more.

## Pull request 10: discards and promotion

**The boundary.** Proved, in `state/discard.rs` with the proofs in
`state/plane.rs`: `discard`, `clear_discards`, and what the other operations do
with the discards (`take_discards`, `move_discards`, `let_go_discards`,
`clear_written`). In `state/promote.rs`, which is new: `next_is_whole`,
`whole_held`, `hold_every_block_if_whole`, `whole_cuts_vouched` and
`vouch_whole_cuts`. With this each function of the cut state has its contract, but
for `view`, which only gives a refusal its words. What is left for 11 is the one rule
of the region.

**What is said.**

- *The discards in memory are the theorem's.* `stands`, which each operation keeps, says
  so now, and that the summary of the plane names each word of theirs that is not zero.
  So a taking, a map let go and a write are held to the model's `take_discards`,
  `let_go` and `clear_written`, which the theorem was proved of. `a_read_is_right` no
  longer asks for it. The row of `TRUSTED.md` on it says so no more.
- A change leaves no discard on a block that it wrote (`forgot` at its beginning and
  after each part, and the contract of `change` at its end).
- `discard` (`noted_more`) notes the blocks of its range that lie in the volume, in the
  open map and nowhere else, and says how many they are. In a `cache` volume's state it
  notes none.
- `clear_discards` (`forgot_all`) leaves none in any map, whatever cuts are held.
- `whole_held` (`waits_for`) names the oldest held cut that is whole, or the newest one
  where only the open epoch is.
- `hold_every_block_if_whole` (`filled`) puts every block into the open map if no cut is
  held and the open epoch is whole. If not, no word changes. Nothing else changes in
  either case. Between two of its stores the open map has what it had, and more
  (`filling`).
- `vouch_whole_cuts` (`said`) changes its one word from 0 to 3 or back, and leaves the
  word of a hole set as it is.

**The rules in their own words**, five lemmas in `state/proof.rs`:

| Lemma | Rules | It says |
|---|---|---|
| `a_discard_is_of_the_open_map` | P34, P51 | Each held cut has the discards that it had, and the next one those of the range more, unless the volume is a `cache` one |
| `what_is_noted_was_free` | P35, P36 | A block that a held cut has as discarded was free at the cut's instant, also where the cut took the map of an older one. A map that nothing names has none |
| `a_fill_keeps_the_rule` | P67 | A death while the open map is being filled finds the theorem's rule kept |
| `a_fill_changes_the_open_map_alone` | P70 | A fill changes no word of the region but the open map's, the summaries of the other maps among those it leaves |
| `the_kind_may_change` | P68 | With every block present, `whole_held` naming none and the open map filled, the state keeps the rule as a `complete` volume's too. Each held cut gives the same answers either way and reads the same content. A next cut that counts the whole volume has every block by its map |

**What is not proved in one piece.** Rows in `TRUSTED.md`.

- *P68 after that moment.* The lemma is of the moment when the kind changes. That it
  stays so is the theorem's part, which holds of a `complete` volume from there on. That
  the caller asked, filled and vouched in that order, with every block present, is A17
  and A18.
- *The last part of P69*: that after a begin nothing but `vouch_whole_cuts` and the drop
  of the hole set stores the word. The other operations' contracts leave that word of
  the region open, among those that tell of cuts and of the hole set. Which of the four
  meanings the word has they do say, but 0 and 3 mean the same to the theorem. The rule
  of 11 can say it.
- *One store and not two* in `vouch_whole_cuts`. That there is none where the word says
  already what it is to say is proved: a store needs the region's rule to allow it, and
  `may_vouch` says so of the one alone that changes the word. That the same store is not made twice is left to the tests, which count.

**What else changed in the code.** Every answer is what it was, and nothing on disk is touched.

- *What a list reads of the discards* (the review of #429). For each word that a list has
  from the changed blocks, `with_discarded` looked in the plane up to the end of the stretch
  of 4096 blocks. Now it looks up to the end of that word, or of the stretch if there is
  none. A list of 64 written blocks, one a word, each discarded before it was written, read
  2144 words of the plane and reads 128. The test
  `a_list_of_written_blocks_reads_each_word_of_the_plane_once` counts them, by a
  counter in `Plane::load` that is there with the feature `planted-defects` alone, and
  fails with the old look. No contract speaks of cost, so the old look has no patch: the
  proof holds with it.
- The passes over the plane call `move_into` and `clear` of stage 1, which go by the
  plane's own summary (P36).
- **No defect is planted in proved code any more.** Four of the discards were
  branches in `state/discard.rs`. `state/planted.rs` plants them around the operations
  now, by the same flags, so the tests and the rigs' `serve --plant` find them as before.
- Two debug assertions and a look at the map's number are gone. The proof has them.

**New statements for the owner**, in `state/spec.rs`: `discards_in`, `noted_open`, `forgot`;
under "a discard" `is_planted`, `noted_more`, `forgot_all`; and under "a promotion"
`is_waited_for`, `waits_for`, `is_to_fill`, `filling`, `may_fill`, `filled`,
`is_vouched`, `vouched_as`, `may_vouch`, `said`. `lo_after` moved there from
`state/stores.rs`.

**Changed statements that were approved.** Each says more than it did:

- `stands` (of 7): with `plane_summed`, and the discards in memory are the theorem's.
- `Turn` (of 8) has the first block of the change (`first`), and `goes_to` says of the step
  that takes discards back which ones go, where it said that the plane alone changes.
- `noted_discards` (of 9) is by way of `discards_in`, and says what it said.

`cuts/spec.rs` is as it was.

**The size, ahead.** The cut state is at 8164 lines to 1991, or 4.10. 10 alone is 650
to 61, just above the middle row of the last forecast (600). 11 has next to no
product of its own, so its lines are given as a sum again. They are a guess, with no
part to compare.

| | 11, lines | Total |
|---|---|---|
| Low | 500 | 4.35 |
| Middle | 850 | 4.53 |
| High | 1200 | 4.71 |

**So the total should stay below 5.00** at the end of 11, with room for about 1,780
lines.

**The patches.** Nineteen are new, 125 in all: fourteen defects of the code, each noticed
by a proof and a test, and five of the statement, each noticed by a proof, four of them
by a lemma of the table above. Among the fourteen are the two that leave out
`take_discards` (`discards-not-taken-over`) and `let_go_discards`
(`discards-of-a-map-let-go-stay`), which nothing in the proofs noticed until now. Four
older ones did not apply any more and were written again, with the same defect each. Of the
older ones, 98 had their proofs run again. Two heads name more proofs now, since 10 proves more
from what the patch takes away: `statement-lets-a-copy-stay` and
`model-discards-unmasked`, where the code's own proof fails now and not the model's alone.
`ci.yml` runs them in sixteen jobs now, not fourteen, so each has 7 or 8 as before.

**What a patch found.** The one that lets a promotion pass over a held cut where the open
epoch alone is whole (`statement-lets-a-promotion-pass-the-open-epoch`) went unnoticed at
first: `the_kind_may_change` spoke of the next cut's blocks only where no cut is held. It
speaks of every state now, and fails.

**Mutations that no test notices.** Sixteen more edits of the code of 10 were tried, one at a
time. Fifteen make a proof fail. The sixteenth is the old look into the discards,
which verifies, and which the test of its cost notices. Three of the fifteen fail no test:

- A change without the first of its two calls that take back the discards of what is
  written. The second one, after each part, takes the same ones, and no cut is frozen in
  between, so no answer is another.
- `clear_written` that leaves the open map's second part alone (CS279). The open map has
  two parts only inside an operation, or after a death, which takes the discards.
- `whole_held` that names the newest whole cut and not the oldest. Two whole cuts are
  not held at once (CS317).

**The tests.** Four are new: the count of what a list reads, above, and one each for defects
of the reviewer's list that no test noticed: CS275
(`a_discard_notes_its_range_up_to_the_end_of_the_volume`), CS273 and CS339
(`a_cache_volumes_state_notes_no_discard`), and CS290
(`clearing_the_discards_takes_those_of_the_held_cuts_too`).

**The time.** On a development machine with four cores `verus.sh verify` proved 1129
functions in 71 s of solver time, the slowest (`twin_release`, of 7) in 3.7 s of its 10,
and none of 10 is among the five slowest. `change` (of 8) says more now, and takes 2.8 s.
With eight solver seeds at two fifths of the resource limit, the files of 10
and those that it changed (`state/plane.rs`, `state/discard.rs`, `state/promote.rs`,
`state/lemmas.rs`, `state/bound.rs`, `state/proof.rs`, `state/stores.rs`) pass, but for one
proof with one seed (`a_new_plane`). That was written again, and all of `state/plane.rs`
passes with twelve seeds at a fifth.

After the review of #430, which found that a fill could change the summaries of other maps,
the crate proves 1131 functions.
