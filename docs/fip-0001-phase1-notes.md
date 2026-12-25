# FIP-0001 stage 1 ("phase 1"): the trial

Rules and limits are in `fip-0001-verus.md` (§4 to §6); this file holds the
state. Update it when a task changes state, so that a new session or a new
sandbox can continue from it.

## Dates

| | |
|---|---|
| Start (day 0) | 2026-12-22 |
| Day 11: the owner picks an upkeep change if none to the two modules has come up | 2027-01-02 |
| Day 18: upkeep done (one change to a proved module, one pin upgrade) | 2027-01-09 |
| Day 25: gate 1, judged by the owner with a reviewer | 2027-01-16 |

## Roles

| Work | Who |
|---|---|
| Specification and proof, PR 1 and PR 2 | coding session (`skyzfs-coding`) |
| List of defects (§4.6): every one the module's tests catch, plus the reviewer's own | reviewer subagent, not the specification's author |
| Specification review (§4.6.1) | reviewer subagent, then the owner |
| Upkeep change | not the proof's author and not the reviewer (testing session) |
| Throughput measurement (§6), defect patches job | testing session (`skyzfs-testing`) |
| Gate 1 judgement | owner, with a reviewer; the lead assembles the table |

## Tasks

| # | Task | State |
|---|---|---|
| 1 | Record the start (FIP status, design D9) and vet the record | done (#377) |
| 2 | Defect list for the maps and the intent map | done: `fip-0001-phase1-defects.md`, 215 defects |
| 3 | PR 1: crate `skyzfs-proved`, pin, job `verify`, `TRUSTED.md`, maps moved in and proved; `CONTRIBUTING.md` change of §5.2; the maps' planted defects as patches and the CI job that applies them (§4.6.3, §5.1) | done: #378 merged 2026-12-23 |
| 3a | The owner approves the maps' specification (§4.6.1), before PR 1 merges | done: approved 2026-12-23 |
| 4 | PR 2: intent map moved in and proved, `sync_begin` refusal and token (§4.2), power-cut test for the start's file sync (§4.4); its planted defects as patches | done: #382 merged 2026-12-23 |
| 4a | The owner approves the intent map's specification, before PR 2 merges | done: approved 2026-12-23 |
| 6 | Weekly beta-Rust build of the crate (§4.5) | done: #385 merged 2026-12-23. The lead checks the weekly run: nothing alerts anyone reliably when it fails |
| 7 | Throughput measurement, `--hold-cuts`, five jobs (§6) | done: passes over ten jobs (loss 0.1%), see the log |
| 8 | Upkeep change and pin upgrade | not started |
| 9 | Gate 1 table for the owner | filled 2026-12-25; open: T17, one `TRUSTED.md` row, upkeep |
| 10 | After a pass: the owner makes `verify` a required check, then the test deletions (§6, the table of seven tests) | not started |

(Task 5, the patches, is part of 3 and 4.)

## Gate 1 criteria (measured values go here)

Measured on `main` at `8f83739c` (2026-12-25) by an agent that wrote none
of the proofs. Throughput is from the log below and was not run again.

| Criterion (§6) | Limit | Measured | Verdict |
|---|---|---|---|
| Lines of spec and proof per product line | at most 5 | 3.19 (2049 / 642); 2.78 if types and constants count as product | met |
| Time of `verify` | at most 5 min | job: 40 to 65 s, median 50, 15 runs. Local: 63 s with the download, then 40 and 34 s | met |
| Defects rejected | every one on the list | of 215: 177 by the proof, 37 by a test alone in §4.6's classes, 1 (T17) in part by neither | **not met** |
| Assumptions beyond §4.4 | none unaccepted | `TRUSTED.md` has rows beyond §4.4's table, merged under review; one precondition is not named (below) | open, one row |
| Tests §4.4 promises | all on `main` | all present; the start's sync test fails when that sync is removed | met |
| Throughput loss | at most 3% | 0.1% (median of ten jobs) | met |
| Upkeep | by day 18 | not started | open |

T17 and the missing `TRUSTED.md` row were closed after this by #389 (2026-12-25); the rows stand as measured.

**How it was counted.** Blank lines, comments and `intent/format.rs` are
left out. Product is the signature and body of each exec function with a
theorem. Spec and proof is `spec.rs`, `proof.rs` and the inline contracts,
invariants, assertions, ghost code and proof blocks. `use`, `mod`,
`struct` and `const` lines are in neither. §6 does not say this much; the
script is `fip-0001-phase1-gate-lines.py`.

**Defects.** The 215 are M01 to M98 without M88, I01 to I98 without I79,
and T01 to T21, planted as 241 variants one at a time. Each variant's
outcome is in `fip-0001-phase1-gate-results.tsv`; the planting script is
`fip-0001-phase1-gate-defects.py`.

- **T17 is not rejected in one of its four variants.** A new public
  function that forges a `SyncToken` verifies, and every test passes. The
  public-field and `Default` variants each fail a `compile_fail` example. A
  `compile_fail` example cannot name a function that does not exist yet.
- **The precondition not in `TRUSTED.md`:** `IntentMap::clear` requires
  `changed.requires` for every region, a closure the caller passes.
- **Weaker than the count shows.** I22 and I68 fail only with "resource
  limit exceeded". T18 is accepted by the proof and is caught by the
  example that must compile and by `tests/intent.rs`, not by its
  `compile_fail` example. Many defects fail on a loop invariant or an
  inline assertion, and the harmless form of each edit was not checked to
  still verify.
- M93, which the list says the proof accepts, is now rejected by it.
- Not run: the rigs, `skyzfsd`'s tests and the feature builds.

## Log

- 2026-12-22: started on the owner's instruction ("Incorporate it into the
  task plan and drive the plan to completion").
- 2026-12-22: the owner confirmed day 0.
- 2026-12-22: the defect list found points for the pull requests. PR 1:
  `move_words` with `from == to` or an index past the end; `insert`'s
  precondition on the summary. PR 2: theorems over all pages (I09 and the
  other wrong-page defects); tests for I40, I41, I86 and I89, which nothing
  catches; no `Clone` on the intent map and `kept_by` during a sync (§4.2);
  `compile_fail` tests for T16 to T20.
- 2026-12-23: #378 and #382 merged; the owner approved both specifications.
  Testing flakes fixed on the way: #383 (publish rig `ptrim`), #384 (cache
  rig `cswap`).
- 2026-12-23: throughput, before `63fc4778`, after `08bd4191`, five jobs
  (runs 51401250459, 51401274692, 51401295934, 51401321091, 51401347286):
  after/before 1.032, 0.994, 0.996, 1.004, 1.006, median 1.004; the two
  "before" rows differ by 4.1% in the median, above 3%, so no verdict yet.
- 2026-12-23: throughput passes. Five more jobs (runs 51429949456,
  51429974213, 51429998610, 51430019965, 51430040949, on `ff3a2ba8` with
  the benchmark's files unchanged): after/before 0.992, 0.992, 1.006, 0.998,
  1.000. Over all ten the median is 0.999 and the median difference of the
  "before" rows 1.8%, within 3%.
- 2026-12-24: the owner approved two defaults. The lead assembles the gate
  table and proposes the upkeep change. A test stands in for the proof only
  for a listed defect outside the theorems, as §4.6 says.
- 2026-12-25: the gate table filled, at the owner's request. Testing is to
  add a CI check that fails on an unlisted function returning a token or a
  map (T17), and the missing `TRUSTED.md` row.
- 2026-12-25: **the owner approved gate 1**, as an exception to "all of
  these, or we stop", with three criteria open: the T17 check and the
  missing `TRUSTED.md` row (both in review, #389) and the upkeep. Stage 1
  is closed. These and the seven test deletions are carried to
  `fip-0001-phase2-notes.md`.
- 2026-12-25: the owner decided to keep the CI check for T17
  (`scripts/ci/verus_tokens.py`, #389).
