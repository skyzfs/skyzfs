# FIP-0001 stage 2: the list of defects

Written for §4.6, measure 2, by a reviewer agent who wrote none of the specification or proof and has not read the design note of PR 391. The code is `crates/skyzfs-local/src/inplace/state.rs` and `state/discard.rs` at `main` 319ce00f. `stage2-defects.py` holds the exact edit of every defect (`plant REPO ID`), for the patches of measure 3. The maps' own functions are stage 1's list and are not repeated.

**311 defects.** I planted every one, alone, and ran the tests: 243 are caught, 68 are not.

- Tests run: `inplace::state`, and for a defect that passed them all other `inplace::` tests of `skyzfs-local`, without the conformance suite and the tests that are themselves controls. For the 70 that nothing there caught, the tests of `skyzfs-upload` too: they caught CS103 and CS132, which no test of `skyzfs-local` does.
- Not run: the ignored forty-program test, the rigs, the conformance suite.
- "+n" is how many further tests failed in that step; later steps were not run. CS256 and CS268 also make tests hang.
- **none (A)**: the shipped code can reach it, and a cut, a mark, or what the state says of a cut comes out wrong. 17. **Each but CS088, and CS061, CS103 and CS132, is shown by a test** in `stage2-defects-tests.rs`, which passes on the shipped code and fails under the defect. What follows from the wrong state is by reading. CS088 was first counted in class C; the review of the design note found it harmful, and its test is `a_second_death_in_the_start_after_an_abandoning_leaves_every_cut_right` (skyzfs/skyzfs#397).
- **none (B)**: reachable, but only room, cost, a figure or a report suffers. 12. By reading.
- **none (C)**: this code or its callers never get there, or another rule covers it. 39. By reading. The proof should still reject those the contracts can state; where two rules cover each other the proof may accept either alone, and has to reject both together (CS252).

## What to look at first

1. **The 17 defects of class A.** No test notices them today. (CS103 and CS132 are in the table too: only `skyzfs-upload`'s tests notice them.)

| Id | Function | Change | Why it matters |
|---|---|---|---|
| CS008 | `held_at` | a cut's `lo` is read in 16 bits (wrong above 65,535 cuts) | after 65,536 cuts, under four days at a cut every five seconds: `lo` wraps, and the cut's epochs with it |
| CS009 | `record_plan` | a record's epochs are kept in 16 bits each (wrong above 65,535 cuts) | after 65,536 cuts: a record's epochs name other cuts |
| CS010 | `count` | the count is read in 16 bits | after 65,536 cuts the count begins again at 0, and no held cut is one |
| CS011 | `begin_marked` | only the header is zeroed: a map keeps the bits an earlier state left | a region kept from a state that is not trusted (same length): a stale bit in a later open map is a block never copied. The tests begin over a region whose old state left no such bit |
| CS023 | `begin_marked` | the changed blocks are put in the open map after the magic | a death inside a begin from an intent map leaves a state the next start trusts, with regions missing |
| CS057 | `put_double` | the state is written into the slot in use | a death between two stores leaves a mark of the new group and the old root; a flush done again before the write is cuts it. For the newest cut `settle` makes it good |
| CS058 | `put_double` | the selector is stored before the state | as CS057 |
| CS063 | `freeze` | the newest cut's state is recorded before the count's store | a death before the count, with the cut before already released: `settle` finds the mark equal to the newest and clears it, and the group is never cut |
| CS066 | `freeze` | the mark is cleared whatever state it holds | a newer uberblock marked while the flush waited; after a death its group is not cut |
| CS067 | `freeze` | the mark is cleared when its group is the cut's (the root not compared) | as CS066, where the newer uberblock is of the same group (a rewind) |
| CS088 | `give` | a taking found at a start is begun again | a second death in that start, just after the move: the donor is still held with an empty map, and reads as if its blocks had not changed. First counted in class C |
| CS101 | `freeze` | whether the cut opens as itself is stored after the count | a death between the two stores: the cut has the flag of the slot's last cut, and says it opens as itself when it does not |
| CS103 | `freeze` | whether the cut opens as itself is not stored: no held cut says it does | no death needed: every held cut says it does not open as itself, so `publish.rs` publishes none |
| CS126 | `release` | the open map's `lo` becomes the count, not the cut's number | a newer cut let go at a failed copy, then the last cut released: the next cut's `lo` leaves out epochs its map holds |
| CS132 | `release` | the cut that waits is made the next before the released one goes | a death between the two stores: two cuts are being uploaded after the start, and the older one's map can pass the newer by |
| CS157 | `abandon_all_with` | the present blocks are put in the open map after the epoch is marked | `cache` volume, a death between: the next cut counts as whole and lacks present blocks, unless the uploader's check finds the mismatch again |
| CS169 | `settle` | a cut's unfinished move is left | a death inside a move whose donor has gone: the cut keeps two maps, `release` clears one, and a later freeze finds no clean map or a dirty one |
| CS202 | `plan` | a block already in the open map is planned again | a newer cut let go at a failed copy gives a changed block to the open map; the block written again gets a second record, of newer content, for the older cut, which reads it after a start |
| CS229 | `record_plan` | the failed block's bit is set before the cuts that need it go | a death between: the block has its bit and no copy; the write done again goes over what the held cut reads |

2. **The mark and the newest cut** (CS057 to CS067). A theorem about what held cuts read says nothing of them, and eight of these eleven pass every test. The specification needs a clause of its own (U): at every store, an applied group is in the mark or in a counted cut.
3. **The figures of a held cut**: its `lo`, its phase, whether it opens as itself. A cut that reads right with the wrong `lo` or flag is uploaded onto the wrong base or published wrongly (CS101, CS103, CS126, CS132).
4. **Defects that only the exact value rejects.** Class B, and the copies kept too long (CS107, CS116, CS122, CS178, CS182). "Every needed record is there" accepts them; "a record is there exactly when a held cut reads it" does not.
5. **Defects that need the write model:** CS199, CS200, CS201, CS217, CS218, CS222, CS229. In the region alone they look right. CS229 needs the write that comes again after the death.
6. **Limits.** The count has 56 bits, a cut's `lo` 48 and a record's epochs 32 each. The proof needs a precondition (count below 2^32) or it fails here; CS008 to CS010 show that no test goes past 65,535.
7. **Outside the theorem, a test has to stay:** the format and the trust rules (sections a and c), the figures (N), the costs (W).

## Seen in the shipped code

Neither is a defect of the content. Both matter to a contract that states what the comments say.

- **`slice_from` does not count discards in `limit`** for a cut that reads holes (`state.rs:2693`), though its comment says each counts. With a limit of 1, one slice of a first cut named 200,000 discarded blocks and took 14 ms in the test build, on what is the queue's thread in the store. The time grows with the range discarded.
- **A discarded block in a hole chunk that nothing wrote is named in `zeroes`, not in `discards`,** when the run began before it. `Slice::discards` reads as if it held every discarded block. It reads as zeros either way.

## The clauses

| | |
|---|---|
| **R** | Every held cut reads, block by block, as the volume was at its instant, now and after every later change |
| **Z** | The same at every store a death can follow: for a reader of the region as it is, and for the next instance |
| **M** | Exact maps: a cut's map is the blocks changed in the epochs `(lo, number]`, and `lo` is right |
| **H** | Which cuts are held, in which order and phase (D7), exactly |
| **K** | The records: one exactly where a held cut reads it, no slot lost, the bound kept |
| **U** | The mark and the newest cut's state, at every store |
| **P** | The discard plane, exactly |
| **O** | The hole set |
| **F** | A map nothing names is clean, and no named map is cleared |
| **Q** | What the uploader is given: every block once, in order, bounded |
| **E** | The exact result for every input |
| **N** | Figures and names |
| **T** | Trust: which states are taken up. Outside the theorem |
| **L** | The layout and the packing of words |
| **W** | Cost only. No theorem rejects it; a test has to |


### (a) The layout and its sizes

| Id | Function | Change | Caught by | The specification must say |
|---|---|---|---|---|
| CS001 | `STATE_ID` | the state's name lies over the last held cut's last word (`CUTS + HELD * CUT_WORDS` → `CUTS + HELD * CUT_WORDS - 1`) | P22 +1 | L |
| CS002 | `HEADER` | the maps begin at the state's name (`+ 2` left out) (`STATE_ID + 2` → `STATE_ID`) | P22 +15 | L |
| CS003 | `NEWEST_SEL` | the newest cut's slots lie over the mark's second slot (`MARK + 2 * STATE_WORDS` → `MARK + STATE_WORDS`) | P22 +1 | L |
| CS004 | `words_of` | the hole set not counted in the size (`words + HOLE_HEADER + hole_words(blocks)` → `words`) | P49 +16 | L |
| CS005 | `words_of` | one record too few in the size (`records * RECORD_WORDS` → `(records - 1) * RECORD_WORDS`) | P49 +17 | L |
| CS006 | `holes_base` | the hole set lies over the last record (`capacity * RECORD_WORDS` → `(capacity - 1) * RECORD_WORDS`) | P10 +4 | L |
| CS007 | `records_for` | a bound under a block has room for no record (`.max(1)` left out) (`.max(1)` → removed) | **none** (C) | L: for every bound |
| CS008 | `held_at` | a cut's `lo` is read in 16 bits (wrong above 65,535 cuts) (`lo: map >> LO_SHIFT` → `lo: (map >> LO_SHIFT) & 0xffff`) | **none** (A) | L: the packing is right for every count below 2^32, or the limit is a precondition |
| CS009 | `record_plan` | a record's epochs are kept in 16 bits each (wrong above 65,535 cuts) (`copy.lo \| (plan.epoch << 32)` → `(copy.lo & 0xffff) \| ((plan.epoch & 0xffff) << 32)`) | **none** (A) | L: the packing is right for every count below 2^32, or the limit is a precondition |
| CS010 | `count` | the count is read in 16 bits (`((1 << OPEN_SHIFT) - 1)` → `0xffff`) | **none** (A) | L: the packing is right for every count below 2^32, or the limit is a precondition |
| CS298 | `open, impl Taken` | a named state of version 2 is made again at this version's length (`len == old_words as u64 * 8 => old_words` → `len == old_words as u64 * 8 => words`) | P22 | T, L: a version 2 state is kept at its own length |
| CS299 | `open, impl Taken` | a region in memory of another length counts as kept (`MemRegion::new(words)), false)` → `MemRegion::new(words)), true)`) | **none** (C) | T |
| CS300 | `open, impl Taken` | with no start token found, the one this open writes is looked for (`start: found.unwrap_or_default()` → `start: found.unwrap_or(start)`) | **none** (C) | T |

### (b) Beginning a state

| Id | Function | Change | Caught by | The specification must say |
|---|---|---|---|---|
| CS011 | `begin_marked` | only the header is zeroed: a map keeps the bits an earlier state left (`if region.load(i) != 0 {` → `if i < at::HEADER && region.load(i) != 0 {`) | **none** (A) | F: every map nothing names is clean, from the first store on |
| CS012 | `begin_marked` | the region is zeroed from its end, the old magic last (`for i in 0..region.words() {` → `for i in (0..region.words()).rev() {`) | **none** (C) | T: no store of a begin leaves the old magic over a state part zeroed |
| CS013 | `begin_marked` | the magic is stored first (`region.store(at::VERSION, version);` → `region.store(at::MAGIC, MAGIC); region.store(at::VERSION, version);`) | P06 +1 | T |
| CS014 | `begin_marked` | always of version 3, whatever the region's length (`if region.words() >= words_of(VERSION, blocks, capacity)` → `if region.words() >= at::HEADER`) | P37 | L |
| CS015 | `begin_marked` | the state's name is not stored (`region.store(at::STATE_ID + i, word);` → removed) | P38 | N: the state's name |
| CS016 | `begin_marked` | the start token is not stored (`region.store(at::START + i, word);` → removed) | P38 +12 | T |
| CS017 | `begin_marked` | the open map's second part is left at 0 (it names map 0) (`region.store(at::OPEN_ALSO, NO_MAP);` → removed) | P05 +18 | F: no part named that is not one |
| CS018 | `begin_marked` | the whole volume is not marked (`region.store(at::WHOLE, 1);` → removed) | P37 +27 | M: the first cut is whole |
| CS019 | `begin_marked` | the whole mark names epoch 2 (`region.store(at::WHOLE, 1);` → `region.store(at::WHOLE, 2);`) | P37 +32 | M: the first cut is whole |
| CS020 | `begin_marked` | the whole mark is stored after the magic | P06 +1 | T: the magic is the last store |
| CS021 | `begin_marked` | a state begun from an intent map is marked whole too (`if changed.is_none() \|\| whole {` → `if changed.is_none() \|\| whole \|\| !whole {`) | Q14 +4 | M: exactly what `changed` names |
| CS022 | `begin_marked` | a `cache` volume's state is not marked whole (`if changed.is_none() \|\| whole {` → `if changed.is_none() {`) | Q04 | M: whole **and** present only |
| CS023 | `begin_marked` | the changed blocks are put in the open map after the magic | **none** (A) | T: the magic is the last store |
| CS024 | `begin_marked` | only the first range of the changed blocks is taken (`for &(first, count) in changed {` → `for &(first, count) in changed.iter().take(1) {`) | Q07 +5 | M: exactly what `changed` names |
| CS025 | `begin_marked` | the changed blocks go into map 1, which nothing names (`maps.insert_range(&mut region, 0, first, count);` → `maps.insert_range(&mut region, 1, first, count);`) | Q07 +9 | M: exactly what `changed` names |
| CS026 | `begin_marked` | the hole set is recorded though only `changed` counts (`(None, Some(holes), true)` → `(_, Some(holes), true)`) | P36 | O |
| CS027 | `begin_marked` | the hole set is stored after the magic | P06 | T: the magic is the last store |
| CS028 | `begin_marked` | the count of hole chunks counts words (`chunks += u64::from(word.count_ones());` → `chunks += 1;`) | P35 +8 | N |
| CS029 | `hole_bits` | a chunk that is a hole in part at its beginning counts (`first.div_ceil(HOLE_BLOCKS)` → `first / HOLE_BLOCKS`) | P02 | O: a chunk is named exactly when all of it inside the volume was a hole |
| CS030 | `hole_bits` | a chunk that is a hole in part at its end counts (`(chunk * HOLE_BLOCKS + HOLE_BLOCKS).min(blocks) <= end` → `chunk * HOLE_BLOCKS < end`) | P02 | O: a chunk is named exactly when all of it inside the volume was a hole |
| CS031 | `hole_bits` | the last, shorter chunk never counts (`(chunk * HOLE_BLOCKS + HOLE_BLOCKS).min(blocks) <= end` → `chunk * HOLE_BLOCKS + HOLE_BLOCKS <= end`) | P02 +9 | O: a chunk is named exactly when all of it inside the volume was a hole |
| CS032 | `begin_present` | the state is not marked `present_only` (`state.hold_present_only(true);` → `state.hold_present_only(false);`) | Q05 +3 | M |

### (c) Checking and taking up a state

| Id | Function | Change | Caught by | The specification must say |
|---|---|---|---|---|
| CS033 | `check` | the magic is not checked (`region.load(at::MAGIC) != MAGIC` → `region.load(at::MAGIC) == 1`) | P06 +2 | T |
| CS034 | `check` | version 1 is read (`(OLDEST_READ..=VERSION)` → `(1..=VERSION)`) | P30 | T |
| CS035 | `check` | a later version is read (`(OLDEST_READ..=VERSION)` → `(OLDEST_READ..=VERSION + 1)`) | P30 | T |
| CS036 | `check` | the volume's size is not checked (`region.load(at::BLOCKS) != blocks` → `region.load(at::BLOCKS) == u64::MAX`) | **none** (C) | T |
| CS037 | `check` | the region's length is not checked against its records (`region.words() < words_of(version, blocks, capacity)` → `region.words() < at::HEADER`) | **none** (C) | T |
| CS038 | `check` | flag `IDENTITY_UNCHECKED` (`!mutants.has(Mutants::IDENTITY_UNCHECKED)` → `mutants.has(Mutants::IDENTITY_UNCHECKED)`) | P30 | T |
| CS039 | `check` | flag `BOOT_UNCHECKED` (`!mutants.has(Mutants::BOOT_UNCHECKED)` → `mutants.has(Mutants::BOOT_UNCHECKED)`) | P07 +1 | T |
| CS040 | `check` | flag `START_UNCHECKED` (`!mutants.has(Mutants::START_UNCHECKED)` → `mutants.has(Mutants::START_UNCHECKED)`) | Q12 +7 | T |
| CS041 | `check` | only the first eight bytes of the volume's identity are compared (`words(at::IDENTITY) != id_words(owner.volume)` → `words(at::IDENTITY)[0] != id_words(owner.volume)[0]`) | **none** (C) | T |
| CS042 | `check` | only the first eight bytes of the boot id are compared (`words(at::BOOT) != id_words(owner.boot)` → `words(at::BOOT)[0] != id_words(owner.boot)[0]`) | P30 | T |
| CS043 | `check` | only the first eight bytes of the start token are compared (`words(at::START) != id_words(owner.start)` → `words(at::START)[0] != id_words(owner.start)[0]`) | Q13 | T |
| CS044 | `view` | the records are not indexed (`index` left out) (`state.index();` → removed) | P31 +3 | K: the index is the records' own |
| CS045 | `take_up` | the new token is not stored (`self.store(at::START + i, word);` → `let _ = (i, word);`) | P38 | T |
| CS046 | `take_up` | the token is stored after `settle` | Q13 | T: the token is the first store of a take-up |
| CS047 | `take_up` | the state's name is stored again with the token (`self.store(at::START + i, word);` → `self.store(at::START + i, word); self.store(at::STATE_ID + i, word);`) | P38 | N: the state's name never changes |
| CS048 | `take_up` | `settle` is left out (`self.settle();` → removed) | P05 +8 | Z |
| CS049 | `index` | the last record is not read (`(0..self.capacity).rev()` → `(0..self.capacity - 1).rev()`) | P31 +2 | K: the index is the records' own |
| CS050 | `index` | a slot that holds a record is free too | P31 +4 | K: the index is the records' own |

### (d) Epochs, the whole mark, the mark and the newest cut

| Id | Function | Change | Caught by | The specification must say |
|---|---|---|---|---|
| CS051 | `epoch` | the open epoch is the newest cut's (`self.count() + 1` → `self.count().max(1)`) | P21 +7 | M |
| CS052 | `is_whole` | `whole >= lo`: the cut after the whole one is whole too (`whole > cut.lo` → `whole >= cut.lo`) | P23 +16 | M: whole exactly when `lo < whole <= number` |
| CS053 | `is_whole` | `whole < number`: the cut of that very epoch is not whole (`whole <= cut.number` → `whole < cut.number`) | P21 +30 | M: whole exactly when `lo < whole <= number` |
| CS054 | `is_whole` | the upper end left out: a cut held before the mark is whole (`&& whole <= cut.number` → removed) | **none** (C) | M: whole exactly when `lo < whole <= number` |
| CS055 | `counts_every_block` | `present_only` ignored (`!self.present_only &&` → removed) | Q03 +5 | M |
| CS056 | `is_whole_cut` | asks `counts_every_block`: a `cache` volume's first cut is not said to be whole (`self.is_whole(&h.cut)` → `self.counts_every_block(&h.cut)`) | Q03 +4 | R: exact, for a `cache` volume too |
| CS057 | `put_double` | the state is written into the slot in use (`== 1 { 2 } else { 1 }` → `== 1 { 1 } else { 2 }`) | **none** (A) | U: at every store the old state or the new, whole |
| CS058 | `put_double` | the selector is stored before the state | **none** (A) | U: at every store the old state or the new, whole |
| CS059 | `put_double` | the selector is compared with its flag in it (the slot in use is written once the newest cut opens as itself) (`self.load(sel) & SEL_SLOT == 1` → `self.load(sel) == 1`) | **none** (B) | U: at every store the old state or the new, whole |
| CS060 | `put_state` | only the first word of the root block pointer is kept (`state.root.iter().enumerate()` → `state.root.iter().enumerate().take(1)`) | P23 +13 | U: all words |
| CS061 | `put_newest` | the flag "opens as itself" is always stored (`if itself { NEWEST_ITSELF } else { 0 }` → `if itself \|\| !itself { NEWEST_ITSELF } else { 0 }`) | **none** (B) | U |
| CS062 | `freeze` | the newest cut's state is not recorded (`self.put_newest(state, itself);` → removed) | Q15 | U |
| CS063 | `freeze` | the newest cut's state is recorded before the count's store (`self.store(base, number);` → `self.put_newest(state, itself); self.store(base, number);`) | **none** (A) | U: a state is the newest cut's only once that cut is counted |
| CS064 | `freeze` | the mark is not cleared (`self.set_mark(None);` → removed) | **none** (B) | U |
| CS065 | `freeze` | the mark is cleared before the count's store (`self.store(base, number);` → `if self.mark().as_ref() == Some(state) { self.set_mark(None); } self.store(base, number);`) | Q09 | U: at every store the group is in the mark or in a counted cut |
| CS066 | `freeze` | the mark is cleared whatever state it holds (`if self.mark().as_ref() == Some(state) {` → `if self.mark().is_some() {`) | **none** (A) | U: only the state the cut takes |
| CS067 | `freeze` | the mark is cleared when its group is the cut's (the root not compared) (`self.mark().as_ref() == Some(state)` → `self.mark().is_some_and(\|mark\| mark.txg == state.txg)`) | **none** (A) | U: only the state the cut takes |

### (e) Held cuts, maps and takings

| Id | Function | Change | Caught by | The specification must say |
|---|---|---|---|---|
| CS068 | `held_at` | a cut recorded and not counted is held (`number == 0 \|\| number > self.count()` → `number == 0`) | P11 +2 | H: held exactly when counted |
| CS069 | `holds` | in the order of their slots, not of their numbers (`held.sort_by_key(\|h\| h.cut.number);` → `held.sort_by_key(\|h\| h.entry);`) | P44 +6 | H: the order is the numbers' |
| CS070 | `next_lo` | the oldest held cut's number (`.last()` → `.first()`) | P16 +3 | M: `lo` |
| CS071 | `next_lo` | the newest held cut's `lo` (`Some(cut) => cut.number` → `Some(cut) => cut.lo`) | P05 +8 | M: `lo` |
| CS072 | `next_lo` | with none held, the count (what an abandoned or failed cut gave the open map is not said) (`self.load(at::OPEN_LO)` → `self.count()`) | P24 +4 | M: `lo` |
| CS073 | `in_parts` | the second part is not looked at (`.is_some_and(\|also\| self.maps.contains(&self.region, also, block))` → `.is_some_and(\|also\| also > MAPS && self.maps.contains(&self.region, also, block))`) | P46 | M at every store of a taking |
| CS074 | `owned` | the open map is not counted (`std::iter::once(self.open()).chain(self.holds().into_iter().map(\|h\| h.parts))` → `self.holds().into_iter().map(\|h\| h.parts)`) | P05 +14 | F: named is named as either part, by the open map or a held cut |
| CS075 | `owned` | second parts are not counted (`std::iter::once(parts.first).chain(parts.also)` → `std::iter::once(parts.first)`) | **none** (C) | F: named is named as either part, by the open map or a held cut |
| CS076 | `owned` | held cuts' second parts are not counted (the open map's is) (`self.holds().into_iter().map(\|h\| h.parts)` → `self.holds().into_iter().map(\|h\| Parts { also: None, ..h.parts })`) | **none** (C) | F: named is named as either part, by the open map or a held cut |
| CS077 | `let_go` | a map still named is cleared too (`!self.owned()[map]` → `(map < MAPS)`) | P05 +6 | F |
| CS078 | `let_go` | flag `MAP_NOT_CLEARED` (`!self.mutants.has(Mutants::MAP_NOT_CLEARED)` → `self.mutants.has(Mutants::MAP_NOT_CLEARED)`) | P16 +3 | F |
| CS079 | `set_parts` | the open map's second part is stored before its first, and `finish` names the larger map alone at once | P15 | Z between the two stores |
| CS080 | `finish` | the larger map is named alone before the move | P15 +1 | M at every store of a move |
| CS081 | `finish` | the smaller part is not moved (`self.maps.move_into(&mut self.region, small, large);` → removed) | P18 +11 | M at every store of a move |
| CS082 | `finish` | the larger part is moved into the smaller (`<= self.maps.weight(&self.region, parts.first)` → `> self.maps.weight(&self.region, parts.first)`) | P26 +1 | W |
| CS083 | `finish` | a map that is both parts is moved into itself (which clears it) (`let large = if also == parts.first {` → `let large = if also == parts.first && also > MAPS {`) | **none** (C) | M: `finish` for a map named twice |
| CS084 | `finish` | the changed blocks move before the discards are masked | P43 +1 | P: `D_heir or (D_donor and not C_heir)` |
| CS085 | `finish` | the discards do not move (`self.take_discards(parts.first, also, small, large);` → removed) | P26 +3 | P: `D_heir or (D_donor and not C_heir)` |
| CS086 | `give` | a taking of the donor's own is not finished first (`self.finish(Heir::Cut(donor.cut.number));` → removed) | **none** (C) | M: no part is lost when a taking meets one under way |
| CS087 | `give` | a taking the heir has under way is not finished first, and its second part would be lost | **none** (C) | M: no part is lost when a taking meets one under way |
| CS088 | `give` | `taken` is always false: a taking found at a start is begun again (`parts.also == Some(donor.parts.first)` → `parts.also == Some(MAPS)`) | **none** (A) | M: no part is lost when a taking meets one under way |
| CS089 | `give` | the heir keeps its own `lo` (`held.cut.lo.min(donor.cut.lo)` → `held.cut.lo`) | P12 +7 | M: `lo` and the map change in one store |
| CS090 | `give` | the heir's `lo` is lowered in a store of its own, before the map is named | P46 | M: `lo` and the map change in one store |
| CS091 | `give` | the map is named first, the heir's `lo` lowered in a store after it | P13 +2 | M: `lo` and the map change in one store |
| CS092 | `give` | the open map's `lo` is not stored (`self.store(at::OPEN_LO, donor.cut.lo);` → removed) | P43 +1 | M: `lo` and the map change in one store |
| CS093 | `give` | the open map's `lo` becomes the donor's number (`self.store(at::OPEN_LO, donor.cut.lo);` → `self.store(at::OPEN_LO, donor.cut.number);`) | P24 +4 | M: `lo` and the map change in one store |
| CS094 | `give` | the open map names the donor's map before its `lo` is stored | P08 | Z: the donor's `lo` is there before its map |
| CS095 | `give` | the donor goes before the heir names its map | P13 +3 | Z: a map is always named |
| CS096 | `give` | the donor stays held until the move is done | P46 | Z: which cuts a death leaves held |
| CS097 | `give` | the taking is left unfinished (two parts) | P44 +10 | M: one part when a call returns |
| CS311 | `weight's use, finish` | the first part is always the larger (cost) (`<= self.maps.weight(&self.region, parts.first)` → `<= u64::MAX`) | **none** (B) | W |

### (f) Freeze and flush

| Id | Function | Change | Caught by | The specification must say |
|---|---|---|---|---|
| CS098 | `freeze` | flag `FREEZE_SPLIT`: the count moves before the record | P05 +3 | Z: a cut is whole in the store that counts it |
| CS099 | `freeze` | the cut's map word is stored after the count | P11 +2 | Z: a cut is whole in the store that counts it |
| CS100 | `freeze` | the cut's phase is stored after the count | P08 | Z: a cut is whole in the store that counts it |
| CS101 | `freeze` | whether the cut opens as itself is stored after the count | **none** (A) | Z: a cut is whole in the store that counts it |
| CS102 | `freeze` | the cut's state is stored after the count | P11 +2 | Z: a cut is whole in the store that counts it |
| CS103 | `freeze` | whether the cut opens as itself is not stored: no held cut says it does (`self.store(base + 3, u64::from(itself));` → removed) | none here; `skyzfs-upload`: `a_publish_waiting_through_a_sweep_lands_on_a_whole_commit` +60 | N: the cut's own flag |
| CS104 | `freeze` | the count and the open map move in two stores, the map first | P11 +2 | Z: the count and the open map in one store |
| CS105 | `freeze` | the count and the open map move in two stores, the count first | P11 +2 | Z: the count and the open map in one store |
| CS106 | `freeze` | the cut whose flush is under way is not let go: no slot is free, and no cut is made (`.find(\|h\| h.cut.phase == Phase::Flushing)` → `.find(\|h\| h.cut.phase == Phase::Flushing && h.entry > HELD)`) | P44 +3 | H: a freeze always makes its cut |
| CS107 | `freeze` | that cut's unneeded copies are not freed (`self.free_unneeded(None);` → removed) | **none** (B) | K |
| CS108 | `freeze` | that cut is not counted as replaced (`self.replaced += 1;` → removed) | P44 | N |
| CS109 | `freeze` | `lo` is the count: with no cut held it leaves out what the open map was given (`let lo = self.next_lo();` → `let lo = self.count();`) | P24 +5 | M: `lo` |
| CS110 | `freeze` | flag `REPLACED_AT_INSTANT` (`self.mutants.has(Mutants::REPLACED_AT_INSTANT)` → `!self.mutants.has(Mutants::REPLACED_AT_INSTANT)`) | P44 +14 | H |
| CS111 | `flushed` | the phase is not looked at: a flush done twice moves the cut again (`cut.cut.phase != Phase::Flushing` → `cut.cut.number == 0`) | **none** (C) | H: only a cut whose flush is under way |
| CS112 | `flushed` | flag `REPLACED_MAP_DROPPED` (`self.mutants.has(Mutants::REPLACED_MAP_DROPPED)` → `!self.mutants.has(Mutants::REPLACED_MAP_DROPPED)`) | P12 +6 | M |
| CS113 | `flushed` | flag `REPLACED_COPIES_FREED` | P46 +2 | R |
| CS114 | `flushed` | the newer cut's phase is stored before it takes the map | **none** (B) | H at every store |
| CS115 | `flushed` | the newer cut's phase stays "flushing" (`self.set_phase(number, Phase::Waiting);` → removed) | P44 +6 | H |
| CS116 | `flushed` | the replaced cut's unneeded copies are not freed | **none** (B) | K |
| CS117 | `flushed` | the replaced cut is not counted (`self.replaced += 1;` → removed) | P44 | N |
| CS118 | `flushed` | with none waiting the cut is always the one being uploaded: two are (`None if !uploading => self.set_phase(number, Phase::Uploading)` → `None if !uploading \|\| uploading => self.set_phase(number, Phase::Uploading)`) | P44 +16 | H: exactly one is being uploaded, if any flush completed |
| CS119 | `flushed` | with nothing being uploaded the cut only waits (`None if !uploading => self.set_phase(number, Phase::Uploading)` → `None if !uploading => self.set_phase(number, Phase::Waiting)`) | P21 +27 | H: exactly one is being uploaded, if any flush completed |
| CS120 | `flush_failed` | the map always goes to the open map, past a newer cut (`.find(\|c\| c.number > number)` → `.find(\|c\| c.number > number && c.number == 0)`) | **none** (C) | M |
| CS121 | `flush_failed` | the map is dropped with the cut (`self.give(cut, heir);` → `let _ = heir; self.drop_map(cut);`) | P46 +2 | M |
| CS122 | `flush_failed` | the unneeded copies are not freed (`self.free_unneeded(None);` → removed) | **none** (B) | K |

### (g) Release

| Id | Function | Change | Caught by | The specification must say |
|---|---|---|---|---|
| CS123 | `release` | a cut that is not the one being uploaded can be released (`h.cut.number == number && h.cut.phase == Phase::Uploading` → `h.cut.number == number`) | **none** (C) | H |
| CS124 | `release` | the open map's `lo` is not stored when the last cut goes (`self.store(at::OPEN_LO, number);` → removed) | P23 +17 | M: `lo`, at every store |
| CS125 | `release` | the open map's `lo` is stored after the cut has gone | P09 +1 | M: `lo`, at every store |
| CS126 | `release` | the open map's `lo` becomes the count, not the cut's number (`self.store(at::OPEN_LO, number);` → `let count = self.count(); self.store(at::OPEN_LO, count);`) | **none** (A) | M: `lo`, at every store |
| CS127 | `release` | the cut's map is let go while the cut still names it (so it is not cleared) | P16 +3 | F: clean once unnamed |
| CS128 | `release` | the cut's map is cleared before the cut goes | P11 +1 | Z: a map is cleared only once unnamed |
| CS129 | `release` | the released cut gives its map to the next one | P12 +6 | M: the next cut's map is its own epochs' alone |
| CS130 | `release` | the cut that waits is not the next to be uploaded (`self.set_phase(waiting.cut.number, Phase::Uploading);` → `let _ = waiting;`) | P44 +8 | H |
| CS131 | `release` | the next cut is being uploaded though its flush is under way (`holds.iter().find(\|h\| h.cut.phase == Phase::Waiting)` → `holds.get(1)`) | P43 +1 | H |
| CS132 | `release` | the cut that waits is made the next before the released one goes | none here; `skyzfs-upload`: `a_death_at_any_store_into_the_cut_state_of_a_sparse_volume` +1 | H at every store: never two being uploaded |
| CS133 | `release` | the unneeded copies are not freed (`self.free_unneeded(None);` → removed) | P01 | K |
| CS134 | `release` | the hole set is not dropped (`self.drop_unneeded_holes();` → removed) | P39 +5 | O |

### (h) Abandoning

| Id | Function | Change | Caught by | The specification must say |
|---|---|---|---|---|
| CS135 | `abandon_uploading` | a cut that is not being uploaded is abandoned too (`&& cut.phase == Phase::Uploading` → removed) | **none** (C) | R: exact, a cut not asked for stays |
| CS136 | `abandon_uploading` | whatever number is asked, the cut being uploaded goes (`cut.number == number &&` → removed) | **none** (C) | R: exact, a cut not asked for stays |
| CS137 | `abandon` | the newest cut goes, not the oldest (`holds.first().copied()?` → `holds.last().copied()?`) | P18 +8 | H |
| CS138 | `abandon` | flag `ABANDONED_TO_FLUSHING` (`if self.mutants.has(Mutants::ABANDONED_TO_FLUSHING)` → `if !self.mutants.has(Mutants::ABANDONED_TO_FLUSHING)`) | P13 +2 | M, H |
| CS139 | `abandon` | flag `ABANDONED_TO_OPEN` (`if self.mutants.has(Mutants::ABANDONED_TO_OPEN)` → `if !self.mutants.has(Mutants::ABANDONED_TO_OPEN)`) | P13 +3 | M, H |
| CS140 | `abandon` | flag `ABANDONED_MAP_DROPPED` (`if self.mutants.has(Mutants::ABANDONED_MAP_DROPPED)` → `if !self.mutants.has(Mutants::ABANDONED_MAP_DROPPED)`) | P18 +7 | M, H |
| CS141 | `all_of` | flag `ABANDONED_COPIES_FREED` (`.has(Mutants::ABANDONED_COPIES_FREED)` → `.eq(&self.mutants)`) | P46 +2 | R |
| CS142 | `abandon` | an oldest cut not being uploaded gives its map to the open map, past a newer cut (`.get(1)` → `.get(HELD)`) | **none** (C) | M |
| CS143 | `abandon` | the cut that waits is not the next to be uploaded (`self.set_phase(waiting.cut.number, Phase::Uploading);` → `let _ = waiting;`) | P14 +4 | H |
| CS144 | `abandon` | the cut is counted before it goes | P34 +3 | N: each cut abandoned counts once, whatever store a death comes at |
| CS145 | `abandon` | the cut is not counted (its entry stays in the word) (`self.store(at::ABANDONED, abandoned + 1);` → `let _ = abandoned;`) | P03 +8 | N: each cut abandoned counts once, whatever store a death comes at |
| CS146 | `begin_abandoning` | the entry is not stored: a death in the abandoning counts nothing | P34 +3 | N: each cut abandoned counts once, whatever store a death comes at |
| CS147 | `begin_abandoning` | the entry is stored without the plus one: slot 0 is no entry, slot 1 names slot 0 (`(held.entry as u64 + 1)` → `(held.entry as u64)`) | P34 +3 | N: each cut abandoned counts once, whatever store a death comes at |
| CS148 | `abandon` | the unneeded copies are not freed (`self.free_unneeded(self.all_of(oldest.cut.number));` → removed) | P03 +3 | K |
| CS149 | `abandon_all_with` | only one cut goes (`for _ in 0..HELD {` → `for _ in 0..1 {`) | P19 +4 | H |
| CS150 | `abandon_all_with` | the open epoch is marked whole first (`let mut abandoned = Vec::new();` → `let mut abandoned = Vec::new(); let epoch = self.epoch(); self.store(at::WHOLE, epoch);`) | P13 | Z: a held whole cut stays whole until it is gone |
| CS151 | `abandon_all_with` | the open epoch is not marked whole (`self.store(at::WHOLE, self.epoch());` → removed) | P21 +4 | M: the next cut is whole, and holds every block changed |
| CS152 | `abandon_all_with` | the newest cut's epoch is marked, not the open one (`self.store(at::WHOLE, self.epoch());` → `self.store(at::WHOLE, self.count());`) | P21 +1 | M: the next cut is whole, and holds every block changed |
| CS153 | `abandon_all_with` | the open map is cleared before the epoch is marked | P20 +1 | M: the next cut is whole, and holds every block changed |
| CS154 | `abandon_all_with` | the hole set is dropped | P20 +1 | O |
| CS155 | `abandon_all_with` | flag `REWIND_KEEPS_D` (`!self.more.has(MoreMutants::REWIND_KEEPS_D)` → `self.more.has(MoreMutants::REWIND_KEEPS_D)`) | P42 | P |
| CS156 | `abandon_all_with` | the present blocks are not put in the open map (`self.maps.insert_range(&mut self.region, open, first, count);` → `let _ = (open, first, count);`) | Q06 | M: every present block |
| CS157 | `abandon_all_with` | the present blocks are put in the open map after the epoch is marked | **none** (A) | M: every present block |
| CS158 | `abandon_all_with` | only the first range of the present blocks is taken (`in present {` → `in present.iter().take(1) {`) | Q06 | M: every present block |

### (i) Settling after a death

| Id | Function | Change | Caught by | The specification must say |
|---|---|---|---|---|
| CS159 | `settle` | a cut recorded and not counted stays in its slot (`if self.load(base) > count {` → `if self.load(base) == u64::MAX && count > 0 {`) | P05 | Z, H |
| CS160 | `settle` | the newest cut's state is not made good after a death between the count and it (`self.put_newest(&newest.state, newest.itself);` → removed) | Q09 | U: exact after a take-up |
| CS161 | `settle` | the newest *held* cut is recorded as the newest, whatever the count (`newest.number == count &&` → removed) | Q11 | U: exact after a take-up |
| CS162 | `settle` | only the state is compared: a wrong "opens as itself" stays (`self.newest_cut() != Some((newest.state, newest.itself))` → `self.newest() != Some(newest.state)`) | **none** (C) | U: exact after a take-up |
| CS163 | `settle` | a taking by the open map is not finished (`if open.also == Some(donor.parts.first) {` → `if open.also == Some(MAPS + donor.parts.first) {`) | P46 | Z |
| CS164 | `settle` | a taking by a cut is not finished (`.find(\|heir\| heir.parts.also == Some(donor.parts.first))` → `.find(\|heir\| heir.parts.also == Some(MAPS + donor.parts.first))`) | P46 | Z |
| CS165 | `settle` | the cut under abandoning is counted though it is still held (`self.abandoned() + u64::from(gone)` → `self.abandoned() + 1 + u64::from(gone && !gone)`) | P34 +3 | N |
| CS166 | `settle` | the cut under abandoning is never counted (`self.abandoned() + u64::from(gone)` → `self.abandoned() + u64::from(gone && !gone)`) | P34 +3 | N |
| CS167 | `settle` | the entry stays in the word once its cut is counted (`self.abandoned() + u64::from(gone)` → `self.load(at::ABANDONED) + u64::from(gone)`) | P34 | N |
| CS168 | `settle` | the abandoning is judged before the takings are finished | P34 +3 | N |
| CS169 | `settle` | a cut's unfinished move is left (`self.finish(Heir::Cut(held.cut.number));` → `let _ = held;`) | **none** (A) | Z |
| CS170 | `settle` | the open map's unfinished move is left (`self.finish(Heir::Open);` → removed) | P15 +1 | Z |
| CS171 | `settle` | a flush under way is not taken as done by the start's sync (`self.flushed(cut.number);` → removed) | P31 +4 | H after a take-up |
| CS172 | `settle` | a cut whose flush was under way is let go, not kept (`self.flushed(cut.number);` → `self.flush_failed(cut.number);`) | P31 +4 | H after a take-up |
| CS173 | `settle` | two waiting cuts stay two (`self.give(*older, Heir::Cut(newest.cut.number));` → `let _ = (older, newest);`) | **none** (C) | H after a take-up |
| CS174 | `settle` | no cut is made the one being uploaded (`self.set_phase(oldest.number, Phase::Uploading);` → `let _ = oldest;`) | P12 +4 | H after a take-up |
| CS175 | `settle` | a mark the newest cut has taken is not cleared (`if self.mark() == self.newest() {` → `if self.mark() == self.newest() && self.mark().is_none() {`) | Q09 | U: cleared exactly when a cut took it |
| CS176 | `settle` | every mark is cleared (`if self.mark() == self.newest() {` → `if self.mark().is_some() {`) | Q10 +1 | U: cleared exactly when a cut took it |
| CS177 | `settle` | maps that nothing names are not cleared (`self.let_go(map);` → `let _ = map;`) | P11 | F after a take-up |
| CS178 | `settle` | the unneeded records are not freed (`self.free_unneeded(None);` → removed) | **none** (B) | K after a take-up |
| CS179 | `settle` | the hole set is not dropped (`self.drop_unneeded_holes();` → removed) | P45 | O after a take-up |

### (j) Records of copies

| Id | Function | Change | Caught by | The specification must say |
|---|---|---|---|---|
| CS180 | `needed` | a record made in the epoch after `lo` is not needed (`lo < number`) (`record.lo <= h.cut.number` → `record.lo < h.cut.number`) | P17 +4 | R: `lo <= number < hi`, both ends |
| CS181 | `needed` | a record is needed by the cut of its `hi` too (`h.cut.number < record.hi` → `h.cut.number <= record.hi`) | P45 +1 | K: only what is read |
| CS182 | `needed` | every record of a held cut's epochs is needed, in its map or not (`&& self.reads_content(h, record.block)` → removed) | **none** (B) | K: only what is read |
| CS183 | `needed` | a whole cut's need of a block outside its map is not counted (`self.reads_content(h, record.block)` → `self.in_parts(h.parts, record.block)`) | P45 +2 | R: a whole cut reads blocks outside its map |
| CS184 | `free_record` | the record is freed in memory only (`self.store_record(base, 0);` → `let _ = base;`) | P11 | K after a take-up |
| CS185 | `free_record` | the slot is not free again (`self.free_records.push(index);` → removed) | P03 +6 | K |
| CS186 | `free_record` | every record of the block leaves the index (`list.retain(\|&i\| i != index);` → `list.clear();`) | P11 +2 | K |
| CS187 | `bound` | the bound is not held to the room for records (`.min(self.capacity as u64 * BLOCK_SIZE)` → removed) | **none** (C) | K, for a bound given anew at a start |
| CS188 | `reads_content` | a cut that counts every block reads only its map (`(self.counts_every_block(&held.cut) && !self.hole_of(&held.cut, block))` → `(held.entry > HELD && !self.hole_of(&held.cut, block))`) | P03 +8 | R |
| CS189 | `reads_content` | a hole's zeros are content: a write into a hole is copied (`&& !self.hole_of(&held.cut, block)` → removed) | P41 +1 | K: a hole needs no copy |
| CS190 | `wanted` | the oldest held cut whose map holds the block, not the newest (`holds.iter().rev().find(` → `holds.iter().find(`) | P11 | R: a record's epochs are exactly those in which the block held that content |
| CS191 | `wanted` | the record's `lo` is the cut's own `lo`: one epoch too early (`newest.cut.lo + 1` → `newest.cut.lo`) | P11 | R: a record's epochs are exactly those in which the block held that content |
| CS192 | `wanted` | always 0: the copy counts for every older cut too (`newest.cut.lo + 1` → `0 * newest.cut.lo`) | P11 | R: a record's epochs are exactly those in which the block held that content |
| CS193 | `wanted` | a block in no held map is never copied, whole cuts or not (`.then_some(0)` → `.then_some(0).filter(\|_\| self.blocks == 0)`) | P03 +8 | R |
| CS194 | `wanted` | with the block in no map, only the newest held cut is asked | P45 +2 | R |

### (k) A change

| Id | Function | Change | Caught by | The specification must say |
|---|---|---|---|---|
| CS195 | `change` | a range is not cut at the volume's end (`.min(self.blocks)` → removed) | **none** (C) | E: exact for every `first` and `count` |
| CS196 | `change` | `wrapping_add` for `saturating_add`: a change that overflows is no change (`first.saturating_add(count)` → `first.wrapping_add(count)`) | **none** (C) | E: exact for every `first` and `count` |
| CS197 | `change` | the discard bits are not cleared before the first part (`self.clear_written(first, end);` → removed) | **none** (C) | P: a write wins over a discard before it |
| CS198 | `change` | the discard bits are not cleared again once a part is recorded (`self.clear_written(run, from.min(end));` → `let _ = run;`) | P43 +1 | P: a write wins over a discard before it |
| CS199 | `change` | the records and bits are stored before the copies are made | P28 +9 | Z: copy whole, then record, then bit, then the write |
| CS200 | `change` | the bits are set before the copies are made and recorded (`let made = plan.copy(io);` → `self.set_bits(plan.from, plan.to); let made = plan.copy(io);`) | P17 +3 | Z: copy whole, then record, then bit, then the write |
| CS201 | `change` | a copy that failed is taken as made (`let made = plan.copy(io);` → `let made = plan.copy(io).or(Ok(()));`) | P28 +6 | R: with a copier that fails |
| CS202 | `plan` | a block already in the open map is planned again (`if self.in_parts(open, block) {` → `if self.in_parts(open, block) && self.blocks == 0 {`) | **none** (A) | W |
| CS203 | `plan` | a record made for this change before a death is made again (`record.hi == plan.epoch` → `record.hi > plan.epoch`) | **none** (B) | K after a take-up |
| CS204 | `plan` | any record of the block, of an older epoch too, counts as made for this change (`record.hi == plan.epoch` → `record.hi <= plan.epoch`) | P11 +2 | R |
| CS205 | `plan` | the bound is not looked at (`if self.copied() + BLOCK_SIZE > self.bound() {` → `if self.copied() > self.bound() + self.blocks * BLOCK_SIZE {`) | P03 +5 | K: the bound holds |
| CS206 | `plan` | a cut goes one copy before the bound is reached | P34 +2 | H: a cut goes only when it has to |
| CS207 | `plan` | only one cut goes at the bound, though the copies stay past it (`self.unplan(&mut plan, gone);` → `self.unplan(&mut plan, gone); break;`) | P43 +1 | K: the bound holds |
| CS208 | `plan` | the copies planned for a cut that went stay in the plan (`self.unplan(&mut plan, gone);` → `let _ = gone;`) | P03 | K |
| CS209 | `plan` | the held cuts are not read again after the bound | P03 | K |
| CS210 | `plan` | the open map is not read again after the bound | **none** (C) | M: the open map's first part after a move |
| CS211 | `plan` | the slots are not put in the order of the blocks (`slots.sort_unstable();` → removed) | P01 | W |
| CS212 | `plan` | flag `DISCARD_COPY_SKIPPED` (`self.more.has(MoreMutants::DISCARD_COPY_SKIPPED)` → `!self.more.has(MoreMutants::DISCARD_COPY_SKIPPED)`) | P43 +1 | R after a take-up, when `D` is gone |
| CS213 | `unplan` | a slot taken out of the plan is not free again (`self.free_records.push(copy.slot);` → `let _ = copy;`) | P03 | K |
| CS214 | `runs` | blocks in a row are one run whatever their slots (`&& last.slot + 1 == copy.slot` → removed) | P43 +1 | R: each copy in its own slot |
| CS215 | `runs` | slots in a row are one run whatever their blocks (`last.block + 1 == copy.block &&` → removed) | P01 +3 | R: each copy in its own slot |
| CS216 | `runs` | every copy is a run of its own (`last.block + 1 == copy.block &&` → `last.block == copy.block &&`) | P01 +1 | W |
| CS217 | `copy, impl Plan` | a failed run is told as made: the index after it (`.map_err(\|e\| (at, e))?;` → `.map_err(\|e\| (at + n, e))?;`) | P28 +5 | R: with a copier that fails |
| CS218 | `copy, impl Plan` | a failed write of a copy is not told (`.and_then(\|()\| io.write_copies(slot, &buf))` → `.map(\|()\| { let _ = io.write_copies(slot, &buf); })`) | P28 +6 | R: with a copier that fails |
| CS219 | `record_plan` | a record's block is stored before its epochs | P11 | Z |
| CS220 | `store_record` | flag `COPY_UNRECORDED` (`self.mutants.has(Mutants::COPY_UNRECORDED)` → `!self.mutants.has(Mutants::COPY_UNRECORDED)`) | P11 +2 | Z |
| CS221 | `record_plan` | a record holds the epoch after too (`hi` one more) (`plan.epoch << 32` → `(plan.epoch + 1) << 32`) | P11 +4 | R: the content in `[lo, hi)`, `hi` left out |
| CS222 | `record_plan` | the bits are set before the records | P11 +2 | Z: the record before the bit |
| CS223 | `record_plan` | the copies made before a failed run are not recorded (`&plan.copies[..made]` → `&plan.copies[..if failed.is_some() { 0 } else { made }]`) | P17 | R |
| CS224 | `record_plan` | the slots of the copies not made are not free again (`self.free_records.push(copy.slot);` → `let _ = copy;`) | P28 +2 | K |
| CS225 | `record_plan` | at a failed run the bits of the whole part are set (`self.set_bits(plan.from, block);` → `self.set_bits(plan.from, plan.to);`) | P17 | M, R: with a copier that fails at any run |
| CS226 | `record_plan` | at a failed run the bits before it are not set (`self.set_bits(plan.from, block);` → removed) | P17 | M, R: with a copier that fails at any run |
| CS227 | `record_plan` | the change goes on after the part, not after the failed block (`Ok(block + 1)` → `Ok(plan.to)`) | P27 +3 | M, R: with a copier that fails at any run |
| CS228 | `record_plan` | the failed block's bit is not set (`self.maps.insert(&mut self.region, open.first, block);` → `let _ = open;`) | **none** (C) | M, R: with a copier that fails at any run |
| CS229 | `record_plan` | the failed block's bit is set before the cuts that need it go | **none** (A) | Z: no bit without a copy while a cut needs one |
| CS230 | `record_plan` | the cuts that need the failed copy stay (`self.abandon_needing(&holds, block);` → `let _ = &holds;`) | P28 +6 | R |
| CS231 | `record_plan` | flag `COPY_FAILURE_FAILS` (`self.mutants.has(Mutants::COPY_FAILURE_FAILS)` → `!self.mutants.has(Mutants::COPY_FAILURE_FAILS)`) | P28 +7 | E: a copy that fails never fails the change |
| CS232 | `abandon_needing` | the oldest cut that holds the block, and every newer one, go (`.rposition(\|h\| self.in_parts(h.parts, block))` → `.position(\|h\| self.in_parts(h.parts, block))`) | Q08 +2 | H: the older cuts stay |
| CS233 | `abandon_needing` | the newer cuts stay (`holds[from..].iter().rev()` → `holds[from..=from].iter().rev()`) | P24 +5 | R |
| CS234 | `abandon_needing` | every held cut goes (`holds[from..].iter().rev()` → `holds[from.min(0)..].iter().rev()`) | P27 +3 | H: the older cuts stay |
| CS235 | `abandon_needing` | the cuts go oldest first (`holds[from..].iter().rev()` → `holds[from..].iter()`) | P24 +1 | M: the donor's map and `lo` |
| CS236 | `abandon_needing` | a cut that counts every block and reads the block in no map stays (`.or_else(\|\| holds.iter().rposition(\|h\| self.reads_content(h, block)))` → removed) | P28 +1 | R |
| CS237 | `abandon_needing` | the cuts are not counted (`self.store(at::ABANDONED, abandoned + 1);` → `self.store(at::ABANDONED, abandoned);`) | P25 | N |
| CS238 | `abandon_needing` | each cut is counted before it goes | Q11 | N |
| CS239 | `abandon_needing` | the unneeded copies are not freed (`self.free_unneeded(None);` → removed) | P29 +1 | K |
| CS308 | `change` | a change of any length is planned as one part (`from.saturating_add(RUN_BLOCKS)` → `from.saturating_add(count)`) | P01 | W: one read or write is at most 1 MiB |

### (l) Reading a held cut

| Id | Function | Change | Caught by | The specification must say |
|---|---|---|---|---|
| CS240 | `read` | a discarded block reads its content (`self.discarded_in(cut.parts, block)` → `self.blocks == 0 && self.discarded_in(cut.parts, block)`) | P42 +3 | R |
| CS241 | `read` | a block a newer cut or the open map discarded reads as zeros too (`self.discarded_in(cut.parts, block)` → `self.discarded_in(cut.parts, block) \|\| self.discarded_in(self.open(), block)`) | P43 +1 | R: the cut's own `D` alone |
| CS242 | `read` | a block outside the map of a cut that is not whole reads as the image (`return Some(Read::Unchanged);` → `return Some(Read::Image);`) | P31 +7 | R |
| CS243 | `read` | the hole set is not read: a hole's block reads as the image | P40 +8 | O |
| CS244 | `read` | a change in the open epoch is not seen | P01 +8 | R |
| CS245 | `read` | a change in a newer held cut's epochs is not seen (`holds[at + 1..]` → `holds[holds.len()..]`) | P31 +5 | R |
| CS246 | `read` | the cut's own changes count as made after it (`holds[at + 1..]` → `holds[at..]`) | **none** (C) | R |
| CS247 | `read` | a record whose `hi` is the cut's number is read (`number < record.hi` → `number <= record.hi`) | P11 +2 | R |
| CS248 | `read` | a record of a later `lo` is read (`record.lo <= number &&` → removed) | P11 | R |
| CS249 | `read` | a block with no record reads as unchanged, not as the image (mid-taking) (`.map_or(Read::Image,` → `.map_or(Read::Unchanged,`) | P46 | Z: a view between two stores of a taking |
| CS250 | `in_hole` | a dropped hole set is still read (`self.holes() != Holes::Held` → `self.holes() == Holes::None`) | **none** (C) | O |
| CS251 | `hole_of` | a cut whose `lo` is not 0 reads holes as zeros (`cut.lo == 0 &&` → removed) | **none** (C) | O |
| CS252 | `hole_of` | both: a dropped set is read, by a cut whose `lo` is not 0 | P04 +1 | O |
| CS253 | `drop_unneeded_holes` | dropped while a held cut with `lo` 0 reads by it | P45 | O |
| CS254 | `drop_unneeded_holes` | dropped while the next cut's `lo` is 0 | P10 +1 | O |
| CS255 | `hole_run_end` | the run goes on past `stop` to its chunk's end | P32 +9 | O, Q |
| CS256 | `hole_run_end` | the bits before the block's chunk count too (`(word >> (chunk % 64)).trailing_ones()` → `word.trailing_ones()`) | P48 +2 | O, Q |
| CS257 | `zero_run_end` | the map's next block does not end the run (`.unwrap_or(stretch)` → `.unwrap_or(stretch).max(stretch)`) | P32 +9 | O, Q |
| CS258 | `zero_run_end` | a run ends where the look does, every 4096 blocks (`if end < stretch \|\| stretch >= self.blocks {` → `if end <= stretch {`) | P32 +2 | W |
| CS259 | `map_from` | the second part's blocks are left out | P14 | Q |
| CS260 | `map_from` | the discarded blocks are left out (`Some(self.with_discarded(&maps, changed, from, limit))` → `Some(changed)`) | P16 +2 | Q |
| CS261 | `map_from` | a whole cut lists only the blocks changed (`if self.counts_every_block(&cut.cut) {` → `if self.counts_every_block(&cut.cut) && self.blocks == 0 {`) | P23 +8 | Q |
| CS262 | `map_from` | of a whole cut the last block is left out | P23 +7 | Q |
| CS263 | `slice_from` | a discarded block is named to be read, where the cut reads no holes (`if !self.take_discarded(&cut, block, &mut slice) {` → `if self.blocks > 0 \|\| !self.take_discarded(&cut, block, &mut slice) {`) | P16 +2 | Q, R |
| CS264 | `slice_from` | a discarded block is named to be read, where the cut reads holes | P43 +1 | Q, R |
| CS265 | `slice_from` | a block written into a hole before the instant is named as zeros (`\|\| self.in_parts(cut.parts, block)` → removed) | P32 +7 | Q, R |
| CS266 | `slice_from` | the runs of zeros in a slice are not bounded | P35 +1 | Q: bounded |
| CS267 | `slice_from` | the slice after one that ends at the limit leaves a block out (`slice.next = (block < self.blocks).then_some(block);` → `slice.next = (block + 1 < self.blocks).then_some(block + 1);`) | P35 +9 | Q: no block left out |
| CS268 | `changed_after` | a cut whose own epoch is the whole one says `None` (`>=`) (`self.whole() > number` → `self.whole() >= number`) | Q01 +12 | E. A `None` is safe, and keeps bits of the intent map |
| CS269 | `changed_after` | a later whole mark is not seen: the answer is the maps' words (`self.whole() > number` → `self.whole() == u64::MAX`) | **none** (C) | E: `None` when all may have changed |
| CS270 | `changed_after` | the open map is left out | Q02 +2 | E: every word changed after the cut |
| CS271 | `changed_after` | the newer held cuts are left out (`.filter(\|h\| h.cut.number > number)` → `.filter(\|h\| h.cut.number > number && h.entry > HELD)`) | Q02 +3 | E: every word changed after the cut |
| CS272 | `changed_after` | second parts are left out (`maps.extend(parts.also);` → removed) | **none** (C) | E: every word changed after the cut |
| CS301 | `zero_run_end` | each look into the hole set begins at the run's first block (cost) (`self.hole_run_end(from, stop)` → `self.hole_run_end(block, stop)`) | P33 | W |
| CS302 | `zero_run_end` | each look into the map begins at the run's first block (cost) (`maps, from, stretch)` → `maps, block, stretch)`) | P33 | W |
| CS303 | `zero_run_end` | each look into the map goes to the volume's end (cost) | P48 +1 | W |
| CS304 | `hole_run_end` | the look goes to the hole's end, past `stop` (cost) (`stop.div_ceil(HOLE_BLOCKS).min(chunks)` → `chunks`) | P47 +1 | W |
| CS305 | `slice_from` | a limit of 0 gives an empty slice that goes on from itself (`let limit = limit.max(1);` → removed) | **none** (C) | Q: at least one block |
| CS306 | `slice_from` | the limit on the blocks is not looked at, where the cut reads holes (`&& slice.blocks.len() < limit` → `&& slice.blocks.len() < limit.max(usize::MAX)`) | P48 +2 | Q: bounded |
| CS307 | `map` | the second part's blocks are left out | P14 +1 | Q |

### (m) Discards, `state/discard.rs`

| Id | Function | Change | Caught by | The specification must say |
|---|---|---|---|---|
| CS273 | `notes_discards` | flag `DISCARD_ON_CACHE`: a `cache` volume notes discards (`!self.present_only \|\|` → `!self.present_only \|\| self.present_only \|\|`) | **none** (C) | P: none on a `cache` volume |
| CS274 | `discard` | a discard sets the changed bit too: the next write makes no copy | P42 +4 | R: a discard sets no `C` |
| CS275 | `discard` | a range is not cut at the volume's end (`.min(self.blocks)` → removed) | **none** (C) | E |
| CS276 | `discard` | a discard is noted in the newest held cut's map, if one is held (`let open = self.open().first;` → `let open = self.holds().last().map_or(self.open().first, \|h\| h.parts.first);`) | P26 +3 | P |
| CS277 | `discard` | a discard clears the range's bits (a second discard undoes the first) | P43 +1 | P |
| CS278 | `clear_written` | flag `DISCARD_KEEPS_ON_WRITE` (`self.more.has(MoreMutants::DISCARD_KEEPS_ON_WRITE)` → `!self.more.has(MoreMutants::DISCARD_KEEPS_ON_WRITE)`) | P43 +1 | P |
| CS279 | `clear_written` | only the open map's first part is cleared (`.chain(open.also)` → removed) | **none** (C) | P. The open map has two parts only inside a call or a death, and `D` does not outlive a death |
| CS280 | `clear_written` | every map's bits are cleared, the held cuts' too (`std::iter::once(open.first).chain(open.also)` → `0..MAPS + 0 * open.first`) | P26 +2 | P |
| CS281 | `clear_written` | the last block of a write keeps its bit (`remove_range(plane, map, first, end - first)` → `remove_range(plane, map, first, end - first - 1)`) | P43 +1 | P |
| CS282 | `discarded_in` | the second part is not looked at (`.chain(parts.also)` → removed) | **none** (C) | P, inside a call |
| CS283 | `take_discards` | flag `GIVE_NO_MASK` (`!self.more.has(MoreMutants::GIVE_NO_MASK)` → `self.more.has(MoreMutants::GIVE_NO_MASK)`) | P26 +2 | P: `D_heir or (D_donor and not C_heir)` |
| CS284 | `take_discards` | the donor's bits are masked by the donor's own changed blocks (`maps.word(&self.region, first, word)` → `maps.word(&self.region, also, word)`) | P26 +2 | P: `D_heir or (D_donor and not C_heir)` |
| CS285 | `take_discards` | the roles go by size: the smaller part's bits are masked by the larger's changed blocks (`let words = self.discard_words(also);` → `let (first, also) = (large, small); let words = self.discard_words(also);`) | P43 +1 | P: `D_heir or (D_donor and not C_heir)` |
| CS286 | `take_discards` | the heir's bits are masked by the donor's changed blocks too | P43 +1 | P: `D_heir or (D_donor and not C_heir)` |
| CS287 | `discard_words` | flag `D_BY_C_SUMMARY` (`self.more.has(MoreMutants::D_BY_C_SUMMARY)` → `!self.more.has(MoreMutants::D_BY_C_SUMMARY)`) | P26 +3 | P: the plane's own summary |
| CS288 | `let_go_discards` | flag `D_NOT_CLEARED_AT_LET_GO` (`\|\| self.more.has(MoreMutants::D_NOT_CLEARED_AT_LET_GO)` → `\|\| !self.more.has(MoreMutants::D_NOT_CLEARED_AT_LET_GO)`) | P16 +2 | F, P: a clean map has no `D` |
| CS289 | `freeze` | flag `DISCARD_NOT_FROZEN` (`self.more.has(MoreMutants::DISCARD_NOT_FROZEN)` → `!self.more.has(MoreMutants::DISCARD_NOT_FROZEN)`) | P42 +4 | F, P: a clean map has no `D` |
| CS290 | `clear_discards` | only the open map's bits go | **none** (C) | P |
| CS291 | `with_discarded` | a block both changed and discarded is listed twice (`all.dedup();` → removed) | P43 +1 | Q |
| CS292 | `with_discarded` | the list is not in order (`all.sort_unstable();` → removed) | P43 +1 | Q |
| CS293 | `with_discarded` | the next block is the changed blocks' alone (`for after in [cnext, dnext].into_iter().flatten() {` → `for after in [cnext, dnext].into_iter().take(1).flatten() {`) | Q16 | Q |
| CS294 | `with_discarded` | more than `limit` blocks are given (`all.truncate(limit);` → removed) | P43 +1 | Q |
| CS295 | `take_discarded` | a discard over a block not changed counts as a read saved (`if self.in_parts(cut.parts, block) \|\| self.counts_every_block(&cut.cut) {` → `if block < self.blocks {`) | P16 +2 | N: `discard_saved` |
| CS296 | `take_discarded` | a run is one block longer than it is at each join (`*count += 1` → `*count += 2`) | P16 +2 | Q, R |
| CS297 | `take_discarded` | blocks not in a row are one run (`if *first + *count == block =>` → `if *first + *count <= block =>`) | P43 +1 | Q, R |
| CS309 | `discarded` | the second part's blocks are left out (`.chain(cut.parts.also)` → removed) | **none** (C) | P, inside a call |
| CS310 | `discard` | the first discard makes a plane, a later one makes it anew (`let dmaps = self.dmaps;` → `let dmaps = self.dmaps; if end - first > 64 { self.discards = None; }`) | **none** (B) | P: exact. A forgotten discard is safe |

## Why the others that nothing catches are B or C

| Id | | |
|---|---|---|
| CS059 | B | the newest cut's slot only, which `settle` makes good while the cut is held |
| CS061 | B | the status and the publish read it after the cut is gone |
| CS064 | B | `settle` clears it at the next start |
| CS107 | B | copies kept until the next cut goes; the bound is reached sooner |
| CS114 | B | a death between: two cuts wait, and `settle` joins them |
| CS116 | B | as CS107 |
| CS122 | B | as CS107, on a volume that has failed |
| CS178 | B | after a death between a cut's going and the freeing; freed when the next cut goes |
| CS182 | B | as CS107 |
| CS203 | B | a second copy of the same content, after a death between record and bit |
| CS310 | B | a discard may be forgotten; the cut then carries content |
| CS311 | B | cost: a taking moves the donor's map, however large |
| CS007 | C | only with a bound under 4096 bytes |
| CS012 | C | the start token, new at each open, refuses the state as well |
| CS036 | C | the identity differs too |
| CS037 | C | `Taken::open` keeps a region only at a length that fits |
| CS041 | C | two random identities with the same first half |
| CS054 | C | the mark is stored only with no cut held |
| CS075 | C | no map is let go or taken while a taking is under way; `settle` finishes them first |
| CS076 | C | as CS075 |
| CS083 | C | `move_into` returns when both are one map |
| CS086 | C | one taking at a time, and `give` ends it |
| CS087 | C | as CS086 |
| CS111 | C | the store completes a cut's flush once |
| CS120 | C | a freeze lets the flushing cut go first, so no newer cut is held |
| CS123 | C | `release_cut` checks the phase too |
| CS135 | C | both callers ask `uploading(number)` first |
| CS136 | C | as CS135: both callers ask `uploading(number)` first |
| CS142 | C | the oldest cut is being uploaded whenever a newer one is held |
| CS162 | C | two cuts one after the other never have the same state |
| CS173 | C | `flushed` joins them; only CS114's death makes two |
| CS187 | C | a kept region has room for the bound asked, else it is made again |
| CS195 | C | the store passes ranges within the volume |
| CS196 | C | as CS195 |
| CS197 | C | the second clearing covers it; CS198 is caught |
| CS210 | C | the open map takes a map there only when no cut is left, and then no copy is wanted |
| CS228 | C | the cut let go gives the bit with its map, or the open epoch counts as whole. Exact maps reject it |
| CS246 | C | with no change after the cut there is no record of its epoch, so it reads the image all the same |
| CS250 | C | alone, `lo == 0` in `hole_of` covers it; CS252 plants both |
| CS251 | C | alone, `holes() != Held` in `in_hole` covers it; CS252 plants both |
| CS269 | C | no cut is held from before a mark, and on a `cache` volume the open map then holds every present block |
| CS272 | C | as CS075 |
| CS273 | C | the store does not call `discard` there |
| CS275 | C | as CS195; `insert_range` cuts the range too |
| CS279 | C | the open map has a second part only inside a call or after a death, and `D` does not outlive a death |
| CS282 | C | as CS279 |
| CS290 | C | every map but the open one is let go by then |
| CS299 | C | the memory is new, and `check` finds no state in it |
| CS300 | C | the token is random and in no state yet |
| CS305 | C | the store refuses a buffer under a block |
| CS309 | C | as CS279 |

## Defects in the callers

Existing flags that act outside the two files but break what the state's theorem assumes of its caller. The proof does not reject them; the test named has to stay. Tests are in `inplace::tests` unless said.

| Flag | What the caller owes | Test that stays |
|---|---|---|
| `COPY_AFTER_OVERWRITE` | the write begins after `change` returns | `cuts::a_held_cut_reads_as_the_volume_at_its_instant_after_an_overwrite`, `state::tests::the_tests_notice_each_defect_of_the_cut_state` |
| `MARK_BEFORE_WHOLE`, `MARK_AFTER_COMPLETION` | `set_mark` between the write and its completion | `cuts::a_death_at_any_store_of_a_mark_leaves_the_group_cut_whole` |
| `CUT_AT_RECEIPT` | `freeze` at the flush's barrier | `cuts::a_cut_is_counted_at_its_flushs_barrier` |
| `PASSES_WAITING_FLUSH` | no later write begins before the freeze | `nothing_received_after_a_waiting_flush_begins_before_it` |
| `DISCARD_AT_RECEIPT` | `discard` when executed, not when received | `discard::a_discard_behind_a_waiting_flush_belongs_to_the_next_cut` |
| `COPIES_SYNC_UNCHECKED`, `ACKNOWLEDGED_TRUSTED` | the copies are on the disk before a state is taken up | `cuts::a_held_cut_is_taken_up_only_where_its_state_is_trusted` |
| `START_KEPT_WITHOUT_CUTS` | every open writes a new token | `cuts::a_start_that_holds_no_cuts_between_two_that_do` |
| `START_AFTER_ACKNOWLEDGING` | the token before the marker goes | `cuts::an_acknowledging_open_lost_at_any_write_leaves_the_marker_or_a_new_token` |
| `MARK_KEPT_ON_CREATED` | the mark is cleared on a created device | `cuts::a_start_on_a_created_device_keeps_no_mark` |
| `REWIND_NOT_WHOLE`, `REWIND_BY_TOP_ONLY` | `abandon_all` before a rewind's freeze | `discard::a_rewind_abandons_every_cut_and_makes_the_next_whole` |
| `NO_REWIND_START_CHECK` | the same at a start | `discard::a_start_after_a_death_in_a_rewind_makes_the_next_cut_whole`, `discard::a_start_after_a_death_before_the_first_flush_of_an_import_by_f_fires` |
| `CACHE_MISMATCH_COUNTS_ABSENT`, `CACHE_BEGIN_NOT_WHOLE` | a `cache` volume begins and abandons by its present blocks | `cache::a_mismatch_on_a_cache_volume_cuts_every_present_block`, `cache::a_cache_volumes_start_with_no_intent_map_cuts_onto_the_present_base` |

## Not defects

A specification that rejects these is stricter than the rules need. By reading, not run.

- `wanted` gives 1 and not 0 for a block in no held map: cuts begin at 1.
- `give` stores the open map's `lo` though other cuts are held: it is not read until none is.
- `finish` without its step "both parts are the larger map": `set_parts` stores the first part first, which is the same store. (With the order of `set_parts` turned round as well it is CS079.)
- `free_map` gives any clean map, and `plan` any free slots.
- `begin_marked` stores the hole set's word before its bits: both come before the magic.

## Tests named above

P: `inplace::state::tests`. Q: other modules of `inplace`.

| | |
|---|---|
| P01 | `a_change_copies_each_run_in_one_read_and_one_write` |
| P02 | `a_chunk_is_a_hole_only_where_all_of_it_is` |
| P03 | `a_cut_abandoned_while_a_change_is_planned_takes_its_planned_copies` |
| P04 | `a_cut_made_whole_after_the_drop_reads_the_holes_written_before_it` |
| P05 | `a_cut_recorded_and_not_counted_is_none` |
| P06 | `a_daemon_lost_inside_a_begin_with_holes_leaves_the_set_whole_or_no_state` |
| P07 | `a_daemon_lost_inside_begin_leaves_no_state_half_begun` |
| P08 | `a_death_at_any_store_leaves_every_held_cut_whole` |
| P09 | `a_death_at_any_store_through_mismatches_leaves_every_held_cut_whole` |
| P10 | `a_death_between_a_holes_bit_and_its_write_reads_the_image` |
| P11 | `a_death_between_a_records_two_words` |
| P12 | `a_death_in_a_release_leaves_the_cut_being_uploaded_or_gone` |
| P13 | `a_death_while_a_mismatch_abandons_leaves_the_oldest_cut_whole` |
| P14 | `a_death_while_a_mismatch_abandons_the_held_cuts` |
| P15 | `a_death_while_a_refused_copy_lets_cuts_go` |
| P16 | `a_discard_where_no_block_changed_moves_and_goes_with_its_map` |
| P17 | `a_failed_run_in_the_middle_of_a_change_keeps_what_an_older_cut_reads` |
| P18 | `a_map_is_listed_from_any_block_over_several_words_of_summary` |
| P19 | `a_mismatch_abandons_every_held_cut_and_the_next_cut_holds_the_whole_volume` |
| P20 | `a_mismatch_while_the_holes_are_held_keeps_them_and_the_writes_before_it` |
| P21 | `a_mismatch_with_no_cut_held_makes_the_next_cut_whole` |
| P22 | `a_named_region_of_version_2_is_kept_at_its_own_length` |
| P23 | `a_new_states_first_cut_holds_the_whole_volume` |
| P24 | `a_refused_copy_for_the_oldest_cut_leaves_the_next_cut_its_lo` |
| P25 | `a_refused_copy_gives_back_the_room_of_the_cuts_that_went` |
| P26 | `a_refused_copy_gives_the_discards_of_the_cuts_it_lets_go` |
| P27 | `a_refused_copy_lets_go_the_cut_that_reads_it_and_every_newer_one` |
| P28 | `a_refused_copy_that_lets_every_cut_go_copies_nothing_more` |
| P29 | `a_refused_run_stops_the_copies_after_it` |
| P30 | `a_region_of_another_version_volume_or_boot_is_refused` |
| P31 | `a_region_of_version_2_is_read_as_it_was_written` |
| P32 | `a_run_of_zeros_goes_on_over_the_looks_to_the_next_block_of_the_map` |
| P33 | `a_run_of_zeros_over_an_empty_volume_reads_the_map_and_hole_set_once_over` |
| P34 | `a_second_start_after_a_death_in_an_abandoning_counts_the_cut_once` |
| P35 | `a_slice_names_at_most_its_runs_of_zeros` |
| P36 | `a_state_begun_from_an_intent_map_has_no_hole_set` |
| P37 | `a_state_begun_in_a_region_of_version_2s_length_is_of_version_2` |
| P38 | `a_state_keeps_the_name_of_the_start_that_began_it` |
| P39 | `a_whole_cut_slices_its_holes_as_runs_of_zeros` |
| P40 | `a_write_into_a_hole_before_the_instant_reads_as_written` |
| P41 | `a_write_into_a_hole_under_a_held_whole_cut_makes_no_copy` |
| P42 | `abandoning_every_cut_clears_every_discard` |
| P43 | `every_held_cut_reads_as_the_volume_at_its_instant` |
| P44 | `the_cuts_replaced_before_their_upload_are_counted` |
| P45 | `the_hole_set_holds_until_the_first_whole_cut_is_uploaded` |
| P46 | `the_rules_of_the_bound_and_of_replacing_hold_on_fixed_programs` |
| P47 | `the_slices_of_a_large_hole_read_the_hole_set_once_over` |
| P48 | `the_slices_of_a_sparse_volume_read_the_map_and_hole_set_once_over` |
| P49 | `the_state_of_a_tebibyte_takes_148_mib` |
| Q01 | `intent::model::a_map_is_not_taken_up_after_a_start_that_did_not_keep_it` |
| Q02 | `intent::model::after_a_power_cut_at_any_point_the_next_cut_holds_every_changed_block` |
| Q03 | `tests::cache::a_cache_state_taken_up_cuts_only_present_blocks_after_a_mismatch` |
| Q04 | `tests::cache::a_cache_volumes_start_with_no_intent_map_cuts_onto_the_present_base` |
| Q05 | `tests::cache::a_cut_of_a_cache_volume_holds_no_absent_block` |
| Q06 | `tests::cache::a_mismatch_on_a_cache_volume_cuts_every_present_block` |
| Q07 | `tests::cuts::a_committed_cut_the_bound_took_is_named_as_committed` |
| Q08 | `tests::cuts::a_copy_that_cannot_be_made_lets_its_cuts_go_and_the_write_goes_on` |
| Q09 | `tests::cuts::a_death_at_any_store_of_a_cuts_flush_cuts_the_group_once` |
| Q10 | `tests::cuts::a_death_at_any_store_of_a_mark_leaves_the_group_cut_whole` |
| Q11 | `tests::cuts::a_death_while_a_refused_copy_lets_a_cut_go_counts_it_once` |
| Q12 | `tests::cuts::a_failed_sync_of_the_copies_heard_by_a_start_that_is_lost` |
| Q13 | `tests::cuts::a_start_lost_after_it_trusted_the_state_leaves_it_to_the_next` |
| Q14 | `tests::cuts::a_write_whose_bit_a_clear_takes_while_it_waits_sets_it_again` |
| Q15 | `tests::cuts::the_newest_cut_says_it_opens_as_itself_after_it_is_let_go` |
| Q16 | `tests::discard::a_discard_across_a_word_and_of_the_last_block_is_noted_whole` |

**Tests of the module that no defect here failed:** `a_death_at_any_store_leaves_every_held_cut_whole_over_forty_programs`, `the_tests_notice_each_defect_of_the_cut_state`, `the_tests_notice_each_defect_of_discard_tracking`, `the_words_set_in_several_maps_are_those_not_zero_in_order`, `the_weight_of_a_map_is_the_words_a_pass_visits`, `a_slice_of_no_blocks_holds_one`, `a_bit_past_the_end_of_the_volume_is_not_listed`, `the_first_block_in_a_range_is_found_over_several_words_of_the_summary`. The first is ignored by default, the two `the_tests_notice_...` are controls and were not run, and the rest hold the maps' helpers, which stage 1's list covers.
