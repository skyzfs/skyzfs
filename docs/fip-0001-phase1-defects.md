# FIP-0001 stage 1: the list of defects

Written for §4.6, measure 2, by a reviewer agent who wrote none of the specification or proof. `fip-0001-phase1-defects.py` holds the planted changes, for the patches of measure 3; it names the code at `main` 6464594.


215 defects: 97 in the maps of changed blocks, 118 in the intent map. The proof has to reject 176 of them. The other 39 it cannot reject, or not in the trial, and a test has to (see 4 and 5 below). I did not write any of the specification or proof. Read at `main` 6464594.

**How "caught by" was found.** I planted 190 of them one at a time in a scratch copy and ran the tests: 138 are caught and 52 are not. The other 25 were not run: 5 are what the shipped code does with an input nobody passes, and 20 concern the token of §4.2, which is not built.

- Tests run: `inplace::state` and `inplace::intent`, the store's cut, discard, demote and evict tests as they apply, and for each defect that passed them, the store's other tests without the conformance suite.
- **"none"** means that no test in those runs failed. It does not mean that the shipped code can reach the defect.
- "+n" is how many further tests failed. For a defect caught early the two slowest death tests were not run, so n can be higher.

Changes after the list was written (2026-12-23): §4.2 now requires `kept_by` to end a running sync, so I79 is withdrawn, T14 leaves `kept_by` out and T21 is added. M88 is under "Not defects" and is not planted by the script.

**What to look at first**

1. **A map of more than one page.** I09, I28, I41, I42, I55, I73, I89 and I91 to I94 use the wrong page, and no test notices. §4.2 states the theorem for one page. If it is proved that way, neither the proof nor a test sees them. They matter above 32,672 regions, which is 127.6 GiB at the default region of 4 MiB.
2. **Defects that only the safety side accepts.** I34, I38, I44, I46, I48, I50, I51, I60, I95, T04 and T11 lose no durability. Only a contract that gives the whole value rejects them.
3. **Defects that only an exact step rejects.** M10, M13, M15, M24, M42, M44 and M61 are right again at the end of the call.
4. **Defects that need a test, because no theorem covers them.**
   - Page format and trust: I40, I41, I43, I80 to I84, I86 to I89, I97, I98. **No test catches I40, I41, I86 and I89 today.** A map read back over two full pages would.
   - The region's layout: M93, which the test of the format catches.
   - What the compiler has to refuse or warn about: T16 to T20 (T19: the test requires `IntentMap: Clone` and must not compile). They need `compile_fail` tests.
5. **Helpers that stay unproved in `skyzfs-local`:** `set_words`, `weight`, `blocks_from` and `blocks` (M27 to M30, M71 to M82, M89 to M91). Tests have to reject these. **No test catches M29, M30, M71, M72, M79, M80 and M89 today**; PR 1 adds them.

### The clauses

| | |
|---|---|
| **N** | After every store, the summary of each map names every word of it that is not zero |
| **X** | After every store, each bitmap word is its old value or its final one. For a move, the rule of §4.2 |
| **E** | The exact value of the map's words **and summary** at the end |
| **F** | After every store, everything else in the region is as before: other maps, the header, the records |
| **L** | The layout: maps are disjoint, long enough, and within `words()` |
| **R** | The exact result, for every input |
| **V** | The whole value of the intent map after the call, over all pages: what changes, and that every other field is as it was |
| **S** | A bit counted as durable is in every image a power cut may leave |

### (a) The maps, `state/maps.rs`

| Id | Function | Change | Caught by | The specification must say |
|---|---|---|---|---|
| M01 | `shape` | `bits = blocks / 64` (rounded down) | S2 +8 | L: every block below `blocks` has a word of its own map |
| M02 | `shape` | `summary = bits / 64` (rounded down) | U7, S1 +41 | L: every bitmap word has a summary bit of its own map |
| M03 | `summary_base` | stride `self.bits` instead of `summary + bits` | U7, S2 +8 | L: the ranges of two maps are disjoint |
| M04 | `words` | `(MAPS - 1) * (summary + bits)` | S2 +19 | L: `words` covers all `MAPS` maps, so the records begin after them |
| M05 | `contains` | `!= 0` on the whole word, bit not masked | S1 +39 | R: true exactly when that block's bit is set, not a neighbour's |
| M06 | `contains` | `&& load(summary_base(map)) != 0` added | S9 +1 | R: the result depends on the block's bit alone |
| M07 | `note_word` | never stores | U7, S1 +44 | N, at every store |
| M08 | `note_word` | stores `bit` instead of `summary \| bit` | S1 +28 | N for the words already noted, not only for this one |
| M09 | `insert` | flag `SUMMARY_AFTER_BIT`: noted after the bit | S2 +2 | N between the two stores, not only at the end |
| M10 | `insert` | stores `bits \| bit \| bit << 1`, then `bits \| bit` | S2 +2 | X (hole 1 of §2.3) |
| M11 | `insert` | never stores the bit | U7, S1 +52 | E: the block is in the map. N, X and F all accept this |
| M12 | `insert` | stores `bit` instead of `bits \| bit` | S1 +31 | E and X: the word's other blocks stay |
| M13 | `insert` | stores 0, then `bits \| bit` | S2 +3 | X: no block is out of the map between two stores |
| M14 | `insert` | returns early when `bits != 0` | S1 +27 | E |
| M15 | `insert` | zeroes the word behind the last map (the first record), then restores it | S2 +1 | F **at every store**. A frame given only as a postcondition accepts this |
| M16 | `insert` | also puts the block in map `map + 1` | S2 +46 | F: no other map changes |
| M17 | `insert_range` | `note_word` removed | S4 +16 | N |
| M18 | `insert_range` | mask not shifted by `within` | S4 +9 | E |
| M19 | `insert_range` | mask is always `u64::MAX` (blocks before and after the range) | S4 +7 | E: no block outside the range is added |
| M20 | `insert_range` | `while block + 64 <= end` | S4 +9 | E: the last, partial word counts too |
| M21 | `insert_range` | `.min(self.blocks)` removed | **none** | F and E: a range is cut at `blocks`, and nothing behind the map is written |
| M22 | `insert_range` | `wrapping_add` for `saturating_add` | **none** | E for every `first` and `count`, overflow included |
| M23 | `insert_range` | stores `mask` instead of `bits \| mask` | S6 +2 | E |
| M24 | `insert_range` | stores `u64::MAX`, then `bits \| mask` | **none** | X. The function's comment says no name points at the map, but `abandon_all_with` calls it on the open map |
| M25 | `insert_range` | stores only when `bits & mask == 0` | S6 +1 | E, for a word that holds some of the range |
| M26 | `insert_range` | `note_word` moved behind the store | **none** | N between the two stores |
| M27 | `set_words` | only the first of `maps` is walked | K6 +2 | R: the words set in **any** of the maps |
| M28 | `set_words` | `.all` for `.any` | K6 +2 | R |
| M29 | `set_words` | the filter on zero words removed | **none** | R: exactly the nonzero words. A superset is safe but keeps bits of the intent map for no reason |
| M30 | `set_words` | `sort_unstable` removed | **none** | R: ascending, no word twice |
| M31 | `noted_words` | `if` for `while`: one word for each summary word | S1 +26 | R: every noted word |
| M32 | `noted_words` | only the first summary word is read | S1 +1 | R, for a summary of more than one word (over 4096 blocks) |
| M33 | `noted_words` | `i + bit` for `i * 64 + bit` | S1 +1 | R |
| M34 | `move_into` | flag `MOVE_CLEARS_FIRST`: source cleared before the target is set | S2 +1 | X: a source word is zero only once the target has its bits |
| M35 | `move_into` | source word never cleared | S4 +7 | E: `from` is empty afterwards |
| M36 | `move_into` | `clear_summary(from)` removed | **none** | E: **the summary of `from` is zero too**. N accepts it, since the summary may name more |
| M37 | `move_into` | `note_word(to)` removed | S1 +3 | N for the target |
| M38 | `move_into` | `note_word(to)` moved behind the store | **none** | N for the target between the two stores |
| M39 | `move_into` | target gets `bits`, not `there \| bits` | S2 +10 | E and X: the target keeps its own blocks |
| M40 | `move_into` | target gets `there ^ bits` | S2 +3 | E, for a block that is in both maps |
| M41 | `move_into` | target stored only when it was 0 | S2 +9 | X: the source may be cleared only when the target has **all** its bits |
| M42 | `move_into` | source stored as `there \| bits`, then 0 | **none** | X for a source word (§4.2). "The union is whole" accepts it |
| M43 | `move_into` | `clear_summary(from)` before the loop | S2 +1 | N for the source at every store: a move redone after a death must find the words |
| M44 | `move_into` | target stored as `u64::MAX`, then `there \| bits` | S2 | X for a target word: no extra block between two stores |
| M45 | `move_into` | target left at `u64::MAX` | S1 +5 | E |
| M46 | `clear` | `clear_summary` before the loop | S3 | N at every store: a clear redone after a death must find the words |
| M47 | `clear` | words not cleared, only the summary | S3 +7 | E, and N at the end |
| M48 | `clear` | `clear_summary` removed | **none** | E: the summary is zero afterwards. N accepts it |
| M49 | `clear_summary` | only the first summary word | **none** | E, over 4096 blocks |
| M50 | `clear` | the first noted word is skipped | S3 +5 | E |
| M51 | `clear` | the words of map `map + 1` are cleared as well | S2 +15 | F |
| M52 | `put_word` | `note_word` moved behind the store | **none** | N between the two stores |
| M53 | `put_word` | `note_word` removed | **none** | N |
| M54 | `put_word` | stores `there \| value` | S5 +2 | E: the word **is** `value`, so a bit can go |
| M55 | `put_word` | does nothing when `value == 0` | S5 +2 | E for `value == 0` |
| M56 | `remove_range` | stores 0 for the word | S6 +2 | E: blocks outside the range stay |
| M57 | `remove_range` | `while block + 64 <= end` | S6 +2 | E: the last, partial word counts too |
| M58 | `remove_range` | stores only when `bits & mask == mask` | S6 +1 | E, for a word that holds some of the range |
| M59 | `remove_range` | clears the word's summary bit as well | S6 +1 | N: other blocks of the word may remain |
| M60 | `remove_range` | `.min(self.blocks)` removed | **none** | F: nothing behind the map is written |
| M61 | `remove_range` | stores 0, then `bits & !mask` | **none** | X |
| M62 | `move_words` | `note_word(to)` removed | S4 +4 | N for the target. §4.2 lifts N only for the map that is emptied |
| M63 | `move_words` | target gets `bits`, not `there \| bits` | S6 +1 | E |
| M64 | `move_words` | source word never cleared | S6 +2 | E: each word given is zero in `from` |
| M65 | `move_words` | `clear_summary(from)` removed | **none** | E: the summary of `from` is zero **whatever words were given** |
| M66 | `move_words` | walks `noted_words(from)` and ignores `words` | S4 +1 | E: a word that was **not** given is unchanged in both maps. Otherwise the plant `d-by-c-summary` stops working and nothing says so |
| M67 | `move_words` | only the first of `words` | S5 +2 | E, for every word given |
| M68 | `clear_words` | words not cleared | S6 +1 | E |
| M69 | `clear_words` | walks `noted_words(map)` and ignores `words` | **none** | E: a word not given is unchanged (as M66) |
| M70 | `clear_words` | `clear_summary` removed | **none** | E: the summary is zero whatever words were given |
| M71 | `weight` | counts summary words that are not 0, not their bits | **none** | R: the sum of the set bits of the summary |
| M72 | `weight` | returns 0 | **none** | R. It only decides which part is moved, so this is a cost and not a safety rule. The list of §4.2 does not mention `weight` |
| M73 | `blocks_from` | summary walked from word 0 (named in the test's comment) | S1 | R: no block below `from` |
| M74 | `blocks_from` | the word's mask for `from` removed (named in the test's comment) | S1 +7 | R |
| M75 | `blocks_from` | the summary's mask for `from` removed | S1 +7 | R |
| M76 | `blocks_from` | `>` for `>=` at the limit | S1 +5 | R: at most `max(limit, 1)` blocks |
| M77 | `blocks_from` | the last block listed is given as the next | S1 +3 | R: `next` is the smallest block of the maps **after** those listed |
| M78 | `blocks_from` | `None` given at the limit | S1 +8 | R: `None` only when no block is left. Otherwise an upload ends early and lacks blocks |
| M79 | `blocks_from` | `limit` for `limit.max(1)` | **none** | R for `limit == 0`: one block at least, or the caller never gets on |
| M80 | `blocks_from` | the check `block >= self.blocks` removed | **none** | R: no block at or past `blocks`, even if a word holds such a bit (`put_word` can store one) |
| M81 | `blocks_from` | the mask for `from` applied to every later word | S1 +7 | R |
| M82 | `blocks_from` | only the first map's bits | S8 | R: the union of the maps |
| M83 | `first_in` | `Some(block)` without `block < until` | U7 (only tests that go) | R: the block is in the range |
| M84 | `first_in` | only the first summary word (plant F4g) | U7 (only tests that go) | R: `None` only when the range holds no block |
| M85 | `first_in` | the word's mask for `from` removed | U7, S6 +14 | R |
| M86 | `first_in` | the **last** block of the word is given | S6 +6 | R: the smallest one. "A block of the maps in the range" accepts it |
| M87 | `first_in` | `until.min(self.blocks)` removed | **none** | R: no block at or past `blocks`, and no load outside the maps |
| M89 | `blocks` | `block < self.blocks` removed | **none** | R, as M80 |
| M90 | `blocks` | `dedup` removed | S2 +1 | R: ascending, no block twice |
| M91 | `blocks` | only the first map's summary is walked | S8 | R: the union of the maps |
| M92 | `word` | 0 for a word that the summary does not name | **none** | R: the word as stored. After `move_words` a word can be left with no summary bit |
| M93 | `summary_base, bits_base` | the bits before the summary, in both functions alike | S7 | **The proof accepts it**: every clause holds in the changed layout. But the region is a format that a running daemon hands on, so the golden test stays |
| M94 | `move_into` | `from == to`: as shipped, every word is stored and then zeroed | **none** (shipped) | E for `from == to`: nothing changes (§4.2) |
| M95 | `move_words` | `from == to`: as shipped, the words given are lost | **none** (shipped; `move_discards` checks first) | E for `from == to`. §4.2 asks for this of `move_into` only |
| M96 | `move_words`, `clear_words`, `put_word` | a word index at or past `bits`: as shipped, the store lands in the next map or a record | **none** (shipped) | F for every index, since §4.3 gives `move_words` and `clear_words` no precondition: such a word is skipped |
| M97 | `insert`, `contains` | a block at or past `blocks`: as shipped, a spare bit or a word of the next map | **none** (shipped) | F and R for every block, or a written precondition (§4.3) |
| M98 | every function that takes a map | `map >= MAPS`: as shipped, words behind the maps | **none** (shipped) | F for every map number, or a written precondition |

### (b) The intent map, `intent.rs`

| Id | Function | Change | Caught by | The specification must say |
|---|---|---|---|---|
| I01 | `regions_of` | the `+ 1` at the end removed | U2, K1 +34 | R: every region that a block of the range lies in |
| I02 | `regions_of` | `end / region_blocks + 1` | U2, K1 +7 | R: and no other region |
| I03 | `regions_of` | `.min(self.blocks)` removed | K1 | R: no region past the volume, for every input |
| I04 | `regions_of` | `wrapping_add` for `saturating_add` | **none** | R for every `first` and `count`. With it a huge range touches no region, and `covers` answers true |
| I05 | `blocks_of` | the short last region is given at full length | K1 | R: every block given is below `blocks` |
| I06 | `regions` | rounded down | U2, K1 +4 | R: the short last region counts |
| I07 | `new` | no region named | U1, K2 +20 | V: every bit set |
| I08 | `new` | the last region not named | U1, K2 +17 | V |
| I09 | `new` | `dirty = 0..=1` | **none** | V: every bit page to be written, not only the first |
| I10 | `new` | `durable` starts as `bits` | U2 (only tests that go) | V: `durable` is empty. With no image written yet, S alone may say nothing: the disk's first image must be "anything", not "all set" |
| I11 | `new` | the header not marked to be written | K3 +1 | V: page 0 is in `dirty` |
| I96 | `new` | no page marked to be written | U2, K3 +5 | V |
| I12 | `covers` | flag `INTENT_WRITE_UNCOVERED`: always true | U2, K6 +32 | R |
| I13 | `covers` | looks at `bits` alone | U2, K6 +22 | R |
| I14 | `covers` | looks at `durable` alone | U2 (only tests that go) | R: a bit cleared and not yet written is still durable, and must not cover |
| I15 | `covers` | `.any` for `.all` | K6 | R: every region of the range |
| I16 | `covers` | only the first region | K6 | R |
| I17 | `covers` | false while the region's page is to be written | U2, K9 | R from the other side: true **whenever** all are set and durable |
| I95 | `covers` | always false for a range that is not empty | U2, K6 +151 | R from the other side (progress). S accepts it |
| I18 | `unnamed_of` | asks `durable` | K7 | R: counts by `bits` |
| I19 | `unnamed_of` | counts the regions that are named | K7 +29 | R |
| I20 | `named` | only the first page's regions | U1 (only tests that go) | R, over more than one page |
| I21 | `named_count` | the check at the page's end removed | U1 (only tests that go) | R: equals the length of `named` |
| I22 | `named_count` | `region + 64 <= regions` removed | **none** | R: a bit past the last region is not counted (a file can hold one: `read` does not check) |
| I23 | `set` | flag `INTENT_SET_UNWRITTEN`: page not marked | U2, K6 +64 | V: `dirty` gains the page of every bit that is not durable |
| I24 | `set` | only the first region | U2, K6 +16 | V |
| I25 | `set` | `*w = bit` | U2, K6 +29 | V: the other bits stay |
| I26 | `set` | a region already named is skipped | U2 (only tests that go) | V: `dirty` depends on `durable`, not on `bits`. After a failed sync a bit can be named, written and not durable, and nobody would write it again |
| I27 | `set` | also sets the bit in `durable` | U2, K6 +26 | V and S |
| I28 | `set` | marks page 1 whatever the region | **none** | V, for the right page |
| I29 | `set` | marks the page even when the bit is durable | **none** | V: `dirty` as it was. Safe, but it costs a write and a wait |
| I30 | `set` | names the next region too | U2 +8 | V: exactly the regions touched |
| I31 | `write_begin` | flag `INTENT_SYNC_UNNARROWED`: the record of the running sync not narrowed (§2.1) | U3, K6 +2 | V for `syncing`, and S |
| I32 | `write_begin` | `durable` not narrowed | U2, K6 +22 | V and S |
| I33 | `write_begin` | `durable \|= word`: durable when written | U2, K6 +22 | V and S |
| I34 | `write_begin` | the write not recorded in `unsynced` | U2, K6 +151 | V. S accepts it (progress) |
| I35 | `write_begin` | `dirty` not emptied | U2 +2 | V: `dirty` is empty afterwards. S accepts it |
| I36 | `write_begin` | only the first dirty page is written, `dirty` is emptied | U2, K3 +31 | V: one image for **each** page of `dirty` |
| I37 | `write_begin` | `unsynced` = old or new image | K6 | V: the **newest** image alone. Two writes before one sync: the disk may keep the second |
| I38 | `write_begin` | `unsynced` = old and new image | U4, K7 +55 | V. S accepts it (progress) |
| I39 | `write_begin` | `unsynced` keeps the older image | U4, K6 +56 | V and S, as I37 |
| I40 | `write_begin` | the page's last word left out of the image | **none** | V: the image holds every bit. The last word is half used, so this is regions 32,640 to 32,671 of a page. **Page format, no theorem in the trial** |
| I41 | `write_begin` | every bit page is numbered 1 | **none** | The image names its page. **Page format** |
| I42 | `write_begin` | every bit page is written at page 1's place | **none** | V: the offset is `page * 4096`. The model must tie the image to the page it is written to |
| I43 | `write_begin` | `seal` removed | U2, K2 +31 | **Page format** |
| I44 | `write_begin` | the running sync's record is emptied | U4 +2 | V: `syncing` is narrowed, not dropped. S accepts it (progress) |
| I45 | `write_begin` | `syncing = word` instead of `&= word` | U4, K6 +1 | V and S: a bit set by the later write is not covered by the earlier sync |
| I46 | `write_begin` | the image is `bits \| durable` | U2, K2 +31 | V: the image is `bits`. S and the invariant accept it, the regions stay named for good and every later upload is larger |
| I92 | `write_begin` | `durable` narrowed at page 1's place whatever the page | **none** | V and S, over more than one page |
| I47 | `sync_begin` | a second sync replaces the running one's record | **none** | V: refused, nothing changes. As shipped the two are merged, which is as wrong (T01) |
| I48 | `sync_begin` | `unsynced` cloned, not taken | **none** | V: `unsynced` is empty afterwards. S accepts it |
| I49 | `sync_begin` | pages still to be written count as covered | **none** | V and S: only pages written before it |
| I50 | `sync_begin` | `syncing` left empty | U2, K6 +151 | V. S accepts it (progress) |
| I51 | `synced` | makes nothing durable (hole 2 of §2.3) | U2, K6 +151 | V. S accepts it |
| I52 | `synced` | `ok` not looked at | U2 (only tests that go) | V for `ok == false`, and S |
| I53 | `synced` | makes durable what `bits` holds now | U4, K6 +4 | V and S: only what the sync covered |
| I54 | `synced` | `durable = word` instead of `\|=` | **none** | V: a bit durable before stays so |
| I55 | `synced` | only the first page of the record | **none** | V, over every page covered |
| I56 | `synced` | pages written while it ran count too | U4, K6 +1 | V and S |
| I57 | `synced` | a failed sync puts its record back into `unsynced` | **none** | V for `ok == false`: `unsynced` as it was. The next good sync would make durable a page that was not written again |
| I58 | `synced` | a failed sync goes on running | **none** | V for `ok == false`: no sync runs afterwards |
| I59 | `synced` | empties `dirty` | **none** | V: `dirty` as it was (a field the obvious contract leaves out) |
| I60 | `synced` | empties `unsynced` | U5 (only tests that go) | V: `unsynced` as it was. S accepts it (progress) |
| I61 | `synced` | a failed sync empties `durable` | **none** | V for `ok == false`: `durable` as it was |
| I93 | `synced` | writes at page 1's place whatever the page | **none** | V and S, over more than one page |
| I62 | `commit` | the header not marked to be written | K2 +29 | V |
| I63 | `commit` | an older base is kept | K8 +6 | V: `base` is the one given |
| I64 | `commit` | also clears every bit | U2, K2 +33 | V: `bits` as they were |
| I65 | `clear` | flag `INTENT_CLEARED_CHANGED`: clears whatever `changed` says | U3, K2 +6 | V: a bit stays where `changed` is true for its region |
| I66 | `clear` | the answer of `changed` turned round | U1, K2 +62 | V |
| I67 | `clear` | the page not marked to be written | U2, K2 +31 | V: `dirty` gains the page of every bit cleared |
| I68 | `clear` | clears the bit in `durable` too | U2 (only tests that go) | V: `durable` as it was. A bit set again before its page is written covers at once |
| I69 | `clear` | asks `changed(first, 1)` | **none** | V: the closure is asked about the **whole** region. The store's closure ignores the count, so nothing in the store shows it |
| I70 | `clear` | asks about the region's last block alone | K2 | V, as I69 |
| I71 | `clear` | stops at the first region that changed | U3, K2 +3 | V: every region is looked at. Safe, but the map stops narrowing |
| I72 | `clear` | the bit not cleared | U1, K2 +63 | V |
| I73 | `clear` | marks page 1 whatever the region | **none** | V, for the right page |
| I74 | `clear` | returns 1 | K2 | R: the number of bits cleared |
| I75 | `clear` | clears the whole word | U3, K2 +5 | V: the other bits stay |
| I76 | `clear` | only bits that are durable are cleared | U1 +3 | V |
| I77 | `kept_by` | the header not marked to be written | K5 +5 | V |
| I78 | `kept_by` | also drops the base | K4 +18 | V: `base` as it was |
| I79 | `kept_by` | withdrawn: ending a running sync is required by §4.2 (see T21) | | |
| I80 | `trust` | flag `INTENT_TOKEN_UNCHECKED` | K4 +6 | R: only the map's own token. **No theorem in the trial** |
| I81 | `trust` | a map with no base is trusted | K4 +2 | R. **No theorem in the trial** |
| I82 | `trust` | no start token found counts as the right one | K4 | R for `None`. **No theorem in the trial** |
| I83 | `read` | flag `INTENT_TORN_TRUSTED` | K3 +1 | **Page format** |
| I84 | `read` | a page's own number not checked | K3 | **Page format** |
| I85 | `read` | `durable` left empty | **none** | V of the map given: `durable == bits`. It is a field of the proved state, so `read` needs this one clause although it has no theorem |
| I86 | `read` | the page's last word left out | **none** | **Page format.** Regions named on the disk are not named in memory: a block is lost |
| I87 | `read` | the header's checksum not checked | K3 | **Page format** |
| I88 | `read` | the volume's identity not checked | K3 | **Page format** |
| I89 | `read` | only the first bit page is read | **none** | **Page format**, over more than one page. A block is lost |
| I90 | `place` | `region / 64` for the word (as if a page held whole words only) | U1 (only tests that go) | No two regions share a bit, and region `r` lies in page `r / PER_PAGE + 1`: otherwise `set` marks another page than the one that holds the bit |
| I91 | `place` | the page left out of the index | **none** | No two regions share a bit |
| I94 | `page_words` | always page 1's words | **none** | V: the image is that page's own |
| I97 | `header_into` | the base's flag not written | K2 +29 | **Page format** |
| I98 | `header_into` | the base's group written as its number | K2 +12 | **Page format** |

### (b) The token of §4.2, not built

No test exists for any of these. "A sync runs" is a field of its own here, as in the pilot.

| Id | Where | Change | The specification must say |
|---|---|---|---|
| T01 | `sync_begin` | a second sync merged into the running one (as shipped) | V: with a sync running the result is `None` and nothing changes |
| T02 | `sync_begin` | refused, but `unsynced` was already taken | V when refused: **every** field as it was |
| T03 | `sync_begin` | `Some` given while a sync runs, nothing else changed | R: `Some` exactly when no sync runs (and the counter is not used up) |
| T04 | `sync_begin` | always `None` | R from the other side. S accepts it |
| T05 | `sync_begin` | the counter not counted up | V: `begun` is one more. Else an old token ends a new sync |
| T06 | `sync_begin` | `wrapping_add` on the counter | R at `u64::MAX`: refused |
| T07 | `sync_begin` | the token carries zeros for the map's bytes | R: the token's map **and** number |
| T08 | `sync_begin` | "a sync runs" not recorded when nothing was unsynced | V: a sync with nothing to cover (the header's alone) runs too, and a second one is refused |
| T09 | `synced` | the number not compared | V: a token of another sync changes nothing |
| T10 | `synced` | the map's bytes not compared, or only the first eight | V: a token of another map changes nothing, for all sixteen bytes. The theorem for swapped ends |
| T11 | `synced` | the running sync is taken before the token is looked at | V: with a foreign token the sync **still runs**. S accepts it |
| T12 | `synced` | the sync ended is not marked as ended when it covered no page | V: no sync runs afterwards, whatever it covered. Else no later sync begins |
| T13 | `write_begin` | resets the counter (hole 3 of §2.3) | V: every other field as it was |
| T14 | `set`, `clear`, `commit` | any of them resets the counter or ends the running sync | V, for each of them. Hole 3 is not special to `write_begin` |
| T15 | `kept_by` | changes the map's bytes while a sync runs | The token given before no longer fits. §4.2: `kept_by` ends the running sync; nothing becomes durable, the old token ends no later sync, a new sync can begin and writes the covered pages again |
| T16 | token type | `derive(Clone)` or `Copy` | **No proof rejects it.** Needs a `compile_fail` test |
| T17 | token type | a public field, constructor or `Default` | **No proof rejects it.** Needs a `compile_fail` test |
| T18 | `synced` | takes `&SyncToken` | The theorem may still hold. Needs a `compile_fail` test (used twice) |
| T19 | `IntentMap` | keeps `derive(Clone)`, as shipped | The crate builds without the derive. A copy has the same sixteen bytes and the same count, so its token ends the original's sync. The derive goes, or this is a row of §4.4 |
| T20 | `sync_begin`, token type | `#[must_use]` removed | **No proof rejects it.** Needs a lint test, or a review by hand |
| T21 | `kept_by` | leaves the running sync running | V: no sync runs afterwards, so a later `sync_begin` gives a token |

### Defects in the callers

Existing flags near these modules that act outside them. The proof does not reject them, and the test named has to stay.

| Flag | Where | Test that stays |
|---|---|---|
| `INTENT_CLEARED_BEFORE_COMMIT` | the model's driver | `the_model_test_notices_each_defect_of_the_map` |
| `INTENT_NOT_CARRIED` | the start | `after_a_reboot_the_next_cut_holds_the_regions_the_map_names` |
| `INTENT_RELEASED_UNCHECKED` | `intent_synced` | `a_write_whose_bit_a_clear_takes_while_it_waits_sets_it_again` |
| `MAP_NOT_CLEARED` | `let_go` | `the_tests_notice_each_defect_of_the_cut_state` |
| `D_BY_C_SUMMARY`, `GIVE_NO_MASK`, `D_NOT_CLEARED_AT_LET_GO`, `DISCARD_KEEPS_ON_WRITE`, `DISCARD_NOT_FROZEN` | `state/discard.rs`, `state.rs` | `the_tests_notice_each_defect_of_discard_tracking` |

### Not defects

A specification that rejects these is stricter than the rules need:

- `note_word` names a word more than it has to (N allows it; E then fails only for the functions that say the summary is zero).
- `first_in` without the summary's mask for `until`: same result, more loads.

### Tests named above

† goes after gate 1 by the table of §6 (of U2 and U4, a part stays). Where a † test is the only kind that catches a defect, the theorem is all that is left.

| | |
|---|---|
| U1 † | `intent::tests::the_regions_named_are_counted_as_listed` |
| U2 † | `intent::tests::a_bit_covers_a_write_only_once_its_write_is_synced` |
| U3 † | `intent::tests::a_bit_cleared_by_a_later_write_is_not_made_durable_by_an_earlier_sync` |
| U4 † | `intent::tests::a_bit_cleared_and_set_again_while_one_sync_runs_is_not_made_durable_by_it` |
| U5 † | `intent::tests::a_sync_covers_only_the_writes_issued_before_it_began` |
| U7 † | `state::tests::the_first_block_in_a_range_is_found_over_several_words_of_the_summary` |
| K1 | `intent::tests::a_shape_counts_its_regions_and_pages` |
| K2 | `intent::tests::a_map_reads_back_as_written` |
| K3 | `intent::tests::a_map_that_is_not_whole_or_not_this_volumes_is_not_taken_up` |
| K4 | `intent::tests::a_map_is_trusted_only_under_its_token_and_with_a_base` |
| K5 | `intent::tests::a_map_kept_by_a_start_has_its_header_written_with_the_new_token` |
| K6 | `intent::model::after_a_power_cut_at_any_point_the_next_cut_holds_every_changed_block` |
| K7 | `tests::evict::after_a_mismatch_writes_go_past_the_bound_until_the_delta_commits` |
| K8 | `tests::cuts::a_committed_cut_the_bound_took_is_named_as_committed` |
| K9 | `tests::cuts::writes_into_clean_regions_while_the_map_syncs_share_the_next_sync` |
| S1 | `state::tests::a_map_is_listed_from_any_block_over_several_words_of_summary` |
| S2 | `state::tests::the_rules_of_the_bound_and_of_replacing_hold_on_fixed_programs` |
| S3 | `state::tests::a_death_between_a_records_two_words` |
| S4 | `state::tests::a_discard_where_no_block_changed_moves_and_goes_with_its_map` |
| S5 | `state::tests::a_refused_copy_gives_the_discards_of_the_cuts_it_lets_go` |
| S6 | `state::tests::every_held_cut_reads_as_the_volume_at_its_instant` |
| S7 | `state::tests::a_region_of_version_2_is_read_as_it_was_written` |
| S8 | `state::tests::a_death_while_a_mismatch_abandons_the_held_cuts` |
| S9 | `state::tests::a_run_of_zeros_goes_on_over_the_looks_to_the_next_block_of_the_map` |

