# FIP-0001 stage 2: the write model, the theorem, and the three lists

| | |
|---|---|
| Status | Proposed. For review, then the owner's approval, before any proof is written ([`fip-0001-verus.md`](fip-0001-verus.md) §6) |
| Covers | The cut state: `crates/skyzfs-local/src/inplace/state.rs` with `state/discard.rs` and `state/maps.rs`, read at ee614f00 |
| Contains | §1 the model of the writes, §2 the theorem, §3 the lists, §4 what moves, §5 size, §6 risks, §7 questions |

**In short**

- **The theorem.** After a death at any store, and in the middle of any
  write, every held cut reads as the volume was at its instant.
- **The lists.** 40 rules proved, 12 assumed, 10 checked.
- **Nothing that the theorem needs inside the module was found that cannot
  be proved.** So the stop rule of §6 does not apply today. The theorem
  also needs 12 things from callers and from the machine. They cannot be
  proved here, and §6 leaves them to §4.3 and §4.4: they are the assumed
  list, and the owner approves them with it.
- **One defect was found while writing this**, too far away to meet in
  practice: a record of a copy keeps its cut numbers in 32 bits. From cut
  4,294,967,295 of one state on, a held cut can read wrong content (§3.4).
- **Nine rules were broken on purpose and no test failed** (§3.4). Three more
  have no test: A5, A12 and C9.

Words marked *(inference)* were reasoned out and not checked by a run.

Terms: a **cut** is a state of the volume that is held until it is
uploaded. Its **instant** is the flush that froze it. The **image** is the
file with the volume's content now. The **copies file** has the old content
of blocks that were overwritten while a held cut still needed them, one
block to a **slot**. A **record** says which block a slot holds and for
which cuts. A **map** has one bit for each block that changed. The **open
map** is the one that new changes go to. The **region** is the memory, kept
over a `kill -9`, that has the maps, the records and the list of cuts.

## 1. The model of the writes

### 1.1 What is written, and by whom

| What | Written by | How |
|---|---|---|
| Region | One thread, the queue's, which owns the store and the cut state by `&mut` | A 64-bit release store into locked tmpfs pages |
| Copies file | The same thread, inside `CutState::change` (`Copies::write_copies`, `inplace.rs`) | A blocking `pwrite`, direct I/O. The call returns before the record is stored |
| Image, by a write | A pool of threads, eight by default (`inplace/pool.rs`) | A blocking `pwrite`, direct I/O. It is pushed to the pool after `change` has returned (`InPlace::write`) |
| Image, by a write of zeros | The queue's thread (`InPlace::write_zeroes`) | The same |
| Image, by a `cache` volume's fill, eviction and take-up | `inplace/cache.rs`, `inplace/evict.rs` | Only blocks that are absent, or that no held cut needs from the image |

The uploader runs on a thread of its own, but it touches neither the cut
state nor the files: it asks, and the queue's thread answers between two
requests (`crates/skyzfs-upload/src/queued.rs`). There is no other reader
beside the daemon today.

### 1.2 Which writes have ended, and what a death leaves

| Write | Ended without error | Under way, failed, or cut off by `kill -9` |
|---|---|---|
| A store into the region | Whole | A store is done or not done, never half. Those done are the first *n* that the thread made, in order |
| A copy | The slots hold the data, whole | **The slots of that write may hold anything**: old, new or torn, at any size of piece. No other slot changes |
| A write of the image | The blocks hold the data, whole | **The blocks of that write may hold anything.** No other block changes |

Two consequences, and they are the whole of what the proof has to respect:

1. A slot is written only while no record names it. The record is stored
   after the copy has ended.
2. No held cut may need the image at a block that is being written, or that
   a death may have left half written.

After a `kill -9` the image and the copies file hold what the kernel had
taken. They do not change again until the next instance writes them
*(inference: a blocking `pwrite` that is under way holds its thread, and so
the process and its lock, until it is done)*. The driver then gives the
unanswered requests to the next instance, which starts each from the
beginning, `change` included.

**A power cut, or a new boot, is outside the theorem.** The region is on
tmpfs and is gone, and one that is somehow found names another boot and is
refused (`CutState::check`). The state is begun anew: whole, or with the
regions that the intent map names (proved in stage 1). The same goes for a
volume that has failed.

### 1.3 Writes that run at the same time

The proof does not list the writes under way and does not go through their
orders. It takes the content of a block that is being written **out of the
model**:

- The image is a map from blocks to content **with holes in it**. A block
  whose change has been allowed has no known content.
- `change` takes the blocks out, as its last act. From then on, any thread
  may write them at any time, in any order, torn or whole.
- `freeze` puts them back, with any content at all. Whatever that is *is*
  the volume at the cut's instant. So `freeze` needs that no write is under
  way, which the flush ensures.
- A death puts them back too, with any content, but freezes nothing.

The rule of §2.2 may then not speak of the image at such a block, since the
model has nothing there. A proof that relied on it would not verify. That
is how every interleaving of the writers is covered without naming one.

It also shows why a copy is never taken from a block that is half written:
a block that is out is in the open map, and `change` copies only blocks
that are not in it.

Between two stores of one operation, the open map may for a moment name a
cut's map as well as its own (while it takes that map over). Such a block is
in the open map and yet its content is known, and the cut may still read it.
The set of blocks that are out is therefore kept apart from the open map: at
rest it is part of it, and only `change`, `freeze` and a death alter it.

### 1.4 What is assumed of the kernel

Four things, and each is a row of §3.2: stores to shared tmpfs pages outlive
the process, in order (A1). A blocking direct write that returned without
error has written its whole range (A3). What was written to the copies file
is what is read back (A4). No write of a dead process lands after the next
instance has the lock (A5). Nothing is assumed about how large a piece of a
torn write is, and nothing about `fsync`: the theorem does not cross a power
cut.

## 2. The theorem

### 2.1 In words

> For every volume, every order of the operations below, and every point at
> which the process may die: each cut that the region then lists as held
> reads, block by block, as the volume was at that cut's instant. This
> holds before the next start has repaired anything, after each store of
> the repair, and after it.

"Reads" is the answer of `CutState::read` for a cut and a block. For each
answer it means:

| Answer | What the theorem says |
|---|---|
| `Image` | The image's content now is known, and it is the block's content at the instant |
| `Copy(slot)` | The slot's content is known, and it is the block's content at the instant |
| `Zero` | The content at the instant was zeros; or the block was discarded before the instant and not written since, so any content would do |
| `Unchanged` | The content at the instant is that of the cut that this one is built on, its `lo`. If the block could be a hole there, it was still discarded at this cut's instant |

The last row keeps the object store out of the model: a cut is told to be a
difference from an earlier cut, and the theorem says the difference lacks
nothing. For that, the earlier cut must be the right one. So the theorem has
a second clause, the **chain**: a held cut's `lo` is the number of the held
cut before it, and the oldest one's is the last cut that was released, or 0
for the content the state began on. On a `cache` volume, a cut that counts
the whole volume is built on the base instead, and a block outside its map
is one that is absent and has the base's content.

**The clause on content alone is too weak.** A state that throws every cut
away satisfies it. So a second theorem goes beside it, in the contracts of
the operations: which cuts are held after each one, in which phase, how many
were abandoned, and which mark and newest cut are kept, as decision D7 has
it (§3.1, P19 to P27).

### 2.2 As the verifier would see it

A sketch, to fix the meaning. The names are open.

```rust
/// What the region does not hold. Ghost: it exists for the proof alone.
pub ghost struct Files {
    pub image: Map<int, Content>,   // block -> content; none while it is written
    pub copies: Map<int, Content>,  // slot -> content; none if never written whole
}

/// What the volume was, for the proof alone.
pub ghost struct Instant { pub content: Map<int, Content>, pub free: Set<int> }
pub ghost struct Past {
    pub at: Map<nat, Instant>,      // by cut number; at[0]: what the state began on
    pub free: Set<int>,             // discarded and not written since, now
}

/// The rule: `words` is the region, `discards` the bits kept in memory.
pub open spec fn held_cuts_read_right(
    words: Seq<u64>, files: Files, discards: Seq<u64>, past: Past,
) -> bool {
    &&& chain(words, past)
    &&& forall|c: nat, b: int| held(words, c) && 0 <= b < blocks(words) ==>
        right(#[trigger] answer(words, discards, c, b), files, past, c, b)
    &&& /* which slots are free, where the maps are, what is half done */
}

/// The region with the files beside it. Implemented outside the crate.
pub trait Medium: Region<Rest = Files> {
    fn read_image(&self, first: u64, buf: &mut [u8]) -> (r: Result<(), Failed>)
        requires blocks_of(first, old(buf)).subset_of(self.rest().image.dom()),
        ensures r.is_ok() ==> holds(buf, self.rest().image, first);

    /// May leave anything in the slots, so the rule must allow anything.
    fn write_copies(&mut self, first: usize, buf: &[u8]) -> (r: Result<(), Failed>)
        requires forall|torn| old(self).allows(#[trigger] with_slots(old(self), first, torn)),
        ensures
            only_slots_changed(old(self), final(self), first, buf),
            r.is_ok() ==> slots_hold(final(self).rest().copies, first, buf);
}

pub fn change(&mut self, first: u64, count: u64)   // no error: a copy that fails lets cuts go
    ensures self.sound(), blocks first..first+count are out of image.dom();
pub fn freeze(&mut self, state: &State, itself: bool) -> (number: u64)
    requires no write of the image is under way,                         // A6
    ensures  past.at[number] == the volume now, held(number), self.sound();
pub fn take_up(self, start: Token) -> (r: Self)    // `self` as a death left it
    ensures  r.sound(), the cuts held are those of D7;
pub fn read(&self, cut: u64, block: u64) -> (r: Option<Read>)
    ensures  r is Some <==> held(cut), r is Some ==> right(r, ..);
```

As in stage 1, the crash is in the precondition of `store`: a store is
refused by the verifier unless the state it leaves is one the rule allows.
`write_copies` has the same precondition for every content that a cut-off
write could leave. Nothing else is needed to cover a death at any point.

### 2.3 The steps

| Step | Effect on the ghost state |
|---|---|
| Begin (three forms: whole, some blocks, a `cache` volume's present blocks) | A new past with `at[0]` |
| `change`: plan, copy, record, bit, a run of up to 256 blocks at a time | Its blocks leave the image, and are no longer free |
| `discard` | Its blocks become free. The content stays |
| `freeze` | `at[number]` is made; the image is whole again |
| `flushed`, `flush_failed`, `release`, `abandon_uploading`, `abandon_all`, `abandon_all_present` | None. Cuts go, or change phase |
| The bound is reached, or a copy cannot be made, inside `change` | None. Cuts go |
| `set_mark`, `clear_discards` | None |
| A death | The bits of the discards are gone; the image is whole again, with any content where it was not |
| The next start: `view`, then `take_up` | None |

`view` takes any region at all and must be total: it refuses, or gives a
state. That the state is sound is shown for a region left by a death (the
rule held at its last store).

A death loses the discard bits, which live in memory only. That is safe
without any repair, because a discard does not change the image: the block
then reads with the content it had at the instant, instead of zeros.

### 2.4 How it rests on stage 1

Stage 1's contracts of `insert`, `insert_range`, `move_words` and
`clear_words` allow the region to pass through exactly these states: some
bits put in; some bits moved with the old ones still in the source; some
bits gone. Each is fine for the cut state in the place where it calls them:

- bits go into the open map only after the records they need;
- a map is moved between two maps that one cut names both, so their union
  does not change;
- a map is cleared only when nothing names it.

This discharges two rows of today's `TRUSTED.md` ("`insert` is called on a
map whose summary names every word", "a map that is cleared is one that
nothing names, and ... get every word"), and the cut state's half of a
third (`IntentMap::clear` gets "the changes since its instant").

**One change to stage 1's trait is needed.** The rule there is over the
region's words. Here it also speaks of the files. Stage 1's functions say
what they do to the words and to the rule, but not that everything else is
as it was. After a call the proof would have lost the content of the image.
The remedy is one ghost item in the trait and one more line in the contract
of `store` and of the eleven functions that take a region by `&mut`:

```rust
type Rest; spec fn rest(&self) -> Self::Rest;      // what a store of a word does not touch
... ensures final(self).rest() == old(self).rest()
```

This was tried on a toy, outside the repository, with the pinned Verus: one
block, one slot, a copy that may tear, and a stage 1 style function that
sets the bit. Without the line the proof fails after the call. With it, it
verifies. A record stored before its copy, and a bit set before its record,
are then each refused at the store in question. The toy shows that the shape
works. It says nothing about the effort for the real module.

## 3. The lists

Sorted by the definitions of FIP-0001 §6. The functions are in `state.rs`
unless another file is named; tests are in `inplace/state/tests.rs` (S),
`inplace/tests/cuts.rs` (T), or as named.

The column "breaks today" says what fails now when the rule is broken.
"Program tests" are `every_held_cut_reads_as_the_volume_at_its_instant` and
`a_death_at_any_store_leaves_every_held_cut_whole` (S) with their fixed
programs. "Planted" means that the rule was broken for this note, in a
scratch copy, and the tests were run (§3.4). **None** is a gap.

### 3.1 Proved

| # | Rule | Function | Breaks today |
|---|---|---|---|
| **Layout and start** | | | |
| P1 | The parts of the region do not overlap and end inside it. Each packed word gives back what was put in | `at`, `words_of`, `cut_base`, `record_base`, `Parts` | Nearly every test |
| P2 | No arithmetic overflows, no index is out of range, nothing panics, and the branches marked "not reached" are not reached | All | In part, by tests |
| P3 | A state is one only from its last store on, the magic number | `begin_marked` | `a_daemon_lost_inside_begin_leaves_no_state_half_begun` (planted) |
| P4 | A region of another size, owner, boot, start or version is refused, and so is one too short for what it claims | `check` | `a_region_of_another_version_volume_or_boot_is_refused`. That it is too short: **None** (planted) |
| P5 | A start stores its token before it changes anything else | `take_up` | T `a_start_lost_after_it_trusted_the_state_leaves_it_to_the_next` (planted) |
| **Copies and records** | | | |
| P6 | Before `change` returns, each block it covers has its content copied for every held cut that needs it, or those cuts are gone | `change`, `plan`, `wanted` | Program tests; defect `COPY_UNRECORDED` |
| P7 | The order for each block: copy whole, record, bit | `Plan::copy`, `record_plan`, `set_bits` | Program tests (planted) |
| P8 | A record's cuts are stored before its block, and it is a record from the second store on | `record_plan` | `a_death_between_a_records_two_words` (planted) |
| P9 | A record is for exactly the cuts from `lo` up to, not including, its own epoch | `wanted`, `needed`, `read` | Program tests (planted, both ends) |
| P10 | A slot is written only while no record names it, and a record goes only when no held cut needs it | `plan`, `free_record`, `free_unneeded`, `needed` | Program tests (planted) |
| P11 | The slots in use never pass the bound; planned copies of a cut that goes are given back | `plan`, `unplan` | `a_cut_abandoned_while_a_change_is_planned_takes_its_planned_copies` (planted) |
| P12 | When a copy fails, the copies before it are recorded and the failed one is not | `record_plan` | `a_failed_run_in_the_middle_of_a_change_keeps_what_an_older_cut_reads` (planted) |
| P13 | When a copy fails, the cut that needs it and every newer one go, newest first | `abandon_needing` | `a_refused_copy_for_the_oldest_cut_leaves_the_next_cut_its_lo` (planted) |
| P14 | They go **before** the block's bit is set | `record_plan` | **None** (planted) |
| P15 | The list of records in memory is that of the region | `index`, `record_plan`, `free_record`, `new` | Program tests |
| **Cuts and maps** | | | |
| P16 | One store makes a cut, the count, and gives the open epoch a clean map. A cut that is recorded and not counted is none | `freeze`, `held_at` | `a_cut_recorded_and_not_counted_is_none`; defect `FREEZE_SPLIT` |
| P17 | The chain of `lo` (§2.1) | `next_lo`, `give`, `release`, `freeze` | Program tests (planted, three ways) |
| P18 | A map changes hands without a moment in which no cut has it: the heir names it first, then the donor goes, then the bits move, then the emptied part is dropped | `give`, `finish`, `set_parts` | Program tests (planted, three ways) |
| P19 | A map is cleared only when nothing names it, with every word its summary names, and an unnamed map is clean before it is used | `let_go`, `free_map`, `settle` | Defect `MAP_NOT_CLEARED`; planted |
| **Which cuts are held (D7)** | | | |
| P20 | At most three cuts are held, and the third only while its flush is under way; at the next freeze such a cut gives way | `freeze` | `the_rules_of_the_bound_and_of_replacing_hold_on_fixed_programs` |
| P21 | A cut whose flush completed replaces the one that waits, or is uploaded | `flushed` | The same; defects `REPLACED_*` |
| P22 | A cut whose flush failed goes, and its map to its heir | `flush_failed` | Program steps. The branch with a newer cut held cannot be reached *(inference)*, and breaking it fails no test (planted) |
| P23 | Only the cut being uploaded is released, and the one that waits follows | `release` | The rule: `the_rules_of_the_bound...`. The refusal of any other cut: **None** (planted) |
| P24 | At the bound the oldest goes, to the cut that waits, else to the one in its flush, else to the open map | `abandon` | Defects `ABANDONED_*` |
| P25 | When all go, the whole volume is marked as changed only once none is held | `abandon_all_with` | `a_death_while_a_mismatch_abandons_leaves_the_oldest_cut_whole` (planted) |
| P26 | On a `cache` volume, the present blocks are in the open map before that mark | `abandon_all_with` | **None** (planted) |
| P27 | A cut that is abandoned is counted once, whatever dies | `begin_abandoning`, `abandon`, `abandon_needing`, `settle` | `a_second_start_after_a_death_in_an_abandoning_counts_the_cut_once` (planted) |
| P28 | A start finishes what a death interrupted, and dying in it changes nothing | `settle` | Program tests (planted, five ways). That it frees records no cut needs: **None** (planted); they stay until the next cut goes |
| P29 | The mark and the newest cut are replaced whole: a death leaves the old or the new. The mark of a cut that was made is gone | `put_double`, `put_newest`, `freeze`, `settle` | T `a_death_at_any_store_of_a_cuts_flush_cuts_the_group_once` for the second. That a mark is replaced whole: **None** (planted) |
| **Reading a cut** | | | |
| P30 | The answer for a block is right (§2.1) | `read`, `counts_every_block`, `reads_content` | Program tests |
| P31 | The lists for the upload name every block that must be carried, once, with the right kind, and each slice goes on where the last ended | `map`, `map_from`, `slice_from`, `zero_run_end`, `state/maps.rs` (`blocks_from`, `blocks`), `discard.rs` (`with_discarded`, `take_discarded`) | `random_slices_over_several_stretches_read_each_block_once_as_the_holes_say`, `assert_listed_in_slices` in the program tests |
| P32 | A hole reads as zeros only in a whole cut with `lo` 0, only where the cut's map lacks the block, and the hole set stays until no such cut is held | `in_hole`, `hole_of`, `drop_unneeded_holes` | `the_hole_set_holds_until_the_first_whole_cut_is_uploaded` (planted) |
| P33 | The words named as changed after a cut miss none, and the answer is "anything" where the whole volume counts as changed since | `changed_after`, `set_words` | The words: the intent map's tests (T). "Anything": **None** (planted) |
| **Discards** | | | |
| P34 | A discard is a bit of the open map alone, a write clears it, and it stays with its cut at a freeze | `discard`, `clear_written`, `discarded_in` | `the_tests_notice_each_defect_of_discard_tracking` |
| P35 | When a cut takes another's map, its own writes win over the older discards | `take_discards`, `finish` | The same (planted, two ways) |
| P36 | A map that is let go loses its discards, by the summary of the discards and not of the changes | `let_go_discards`, `move_discards`, `discard_words` | The same, and the rigs' plant `d-by-c-summary` |
| **Figures and cost** | | | |
| P37 | The words a state needs for a size and a bound, and the default bound | `words_for`, `default_bound` | `the_state_of_a_tebibyte_takes_148_mib` |
| P38 | A run of blocks is one read and one write | `Plan::runs`, with a count of the calls beside the content | `a_change_copies_each_run_in_one_read_and_one_write` |
| P39 | The slices of one stretch go over the map and the hole set once | `slice_from`, `zero_run_end`, with a count of the words read | `the_slices_of_a_large_hole_read_the_hole_set_once_over`, `the_slices_of_a_sparse_volume_read_the_map_and_hole_set_once_over` |
| P40 | The figures for the status count what was replaced and copied | `figures` | `the_cuts_replaced_before_their_upload_are_counted` |

The theorem does not need P37 to P40. They are here because the verifier can
state them with little beside the code, and §6 leaves no rule off for the
cost of its proof.

Some things in the code can be broken alone without harm *(inference: ten
plants survived, and I found no state where they matter)*. They are kept, and
proved with their function:

- `plan` skips a block that was copied already in this epoch. Without it one
  more slot is used.
- `change` clears the discards before the plan as well as after each run.
- `freeze` clears the mark, and does it after the newest cut is stored. A
  start would put both right.
- `changed_after` and `read` look at the open map's second part, which is
  there only while a map is taken over, or after a death in it.
- `finish` renames the open map in two steps, and either step alone is
  enough. Without both, three program tests fail.
- `flush_failed` looks for a newer cut (P22), and a `cache` volume's state is
  told so after the repair and not before.

### 3.2 Assumed

Each is a row for `TRUSTED.md`. Two exist and get more words. The reason why
it is not proved is the same for all: it speaks of code outside the crate,
or of the machine.

| # | Row: assumption | Why we may believe it | Tested by |
|---|---|---|---|
| A1 | *(exists)* `Region` keeps its contract: a load gives the word last stored, a 64-bit store is whole and changes no other word **and neither file**, and the next process sees the stores of one thread in order | Release stores to locked tmpfs pages | `a_death_leaves_every_store_made_before_it` in `skyzfs-mapped`; the daemon rig's kills |
| A2 | *(exists)* Nothing else stores into the region **or writes the copies file** during a call or between two. One instance has the volume | `&mut`, and the volume's lock | `a_second_instance_is_refused_on_real_files`; the compiler |
| A3 | A write of the image or the copies that returns without error has written its whole range. One that is under way, failed, or was cut off changes no byte outside its range | Blocking `pwrite` to the end of the buffer, by direct I/O (`fs.rs`) | Whole when it returns: T `the_copies_are_written_and_read_past_the_cache`, and planted: a failed write of a copy taken as made fails three tests. Range: the conformance suite and the daemon rig's check c |
| A4 | A slot reads back as it was last written, in this process and after a `kill -9` | The same file, no power cut between. An error of a direct write is told to the writer | `a_held_cut_outlives_kill_9_in_its_mapped_region` in `tests/inplace_real.rs`; the cut rig on the daemon, `held_content` and `takeover` |
| A5 | No write of a process that died reaches the image or the copies once the next instance has the volume's lock | A blocking write holds its thread in the kernel, and the lock goes when the last thread has gone *(inference)* | **No test** that aims at it. The daemon rig kills under load and checks what is read afterwards |
| A6 | `freeze` is called while no write of the image is under way | A flush reaches its barrier when every write before it has ended, and nothing received after it has begun (`must_wait`, `waits_behind`) | `a_flush_waits_for_the_writes_on_the_threads` and `nothing_received_after_a_waiting_flush_begins_before_it` in `inplace/tests.rs`, each with its planted defect |
| A7 | A write or a write of zeros begins only after `change` has returned for all its blocks, and in the same epoch: after a freeze it asks again | `InPlace::write` and `write_zeroes` call `note_change` first; a write that was held for space comes through the same functions | T `a_held_cut_reads_as_the_volume_at_its_instant_after_an_overwrite` with its defect `COPY_AFTER_OVERWRITE`. That a write held for space asks again: **No test** (planted) |
| A8 | Any other writer of the image (fill, eviction, take-up) touches no block that a held cut reads there | A fill writes absent blocks only; eviction takes no chunk that the intent map names, and that map names what a held cut has | `the_fill_test_notices_a_fill_over_a_present_block`, `the_uplink_test_notices_a_held_cut_evicted`, `the_candidate_test_notices_each_defect_of_the_rule` |
| A9 | A region that passes `check` is the one the last instance left, and nobody has changed the image or the copies since | The boot id differs at each boot. Every open of the volume writes a new random token first | T `a_held_cut_is_taken_up_only_where_its_state_is_trusted`, `a_start_that_holds_no_cuts_between_two_that_do`; defects `BOOT_UNCHECKED`, `IDENTITY_UNCHECKED`, `START_UNCHECKED` |
| A10 | What a state is begun with is true: the blocks not in `changed` are as in the newest committed cut, `holes` read as zeros, `present` are the blocks present, and the state is told whether the volume is a `cache` one | The intent map's proof for the first; the file system's answer for the second; the present map for the rest | T `after_a_reboot_the_next_cut_holds_the_regions_the_map_names`; `a_whole_cut_slices_its_holes_as_runs_of_zeros` (S); `no_cut_is_abandoned_over_an_absent_block` and, planted, `a_cache_state_taken_up_cuts_only_present_blocks_after_a_mismatch` in `inplace/tests/cache.rs` |
| A11 | `discard` is called only for whole blocks that the guest discarded, after the writes before it and before those after it. A discard does not change the image | `note_discard` rounds inwards; the queue's order | `a_discard_behind_a_waiting_flush_belongs_to_the_next_cut`, `a_discard_is_a_hole_in_the_next_cut_and_a_write_after_it_wins` in `inplace/tests/discard.rs` |
| A12 | A volume has fewer than 2^56 blocks and 2^32 records, and one state counts fewer than 2^32 cuts | Sizes are far below. At ten cuts a second, the last takes over thirteen years without a reboot | **No test.** Better: a check in the code, and no row for the cuts (question 1) |

### 3.3 Checked

| # | Rule | Where | Why not proved | Covered by |
|---|---|---|---|---|
| C1 | The bytes of the region are those of version 3, and version 2 is still read | `at`, `VERSION`, `OLDEST_READ` | The verifier cannot state what an older daemon wrote | `a_region_of_version_2_is_read_as_it_was_written` with a recorded region |
| C2 | `flushed` is called only when the flush ended well | `InPlace::complete` | It is a caller. The theorem holds either way; what is lost is that an uploaded cut was synced first | **None** (planted) |
| C3 | A cut is released only when it is committed, and the intent map names it first | `InPlace::release_cut` | A caller, and the object store is not in the model | T `a_death_after_the_commit_leaves_the_cut_to_release_or_named_as_committed`; planted: the other order fails many |
| C4 | The copies are synced before a commit that used them, and at each start | `InPlace::sync_cut_copies`, `take_up_cut_state` | A caller, and `fsync` is not in the model (§1.4) | T `a_failed_sync_of_the_copies_abandons_the_cut_being_uploaded`, `a_start_that_heard_a_failed_sync_of_the_copies_lost_at_any_store` |
| C5 | A block is read in the same turn as the state said where it is | `InPlace::read_cut_from` | A caller's order of calls | The cut rig on the daemon, `held_content` |
| C6 | After a rewind of the pool every cut goes before the next is frozen | `InPlace::rewound`, `check_rewind_at_start` | A caller, and a rule about ZFS | `a_rewind_abandons_every_cut_and_makes_the_next_whole` in `inplace/tests/discard.rs` |
| C7 | The mark is stored when the uberblock's write has ended and before it is answered | `InPlace` with `inplace/cuts.rs` | A caller, across two threads | T `a_death_at_any_store_of_a_mark_leaves_the_group_cut_whole`, with both defects |
| C8 | Requests that overlap run one after the other | `InPlace::must_wait` | It is the image's rule and not the cut's: the theorem does not need it (§1.3) | `an_overlapping_request_waits_for_the_one_on_the_threads` in `inplace/tests.rs` |
| C9 | No public function hands out the region, or a cut state made another way | The crate's public items; `into_region` | The verifier cannot state that a function does not exist (T17) | **None yet.** The CI check of skyzfs/skyzfs#389, extended to this module |
| C10 | In the end cuts are uploaded and slots come free | The store and the uploader | That something happens in the end is out of stage 1's reach, and of this model's | The cut rig on the daemon, `bound` |

### 3.4 What was planted, and what no test sees

For this note 55 defects were planted, each alone (one of them a pair), in a
scratch copy at ee614f00. The unit tests of `skyzfs-local` for the cut state, the cuts, the
discards and the intent map were run on each, and the whole suite of 622 on
those that survived and could matter. Tests rejected 36. Of the 19 that
survived, ten are harmless (after the table of §3.1), and nine are below: no
test rejects them. The rigs were not run on them. Nothing of this is in the
repository. It is not the reviewer's list of defects (§4.6.2).

| Rule | What was broken | What happens then |
|---|---|---|
| P14 | The bit of a block whose copy failed is set before the cuts that need it go | After a death in between, the held cut reads the new content of the block |
| P26 | On a `cache` volume the whole-volume mark is stored before the present blocks are listed | After a death in between, the next cut lacks blocks that are present |
| P29 | A new mark is written over the old one and not beside it | After a death in between, the mark is half old and half new |
| P33 | "Anything may have changed" is not said after all cuts were let go | Blocks that changed are missing from the answer, so the intent map can drop their bits |
| P4 | The length of a region is not compared with what it claims | Words past the end read as 0 *(inference)* |
| P23 | `release` lets go a cut that is not the one being uploaded | A cut that was never uploaded goes *(inference)*. The store does not ask for it |
| P28 | A start does not free the records that no cut needs | Slots stay in use until the next cut goes *(inference)*. No wrong content |
| A7 | A write held for a full disk is tried again without asking `change` again | If a cut was frozen while it was held, that cut can read the new content *(inference)* |
| C2 | A failed flush is reported to the cut state as a good one | The cut counts as ready for upload though it was not synced *(inference)* |

For the first four rows a small scratch test, a few lines each, fails with
the plant and passes without it. So these four are gaps in the tests and not
harmless changes; the other five are judged by reading. **I propose to add
tests for them to the code as it is now**, before anything moves: the rules
hold today, and the tests then show that the move kept them.

**The 32 bits.** `record_plan` stores a record's two cut numbers in one word,
32 bits each. Nothing checks that they fit. A scratch test that starts the
count at 4,294,967,294 shows it on the code as it is: cut 4,294,967,295
reads the overwritten content of a block instead of its copy. One state
lives until the next boot at the longest, so no volume will get there soon.
But the theorem is false without either a check or row A12.

## 4. What moves into the crate, and what stays

| Moves to `skyzfs-proved` | Stays in `skyzfs-local` |
|---|---|
| `CutState` with every rule of §3.1, the layout, `Parts`, `Record`, `Plan`, `State`, `Read`, `Slice` | `StoreRegion`, `MemRegion`, and `Taken::open`, which opens the region's file |
| `state/discard.rs`, with its bits as a second region that is memory only | `Copies`, the real reads and writes, behind the trait of §2.2 |
| The lists of `state/maps.rs` that stage 1 left out: `set_words`, `weight`, `blocks_from`, `blocks` | The rest of `state/maps.rs`, which only passes calls on; error texts; `Debug` |
| | `InPlace`: threads, the queue, syncs, the uploader's side. Nothing of it changes but its calls |

Three things change shape on the way:

- **The planted defects.** 22 named defects sit in the module as branches on
  a flag, about 130 lines. In the crate they become patches under
  `defects/`, as in stage 1. Tests of the store that switch them on must
  switch to a patched build, or keep a defect outside the crate.
- **The list of records by block** is a `BTreeMap` changed through `entry`.
  The pinned `vstd` has contracts for `insert`, `iter`, `len` and a few more
  of that type, and none for `entry`, `get` or `remove`. It is replaced by a
  structure that can be proved, or those three become assumptions. The first
  is better, and it is on the path of every write, so the throughput is
  measured (§6 of the FIP).
- **Iterator chains, closures and `sort`** become loops.

`InPlace` keeps the preconditions A6, A7 and A11 with a `debug_assert!` where
it can state them (§4.3). It can for A6: the pool is idle and nothing is
being written.

## 5. Size

Counted with the rules of `docs/fip-0001-phase1-gate-lines.py`: lines of
functions, no comments, no blank lines.

| | Lines |
|---|---|
| Functions in the three files | 1,804 |
| Of these, those that move, without the branches of the defects | about 1,440 |
| Stage 1, for comparison | 642 |

| Ratio of specification and proof to product | From | Lines for 1,440 |
|---|---|---|
| 2.90 | The intent map, stage 1 | about 4,200 |
| 3.19 | All of stage 1 | about 4,600 |
| 3.54 | The maps, stage 1 | about 5,100 |
| 5.00 | The limit | 7,200 |

These are stage 1's ratios applied to another module, not a measurement. The
cut state has more states between two stores than either module of stage 1
and content besides, so I expect the upper half. The product lines will move
too, as loops replace iterator chains.

## 6. Risks

| Risk | What limits it |
|---|---|
| The rule is wrong or too weak, and the proof is of the wrong thing. This note's first draft let the image change at any block of the open map, which is false in the middle of a taking (§1.3) | The reviewer's own list of defects, made before the proof; the toy of §2.4 grown to two cuts first |
| The states inside a taking, an abandoning and a repair are many, and one rule has to allow them all | Prove in this order: records and `change` with one cut; then `freeze` and `give`; then the bound; then `settle`; holes and discards last. A stop in the middle leaves the module where it is, tested |
| The verifier is slow on a rule that speaks of cuts, blocks and slots at once | Keep the parts of the rule apart, one function each; the time limit in CI |
| Rewriting the module for the verifier changes what it does | Move first with all tests, prove after. All of today's tests run on the moved code, and none is deleted before gate 2 |
| The assumptions about the callers are where a bug would now be: A6, A7, A8 | They are three, each has a test with a planted defect, and the rigs run the whole |
| The change to stage 1's trait touches proved code | One clause for each function. Its proofs are run again |

## 7. Questions for the owner and the lead

1. **The 32 bits.** A check in the code, or row A12? I recommend the check:
   a state whose count nears the limit is begun anew, as after a reboot. The
   record's format stays.
2. **The gaps of §3.4.** Add the tests now, before the move? I recommend it.
3. **The second theorem** (which cuts are held, P20 to P28). The FIP names
   only the one on content. I recommend both: without the second, a state
   that drops every cut passes.
4. **Stage 1's trait** gets one ghost item and one clause for each function
   (§2.4). It is a change to a specification that was reviewed. Is a review
   of that change enough?
5. **A5** has no test that aims at it. Is the reasoning about the kernel
   enough, or should the daemon rig get a check: a kill during a write that
   is held in the device, then the next start?
6. **C2 and C9** have nothing that fails today. A defect in either would
   fail gate 2 unless a test or the owner's word comes first. I recommend a
   test for C2 and the CI check for C9.
7. **A stronger rule for A7** would be a value that `change` gives and the
   write must hand over, so that the compiler refuses a write without it. It
   would change `InPlace` and its pool. I would leave it for later.
