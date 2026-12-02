## Review of 67a8ce0

**Verdict: can merge. Nothing here blocks.**

- The first kernel run of case O is clean: rt on ubuntu-26.04 (job 143116606290) has 131 ok, 0 FAILED, 0 ERROR and worst exit 0.
- Every O pin is ok, and `ctl_O_unforgotten` is CAUGHT.
- TG1's line on this head reads 3 retires over 3 ok rounds before the SIGTERM.

Below, most severe first:

- G1 to G3: three places where an agent that forgets or reports wrongly still passes a pin of O.
- R1: one way a correct agent could fail one.
- G4 and G5: untested branches.

I would fix G1 and G2 here or in the next pull request. None of them is a defect in what the kernel run showed.

Method: a worktree at the head; fmt, clippy `-D warnings` (rustc 1.100.1), the nodeb tests, the Python tests with `-I`, `test_agent_record.sh` and shellcheck. Then wrong agents run through the unit test's model, and one plant at a time in the judge, the shell and `move-snap`, each restored after.

### G1. `pin_O_forgotten` compares name sets, not the record (gap, high certainty)

`tests/kernel/agent_retain_check.py:900-914`. The docstring says "the record after it the record before it less T". The code checks two things only: t is in no list, and no name left a list. It does not compare a published line's fields. It does not read `publish T phase=...` lines, which `read_dump` skips.

A forget that removes o1 passes `pin_O_forgotten` with exit 0 through the model if it also does any one of these:

- sets o6 to `retire=ref`;
- sets o6's `members=4` to `members=1`;
- drops a publish under way;
- adds a name.

`pin_O_forget_refused` reads only the kept name's `retire`.

Forget rewrites the record. A save from a stale copy that writes out the publishes under way is the class of bug that Codex's P2 on #167 found in `begin` (`program.rs:1795-1800`).

On the kernel, `forgotten-dump.txt` is exactly `stopped-dump.txt` less t1's `published` line, so an exact comparison holds. Suggest:

- compare every line but t1's `published` line, the `publish` lines included;
- add a fixture with a publish under way, and one with a field changed.

### G2. `pin_O_run_after` finds t1 on stderr only between whitespace, `:` and parentheses (gap, high certainty)

`agent_retain_check.py:1002-1003` checks `t1 in re.split(r'[\s:()]+', ln)`. The agent names a name as `snap/T` (`retain.rs:732`), as `POOL@T`, and in backticks (the record's errors). Each of these lines on the last run's stderr passes:

- `report snap/o1 not-retired: ...`
- `zfs destroy skzcut@o1 failed`
- `names stopped: o1, o3`
- `report 'o1' ...`
- `stopped o1; ...`

A stdout line that the parser does not read as a kind and a name also passes, for example `forgotten o1` or `stopped o1` without a reason. The description says "names t1 as a word".

What is still caught:

- a retire of t1 asked again fails `pin_O_refused_other`;
- t1 left in the record fails the pin's last part.

So what slips is an agent that only says something about t1.

Suggest `re.search(rf'(?<![A-Za-z0-9_.-]){re.escape(t1)}(?![A-Za-z0-9_.-])', ln)` on stderr and on every stdout line that is not a parsed round, retired or `snap/` line. Add tests with `snap/o1`, `pool@o1` and a backticked `o1`.

### R1. `pin_O_stopped` can fail a correct agent after an engine restart (a false FAILED; mechanism certain, likelihood low)

`agent_retain_check.py:944-948` wants run2 and held each to say `stopped t1` exactly once. The agent says it once per engine:

- `Engine::restart` clears `retention.told` (`engine.rs:760`);
- `program.rs:1775-1781` and `1801-1807` restart the engine after a sync or begin error that `restarts()`;
- `say_other` then says it again (`retain.rs:721-737`).

One such round in run2 or held gives a FAILED labelled `[server]`. Nothing in O says whether run2's or held's rounds were ok, so the FAILED gives no hint of the cause.

Suggest one of:

- make "every round of run2 and held ok" a premise;
- allow one more `stopped t1` for each failed round before it.

On the kernel it did not happen: run2 was 3/3 ok and held 2/2 ok.

### G3. run2's stopped text is checked by its prefix only (gap, high certainty)

`agent_retain_check.py:944` checks `startswith('retire refused other: ')`. A run2 line with another found commit passes, and so does one with nothing after the prefix. The detail says "with the daemon's text".

That text is fixed: `snap/T names commit <hex>, not the request's; it is left as it is`, with a literal `T` (`bins/skyzfsd/src/control.rs:114`). It is what the kernel's run2 printed, with found = t2's commit. So the check can want it exactly, with `pr[t2]`.

The fixture's `snap/o1 names commit c2, not c1` is not that format. `pin_O_refused_other` checks `found` in the request log already, so only a wrong relay slips.

### G4. Branches of the judge that no unit test pins (gaps in the tests)

Each plant below, made alone, leaves all 194 tests green. The judge itself handles each case right today.

- `judge_forgotten`:
  - t looked for among `published` only;
  - lost names looked for among `published` only.
- `premise_O_moved`:
  - FROM unchecked;
  - node B's read after the move checked for absence only.
- `pin_O_stopped`:
  - held's text accepted with any `retire refused other: `;
  - `retired` not looked for;
  - `abandoned` and `unsettled` not looked for.
- `pin_O_kept_while_stopped`: t1's commit unchecked.
- `pin_O_forget_held`: exit 1 accepted as well as 8.
- `pin_O_forget_refused`:
  - output unchecked;
  - any non-zero exit accepted.
- `pin_O_ref_untouched`: no row after the case accepted.
- `pin_Z_one_a_round`: the upper bound tightened to the ok rounds before the TERM. No test has the round at the TERM ask one.

The other 48 of 62 Python plants are caught. Among them are all of TG1's (off by one, no bound, failed rounds counted, every round counted, the round at the TERM counted, `rounds.tsv` numbering unchecked) and TG2's.

### G5. move-snap's "its row as it was" is vacuous (gap in a test, high certainty)

`bins/skyzfs-nodeb/src/main.rs:1838, 1857-1864`. `put_small` writes no `skyzfs/snap/t` row: an `assert!(row.is_some())` fails. So the assertion compares None with None, and a move that also deletes the row passes all 27 tests. Suggest writing the row before the move.

The wrapper `move_snap` (962-980) is untested: exit 0 for `raced`, and FROM and TO swapped in its line, both pass. On a kernel either would end as the rig's error, not a pass.

### Asked in particular

**judge_o.** Covered by G1 to G3. A forget that leaves t1 in the record, prints another line, touches `snap/t1` or its row, or is asked again by the next run is caught.

**move-snap's CAS.** Correct.

- It reads `snap/T` (commit and generation) and refuses the same commit.
- It sends one `CasRef { expected: Some(now) }`. `ObjectRefStore::transact` compares the whole value and writes with `If-Match`, reading again on a moved etag.
- A write to another ref in between is merged.
- Any change to `snap/T` gives `Conflict`, which is `Raced`: exit 6, nothing written.

The daemon's ref store is a plain `ObjectRefStore` (`upload.rs:221`), so its next retire sees the move. The kernel shows one `refused other` with found = t2's commit.

The race test really races. Its wrapper moves `snap/t` at the first conditional PUT, which is between transact's read and its write.

Plants caught:

- guard dropped;
- lost race retried;
- lost race said moved;
- no same-commit refusal;
- absent target named as `snap/T`;
- absent target moved to zero;
- another ref moved;
- old commit written.

Missed: only G5's and one equivalent.

**TG1.** Real, and sound for a correct agent:

- every run2 round is between the freeze and the thaw (`agent-record.sh:1565-1574`);
- nothing retires while the store is down, so a name stays due every round;
- rounds are counted by the rig's stamps.

| Run | ok rounds before the SIGTERM | retires |
|---|---|---|
| #185's tip | 3 | 3 |
| this head | 3 | 3 |

On this head, round 3's stamp is 0.11 ms before the TERM, and round 4 came after it (61 ms, asked none).

Its slack: it judges totals, so a round that asks two can hide a round that asks none. The upper bound has the same blind spot. Attributing retire lines to rounds by time would close it. It is small: the negative control's 10 over 4 is caught either way.

**The rest.**

- `ret_forget`'s order and its error paths are right. Shell plants: 19 of 22 are caught. The three missed:
  - "kept" taken as the newest published name whatever its mark: equivalent;
  - `aforget` without `timeout 60`: untested;
  - `term-at` written before the SIGTERM: untested, but it only makes TG1 more lenient.
- The EXIT-trap guard (`[ "$BASHPID" != "$$" ] || rm -rf "$T"`) is in place, and no trap was added.
- No `EXPECTED` table changed.
- TG2 and TG3 hold and are tested.
- shellcheck in CI is green. Locally (0.9.0), the same SC2015 and SC2218 lines appear as on the base.

### Nits

- `agent-record.sh:160-162`: rt's case list in the header does not name O.
- `agent_retain_check.py:975-976`: `premise_O_kept` returns early and hides `pin_O_forgotten`, `pin_O_ref_untouched` and `pin_O_run_after`, which do not depend on it.
- `FORGOTTEN_BY_A_PERSON` (`agent_retain_check.py:250`) copies `program.rs:1079`. A change of wording would show only on a kernel.
- `ENDING` is not in `test_the_tables` beside `REFUSING`.
- `main.rs:263-264`: "node B only reads; the stand-in is the only writer" is stale now that `move-snap` writes beside skyzfsd.
- `agent-record.sh:1639-1640`: `move-snap` exit 3 (`snap/t1` gone after the agent printed it) would be the server's finding, not the rig's error.

### CI at the head

All 63 pull-request checks are green. The 5 cancelled are the push runs that the pull request's runs replaced. Read from the logs:

| Job | Result |
|---|---|
| agent rt | ok 131, FAILED 0, ERROR 0, CAUGHT 3 (K's two and `ctl_O_unforgotten`), worst exit 0 |
| agent k | ok 1082, FAILED 0, ERROR 0, worst exit 0 |
| daemon rig, daemon on 24.04, 26.04 and 26.04-arm | 53 PASS, 1 NA, 1 WAITING (`pin_failed_volume_while_a_request_is_held`), 0 FAIL |
| daemon rig, stand-in on 24.04 and 26.04 | 30 PASS, 25 WAITING, 0 FAIL |
| replay rig, both layouts | 110/110 and 487/487 flush boundaries checked, 0 scrubs failed |

---
_Generated by [Claude Code](https://claude.ai/code)_
