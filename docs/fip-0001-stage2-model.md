# FIP-0001 stage 2: the write model, the theorem, and the three lists

| | |
|---|---|
| Status | Proposed. For review, then the owner's approval, before any proof is written ([`fip-0001-verus.md`](fip-0001-verus.md) §6) |
| Covers | The cut state: `crates/skyzfs-local/src/inplace/state.rs` with `state/discard.rs` and `state/maps.rs`, read at ee614f00 |
| Contains | §1 the model of the writes, §2 the theorem, §3 the lists, §4 what moves, §5 size, §6 risks, §7 questions |

**In short**

- **The theorem.** After a death at any store, and in the middle of any
  write, every held cut reads as the volume was at its instant.
- **The lists.** 45 rules proved, 16 assumed, 9 checked.
- **Nothing that the theorem needs inside the module was found that cannot
  be proved.** So the stop rule of §6 does not apply today. The theorem
  also needs 16 things from callers and from the machine. They cannot be
  proved here, and §6 leaves them to §4.3 and §4.4: they are the assumed
  list, and the owner approves them with it.
- **It covers both kinds of volume**, `complete` and `cache`. On a `cache`
  volume a block can be absent, and its content is then the base's and not
  the image's (§1.4).
- **The theorem is false on today's code in two places**, and each needs a
  small change of the code before the proof (§3.5):
  - A `cache` volume is promoted to `complete` while a cut that counts the
    whole volume is held. After the next start that cut can read content
    written after its instant. **This can happen in practice.**
  - A record of a copy keeps its cut numbers in 32 bits. From cut
    4,294,967,295 of one state on, a held cut can read wrong content. This is
    too far away to meet.
- **Ten rules were broken on purpose and no test failed** (§3.4). Three more
  have no test: A5, A12 and C9. The tests are to be added before the module
  moves.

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
| Image, by a write of zeros | The queue's thread (`InPlace::write_zeroes`, `zero`) | A blocking `pwrite` of zeros with direct I/O, else a punched hole (`fallocate`) where the file system has it |
| Image, by a `cache` volume's fill | The queue's thread (`fill`, `inplace/cache.rs`) | A blocking `pwrite` of the base's content into blocks that are absent |
| Image, by a `cache` volume's eviction, and by its start in a new boot | The queue's thread (`punch`, `inplace/evict.rs`; `inplace/cache.rs`) | A punched hole, over blocks already marked absent |

The uploader runs on a thread of its own, but it touches neither the cut
state nor the files: it asks, and the queue's thread answers between two
requests (`crates/skyzfs-upload/src/queued.rs`). There is no other reader
beside the daemon today.

### 1.2 Which writes have ended, and what a death leaves

| Write | Ended without error | Under way, failed, or cut off by `kill -9` |
|---|---|---|
| A store into the region | Whole | A store is done or not done, never half. Those done are the first *n* that the thread made, in order |
| A copy | The slots hold the data, whole | **The slots of that write may hold anything**: old, new or torn, at any size of piece. No other slot changes |
| A write of the image, or a hole punched in it | The blocks hold the data, or zeros, whole | **The blocks of that write may hold anything.** No other block changes |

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

**A cut may be frozen over a block that is half written.** A write that finds
the disk full is held and tried again later. Its `pwrite` has returned, so a
flush does not wait for it (`must_wait`), and the block may be torn at the
instant. That is allowed: the write was not answered, so the volume may hold
anything there. The cut holds what the volume held.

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
  the image at the cut's instant. So `freeze` needs that no write is under
  way, which the flush ensures. A write held for space is not under way.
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
rest it is part of it, and only `change`, `freeze` and a death alter it. For
an absent block it does not matter, since the image is not its content (§1.4).

### 1.4 Absent blocks

A `cache` volume keeps only some of its blocks. The others are **absent**:
their content is that of the **base**, a committed cut in object storage, and
what the image holds there means nothing. So the model has three things
beside the image: which blocks are present, the content of the base, and
from these the content of the volume:

> a block's content is the image's if the block is present, and the base's if
> it is absent.

On a `complete` volume every block is present, and the rest of this section
says nothing.

| Step | The block | The volume's content |
|---|---|---|
| A write has ended and its blocks are marked | Becomes present | Changes to what was written. `change` allowed it before |
| A fill has ended and its blocks are marked | Becomes present | Stays: what was filled is the base's content |
| An eviction | Becomes absent; then the hole is punched | Stays, if the base holds what the block held (A13) |
| The base moves to a newer committed cut | Stays absent | Stays, if both hold the same there (A13) |
| A write is held, or a death comes before the mark | Stays absent, whatever the image holds | Stays the base's |

**A held cut can name an absent block.** `change` sets the bit; the write
then finds the disk full and is held; a flush freezes a cut. A `kill -9`
between the bit and the mark leaves the same. The cut state knows nothing of
absent blocks and answers `Image`. The image holds zeros or a torn write
there, so that answer alone is wrong. Three things together make it right:

1. **The block did not change.** While a block is absent and a held cut's
   map names it, its content has been the base's at every instant since the
   cut that this one is built on. This is a part of the rule, and it is
   proved: content changes only at a mark, a marked block is present, and an
   eviction takes no block that a map names (A13).
2. **The reader leaves it out.** `InPlace::read_cut_from` drops the absent
   blocks from a slice. The upload is a difference, so leaving out a block
   that did not change is right (A16).
3. **It is never copied.** When the held write is tried again it needs a
   copy for that cut. `Copies::read_image` refuses to read an absent block
   (A15). The copy has failed, and the cut goes, as for any other failure.

The case above was run on today's code, in a scratch test: the cut's map
names the block, the answer is `Image`, the slice leaves the block out, and
the retry abandons the cut. Nothing wrong is uploaded. A cut is lost that
need not be (question 8). The promotion of a `cache` volume is another matter
(§3.5).

### 1.5 What is assumed of the kernel

Five things, and each is a row of §3.2: stores to shared tmpfs pages outlive
the process, in order (A1). A blocking direct write that returned without
error has written its whole range, and a punched hole changes nothing
outside its own (A3). What was written to the copies file is what is read
back (A4). No write of a dead process lands after the next
instance has the lock (A5). The marks of present blocks outlive the process
as the region does (A14). Nothing is assumed about how large a piece of a
torn write is, and nothing about `fsync`: the theorem does not cross a power
cut.

## 2. The theorem

### 2.1 In words

> For every volume, every order of the operations below, and every point at
> which the process may die: each cut that the region then lists as held
> reads, block by block, as the volume was at that cut's instant. This
> holds before the next start has repaired anything, after each store of
> the repair, and after it.

"Reads" is the answer of `CutState::read` for a cut and a block, followed by
a reader that keeps the two rules of A16. "Content" is the volume's, as in
§1.4. For each answer the theorem says:

| Answer | What the theorem says |
|---|---|
| `Image`, and the block is present | The image's content now is known, and it is the block's content at the instant |
| `Image`, and the block is absent | The same as for `Unchanged`, so leaving the block out is right. Its content is the base's |
| `Copy(slot)` | The slot's content is known, and it is the block's content at the instant |
| `Zero` | The content at the instant was zeros; or the block was discarded before the instant and not written since, so zeros will do |
| `Unchanged` | The content was the same at **every** instant from the cut that this one is built on, its `lo`, up to this cut. If the block was free (discarded and not written since) at any of them, it was still free at this cut's instant |

The last row keeps the object store out of the model: a cut is told to be a
difference from an earlier cut, and the theorem says the difference lacks
nothing. It speaks of every instant in between, and not of `lo` alone, for
this reason: a cut can be abandoned here after its commit has landed there.
`InPlace::name_committed_cut` then names it as the base, and the next cut goes
up as a difference from *it*, although its `lo` is older. So the ghost history
keeps the instants of abandoned cuts too.

For the row to mean anything, `lo` must be right. So the theorem has a second
clause, the **chain**: a held cut's `lo` is the number of the held cut before
it, and the oldest one's is the last cut that was released, or 0 for the
content the state began on. On a `cache` volume, a cut that counts the whole
volume is built on the base instead: a block outside its map had the base's
content at the instant.

Zeros will do for a discarded block because the guest said that it needs the
content no more. A rewind of the pool takes that back. It is safe only since
every cut and every discard goes at a rewind (C6).

**The clause on content alone is too weak.** A state that throws every cut
away satisfies it. So a second theorem goes beside it, in the contracts of
the operations (§3.1, P6, P20 to P29 and P45). It has three parts:

- **Which cuts are held** after each operation, in which phase, how many were
  abandoned, and which mark and newest cut are kept, as decision D7 has it.
- **A cut goes only when it must.** Inside `change` there are two reasons and
  no third. A block needs a copy and every slot under the bound is in use:
  the oldest cut goes, and then the next, until a slot is free or no copy is
  needed. Or a copy failed: the cut that needs the first block of the failed
  run goes, and every newer one.
- **A copy is made only when a cut needs it**, and a slot is in use only
  while one does. Otherwise a state that copies too much reaches the bound
  too early, and its cuts go with every rule above kept. A cut needs the
  content that a block has now if no later map names the block, and its own
  map does, or it counts the whole volume and does not read the block as a
  hole. A block that is discarded still counts as
  needed, since a death loses the discard.

### 2.2 As the verifier would see it

A sketch, to fix the meaning. The names are open.

```rust
/// What the region does not hold. Ghost: it exists for the proof alone.
pub ghost struct Files {
    pub image: Map<int, Content>,   // block -> content; none while it is written
    pub copies: Map<int, Content>,  // slot -> content; none if never written whole
    pub present: Set<int>,          // every block, on a `complete` volume
    pub base: Map<int, Content>,    // what an absent block holds
}
/// The volume now. None only for a block that is present and being written.
pub open spec fn content(f: Files, b: int) -> Option<Content> {
    if f.present.contains(b) { f.image.get(b) } else { Some(f.base[b]) }
}

/// What the volume was, for the proof alone.
pub ghost struct Instant { pub content: Map<int, Content>, pub free: Set<int> }
pub ghost struct Past {
    pub at: Map<nat, Instant>,      // by cut number, those gone too; at[0]: what the state began on
    pub free: Set<int>,             // discarded and not written since, now
}

/// The rule: `words` is the region, `discards` the bits kept in memory.
pub open spec fn held_cuts_read_right(
    words: Seq<u64>, files: Files, discards: Seq<u64>, past: Past,
) -> bool {
    &&& chain(words, past)
    &&& forall|c: nat, b: int| held(words, c) && 0 <= b < blocks(words) ==>
        right(#[trigger] answer(words, discards, c, b), files, past, c, b)
    // §1.4: an absent block that a map names has not changed
    &&& forall|c: nat, b: int| held(words, c) && in_map(words, c, b) && !files.present.contains(b)
        ==> #[trigger] unchanged(files, past, c, b)
    &&& /* which slots are free, where the maps are, what is half done */
}

/// The same content at every instant from `lo` to `c`, and free stays free. For an
/// absent block, and for a cut built on the base, it is the base's content too.
pub open spec fn unchanged(files: Files, past: Past, c: nat, b: int) -> bool;

/// The region with the files beside it. Implemented outside the crate.
pub trait Medium: Region<Rest = Files> {
    fn read_image(&self, first: u64, buf: &mut [u8]) -> (r: Result<(), Failed>)
        requires no block of the run is being written,
        // An absent block is refused (A15), so a good read is the volume's content.
        ensures r.is_ok() ==> all present, and buf holds the image's content;

    /// May leave anything in the slots, so the rule must allow anything.
    fn write_copies(&mut self, first: usize, buf: &[u8]) -> (r: Result<(), Failed>)
        requires forall|torn| old(self).allows(#[trigger] with_slots(old(self), first, torn)),
        ensures
            only_slots_changed(old(self), final(self), first, buf),
            r.is_ok() ==> slots_hold(final(self).rest().copies, first, buf);
}

pub fn change(&mut self, first: u64, count: u64)   // no error: a copy that fails lets cuts go
    ensures self.sound(), blocks first..first+count are out of image.dom(),
            (self.cuts(), self.records()) ==                             // P45, P6
                after_change(old(self), first, count, which copies failed);
pub fn freeze(&mut self, state: &State, itself: bool) -> (number: u64)
    requires no write of the image is under way,                         // A6
    ensures  past.at[number] == content now of every block, held(number), self.sound();
pub fn take_up(self, start: Token) -> (r: Self)    // `self` as a death left it
    ensures  r.sound(), the cuts held are those of D7;
pub fn read(&self, cut: u64, block: u64) -> (r: Option<Read>)
    ensures  r is Some <==> held(cut), r is Some ==> right(r, ..);
```

`after_change` is a function, written block by block as §2.1 says it. The
equality is what forbids a cut that goes, or a copy that is made, for no
reason.

As in stage 1, the crash is in the precondition of `store`: a store is
refused by the verifier unless the state it leaves is one the rule allows.
`write_copies` has the same precondition for every content that a cut-off
write could leave. Nothing else is needed to cover a death at any point.

### 2.3 The steps

| Step | Effect on the ghost state |
|---|---|
| Begin (three forms: whole, some blocks, a `cache` volume's present blocks) | A new past with `at[0]` |
| A write has ended and is marked | Its blocks are present. They stay out of the image until the next `freeze` |
| A fill has ended and is marked | Its blocks are present, with the base's content in the image. The volume's content stays |
| An eviction | Its blocks are absent, and the image may hold anything there. The volume's content stays |
| The base moves | `base` changes. The volume's content stays |
| `change`: plan, copy, record, bit, a run of up to 256 blocks at a time | Its blocks leave the image, and are no longer free |
| `discard` | Its blocks become free. The content stays |
| `freeze` | `at[number]` is made, from the image and the base; the image is whole again |
| The promotion of a `cache` volume to `complete`. **Precondition** (the change of §3.5): no held cut counts the whole volume, and the open epoch does not | From the next start on every block is present. No content changes |
| `flushed`, `flush_failed`, `release`, `abandon_uploading`, `abandon_all`, `abandon_all_present` | None. Cuts go, or change phase |
| The bound is reached, or a copy cannot be made, inside `change` | None. Cuts go |
| `set_mark`, `clear_discards` | None |
| A death | The bits of the discards are gone; the image is whole again, with any content where it was not |
| The next start: `view`, then `take_up` | None |

The five steps of a `cache` volume are not operations of the cut state. They
are steps of the store beside it, and the rule has to survive them. It does
under A8, A13 and A14: a fill and a move of the base change no content, an
eviction takes no block that a map names, and a write is marked only after
`change`. The promotion changes no file but the volume's, and it needs its
precondition, which the code does not keep today (§3.5). No other step of the
store touches the image.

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
| P4 | A region of another size, owner, boot, start or version is refused, and so is one too short for what it claims, and one whose count of cuts is past 2^31 (new, question 1) | `check` | `a_region_of_another_version_volume_or_boot_is_refused`. That it is too short: **None** (planted) |
| P5 | A start stores its token before it changes anything else | `take_up` | T `a_start_lost_after_it_trusted_the_state_leaves_it_to_the_next` (planted) |
| P42 | A state has the token of the start that began it as its name, and keeps the name when a later start takes it up | `begin_marked`, `take_up`, `id` | `a_state_keeps_the_name_of_the_start_that_began_it` |
| P44 | A state begun in a region of version 2's length is of version 2 and has no hole set | `begin_marked` | `a_state_begun_in_a_region_of_version_2s_length_is_of_version_2` |
| **Copies and records** | | | |
| P6 | Before `change` returns, each block it covers has its content copied for every held cut that needs it, or those cuts are gone. **No other block is copied**, and none twice in one epoch | `change`, `plan`, `wanted`, `reads_content` | Program tests; defect `COPY_UNRECORDED`. For the holes: `a_write_into_a_hole_under_a_held_whole_cut_makes_no_copy`. That a block is not copied twice: **None** (planted) |
| P7 | The order for each block: copy whole, record, bit | `Plan::copy`, `record_plan`, `set_bits` | Program tests (planted) |
| P8 | A record's cuts are stored before its block, and it is a record from the second store on | `record_plan` | `a_death_between_a_records_two_words` (planted) |
| P9 | A record is for exactly the cuts from `lo` up to, not including, its own epoch | `wanted`, `needed`, `read` | Program tests (planted, both ends) |
| P10 | A slot is written only while no record names it, and a record goes only when no held cut needs it | `plan`, `free_record`, `free_unneeded`, `needed` | Program tests (planted) |
| P11 | The slots in use never pass the bound; planned copies of a cut that goes are given back | `plan`, `unplan` | `a_cut_abandoned_while_a_change_is_planned_takes_its_planned_copies` (planted) |
| P12 | When a copy fails, the copies before it are recorded and the failed one is not | `record_plan` | `a_failed_run_in_the_middle_of_a_change_keeps_what_an_older_cut_reads` (planted) |
| P13 | When a copy fails, the cut that needs the first block of its run and every newer one go, newest first | `abandon_needing` | `a_refused_copy_for_the_oldest_cut_leaves_the_next_cut_its_lo` (planted) |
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
| P28 | A start finishes what a death interrupted, and dying in it changes nothing | `settle` | Program tests (planted, five ways). That it frees records no cut needs: **None** (planted) |
| P45 | No operation lets a cut go but for the reasons of P13 and P20 to P24, or because the store asks for it (`abandon_uploading`, `abandon_all`). `change` has two reasons: the bound, and a failed copy (§2.1) | `change`, `plan`, `record_plan` | Program tests: `Rules` in S has the held cuts after every step. The bound with every slot in need: `the_rules_of_the_bound...` |
| P29 | The mark and the newest cut are replaced whole: a death leaves the old or the new. The mark of a cut that was made is gone | `put_double`, `put_newest`, `freeze`, `settle` | T `a_death_at_any_store_of_a_cuts_flush_cuts_the_group_once` for the second. That a mark is replaced whole: **None** (planted) |
| **Reading a cut** | | | |
| P30 | The answer for a block is right (§2.1) | `read`, `counts_every_block`, `reads_content` | Program tests |
| P31 | The lists for the upload agree with `read`: each block whose answer is `Image` or `Copy` is listed once to be read, each whose answer is `Zero` lies once in a run of zeros or of discards, and one that is in neither is `Unchanged`. Each slice goes on where the last ended | `map`, `map_from`, `slice_from`, `zero_run_end`, `state/maps.rs` (`blocks_from`, `blocks`), `discard.rs` (`with_discarded`, `take_discarded`) | `random_slices_over_several_stretches_read_each_block_once_as_the_holes_say`, `assert_listed_in_slices` in the program tests |
| P32 | A hole reads as zeros only in a whole cut with `lo` 0, only where the cut's map lacks the block, and the hole set stays until no such cut is held | `in_hole`, `hole_of`, `drop_unneeded_holes` | `the_hole_set_holds_until_the_first_whole_cut_is_uploaded` (planted) |
| P33 | The words named as changed after a cut miss none, and the answer is "anything" where the whole volume counts as changed since | `changed_after`, `set_words` | The words: the intent map's tests (T). "Anything": **None** (planted) |
| P41 | A cut is called whole, one that needs no base in object storage, only if it lacks no block: a block that no list names had the base's content at the instant, on a `cache` volume, and there is none on a `complete` one | `is_whole_cut`, `is_whole` | The tests of the mismatch in S, `a_new_states_first_cut_holds_the_whole_volume` |
| P43 | What the cut being uploaded holds, block by block, does not change while it is held, whatever is written, frozen or abandoned in between. So slices read in different turns add up to that cut | `slice_from`, `read`, with `give`, `freeze`, `drop_unneeded_holes` | T `a_cut_read_in_slices_holds_each_block_as_it_reads_alone`; the cut rig on the daemon, `held_content` |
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

Some things in the code can be broken alone without harm *(inference: nine
plants survived, and I found no state where they matter)*. They are kept, and
proved with their function:

- `change` clears the discards before the plan as well as after each run.
- `freeze` clears the mark, and does it after the newest cut is stored. A
  start would put both right.
- `changed_after` and `read` look at the open map's second part, which is
  there only while a map is taken over, or after a death in it.
- `finish` renames the open map in two steps, and either step alone is
  enough. Without both, three program tests fail.
- `flush_failed` looks for a newer cut (P22), and a `cache` volume's state is
  told so after the repair and not before. The proof has to show that the
  repair then keeps no slot that nothing needs (P6). If it does not hold, the
  store tells the state first.

### 3.2 Assumed

Each is a row for `TRUSTED.md`. Two exist and get more words. The reason why
it is not proved is the same for all: it speaks of code outside the crate,
or of the machine.

| # | Row: assumption | Why we may believe it | Tested by |
|---|---|---|---|
| A1 | *(exists)* `Region` keeps its contract: a load gives the word last stored, a 64-bit store is whole and changes no other word **and neither file**, and the next process sees the stores of one thread in order | Release stores to locked tmpfs pages | `a_death_leaves_every_store_made_before_it` in `skyzfs-mapped`; the daemon rig's kills |
| A2 | *(exists)* Nothing else stores into the region **or writes the copies file** during a call or between two. One instance has the volume | `&mut`, and the volume's lock | `a_second_instance_is_refused_on_real_files`; the compiler |
| A3 | A write of the image or the copies that returns without error has written its whole range, and a punched hole reads as zeros. One that is under way, failed, or was cut off changes no byte outside its range | Blocking `pwrite` to the end of the buffer, by direct I/O, and `fallocate` with a punched hole (`fs.rs`) | Whole when it returns: T `the_copies_are_written_and_read_past_the_cache`, and planted: a failed write of a copy taken as made fails three tests. Range: the conformance suite and the daemon rig's check c; for eviction, `a_kill_at_punch_fires_at_the_nth_punch_and_every_block_reads_back` in `inplace/tests/evict.rs` |
| A4 | A slot reads back as it was last written, in this process and after a `kill -9` | The same file, no power cut between. An error of a direct write is told to the writer | `a_held_cut_outlives_kill_9_in_its_mapped_region` in `tests/inplace_real.rs`; the cut rig on the daemon, `held_content` and `takeover` |
| A5 | No write of a process that died reaches the image or the copies once the next instance has the volume's lock | The lock is a `flock` on a file that stays open until the last thread has left the kernel, and a blocking write holds its thread there *(inference)*. This is for a local file system | **No test** that aims at it. The daemon rig kills under load and checks what is read afterwards. A check is proposed (question 5) |
| A6 | `freeze` is called while no write of the image is under way. One that was held for space has returned, and is not | A flush reaches its barrier when every write on the threads, or waiting for the intent map, before it has ended, and nothing received after it has begun (`must_wait`, `waits_behind`). It passes a write held for space | `a_flush_waits_for_the_writes_on_the_threads` and `nothing_received_after_a_waiting_flush_begins_before_it` in `inplace/tests.rs`, each with its planted defect |
| A7 | A write or a write of zeros begins only after `change` has returned for all its blocks, and in the same epoch: after a freeze it asks again | `InPlace::write` and `write_zeroes` call `note_change` first; a write that was held for space comes through the same functions | T `a_held_cut_reads_as_the_volume_at_its_instant_after_an_overwrite` with its defect `COPY_AFTER_OVERWRITE`. That a write held for space asks again: **No test** (planted) |
| A8 | A `cache` volume's store changes the image, other than by a guest's write, only at absent blocks: a fill writes the base's content there and marks them after; an eviction punches after it has cleared the marks | `fill` takes the runs that are absent and that no thread is writing; N1's order in `evict` | `the_fill_test_notices_a_fill_over_a_present_block` in `inplace/tests/cache.rs`; `the_plant_punch_first_loses_a_block_at_a_kill_after_its_first_punch` in `inplace/tests/evict.rs` |
| A9 | A region that passes `check` is the one the last instance left, and nobody has changed the image or the copies since | The boot id differs at each boot. Every open of the volume writes a new random token first | T `a_held_cut_is_taken_up_only_where_its_state_is_trusted`, `a_start_that_holds_no_cuts_between_two_that_do`; defects `BOOT_UNCHECKED`, `IDENTITY_UNCHECKED`, `START_UNCHECKED` |
| A10 | What a state is begun with is true: the blocks not in `changed` are as in the newest committed cut, `holes` read as zeros, `present` are the blocks present, and the state is told whether the volume is a `cache` one. That may not change while a cut that counts the whole volume is held. **Today it can (§3.5)** | The intent map's proof for the first; the file system's answer for the second; the present map for the rest | T `after_a_reboot_the_next_cut_holds_the_regions_the_map_names`; `a_whole_cut_slices_its_holes_as_runs_of_zeros` (S); `no_cut_is_abandoned_over_an_absent_block` and, planted, `a_cache_state_taken_up_cuts_only_present_blocks_after_a_mismatch` in `inplace/tests/cache.rs` |
| A11 | `discard` is called only for whole blocks that the guest discarded, and does not change the image. A write received after the discard calls `change` after it | `note_discard` rounds inwards. A discard waits only behind a flush, so it can pass an older write that waits. That is safe: the older write's `change` then clears the bit | `a_discard_behind_a_waiting_flush_belongs_to_the_next_cut`, `a_discard_is_a_hole_in_the_next_cut_and_a_write_after_it_wins` in `inplace/tests/discard.rs` |
| A12 | A volume has fewer than 2^56 blocks and 2^32 records, and one serve makes fewer than 2^31 cuts | Sizes are far below. At ten cuts a second, one serve would need more than six years. The check of question 1 refuses a state past 2^31 at a start, so that the sum stays below 2^32 | **No test** for the assumption. The check gets one |
| A13 | An eviction takes only blocks whose content the base holds and that neither a held cut's map nor the open map names. A move of the base changes the content of no absent block | It takes no chunk with a region that the intent map names, and that map names every region with a block in one of those maps. An unnamed region is as in the newest committed cut. That cut is the base, or eviction is off (`driver.rs` of the uploader) | `the_uplink_test_notices_a_held_cut_evicted`, `the_candidate_test_notices_each_defect_of_the_rule`, `a_chunk_under_a_request_busy_on_a_thread_is_evicted_only_once_it_ends` in `inplace/tests/evict.rs` |
| A14 | The present map tells the truth, after a `kill -9` too: a block is marked present only when its write or fill has ended well. Once `mark_present` has returned, the mark is there for the next start. A block whose mark was not made is absent, with the base's content | `mark_present` runs when the write has returned and before it is answered, on the queue's thread. The map is the first module of stage 3 | `a_death_between_the_write_and_its_mark_leaves_the_block_absent`, `a_cache_volume_keeps_what_was_promised_after_a_death_or_a_power_cut` in `inplace/tests/cache.rs` |
| A15 | `read_image` gives an error for a run with an absent block, and else the image's content | The check in `Copies::read_image` (`inplace.rs`) | `no_cut_is_abandoned_over_an_absent_block` in `inplace/tests/cache.rs`, with its defect `CACHE_COPIES_READ_ABSENT` |
| A16 | Whoever reads a cut uses an answer in the turn in which it was given, and leaves out a block that was answered `Image` and is absent then | `InPlace::read_cut_from` does both in one call. `read_cut` has no such filter, and is built for tests alone | `a_cut_read_for_an_upload_leaves_out_an_absent_block` in `inplace/tests/cache.rs`, with its defect `CACHE_CUT_SLICE_READS_ABSENT`; the cut rig on the daemon, `held_content`. A block that a held write put into the map: **no test**, only the scratch test of §1.4 |

### 3.3 Checked

| # | Rule | Where | Why not proved | Covered by |
|---|---|---|---|---|
| C1 | The bytes of the region are those of version 3, and version 2 is still read | `at`, `VERSION`, `OLDEST_READ` | The verifier cannot state what an older daemon wrote | Version 2: `a_region_of_version_2_is_read_as_it_was_written` with a recorded region. Version 3: **None** (planted: the hole set put before the records fails no test of the cut state). A recorded region of version 3 is to be added |
| C2 | `flushed` is called only when the flush ended well | `InPlace::complete` | It is a caller. The theorem holds either way; what is lost is that an uploaded cut was synced first | **None** (planted) |
| C3 | A cut is released only when it is committed, and the intent map names it first | `InPlace::release_cut` | A caller, and the object store is not in the model | T `a_death_after_the_commit_leaves_the_cut_to_release_or_named_as_committed`; planted: the other order fails many |
| C4 | The copies are synced before a commit that used them, and at each start | `InPlace::sync_cut_copies`, `take_up_cut_state` | A caller, and `fsync` is not in the model (§1.5) | T `a_failed_sync_of_the_copies_abandons_the_cut_being_uploaded`, `a_start_that_heard_a_failed_sync_of_the_copies_lost_at_any_store` |
| C5 | In the end cuts are uploaded and slots come free | The store and the uploader | That something happens in the end is out of stage 1's reach, and of this model's | The cut rig on the daemon, `bound` |
| C6 | After a rewind of the pool every cut goes before the next is frozen | `InPlace::rewound`, `check_rewind_at_start` | A caller, and a rule about ZFS | `a_rewind_abandons_every_cut_and_makes_the_next_whole` in `inplace/tests/discard.rs` |
| C7 | The mark is stored when the uberblock's write has ended and before it is answered | `InPlace` with `inplace/cuts.rs` | A caller, across two threads | T `a_death_at_any_store_of_a_mark_leaves_the_group_cut_whole`, with both defects |
| C8 | Requests that overlap run one after the other | `InPlace::must_wait` | It is the image's rule and not the cut's: the theorem does not need it (§1.3) | `an_overlapping_request_waits_for_the_one_on_the_threads` in `inplace/tests.rs` |
| C9 | No public function hands out the region, or a cut state made another way | The crate's public items; `into_region` | The verifier cannot state that a function does not exist (T17) | **None yet.** The CI check of skyzfs/skyzfs#389, extended to this module |

### 3.4 What was planted, and what no test sees

For this note 55 defects were planted, each alone (one of them a pair), in a
scratch copy at ee614f00. The unit tests of `skyzfs-local` for the cut state,
the cuts, the discards and the intent map were run on each, and the whole
suite of 622 on those that survived and could matter. Tests rejected 36. Of the 19 that
survived, nine are harmless (after the table of §3.1), and ten are below: no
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
| P28 | A start does not free the records that no cut needs | Slots stay in use until the next cut goes, so the bound can take a cut too early *(inference)* |
| P6 | A block that has its copy already, from before a death, is copied again | One more slot is in use, with the same effect *(inference)* |
| A7 | A write held for a full disk is tried again without asking `change` again | If a cut was frozen while it was held, that cut can read the new content *(inference)* |
| C2 | A failed flush is reported to the cut state as a good one | The cut counts as ready for upload though it was not synced *(inference)* |

For the first four rows a small scratch test, a few lines each, fails with
the plant and passes without it. So these four are gaps in the tests and not
harmless changes; the other six are judged by reading. **Tests for all ten,
and the recorded region of C1, are to be added to the code as it is now**,
before anything moves: the rules hold today, and the tests then show that the
move kept them.

### 3.5 Where the theorem is false today

Both were run on the code as it is, in a scratch copy.

**The promotion.** On a `cache` volume, a cut that counts the whole volume
names only the blocks that were present. The others are the base's, and it is
built on the base. So a write to a block outside its map makes no copy.
`serve --hydrate` then fills every block and rewrites the volume as
`complete`, and nothing there looks at the held cuts. The next start in the
same boot takes the state up and tells it that the volume is `complete`
(`take_up_cut_state`, `hold_present_only`). From then on the same cut counts
every block. For a block that was filled and then written, there is no copy,
and `read` answers `Image`: the content written after the instant.

The scratch test, through the store: a new `cache` volume, a cut (whole, held
for upload), hydration to the end, a write of block 130, a start. The slice
that the upload reads then has block 130 with the new write. The review ran the
same case through the upload driver on `main`: the cut is committed as a whole
cut with the content written after its instant. It needs a
first cut, or the first after a mismatch, that is not yet committed when the
hydration ends, and a restart in the same boot.

The code has to change, and the proof then shows that it holds. The simplest
rule I see is that the promotion waits until no held cut counts the whole
volume and the open epoch does not either, which is so once such a cut is
committed (question 9). The model of §1.4 covers it as it stands: the
promotion is the step that makes A10 false.

**The 32 bits.** `record_plan` stores a record's two cut numbers in one word,
32 bits each. Nothing checks that they fit. A scratch test that starts the
count at 4,294,967,294 shows it on the code as it is: cut 4,294,967,295
reads the overwritten content of a block instead of its copy. One state
lives until the next boot at the longest, so no volume will get there soon.
But the theorem is false without a check (question 1).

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
it can state them (§4.3). It can for A6: none of the requests on the
threads (`busy`) is a write. Reads may be there, since a flush does not wait
for them.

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
cut state has more states between two stores than either module of stage 1,
and content and absent blocks besides, so I expect the upper half. The product lines will move
too, as loops replace iterator chains.

## 6. Risks

| Risk | What limits it |
|---|---|
| The rule is wrong or too weak, and the proof is of the wrong thing. This note's first draft let the image change at any block of the open map, which is false in the middle of a taking (§1.3), and its second one had no absent blocks (§1.4) | The reviewer's own list of defects, made before the proof; the toy of §2.4 grown to two cuts first |
| The states inside a taking, an abandoning and a repair are many, and one rule has to allow them all | Prove in this order: records and `change` with one cut; then `freeze` and `give`; then the bound; then `settle`; holes and discards last. A stop in the middle leaves the module where it is, tested |
| The verifier is slow on a rule that speaks of cuts, blocks and slots at once | Keep the parts of the rule apart, one function each; the time limit in CI |
| Rewriting the module for the verifier changes what it does | Move first with all tests, prove after. All of today's tests run on the moved code, and none is deleted before gate 2 |
| The assumptions about the callers are where a bug would now be: A6, A7, A8, A11 and A13 to A16 | Each has a test, most with a planted defect; the gaps are named in the rows. The rigs run the whole. A14 becomes a theorem if stage 3 proves the present map |
| The change to stage 1's trait touches proved code | One clause for each function. Its proofs are run again |

## 7. Questions, with the answers proposed

The review of this note answered these questions, and the lead took the
answers as proposals. They are approved with the note.

1. **The 32 bits: a check, at a start.** A start refuses a state whose count
   is past 2^31 and begins a new one, as after a reboot. Not inside a serve:
   a state begun anew there would have the same name (the start's token),
   with numbers from 1 again, and its cuts would be taken for cuts that are
   already committed. The format of a record stays. A12 stays as the row for
   the cuts of one serve.
2. **The missing tests: now, before the move.** All ten of §3.4, and the
   recorded region of version 3 (C1).
3. **The second theorem: yes, both**, with the parts "only when it must" and
   "only when a cut needs it" (§2.1).
4. **The change to stage 1's trait** (§2.4) only adds to its contracts.
   **Approving this note approves that change to a reviewed specification**
   (§4.6.1 of the FIP). All proofs and planted patches of stage 1 are run
   again, and the row of `Region` in `TRUSTED.md` gets the words of A1.
5. **A5: a check in the daemon rig before gate 2.** Suspend the device under
   the image, kill the daemon during a write, and require that the next start
   is refused as locked until the device goes on. This note does not wait for
   it.
6. **C2 gets a test, C9 the CI check.**
7. **A value that `change` gives and the write must hand over**, so that the
   compiler refuses a write without it: later. The test for A7, a write held
   for space, is among those of question 2.

Two questions are new, and open:

8. **A cut that is lost without need** (§1.4). A write into an absent block
   finds the disk full, a cut is frozen, and the retry abandons the cut,
   although the block had not changed for it. Nothing wrong is uploaded, and
   the next cut has everything. It costs a recovery point, on a full disk, on
   a `cache` volume. I recommend to leave it as it is and prove it so: the
   other way, the cut state would have to know of absent blocks. If it should
   change, it should change before the proof.
9. **The promotion** (§3.5). It should be repaired and tested now, as a change
   of its own and apart from this stage. I recommend that the promotion waits.
   The other way is to record in the region how a cut was made, which is a new
   version of the format. Until then, a volume with cuts to upload should not
   be served with `--hydrate` before its first cut is committed.
