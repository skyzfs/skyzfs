# PR #193 next look (heads 40b8a37, then 3d57992)

Not committed by me. The comment to post is comment.md beside this file. The plant and probe outputs are in out/ (scratch paths replaced by `<worktree>`).

## Commits since db85f9e

- a86ba9a: agent rig, which covers D1 (the pin behind the premise), G1 (the MS bounds), D2 (judge_stops), the `<=` at the slack, and N11's test.
- 40b8a37: replay rig, which picks by effect at A (changes_at, image_bytes); the controls not built carry their reasons; data and intent are built anyway; same_as_before now counts discards; the shim uses atomics and checks snprintf's length.
- 3d57992: the effect is computed once per candidate, and the candidates are counted (candidates, qualified, unsettled) in the log and the summary.

There is no change to Rust, shell or workflow files since db85f9e (checked with git diff).

## Outcome per item

- **D1: closed.** In the course probe, exit 2, the premise is ERROR, the pin is not put, and there is no FAILED line.
- **D2: closed.** The probe table is in out/probe_d2.out. Nits: two repeats in one failing round pass; and a repeat in the round after a failing round passes, which is ambiguous and therefore lenient.
- **D3: closed.**
  - In my three logs, each picks the effective write, which differs at 6 of 7 reorder points.
  - On 400 random logs, changes_at equals the independent model for every candidate, and 3d57992 picks the same as 40b8a37 on all 400.
  - Real runs: 54/48 (whole-pool) and 51/43 (product) candidates/qualified; reorder took the last write; caught by copies.
  - EXPECTED is unchanged.
- **G1: closed.** 999999, 10001 and 11999 fail; 12001 passes and 12002 fails. The k run at 3d57992: stand 12000.09 ms, not-sent 12001, bound 13078. Nit: the upper bound can be 1 ms short in theory, because of the floors in mono_ms and sent_mono read before the asking line.
- **G2: closed.** N11 caught; E2, E4, E15 and E16 caught.
- **The 3d57992 commit:** the computed-once effect equals the per-pick one; the counts are correct; the pick plants are still killed.
- **Fail vs pass:** I agree with the lead. E18 shows no test pins it (the only test with an unbuilt control also has intent "not run").

## Plants at 3d57992

| set | caught | missed |
|---|---|---|
| total | 98 of 102 | R5, E6, E18, E19 |
| first look (db85f9e) | 71 of 75 | |

## Tests

- Python: all 22 modules pass at 3d57992. Run against a partial archive of tests/kernel, some failed only for missing files; a full archive passes.
- Shell: test_agent_record.sh and test_cut_record.sh pass.
- fmt: clean.
- The shim: builds with -Wall -Wextra -Werror, and the Rust writer run is ok.

## CI on 3d57992

See comment.md. topology-bench "sequence" jobs on the same SHA came from a dispatch on skyzfs-testing by another session, not from this PR.
