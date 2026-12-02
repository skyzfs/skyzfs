# PR #193 review notes (head db85f9e, base 7f6a575)

Not committed. The comment to post is comment.md beside this file.

## Scope

Six commits:

- 151bc3d: O judge — G1, G2, G3, R1.
- 9f62191: G4 tests and Z by round (TG1).
- 82da868: exit 3 as a verdict, premise_O_kept's scope, node B move-snap.
- 833e702: #192's hangup offer, the label and phangup.
- 518de39: the replay filter (the lead's decision (a)).
- db85f9e: case notsent (hold_write.c).

The only Rust change is bins/skyzfs-nodeb/src/main.rs.

## Findings

### D1 (blocks): a shim that does not hold gives exit 1

Where: tests/kernel/agent_check.py:1162-1166, with :1396.

- Mechanism: premise() puts ERROR; holds() puts FAILED and sets any_failed; at the end, any_failed forces rc = 1.
- Probe: the course with no or empty hold.tsv, a plain publish and no not-sent gives exit 1, pin FAILED [server].
- Fix: `if premise(...): holds(...)`, as runrewind does (:902).
- The same finding is on the PR from Codex/Astra (thread 4764952021).

### D2 (blocks): R1 misses the restart inside a round

Where: agent_retain_check.py:1024-1033; program.rs:1781-1788, 1807-1814 against 1823-1828; engine.rs:764 (told.clear).

- A sync_past or begin error restarts at once, and retain_while runs in the same round.
- So `stopped T` is said again before `round N failed`.
- Probe: run2 and held both give FAILED, status 1.
- The same finding is on the PR from the bot (thread 4764876384).

### D3 (gap, recommended): the filter lets the rule pick a write that set-aside rewrites restore

Where: replay_check.py:349-365 and :996-1021.

- Probe through the real functions:
  - single identical rewrite: victim 31, class superseded, not in EXPECTED;
  - two half rewrites: block, not caught;
  - a rewrite over two earlier writes: None, kept, and still #192's failure (this is Codex's P2 on line 349).
- The shape in #192's logs:
  - a1: 2086-2097 fall inside 2082-2085; 2084 is wholly rewritten.
  - a2: 1977, 1976 and 1971 are wholly rewritten.
  - The likely new victims there, 2085 and 1978, keep blocks.

### G1: not-sent MS is checked against the slack only

999999 passes, and so does 10001 after a 12 s stand.

### G2: plants that the tests miss

- N11: the name filter of `ask before` (agent_check.py:588).
- P6: the filter applied to drop.
- P8: None counted as unchanged in main.
- P9: main not passing `unchanged`.

### Nits

- `if not writes: return []` loses data and intent, with no reason given.
- The run prints no count of the writes the filter set aside.
- Discards are ignored (theoretical on #192's logs: 67 and 95 discards, none on a middle-group place).
- O(N²).
- `<` vs `>` at exactly 10 s.
- notsent runs only on 26.04 amd64 on a pull request.
- The description's G2 wording.

## Sound

- G1-G5, TG1 and the #188 nits.
- node B: the move test writes the row first, and the words are tested.
- #192's three points.
- The shim on glibc, dynamic; tested locally against a Rust std writer.
- On the kernel: a 12.000 s stand, `not-sent 12000`, asked anew at +13.4 s.

## Gates (rustc 1.100.1)

- fmt: ok.
- clippy -D warnings: workspace, skyzfsd test-hooks, ublk-sys control-test-program and agent-cli test-hooks all ok.
- nodeb tests: 28.
- Agent release build with test-hooks: ok.

Python (-I), all OK:

| module | tests |
|---|---|
| agent_check | 116 |
| agent_retain_check | 219 |
| publish_agent | 43 |
| replay | 55 |
| agent_fail_check | 63 |
| cut_check | 42 |
| cut_daemon_check | 104 |
| nodeb_check | 29 |
| publish_check | 48 |
| publish_check_main | 73 |

Shell:

- test_agent_record.sh and test_cut_record.sh: ok.
- shellcheck: the base's set plus SC2317 +4 (a false positive of 0.9.0).

## Plants (one at a time, restored)

| set | caught |
|---|---|
| notsent | 14/15 (missed N11) |
| shell and shim | 12/12 |
| retain | 34/34 |
| replay | 7/10 (missed P6, P8, P9) |
| nodeb | 4/4 |

The per-plant output files are in the session's scratchpad (plants-*.out, probe/*.out), with the k artifact and #192's a1/a2 indexes.

## CI on db85f9e

All completed checks are green. Tables read:

- **agent k:** ok 1094, FAILED 0, ERROR 0; CAUGHT 1, CAUGHT_AT_SNAPSHOT 1, CAUGHT_AT_FILES 1.
  - notsent: hold.tsv `held 1827984774000 1839984853259 12`; publish.err `not-sent 12000`.
  - Trace: `ask before` at 0.348 s, then the next line at 13.424 s.
- **agent rt:** ok 131, FAILED 0, ERROR 0, CAUGHT 3, INFO 3; pin_Z_one_a_round 1 1 1 1.
- **replay product:** 128/128, 0 scrubs failed; drop, reorder (copies @1757) and data caught; intent not built.
- **replay whole:** 489/489; fsync 381/381; drop and reorder caught by copies @2061; data and intent caught by fsync.
- **replay through skyzfsd, 24.04 and 26.04:** 119 and 120 prefixes, 0 failed; withheld and stuck caught.
- **daemon rig 24.04 daemon (143227815340):** pins PASS 53, NA 1 (pin_c_kill_with_applied_unacknowledged, in-place store), WAITING 1 (held request); 5 controls caught, 1 control NA; c: 26 cases ok.
- **daemon rig 26.04 and 26.04-arm daemon:** the same counts as 24.04.
- **daemon rig 24.04 and 26.04 stand-in:** PASS 30, WAITING 25 (the stand-in's reasons); 5 controls caught, 1 WAITING; c: 26 cases ok.
- No check incomplete or failed at the end.
