# What the proofs assume

Every assumption under the proofs of this crate, and what tests it
(FIP-0001 §4.4, `docs/fip-0001-verus.md`). A proof says that the code
does what its `spec.rs` states **if** the rows below hold.

The section "Words in the source" names each place where the source
assumes a statement in so many words, or calls one that does, and the
last section each that can hand out a token or an intent map.
`scripts/ci/verus_trusted.py` and `scripts/ci/verus_tokens.py` compare
them with the source in CI, in both directions.

**Those comparisons do not see everything.** A trait that is implemented
outside the crate, and a rule about the order of calls, are assumptions
with no such word in them, and `--no-cheating` accepts them. The rows of
the first table are kept by hand: a change to the crate that adds a public
trait, a precondition, or a rule for the caller in a module's
documentation adds its row here, and the review checks that.

## Assumptions

| Assumption | Why we may believe it | Tested by |
|---|---|---|
| `Words` and `Region` (`src/region.rs`) keep their contract: a load returns the word last stored, a 64-bit store is whole and changes no other word and neither file (the image and the copies file: `Region::Rest`), and the stores of one thread are seen in order by the next process. Implemented by `Loads` and `Stores` in `src/state/maps.rs`, where the verifier does not look (their `spec` functions are `arbitrary`), which pass each call on to a region of `src/state.rs`: `Plane` in `src/state/discard.rs`, and in `skyzfs-local` (`inplace/state.rs`) `Medium` over `StoreRegion` (over `skyzfs-mapped`) or `MemRegion` | Release stores to locked tmpfs pages. The other two are plain memory | `a_death_leaves_every_store_made_before_it` in `skyzfs-mapped`, and the daemon rig's kills |
| The region holds the maps: `Maps::end` words at least. It is the one precondition of the functions that read or store | `state.rs` gives its region, and `discard.rs` its plane, a length computed with `Maps::words` | A debug assertion at every call from `src/state/maps.rs`, so every test of the cut state |
| Nothing else stores into the region during a call | A call has the region by `&mut`, and one daemon at a time has the volume: a second is refused by its lock. A `MemRegion` can be shared, by tests alone | `a_second_instance_is_refused_on_real_files` in `skyzfs-local` for the lock, the compiler for the rest |
| `insert` is called on a map whose summary names every word that is not zero: it returns early on a set bit and repairs nothing | Every function keeps that rule at every store; `move_words` and `clear_words` keep it only when they are given every word that is not zero | The maps' proof, and the cut state's program tests |
| A map that is cleared is one that nothing names, and `move_words` and `clear_words` get every word of the map that is not zero | `CutState`'s order of calls | The cut state's program tests, and the rigs' plant `d-by-c-summary` |
| The shape of an intent map has regions of at least one block (`Shape::region_blocks` is not 0). One of the two preconditions that a caller of `src/intent.rs` can break | `skyzfs-local` refuses a region below 64 blocks before it makes a shape: `inplace/state.rs` the one that is asked for, `demote.rs` the one that it reads from a file. The third shape has a constant | A debug assertion where a map is made or read (`inplace/intent.rs` in `skyzfs-local`), so every test of the intent map. A 0 that comes through panics: it is a division by zero |
| A page's write has ended, and ended well, when a sync of the intent map begins and is later reported as good | The store writes the pages by blocking calls on the thread that then begins the sync | `after_a_power_cut_the_next_cut_holds_every_block_changed_since_the_newest_commit`, which fails when the pages are written after the sync, and `a_write_into_a_clean_region_begins_only_once_its_bit_is_synced`, which fails when the store ignores a failed write of a page |
| The result reported with a token is that of a sync of the intent map's file that covers every page written before the token was given | No page is written between `sync_begin` and the start of the file's sync, in either order, and the store reports what the file's sync returned | The same two tests: the first fails when pages are written after the file's sync began and before `sync_begin`, the second when the store takes a failed sync for a good one. Where the map alone is told that it went well, no test fails and nothing is lost: the volume has failed for good |
| Every token reaches the `synced` of the map that gave it, while the volume serves | The store keeps the token beside the sync under way, and every end of a sync goes through one function (`InPlace::intent_synced`), but for the sync of a start, which begins and ends in one. A failed write or sync fails the volume for good, so a token lost there changes nothing | `a_write_into_a_clean_region_waits_for_the_map_and_no_other_request_does` for a write's sync, `a_write_behind_a_header_sync_waits_for_it_then_for_a_sync_of_its_own` for a header's, and most tests of the cuts for the sync of a start |
| No sync of the intent map's file is relied on after one that failed. The model of the disk (`src/intent/spec.rs`, `Disk`) lets the next good sync cover a page that was written while the failed one ran, and Linux may have dropped that page and told the failed sync alone | A failed sync of the map fails the volume for good, and no write begins after that. The next start reads the file anew, by direct I/O in `skyzfsd`, and syncs it | `a_write_into_a_clean_region_begins_only_once_its_bit_is_synced` for a write's sync, `a_header_sync_that_fails_fails_the_volume` for a header's, `a_start_that_cannot_keep_the_map_is_refused` for a start's |
| No two intent maps in one process hold the same sixteen bytes | Every open writes new random bytes before it serves. A store has one intent map, and keeps the token beside it, so a swap would need a mistake as well | **No test.** The chance is about 1 in 2^128. That a map's own bytes are compared, all of them, is proved |
| Two writes of one page of the intent map are never in flight together | The same blocking calls: one returns before the next is made | **No test.** It holds by construction, and a change to asynchronous writes would break it |
| The intent map's file is synced before a start relies on what `read` found in it | `keep_intent` writes and syncs before it serves | `a_start_syncs_the_map_before_it_relies_on_a_bit_it_found`, by a power cut, and `a_start_that_cannot_keep_the_map_is_refused`, by a sync that fails. Both fail without that sync |
| `IntentMap::clear` is given a `changed` that can be called with the blocks of any region of the map's shape (`changed.requires`, for every region), and that then comes back with an answer. The other precondition that a caller of `src/intent.rs` can break: the verifier does not see the closure, which is in `skyzfs-local` | The store gives one closure (`InPlace::intent_committed`), which looks a region's number up in a set. It divides by the shape's `region_blocks`, which is not 0 (the row above on the shape), and does nothing else that can panic or wait | `a_release_syncs_the_header_only_when_told_to`, and most tests of the cuts that release one: each fails when the closure panics. **No test** has a last region that is short, and the closure does not look at the count |
| `IntentMap::clear` is called only for a committed cut, with the changes since its instant | The order of calls at a release | `the_store_level_test_notices_each_defect_of_the_intent_map` |
| A completed sync makes the covered writes durable, and a write changes no page but its own | The device and the file system keep their word | The power-cut and replay rigs |
| A torn page fails its CRC-32C | True but for a collision, about 1 in 4 billion for a random tear | `a_map_that_is_not_whole_or_not_this_volumes_is_not_taken_up`, and the power cuts of the model test `after_a_power_cut_at_any_point_the_next_cut_holds_every_changed_block` |
| The intent map's page format and its rules of trust (`src/intent/format.rs`) do what they say: the bytes written hold what `Write::holds` says, `read` gives `found` what the bytes hold, and a map is trusted only under its own token and with a base | They have no theorem (FIP-0001 §6), and the verifier does not look at that file. The module lies inside `intent`, so it can see and change the private fields of a map and of a token, and neither the verifier nor the compiler would notice. It does not: it makes no token, makes a map through `IntentMap::found` alone, and changes no field. **The review of a change to the file has to keep it so** | The tests of the intent map in `skyzfs-local` (`inplace/intent/tests.rs`), `tests/intent.rs` here for a map of several pages, and the patches `torn-page-trusted` and `token-unchecked` in `defects/`, which those tests catch |
| No code outside the module `intent` makes or changes a `SyncToken`, copies one or drops one unseen, or copies an `IntentMap` | The fields are private to the module, so the compiler refuses it, or warns, in the rest of this crate as in others. Inside the module are `spec.rs` and `proof.rs`, which have no code that runs, and `format.rs`, for which the row above speaks. No proof covers it | The `compile_fail` examples in `src/intent.rs`, one for each field of a token among them, each beside one that compiles. They are compiled as another crate is, so what holds inside this crate they do not show. That no function hands one out unseen: the last section, and `test_each_way_out_fails` in `scripts/ci/test_verus_tokens.py` |
| `src/cuts/` is a model and no code. That it does what `src/state.rs` does, store by store, was checked by reading alone, and its theorem says nothing of the code but through that. What it leaves out is at the head of `src/cuts.rs` | `src/state.rs` is here, and not proved: the row below. When it is, its own stores take the place of the model's | **No test.** The defects `model-*` show only that the proof notices them in the model |
| **For now:** the cut state itself (`src/state.rs` and `src/state/`: the held cuts, their maps and records, the discard bits, and what a start does after a death) does what `docs/fip-0001-stage2-model.md` says of it. Nothing of it is proved: the verifier does not look at the module. It came as it was, so that the proofs that follow show as proofs in their reviews. This row and the one in the next section go when the last of it is proved, by pull request 11 of the stage at the latest | It is the code that ran before it moved, but for what is planted in it, which a shipped daemon has none of (`src/state/planted.rs`), and names that are `pub` now | Its tests, all of them, where they were: `inplace/state/tests.rs` and `inplace/tests/` in `skyzfs-local`, and the rigs. That a daemon is built without what is planted: `scripts/ci/planted_off.sh` |
| What the model takes from the store and the files beside the cut state, of the note `docs/fip-0001-stage2-model.md`, §3.2. As preconditions, in `src/cuts/spec.rs`: A7, A8, A14 and A17 (`State::allowed`) and A10 (`begun`). In how the model is made: A3 (`World::write_copies` and `World::change`: a write that returned without error is whole, and no write changes anything outside its range), A4 (a slot holds what was last written to it, after a death too), A5 (no write of a dead process lands later), A6 (`World::freeze`), A11 (`World::discard`: a discard changes no content, and a write after it is a change of its own), A15 (`World::part`) and A16 (`State::right`: the reader leaves out an absent block that was answered `Image`, and uses an answer in the state in which it was given). A1 and A2 are the rows above on the region; the model needs them of the image and the copies file too: no store of a word changes them, and nothing else writes the copies | The note's rows | The note's rows. A5: **no test** that aims at it |
| A13, in a stronger form than the note's: an eviction takes only blocks whose content the base holds and that no map which counts names. **A move of the base changes the content of no absent block, and of no block that a cut which counts the whole volume leaves to the base**, be that cut held or the one that the next freeze makes (`State::allowed` in `src/cuts/spec.rs`; why the note's form is not enough: `src/cuts.rs`, "What the note does not say") | The note's row for its form. The rest by reading. The base moves to a committed cut of this state, or to one **of an earlier state** whose commit was under way when that state ended and is found by a later start's check (`descends` in `crates/skyzfs-upload/src/driver.rs`, `Descent::Pending`). In both cases the new base differs from the old one only at blocks that the cut held, and those were present then. The intent map names them until the cut is let go, so they are not evicted, and they are present when a whole epoch begins. That epoch begins with every present block in the open map (`begin_present`, `abandon_all_present`), so the whole cut holds them | The note's row for its form. The addition: **no test**, for neither case. The patch `model-base-moves-under-a-whole-cut` shows only that the proof needs it |
| `usize` is 64 bits | We ship amd64 and arm64 only | A compile-time assertion in `src/lib.rs` |
| Verus, Z3, `rustc` and `vstd` are right, with what `vstd` assumes of the standard library (here `Vec`, slices, `Option`, `Range`, `mem::swap`, `trailing_zeros`, `count_ones`, `saturating_add`, `is_multiple_of`) | Widely used, but not themselves proved | The planted defects (`defects/`), and the tests we keep |

## Words in the source

One row for each line of `src/` that has, outside comments and strings,

- a word of the families `assume`, `admit`, `axiom`,
  `assume_specification` or `external`;
- `exec_allows_no_decreases_clause` or its like: a loop that never ends
  would prove anything;
- a `cfg` other than `#[cfg(verus_keep_ghost)]`: the verifier does not see
  what is compiled under another configuration.

The row has the file, the line as it stands (for an attribute, with the
line that it is on), and why it is there.

| File | Line | Why |
|---|---|---|
| `src/maps/proof.rs` | `axiom_u64_trailing_zeros(x);` | Which bit `trailing_zeros` finds. An axiom by its name alone: `vstd` proves it |
| `src/intent.rs` | `#[cfg_attr(verus_keep_ghost, verifier::external)] pub mod format;` | The page format and the rules of trust, which have no theorem (the row above). The proved code calls nothing in it |
| `src/lib.rs` | `#[cfg_attr(verus_keep_ghost, verifier::external)] pub mod state;` | **Temporary**, and gone by pull request 11 of stage 2 at the latest: the cut state, which is not proved yet (its row above). The proved code calls nothing in it |
| `src/state/planted.rs` | `const PLANTED: bool = cfg!(feature = );` | Whether the defects that the tests and the rigs plant in the cut state are there. They are only with the feature `planted-defects`, and each of the two `has` is `false` without it. The verifier sees the crate without it, as it ships; `scripts/ci/planted_off.sh` checks that a build of the daemon leaves it out. It is in the module `state`, which the verifier does not look at yet |
| `src/state/discard.rs` | `#[cfg(feature = )] pub fn holds_discards(&self) -> bool {` | For the tests alone, under the same feature: it reads and changes nothing |

## What hands out a token, a map or a cut state

A `SyncToken` says that a sync has begun, an `IntentMap` is one that
`intent` made, and a `CutState` has a region that `state` began or
checked, which nothing else stores into while it lives (rule C9 of
`docs/fip-0001-stage2-model.md`). A new function that gives one out is proved like any other,
and no test can name it before it exists (the defect T17 of
`docs/fip-0001-phase1-defects.md`). So each place that can is here: a
function that is not private and has one of the three in its signature or
body, or takes one by `&mut self`, or can hand out a cut state's region; a
constant or static that
holds one; a trait implemented for one; a field that is not private; an
attribute that could make one. `scripts/ci/verus_tokens.py` says at its
head what counts, and what it cannot see.

**A row is a review.** It says why the function gives out no token
without a sync, and no map but one that keeps the invariant
(`IntentMap::wf`). Of the cut state nothing is proved yet: a row of
`src/state.rs` or `src/state/` says what was read, and gets its theorem
where another row has "Proved". A change of the signature needs its row again; a change
of the body does not, so what the row rests on is the contract or, for
`format.rs` and `src/state/`, the review.

| File | In | What | Why it may |
|---|---|---|---|
| `src/intent.rs` | `impl IntentMap` | `pub fn new(shape: Shape, token: [u8; 16]) -> (map: Self)` | A new map, with every region named and no sync under way. Proved: `wf`, and the value `State::new` |
| `src/intent.rs` | `impl IntentMap` | `pub fn found(shape: Shape, token: [u8; 16], base: Option<Base>, bits: Vec<u64>) -> (map: Option<Self>)` | The map that a file held, no sync under way. Proved: `wf`, and the value `State::found`. That the file is synced first is a row above |
| `src/intent.rs` | `impl IntentMap` | `pub fn kept_by(&mut self, token: [u8; 16])` | Changes the map, and ends the sync under way. Proved: `State::kept_by` |
| `src/intent.rs` | `impl IntentMap` | `pub fn set(&mut self, first: u64, count: u64)` | Changes the map. Proved: `State::set` |
| `src/intent.rs` | `impl IntentMap` | `pub fn write_begin(&mut self) -> (writes: Vec<Write>)` | Changes the map. Proved: `State::written` |
| `src/intent.rs` | `impl IntentMap` | `pub fn sync_begin(&mut self) -> (token: Option<SyncToken>)` | **The one that makes a token.** Proved: one for each sync that it begins, with that sync's number and the map's start token, and none while a sync is under way |
| `src/intent.rs` | `impl IntentMap` | `pub fn synced(&mut self, token: SyncToken, ok: bool)` | Takes a token and gives none back. Changes the map. Proved: `State::synced` |
| `src/intent.rs` | `impl IntentMap` | `pub fn commit(&mut self, base: Base)` | Changes the map. Proved: `State::committed` |
| `src/intent.rs` | `impl IntentMap` | `pub fn clear(&mut self, changed: impl Fn(u64, u64) -> bool) -> (cleared: u64)` | Changes the map. Proved: `State::cleared` |
| `src/intent/format.rs` | `impl IntentMap` | `pub fn read(bytes: &[u8], shape: Shape) -> Result<Self, Distrust>` | A map made through `IntentMap::found` alone, from a file's bytes. Not proved: the row above on `format.rs` |
| `src/intent/spec.rs` | `-` | `impl View for IntentMap` | The value that the proofs speak of. Its one function is a `spec` function, so nothing of it is in the product |
| `src/state/discard.rs` | `impl<R: Region> CutState<R>` | `pub fn plant_more(&mut self, more: MoreMutants)` | Sets which defects of the discards are planted, and stores nothing. With no feature `planted-defects` it has no effect |
| `src/state/discard.rs` | `impl<R: Region> CutState<R>` | `pub fn discard(&mut self, first: u64, count: u64) -> u64` | Notes blocks as discarded, in memory alone: no store into the region |
| `src/state/discard.rs` | `impl<R: Region> CutState<R>` | `pub(super) fn clear_written(&mut self, first: u64, end: u64)` | Clears the discard bits of blocks that are written, in memory alone |
| `src/state/discard.rs` | `impl<R: Region> CutState<R>` | `pub(super) fn take_discards(&mut self, first: usize, also: usize, small: usize, large: usize)` | Gives the discard bits of a cut to the one that takes its map, in memory alone |
| `src/state/discard.rs` | `impl<R: Region> CutState<R>` | `pub(super) fn move_discards(&mut self, from: usize, to: usize)` | Moves a map's discard bits into another's, in memory alone |
| `src/state/discard.rs` | `impl<R: Region> CutState<R>` | `pub(super) fn let_go_discards(&mut self, map: usize)` | Clears a map's discard bits, in memory alone |
| `src/state/discard.rs` | `impl<R: Region> CutState<R>` | `pub fn clear_discards(&mut self)` | Forgets every discard bit, in memory alone |
| `src/state.rs` | `-` | `impl<R: Region> std::fmt::Debug for CutState<R>` | Prints figures of the state, and has it by `&self`. No word of the region, and not the region |
| `src/state.rs` | `impl<R: Region> CutState<R>` | `pub fn begin_with( region: R, size: u64, bound: u64, owner: Owner, mutants: Mutants, changed: Option<&[(u64, u64)]>, holes: Option<&[(u64, u64)]>, ) -> Self` | **Makes a cut state**, from a region that it takes whole: it clears the region and writes its header, the magic last |
| `src/state.rs` | `impl<R: Region> CutState<R>` | `pub fn begin_present( region: R, size: u64, bound: u64, owner: Owner, mutants: Mutants, present: &[(u64, u64)], ) -> Self` | **Makes a cut state**, as `begin_with` does, for a `cache` volume: the open map has the present blocks |
| `src/state.rs` | `impl<R: Region> CutState<R>` | `pub fn view( region: R, size: u64, bound: u64, owner: Owner, mutants: Mutants, ) -> Result<Self, (RegionError, R)>` | **Makes a cut state**, from a region that it takes whole and has checked: the version, the size, the three words of the owner, the count of cuts, and that it has the words that its recorded capacity of records needs. The bound is not checked: it is capped at that capacity where it is used (P48). Where a check fails it gives the region back, and there is no state. It stores nothing |
| `src/state.rs` | `impl<R: Region> CutState<R>` | `pub fn into_region(self) -> R` | **The one that hands out the region.** It takes the state by value, so the state is gone. What the region holds becomes a state again only by one of the three above |
| `src/state.rs` | `impl<R: Region> CutState<R>` | `pub fn take_up(mut self, start: [u8; 16]) -> Self` | Takes a state and gives the same one back, with what a death interrupted finished and the new start token stored. A region of version 3 with the room for the words of version 4 becomes one of version 4 there: the words cleared, and then the version, in one store |
| `src/state.rs` | `impl<R: Region> CutState<R>` | `pub fn hold_present_only(&mut self, present_only: bool)` | Sets, in memory, whether the volume is a `cache` one |
| `src/state.rs` | `impl<R: Region> CutState<R>` | `pub fn set_mark(&mut self, state: Option<&State>)` | Changes the state: the mark of the next cut |
| `src/state.rs` | `impl<R: Region> CutState<R>` | `pub fn set_note(&mut self, note: [u64; NOTE_WORDS])` | Changes the three words of the state that say what was read since the last import, behind the maps and the records: nothing of a cut, a map or a copy is read from them |
| `src/state.rs` | `impl<R: Region> CutState<R>` | `pub fn freeze(&mut self, state: &State, itself: bool) -> u64` | Changes the state: a new cut |
| `src/state.rs` | `impl<R: Region> CutState<R>` | `pub fn flushed(&mut self, number: u64)` | Changes the state: the cut's flush came back |
| `src/state.rs` | `impl<R: Region> CutState<R>` | `pub fn flush_failed(&mut self, number: u64)` | Changes the state: the cut's flush failed, and what it held goes to the next cut or the open epoch |
| `src/state.rs` | `impl<R: Region> CutState<R>` | `pub fn release(&mut self, number: u64) -> bool` | Changes the state: a committed cut is let go |
| `src/state.rs` | `impl<R: Region> CutState<R>` | `pub fn abandon_uploading(&mut self, number: u64) -> bool` | Changes the state: the cut being uploaded is let go, and what it held goes to the next cut or the open epoch |
| `src/state.rs` | `impl<R: Region> CutState<R>` | `pub fn abandon_all(&mut self) -> Vec<u64>` | Changes the state: every cut is let go, and the whole volume counts as changed |
| `src/state.rs` | `impl<R: Region> CutState<R>` | `pub fn abandon_all_present(&mut self, present: &[(u64, u64)]) -> Vec<u64>` | Changes the state: every cut is let go, and the present blocks count as changed |
| `src/state.rs` | `impl<R: Region> CutState<R>` | `pub fn hold_every_block_if_whole(&mut self)` | Changes the state: the open map gets every block, where the open epoch is whole and no cut is held |
| `src/state.rs` | `impl<R: Region> CutState<R>` | `pub fn vouch_whole_cuts(&mut self, vouched: bool)` | Changes one word of the state: whether its whole cuts hold every block |
| `src/state.rs` | `impl<R: Region> CutState<R>` | `pub fn change(&mut self, first: u64, count: u64, io: &mut dyn Copier) -> io::Result<()>` | Changes the state: the copies' records and the open map. The `Copier` is given blocks and slots to copy, and neither the state nor the region |
