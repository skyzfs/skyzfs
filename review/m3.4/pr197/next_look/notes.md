# PR #197, next look at 441713a: notes (not committed)

Head 441713a, base 9666ce1 (zfs-topology has moved to 9c26606). Commits since b47095b:

- 230c8ba: trace;
- f1e0793: D4–D6;
- 860b37e: N1 control, ceiling and arguments;
- 441713a: last reading after trace off, probe waits.

## Files in this directory

- `comment.md`: the comment to post (footer rule, no scratch paths).
- `plants.tsv`: the plant table rerun on 441713a (copied from the runner's output file).
  - 42 plants: 41 CAUGHT, 1 SURVIVED (R1, the reuse premise only on the delayed phase).
  - The first look's 23: all caught (17 at b47095b).
- `variants.txt`: one real artifact (441713a, 26.04, PR run 46994369620) fed to the judge as is and changed (V0–V8), with the real judge and with a copy planted with P5b (the rule skips the kept series).

## Outcomes

- **B1: fixed.**
  - Run 46986935767 (860b37e), three images: write issued at 20.0/10.8/18.3 s and completed 660.0 s later; read -0.0 → 660.0.
  - Exactly one covering issue per trace, no LOST lines, issues = completions.
- **Control:** fails when it should, through plants and V5. Weak spots in G3: V6, a half phase with no delay, passes; V7, the new-connection margin of 0.08–0.46 ms, lets a P5b judge pass.
- **Ceiling:** fine (kept medians 10.41–10.81 against 15; V1 and V2 give exit 1). G2: gets 1 or 2 gives a false exit 1 (V8).
- **D4–D7, nits:** done.
  - The D7 answer overclaims a summary line for the judge's own errors.
  - The D6 answer says the workflow says so, but the workflow is unchanged.
- **Threads:** 9, all resolved, answers right. The automated reviews are signed "Gemini".
- **CI at 23:38 UTC:** only `coverage` still running; everything else green; held-pool not dispatched at 441713a.
- **Nothing blocks.**
