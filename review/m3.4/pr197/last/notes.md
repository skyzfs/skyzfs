# PR #197: last look at 0ff666a (notes, not committed)

Diff 441713a..0ff666a: five files.
- `skyzfs-held-pool.yml`: header only.
- `skyzfs-store-delay.yml`: gets must be 3 or more.
- `store_delay_check.py` and its test.
- `held-pool-obs.sh`.

## Files here

- `comment.md`: the comment to post.
- `plants.tsv`: 54 plants (`plants.tsv`'s 42, of which K5 to K8 and A2 were adapted to the changed lines, plus 12 new): 53 CAUGHT.
  - The one survivor is H5: the half-phase premise reading the connecting GET as well. Benign.

## Real-data variants (441713a 26.04 PR artifact) on the new judge

- V6, a half phase with no delay: exit 2, `premise_half_delayed DOES NOT HOLD (0.60 ms)`.
- V8, count 1 or 2: exit 2, "nothing judged: the count must be at least 3", with a summary line. Count 3: exit 0.
- V1, the delay doubled: exit 1 at 20.76. V2, ten times the delay: exit 1 at 100.76.
- V7, one new connection 0.3 ms faster: exit 0, and the words read `small 1, small-reuse 19, large 0`.

## Refusals

Each gives exit 2 and the summary line `**Exit 2**: nothing judged: <why>`:
- a missing file;
- `--delay-ms 1`;
- `--count 2`.

## G1, exercised locally

Run on `hold_times` (extracted from the script):
- an empty trace gives `- - - 0`;
- a missing trace gives a traceback, then the fallback `- - - 0`;
- the arm write trace gives 312+8 and 1392 requests;
- the same trace cut before the held issue gives `- - - 941`.

The cut trace would be recorded as "never issued … (941 requests traced)" and counted as run. This is a residual, not blocking.

## half-phase kept median (premise_half_delayed) against 5

| head | values |
|---|---|
| 860b37e | 5.32, 5.69, 5.64 |
| 441713a | 5.63, 5.65, 5.69 |
| 0ff666a | 5.76, 5.71, 5.75 |

## Held course at 0ff666a: push run 46997088630, 26.04, success

The job ran 23:42 to 00:10 UTC.

| | read | write |
|---|---|---|
| held | -0.0 → 660.0 s | 19.3 → 679.3 s |
| sectors | 9264+256 | 312+8 |
| requests traced | 129 | 1340 |
| issues = completions in trace | yes | yes |
| LOST lines | none | none |

`courses_run 2 of 2`.

## CI at 0ff666a (read 00:10 UTC)

All green or skipped; nothing running.
