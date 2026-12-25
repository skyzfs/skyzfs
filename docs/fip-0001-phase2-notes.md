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
| 1 | CI check for T17 and the `TRUSTED.md` row | testing | in review, #389 |
| 2 | Upkeep change and pin upgrade | testing | not started |
| 3 | `verify` made a required check on `main` | owner (ruleset, admin only) | waiting |
| 4 | Delete the seven tests of §6, with the table of §5.1; after tasks 1 to 3 | coding | waiting |
| 5 | Design note: the model of image and copy writes, the theorem, and the three lists | coding | asked for |
| 6 | List of defects for the cut state (§4.6.2) | reviewer, not the author | done: `fip-0001-stage2-defects.md`, 311 defects, planted on `319ce00f`; 68 caught by no test, 16 of them harmful, each with a test in `fip-0001-stage2-defects-tests.rs` |
| 7 | Review of 5 with 6, then the owner's approval | reviewer, owner | |
| 8 | Move and prove the cut state, planted patches | coding | after 7 |
| 9 | Throughput measurement, as §6 | testing | after 8 |
| 10 | Upkeep of the cut state: one change to it and one pin upgrade, as gate 1 | testing | after 8 |
| 11 | Gate 2 table | lead | after 9 and 10 |

## Stage 3, after gate 2

One module per work package, each with its three lists first. A module is
proved only where the proof says more than its tests; otherwise it is left
tested, and that is recorded here. The present map is first. The second
group of §5.3 needs a refactoring and a proposal of its own.

## Log

- 2026-12-25: gate 1 approved by the owner, who asked that the next stages
  be planned knowing that some rules cannot be easily proved.
