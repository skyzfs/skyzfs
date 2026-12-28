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
| 8 | Move and prove the cut state, planted patches | coding | started 2026-12-25. The statement `state/spec.rs`: approved by the owner 2026-12-27, for version 4 as at 1acd3152. What pull request 6 adds to it is not yet approved ("Pull request 6", below) |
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
  as it was at 37c80cb8, as the lead reported it. Version 4 of the region
  came after that with skyzfs/skyzfs#416 ("Version 4", below, has each
  change). **The owner approved the statement for version 4 as well**, as it
  was at 1acd3152, on the same day, as the lead reported it.
- 2026-12-28: pull request 6 of the stage, "records and change" ("Pull
  request 6", below). It adds statements to `state/spec.rs` and changes one
  line of an approved one. **Both wait for the owner.**

## The cut state, proved part by part

`src/state.rs` moved as it was (skyzfs/skyzfs#413), and each pull request
from here on takes `verifier::external` off what it proves. What is left is
in `TRUSTED.md`, "Words in the source".

| Pull request | Rules of the note, §3.1 | Spec and proof lines | Product lines | Ratio |
|---|---|---|---|---|
| 5: layout, begin, check | P1, P3, P4, P37, P42, P44, P46, P47, P49 to P51 for a begin, P63, P65 and P69 for a begin; P2 for the functions that are proved; P5 but for the order in `take_up`; P48 but for the bound in force | 774 | 383 | 2.02 |
| 6: records and change, with what 5 has | P7 to P10, P12, P15 and P38; P6, P11, P45, P56, P57 and P58 for a part of a change or a pass over the records; P48 in force there | 2780 | 801 | 3.47 |

Counted as `fip-0001-phase1-gate-lines.py` counts, on the files of the state
between `verus! {` and its end (`state.rs`, `state/maps.rs`,
`state/discard.rs`, and from 6 on `state/records.rs` and `state/index.rs`),
and on `state/spec.rs`, `state/proof.rs` and, from 6 on, `state/steps.rs`
whole. With the constants and types counted as product it is 774 to 468, or
1.65, for 5, and 2780 to 953, or 2.92, for 6. The limit is 5.00. What 6 alone
adds is 2006 lines to 418, or 4.80. The 121 lines that it adds to the proof of
the model, `cuts/proof.rs`, are not in these: that proof is counted apart.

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
freed one by one. Their tests are as they were.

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
