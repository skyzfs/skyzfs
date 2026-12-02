## Review of #193 at db85f9e

**Verdict: two findings block the merge, D1 and D2.** Both are small. In both, the rig gives a correct agent exit 1, and both make a claim of the description untrue. D3 is a gap in the replay rig's new filter. I recommend fixing it here, but it does not block. Everything else I looked at is sound (see "Found nothing wrong in").

I reviewed from the code first and read the description afterwards. Each finding below was checked by running the judge on constructed input, not only by reading.

### Defects

**D1 (blocks). When the shim does not hold, a correct agent gets exit 1.**
Where: `tests/kernel/agent_check.py:1162-1166`, together with `:1396-1397` (`if any_failed: rc = 1`).

- `not_sent` returns the rig's premise (`lack`) and the agent's pin (`bad`) separately, and `main` puts both.
- If `hold_write.so` never stands, a correct agent does the right thing: its request is sent at once and it tells nothing.
  - `premise_notsent_held` is then ERROR [rig].
  - `pin_notsent_not_sent` also fails, as FAILED [server].
  - `any_failed` turns the course's exit into 1, which is a verdict against the agent.
- I ran the course judge with `hold.tsv` absent, and again with it empty, each time with a plain publish and no `not-sent`. Both gave exit 1 with:
  - `premise_notsent_held` ERROR;
  - `pin_notsent_not_sent` FAILED [server]: "n1 was not asked anew after the request not sent; the first request was sent: `ask after` at trace line 8, before n1 was asked anew; 0 `not-sent` reports, not 1".
- The shim can stop holding with no fault in the agent:
  - the trace is written with `writev` or `pwrite`;
  - the agent is a static build;
  - the trace's words or separators change, so `\task\tbefore\t` no longer matches;
  - the `env` that carries `LD_PRELOAD` is dropped from `acmd`.
- The description says this case "shows as the rig's error, `premise_notsent_held`, not as a pass". It shows as both, and the exit names the agent.

Certainty: high (run).

Fix: judge the pin behind the premise, `if premise(f'premise_{cid}_held', ...): holds(f'pin_{cid}_not_sent', ...)`, as `runrewind` does at line 902. Add a test with all three conditions together: no stand, a plain publish, and no report. The automated P2 on line 1165 (https://github.com/skyzfs/skyzfs/pull/193#discussion_r4764952021) found the same.

**D2 (blocks). R1's fix misses a restart inside the same round.**
Where: `tests/kernel/agent_retain_check.py:1024-1033`. The agent's side: `crates/skyzfs-agent/src/program.rs:1781-1788` and `:1807-1814`, against `:1823-1828`, and `engine.rs:764`.

- When `sync_past` or `begin` fails with an error that `restarts`, the loop calls `agent.restart()` at once.
  - `restart()` clears `retention.told` (engine.rs:764).
  - `restart` stays false, so `retain_while` runs in the same round.
  - That round says `stopped T` again, and only afterwards does it say `round N failed`.
- `judge_stops` allows a repeat only after a failed `round` line, so it puts FAILED [server].
- I fed `judge_o` both orders, for run2 and for held:
  - a repeat inside the failed round gives `pin_O_stopped` FAILED, status 1: "run2 said `stopped o1` again with no failed round since it said it";
  - a repeat in the round after a failed round (a `retain_while` or `settle` error) passes.
- `test_the_round_of_the_stop_failed` covers only the second order.

Certainty: the mechanism is certain (code read and judge run). Seeing it in a run needs a restarting `sync_past` or `begin` error after the stop, which is rare on a healthy daemon. Even so, this is the closure of R1, and the description states R1 as closed.

Fix: also allow the repeat when the round it belongs to (the next `round` line) failed. TG1's `round_starts` already gives the attribution. Add a test with the stop repeated before the failed round's line. The automated comment on line 1030 (https://github.com/skyzfs/skyzfs/pull/193#discussion_r4764876384) found the same.

### Gaps

**D3 (recommended here, does not block). The replay filter removes #192's victim, but not the kind of victim #192 had.**
Where: `tests/kernel/replay_check.py:349-365` (controls) and `:996-1021` (`same_as_before`).

The old rule's reorder victim was the last data write before flush A, so nothing rewrote it before A. With identical rewrites set aside, the rule can pick an earlier write whose bytes a set-aside rewrite puts back before A. Holding that write back then changes nothing.

I ran three small logs through the real `controls`, `victim_facts`, `victim_class` and `EXPECTED`. For each, I counted the checked prefixes (7) at which the image with the victim held back lacks something the true image has:

| pattern | old rule | this PR | outcome in a run |
|---|---|---|---|
| write X, then one identical rewrite of X | 32, the rewrite (`block`), 0 of 7 differ | 31, X, class `superseded`, 0 of 7 | `EXPECTED['reorder']` names no `superseded`: the job fails |
| X, then two identical half rewrites | 33 (`block`), 0 of 7 | 31 (`block`), 0 of 7 | expected caught by copies, not caught: the job fails |
| two writes, then one identical rewrite over both | 33, 0 of 7 | 33 (`same_as_before` is None, so kept), 0 of 7 | #192's failure, unchanged (the automated P2 on line 349) |

- **Likelihood: unknown.** The shape is common in ZFS's later sync passes, which rewrite in smaller pieces than the first pass wrote.
  - In #192's a1 log, the last 12 data writes before A (2086-2097) each fall inside one of the four before them (2082-2085). 2084 is rewritten whole by 2086 and 2094.
  - In a2, 1977 is rewritten whole by 1984, 1976 by 1980 and 1982, and 1971 by 1982.
  - The artifacts carry no data, so I cannot say which of those rewrites are identical.
  - On those two logs the new rule most likely picks a write with blocks that survive (2085 keeps 3 of 10 blocks, 1978 keeps 4 of 6). This PR's own replay jobs caught reorder.
- **The description's claim is not shown.** It says "the control is now effective in every run".
- **Suggested fix: pick by effect, not by comparison with the moment before.**
  - Model each block's bytes at A from the base image, every earlier write, and the zeroed discards.
  - Take, from the rule's position, the first candidate that leaves some block different at A when it is left out.
  - If there is none, report the control as not built, with that reason.
  - This also covers the automated P2 on line 349 (https://github.com/skyzfs/skyzfs/pull/193#discussion_r4764951796, the overlap) and the comment on line 1021 (https://github.com/skyzfs/skyzfs/pull/193#discussion_r4764876372, discards).

**G1. The not-sent pin accepts any MS past the slack.** Where: `tests/kernel/agent_check.py:606-611`.

- The engine measures `took` from before the trace point to after it. So MS is at least the stand (12 000 here; the run printed `not-sent 12000`) and at most the trace's gap.
- The probe accepts `not-sent 999999`, and `not-sent 10001` after a 12 s stand.
- Suggested pin: the stand's ms ≤ MS ≤ the gap's ms + 1.

**G2. Tests that stay green when the code breaks.** Each plant was applied alone and then restored:

- N11: `not_sent` counts `ask before` of any name (drop the name filter at `agent_check.py:588`). All 116 tests of `test_agent_check` pass.
- P6: the filter applied to reorder only, not to drop. All 55 tests of `test_replay` pass.
- P8: `main` counts None as unchanged (`is not False`). `test_replay` passes.
- P9: `main` does not pass `unchanged` to `controls` at all (`replay_check.py:1644-1646`). `test_replay` passes.

### Nits

- `replay_check.py:350`:
  - when the filter sets aside every candidate, `controls` returns `[]`;
  - that drops the data and intent controls too, though they do not depend on the filter;
  - the job then fails with "not run" for four controls, with no reason given.
- The run does not say how many writes the filter set aside, or which write the old rule would have picked. One line in the summary would make the next #192 readable at a glance.
- `same_as_before` ignores discards (the automated comment on line 1021).
  - On #192's two logs, no discard (67 and 95 of them) falls on the place of a middle-group write after the write it is compared with.
  - So this is theoretical today, and D3's fix covers it.
- `same_as_before` reopens the log and scans every earlier record for each candidate. That is quadratic, but negligible at about 4 000 records.
- The premise compares with the slack using `<` while the engine uses `>`. At exactly 10 000 ms the two disagree; that cannot happen with a 12 s stand.
- notsent runs only on ubuntu-26.04 amd64 on a pull request. The shim's first run on arm64 or 24.04 is dispatch-only, as for the rig's other cases. One dispatch on arm64 would show the interposition there.
- The description of G2 says "lines that are not parsed". The code reads every line, which is stricter and harmless.

### Found nothing wrong in

- **The #188 findings:**
  - G1: forget judged line by line, in order, with `published t` accounted for;
  - G2: `lines_naming` at a name's bounds, so `snap/T` and `pool@T` count and `T-1` does not;
  - G3: the daemon's exact text, and run2's found commit;
  - G4: every branch of the O judge now has a test that fails when the branch is broken;
  - G5: `move_snap_said`;
  - TG1: retires attributed round by round on the same CLOCK_MONOTONIC as the request log;
  - the nits: the exit-3 verdict path, `premise_O_kept` now gating only `pin_O_forget_refused`, the rt list, ENDING;
  - node B's move test now writes the row first and checks it is kept, and its words are tested.
- **#192's three points:**
  - `hangup` refuses data that starts with the offer, before it connects, and the rig exits 2;
  - the line is labelled `hangup LABEL`, and no reader depended on `raw`;
  - `phangup`'s place in `rec_pchannel` and its plumbing are pinned.
- **The shim:**
  - it holds once, at the first match, before the real write, and logs the stand;
  - I tested it against a Rust std writer like the agent's (a `File` opened for append behind `Box<dyn Write>`, with `write_all` then `flush`); it stood 2 s, once;
  - the agent binary is dynamic and imports `write@GLIBC_2.2.5`;
  - on the kernel the stand was 12.000 s, the agent told `not-sent 12000` and asked anew at +13.4 s, and the name was published;
  - the threading and `snprintf` points raised on `hold_write.c` are not real risks here: the engine writes its trace from one thread, each child process gets its own `held`, and the stand's line is at most 58 bytes in a buffer of 128.

### How I checked

- **Toolchain:** `rustup update stable` (rustc 1.100.1).
- **Rust gates:**
  - `cargo fmt --check`: clean;
  - `cargo clippy -D warnings`: clean for the workspace, `skyzfsd --features test-hooks`, `skyzfs-ublk-sys --features control-test-program` and `skyzfs-agent-cli --features test-hooks`;
  - `cargo test -p skyzfs-nodeb`: 28 passed (the only Rust change);
  - a release build of the agent with test-hooks: OK.
- **Python tests (`-I`), all OK:**
  - `test_agent_check`: 116;
  - `test_agent_retain_check`: 219;
  - `test_publish_agent`: 43;
  - `test_replay`: 55;
  - `test_agent_fail_check`: 63;
  - `test_cut_check`: 42;
  - `test_cut_daemon_check`: 104;
  - `test_nodeb_check`: 29;
  - `test_publish_check`: 48;
  - `test_publish_check_main`: 73.
- **Shell tests:** `test_agent_record.sh` and `test_cut_record.sh` pass.
- **shellcheck 0.9.0:** no new finding except SC2317 (+4, the known false positive of 0.9.0).
- **Plants:** each applied alone, the tests run, then restored. Results:

| set | plants | caught | missed |
|---|---|---|---|
| notsent judge (N1-N15) | 15 | 14 | N11 |
| `agent-record.sh` and the shim (S1-S8, H1-H4) | 12 | 12 | |
| O and Z judges (G1a-G4j, R1a-c, T1-T8, M1, K1) | 34 | 34 | |
| replay filter (P1-P10) | 10 | 7 | P6, P8, P9 |
| node B move-snap (B1-B4) | 4 | 4 | |

- **CI on db85f9e:** all checks have completed and none failed (the cancelled runs are earlier push runs that newer runs replaced). Tables read:

| job | table |
|---|---|
| the agent through skyzfsd, k | ok 1094, FAILED 0, ERROR 0, CAUGHT 1, CAUGHT_AT_SNAPSHOT 1, CAUGHT_AT_FILES 1, worst exit 0. notsent: `premise_notsent_held` ok, `pin_notsent_not_sent` ok; `hold.tsv` 12 s, `not-sent 12000` |
| the agent through skyzfsd, rt | ok 131, FAILED 0, ERROR 0, CAUGHT 3, INFO 3, worst exit 0. `pin_Z_one_a_round` ok, 1 1 1 1 by round |
| replay, product layout | 128 of 128 flush boundaries, 0 scrubs failed; drop, reorder (by copies, at 1757) and data caught; intent not built |
| replay, whole-pool layout | 489 of 489, 0 failed; fsync 381 of 381; drop and reorder caught by copies at 2061; data and intent caught by fsync |
| replay through skyzfsd, 24.04 and 26.04 | pull-request budget, 119 and 120 prefixes, 0 failed; withheld and stuck caught |
| the agent rig's other cases (a1, a2, d, f, fz, r), the publish rig, node B, the record jobs (24.04, 26.04 and both arm images), unit-arm64, test, lint, coverage, e2e | green |
| daemon rig, daemon (24.04, 26.04, 26.04-arm) | each: 53 pins PASS, 1 NA (`pin_c_kill_with_applied_unacknowledged`, the in-place store keeps no record), 1 WAITING (`pin_failed_volume_while_a_request_is_held`, not built); 5 controls caught, 1 NA; c: 26 cases ok |
| daemon rig, stand-in (24.04, 26.04) | each: 30 pins PASS, 25 WAITING, each with the stand-in's reason; 5 controls caught, 1 WAITING; c: 26 cases ok |

---
_Generated by [Claude Code](https://claude.ai/code)_
