# M4.2b The held-cut content judge: plan

Plan only, for the reviewer's vet before any code. The follow-up package that M4.2's notes name (`docs/skyzfs-m4-notes.md`, "M4.2: as built", "Where it departs from the plan", items 4 and 8, on the M4.2 branch `claude/m4.2-discard` at 1ebe4ad9, PR #305): tests item 2 of `docs/skyzfs-m4-discard-plan.md`, accepted by the lead to land **before gate G6**. Written 2026-12-16 against `main` at c63d3624 and that branch. Points marked **(check at code)** are assumptions to confirm before the first commit. Estimate: **8 or 9 files** (`model.rs`, `conformance.rs`, `lib.rs`, `tests/capabilities.rs`, `tests/conformance_mem.rs` (its case list), probably `tests/mutants.rs`, `harness.rs`, `inplace/tests.rs` and the notes) and 450 to 650 lines.

## What M4.2 left, and why it matters

M4.2 adds a discard bit `D` a block to each map of the cut state (`inplace/state/discard.rs`): a discarded block goes into the next cut as a hole (`Read::Zero`, a zero extent in the upload), a write after the discard always wins (it clears `D` in the open map), and a restart forgets `D` (a cut taken up carries content again). The one fault that matters is **hazard H**: a cut that holds zeros for a block whose content the pool still needs, for example one written after the discard. M4.2 tests H at the cut state's level (the state model in `state/tests.rs` compares `Read` answers with a model that has `D`) and through the store with hand-written cases (`inplace/tests/discard.rs`). Nothing checks a held cut's **bytes** against the contract's own model, over the random and fixed programs of the conformance suite.

What the code has today, checked:

- **`skyzfs-blk`'s model has no notion of a held cut.** `model.rs` judges what a client sees: submissions, completions, daemon losses and power cuts ("cut" in that file is always a power cut). Its read check (`Model::read`, then `World::explains`) accepts, per block, any state between "certainly applied before the read was submitted" and now, with a discarded block's `Cell` holding the content before the discard, zeros and the base (R6, `Context::step`). Nothing reads or judges a snapshot of the volume. The M4.2 notes are right on this.
- **The conformance suite cannot see a cut.** `Harness` has no hook for one, and `lib.rs` lists "that a discard is recorded for the uploader" among what the interface cannot check. The existing discard cases (`discard_leaves_old_zeros_or_base`, `discard_never_hits_later_writes`) and the random programs (`Step::Discard`) check reads only.
- **The in-place harness holds cuts but does not read them.** With `InPlaceHarness::held_cuts`, `harness.rs` marks a new state before each flush the suite sends (`mark_as_applied`), so every flush cuts, copies are made, cuts are abandoned at a bound of sixteen blocks and taken up after a kill; it never releases a cut. Its module doc says: "What a held cut reads is judged by the cut state's own tests; here, that the cuts change nothing a client sees." `the_in_place_store_passes_the_conformance_suite_while_it_holds_cuts` asserts only that cuts, copies, abandons and take-ups happened (`Seen`).
- **The store can be read as a cut.** `InPlace::read_cut(number, block, buf)` (test and test-hooks builds) returns `false` for a block outside a delta cut's map (`Read::Unchanged`: the cut's base holds it), zeros for a `D` block, else the image or the block's copy. `cut_map` gives `C ∪ D`, `cut_discarded` the `D` blocks, `cut_is_whole` whether the cut needs no base.

## The judge (`crates/skyzfs-blk/src/model.rs`, about 200 lines)

**Inputs.** A held cut is made at a flush's barrier. For the judge it is identified by the flush's request id, and its **instant** is any point of the daemon's order between "every operation acknowledged before the flush was submitted" and "the flush's completion": the window of a read submitted with the flush and completed with it, which is how the order rule of §4.1 puts it ("the same one for every later read and in every cut"). The judge takes, for a set of blocks, the bytes the cut holds.

**The rule, per block,** the set of contents the cut may hold (`allowed`), the union over the model's worlds and over the window:

- a block whose last operation at the instant is a **discard** may hold the content just before the discard, zeros or the base (R6's `Cell`): **zeros are allowed**, and so is the old content, which is what a cut holds once a restart forgot `D`;
- a block **written or written with zeros after the discard**, before the instant, must hold those bytes: zeros there are refused (hazard H);
- a block **never discarded** must hold its content as of the instant;
- a write **after the instant** never shows (a lost copy);
- bytes the model never saw for the block (a tear, another block's bytes) are refused, with `Model::classify`'s kind.

**API (names to settle at code).** `Model::cut_made(flush, cut, readings)` is called when a successful flush's completion arrives and **before** `Model::complete` for it, while the flush is still pending and the tail still holds what its window needs (`Pending::Flush { at }` gives the submission time; `compact`'s horizon counts pending reads only (`model.rs:1054`), so **the judge holds a pending flush's submission time as a horizon, enabled only where cuts are judged** so that every other harness's cost is unchanged: without it, a write acknowledged after this flush's submission and folded by an earlier-completing flush leaves no pre-write state and a correct cut is refused). It computes `allowed` with a new `World::may_hold(cx, block, certain) -> Cell`, the sibling of `explains` that returns the union instead of testing one answer, over the worlds `settle` gives for the blocks (in-flight operations applied by now or not), and keeps it with the first reading, **by cut number** (an abandon right after the cut must not judge an older cut with this flush's window). **The judge learns the base content of every block it is handed** (`touch`): a whole cut's map is all 1024 blocks, and `base_cid` reads zeros for a block the model never touched, which would refuse a correct cut on a `Pattern` base. **It does not narrow the worlds:** a cut is seen by the uploader, not the client, and must not teach the model an order. `Model::cut_looked(cut, readings)` judges a later look: within one start a block must read as its first reading (a held cut does not change); after a daemon loss (`Model::kill` marks every kept cut) a block that first read zeros may read any content in `allowed`, and one that read content must read the same. `Model::power_cut` and `reopened` drop every kept cut (the harness begins a new cut state there). Two new `Violation`s, `BadCut { cut, block, kind }` and `CutChanged { cut, block }`.

**Limits, stated.** Per block, not one point across blocks: a cut that mixes two instants for two blocks is not caught here (the cut rule of §5.2 is the cut rigs' and the state tests'). The union is taken at the flush's completion, so a later read that settles the order does not tighten it: sound, never stricter than the contract. A missing hole is not a fault.

## The suite's hook and its cases (`crates/skyzfs-blk/src/conformance.rs`, about 150 lines)

**Hook.** A default method on `Harness`, `held_cut(&mut self, target, flush: RequestId, blocks: &[u64]) -> Result<Option<CutReading>, HarnessError>`, default `Ok(None)` (as `maintenance` and `boundaries` default), and `held_cut_again(target, cut, blocks)` for a later look. `Driver::account` calls the first for each successful flush before `model.complete`, with the blocks the model has seen touched (`Context::history`'s keys **(check at code)**); the harness adds its cut's map. After each flush completion and after `Driver::kill` it looks again at every cut still held; a cut the harness reports gone (abandoned) is dropped. No look on a failing or failed log. Not a `Capability` (Q1). **The flush horizon is decided when the `Driver` is created**, by a default `Harness` method that returns false (true for a harness that holds cuts), so that it is on from a flush's submission, not turned on lazily at the first `Some`, which could refuse that first cut.

**Cases** (each R6 for every harness, cut or none; the judge sees them where a harness holds cuts; the "Needs / weaker" table in the module doc and `tests/capabilities.rs`'s `expected` gain their rows):

1. `discard_and_writes_in_one_epoch`: on a clone base, block groups each given one sequence, each step acknowledged before the next: `D`; `W D`; `D W`; `D W D`; `W D W`; `Z D`; `D Z` (`Z` a write-zeroes); then a flush, reads, a kill, reads, a flush. A written-last block reads exactly its bytes; a discarded-last one as R6 allows.
2. `discard_across_flushes`: a discard over a range that crosses a 64-block word and fills one word, with no write in the first epoch; a flush; the next epoch writes to half the discarded blocks, **part of them in that filled word** (`d-by-c-summary` is caught only where a word has `D` set and `C` clear in the donor and the next epoch writes into it; stale holes over unwritten blocks are allowed by the contract); a flush; more than 32 blocks rewritten over blocks written before the first flush (a target that holds cuts meets a small copy bound here); a flush; a kill; reads; a flush; a power cut where able; reads.
3. `discard_at_the_edges`: the last block, the first, a range ending on a word boundary, then a write inside each; a flush; a kill; reads.

The existing discard cases and random programs keep running and feed the judge too (`discard_never_hits_later_writes` already writes after a discard in one epoch).

## The in-place harness (`crates/skyzfs-local/src/inplace/harness.rs`, about 100 lines)

`InPlaceHarness` implements the hook when `held_cuts` is set: at a flush's completion the cut is the newest held one if `cuts().count` grew since the flush was submitted, else `None` (**(check at code)** that a cut abandoned at once at the bound is reported gone, not judged). A block is read with `read_cut`; where it returns `false` the harness reads the next older held cut, down to a whole one (`cut_is_whole`); a block whose chain ends on a cut that is not held is not reported (counted, see below). After a kill the cut state is kept (`kill` passes `region` to `start`) and its cuts taken up with no `D`, so the next look sees content where the cut held zeros, which the judge accepts. A new field `more: u32` plants M4.2's `MoreMutants` at each start (`plant_more`). `Seen` gains `judged` (readings judged), `holes` (blocks read as zeros by their `D`, from `cut_discarded`), `forgotten` (a hole before a kill read as content after it) and `unjudged`; the held-cuts test asserts the first three above 0, so the judge cannot pass by seeing nothing. The module doc's sentence on held cuts changes accordingly.

## Tests first, each with the plant it catches (about 150 lines)

- **The judge** (`model.rs` tests, by direct calls, as the existing ones): zeros for a discarded, unwritten block accepted; zeros for a block written after its discard refused; the old content of a discarded block accepted (`D` forgotten); a write after the instant refused; a write in flight across the flush accepted on either side; a block that changes between two looks within one start refused, from zeros to old content after a kill accepted, from content to zeros after a kill refused. **Each judge rule has its own plant**, not only "accepts everything" and "refuses every hole": the window's lower bound ignored; the after-kill loosening applied without a kill; content to zeros accepted after a kill; a write after the instant allowed; the base not learned for an untouched block; the horizon for a pending flush not held. Each is a test that fails with that one rule broken. The two the first draft did not name: **"base not learned"**: a whole cut on a `Pattern` base reading an untouched block's base, accepted; **"horizon not held"**, by direct calls: flush F1 submitted, write W acknowledged, flush F0 submitted and completed (W folded), then F1's cut without W, accepted.
- **Through the store** (`inplace/tests.rs`, a new `the_cut_judge_notices_each_defect_of_discard_tracking`: the held-cuts suite with one plant at a time; each must fail):

| Plant (M4.2's) | Caught by the judge? | Where |
|---|---|---|
| `discard-keeps-on-write` | yes, at the flush | case 1, `discard_never_hits_later_writes` |
| `give-no-mask` | yes, after the bound's abandon | case 2: the heir reads zeros for a block it wrote |
| `d-not-cleared-at-let-go` | **no**: `let_go` runs only from `release` (the harness never releases a cut), from `settle` at a start (the plane is empty, a restart forgets `D`) and from the `drop_map` defect; an abandon or a replacement moves `D` through `give`, `finish` and `take_discards`, never `let_go` | `state/tests.rs` `discards_where_no_block_changed`, and the cut rig on the daemon's control. The harness does not release cuts in M4.2b |
| `d-by-c-summary` | yes, where the plant leaves a stale `D` **(check at code: a lost `D` is allowed and not caught)** | case 2's word with no write |
| `DISCARD_COPY_SKIPPED` | yes, after a kill | case 2: the cut taken up reads the image's later bytes |
| `DISCARD_NOT_FROZEN` | no: a missing hole is allowed | stays with `inplace/tests/discard.rs` |
| `DISCARD_AT_RECEIPT` | no: the contract lets a discard in flight with a flush fall either side | stays with `a_discard_behind_a_waiting_flush_belongs_to_the_next_cut` |
| `DISCARD_ON_CACHE` | no: zeros are allowed, and held cuts do not run on `cache` here | `evict.rs` `a_cache_volume_notes_no_discard` |
| `rewind-keeps-d`, `rewind-not-whole`, `no-rewind-start-check`, `REWIND_BY_TOP_ONLY` | no: the suite writes no pool and no rewind; H there is a pool's need, not the contract's | `abandoning_every_cut_clears_every_discard`, the rewind tests in `inplace/tests/discard.rs`, `a_start_after_a_death_before_the_first_flush_of_an_import_by_f_fires`; the publish rig's `ptrim` and the cut-daemon control are testing's work still to come |

  Plus one harness plant, `cut-read-from-volume` (the harness reads the volume, not the cut): a later write shows in an earlier cut, refused. It shows the wiring is live. The `Mutants` of copies from before M4.2 are run against the judge once and their results recorded, not required. **The plant test runs on the discard cases only** (about six runs of the suite, one per plant), not the whole held-cuts suite.

## Order of commits

1. The judge's tests in `model.rs`, with the API's signatures returning a not-yet error: red.
2. `World::may_hold`, the judge and its violations: green.
3. The hook in `conformance.rs` and the three cases, with `tests/capabilities.rs`'s table; green on `mem.rs`, `tests/mutants.rs`, `tests/review_target.rs`.
4. The plant test and the `Seen` guards in `skyzfs-local`: red (nothing reads a cut yet).
5. The in-place harness's hook and `more`: green, every catchable plant caught by hand and by the test.
6. The notes' "M4.2b: as built", `lib.rs`'s list of what the interface cannot check, `harness.rs`'s module doc.

## Exit criteria

- The held-cuts suite passes with the judge at every look, no case weaker, `judged`, `holes` and `forgotten` above 0, at each harness of `harnesses_io` and both `IoMode`s.
- Each plant marked "yes" (`discard-keeps-on-write`, `give-no-mask`, `d-by-c-summary`, `DISCARD_COPY_SKIPPED`) fails it, and `cut-read-from-volume` too; the eight marked "no" are named with where they are caught.
- The new cases pass on every harness that runs the suite: `mem.rs`, the in-place store plain and on large pages, and the kernel device rig through `skyzfs-blkcheck` (the daemon and control rigs run on a pull request that touches `crates/skyzfs-blk/`).
- `rustup update stable`, then `cargo fmt`, `cargo clippy -D warnings` and the workspace tests, plain and with each of the four features CLAUDE.md names; CI green.

## Risks

- **Cost.** Each look reads every touched block of every held cut; the model's work grows with its worlds. Budget: the held-cuts test at most twice its time on `main`; else Q3's fallback.
- **False refusals** from a wrong window (an operation in flight across the flush, a world dropped by a later read). The judge never narrows worlds and computes `allowed` before `complete`; the in-flight-across-a-flush tests pin both sides.
- **Rewinds in the harness.** The harness marks groups `count + 1`; **(check at code)** that a kill does not make M4.2's trigger (`Cuts::count`'s fall, `check_rewind_at_start`) fire there, which would abandon every cut, clear `D`, and leave `DISCARD_COPY_SKIPPED` unreached. `forgotten > 0` shows it.
- **A delta cut over a cut no longer held.** Its blocks outside its map are not judged; in this harness nothing is released, so **(check at code)** the oldest held cut is always whole; `unjudged` is reported.
- **Tables that move.** The new cases may change what `tests/capabilities.rs` and `tests/mutants.rs` assert and the cost table in `conformance.rs`'s doc ("15 of 24"): updated on purpose, never weakened. The daemon rig's conformance check runs longer; **(check at code)** whether its judge counts cases.

## Open questions (recommendation first)

1. **Where the hook lives.** **Recommendation: a default method on `Harness`.** Options: a seventh `Capability` (its bit would enter `Capabilities::ALL`, from which `mem.rs`, `tests/review_target.rs`, the in-place harness and `skyzfs-blkcheck`'s device harness start, so each would claim it unasked; and the not-exercised machinery fits a case's need, not a check over every case); a shadow model inside the in-place harness (duplicates the Driver's bookkeeping of reissues after a kill, and drifts).
2. **One point across blocks.** **Recommendation: per block in M4.2b**, the stated limit; a one-point check is the cut rule, a package of its own if the review wants it in the suite.
3. **Blocks per look.** **Recommendation: every touched block and the cut's map at each look**; if over budget, later looks read only the blocks changed since the cut's instant and its `D` blocks.
4. **Holes as a requirement.** Should the judge refuse content where `D` is noted? **Recommendation: no**: a hole is efficiency, not the contract; the store's tests keep it (`DISCARD_NOT_FROZEN`).

## Out of scope

The kernel device rig's view of cuts (`skyzfs-blkcheck` has no access to held cuts; the cut rig on the daemon's `held_content` is that check); the one-point cut rule; `cache` volumes (no `D` there since M4.2); rewinds and the pool's needs (publish rig, `ptrim`); any change to the store or to M4.2's behaviour.
