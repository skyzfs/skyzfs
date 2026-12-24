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
| 9 | Gate 1 table for the owner | not started |
| 10 | After a pass: the owner makes `verify` a required check, then the test deletions (§6, the table of seven tests) | not started |

(Task 5, the patches, is part of 3 and 4.)

## Gate 1 criteria (measured values go here)

| Criterion (§6) | Limit | Measured |
|---|---|---|
| Lines of spec and proof per product line | at most 5 | |
| Time of `verify` | at most 5 min | 47 s on #382 (one run) |
| Defects rejected | every one on the list | |
| Assumptions beyond §4.4 | none unaccepted | |
| Tests §4.4 promises | all on `main` | |
| Throughput loss | at most 3% | 0.1% (median of ten jobs) |
| Upkeep | by day 18 | |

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
