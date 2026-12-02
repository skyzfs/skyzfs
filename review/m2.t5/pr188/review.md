# Review of #188: agent rig case O (forget), TG1 to TG3 and the nits of #185, `skyzfs-nodeb move-snap`

Head 67a8ce0 (base `zfs-topology` at 6df1efe). Six files: `bins/skyzfs-nodeb/src/main.rs`,
`tests/kernel/agent-record.sh`, `tests/kernel/agent_retain_check.py`,
`tests/kernel/publish_check.py` (docstring), `tests/kernel/test_agent_record.sh`,
`tests/kernel/test_agent_retain_check.py`. No product code of the agent or the daemon, no
workflow, no `EXPECTED` table changed.

I formed the view below from the code before reading the description, then checked the
description against it.

## Verdict

Can merge. Nothing blocks. The kernel run is clean: rt on ubuntu-26.04, 131 ok, 0 FAILED,
0 ERROR, worst exit 0, and every O pin ok (runs.md). Three places where an agent that
forgets wrongly, or says something wrong, still passes are listed below (G1 to G3), with
one way a correct agent could fail (R1). I would fix G1 and G2 in this pull request or in
the next one. Neither is a defect of what the kernel run shows.

## Gates (local, at the head, current stable toolchain: rustc 1.100.1)

- `cargo fmt --all --check`: clean.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean. Same for `-p skyzfs-nodeb`.
- `cargo test -p skyzfs-nodeb`: 27 passed.
- `python3 -I tests/kernel/test_agent_retain_check.py`: 194 tests OK. Also
  `test_agent_check.py` 112, `test_agent_fail_check.py` 63, `test_publish_check.py` 48 and
  `test_publish_check_main.py` 71, all OK. `publish_check.py` changed only its docstring.
- `bash tests/kernel/test_agent_record.sh`: all passed.
- shellcheck (0.9.0 locally) on the two scripts reports the same SC2015 and SC2218 lines
  as the base, plus more SC2317 infos for the new functions. CI's shellcheck step is
  green.

## Findings, most severe first

### G1. `pin_O_forgotten` compares name sets, not the record (gap; high certainty on the mechanism)

`tests/kernel/agent_retain_check.py:900-914`. The docstring says "the record after it the
record before it less T". The code checks two things: t is in none of
published/abandoned/stuck, and no name left any of them. It does not compare a published
line's fields, and it does not read the lines of a publish under way (`publish T
phase=...`), because `read_dump` skips them.

Through the unit test's model (`agents.py`, `agents.out`), a forget that removes o1 and
also does any one of these passes `pin_O_forgotten`, with exit 0:

- sets o6 from `retire=-` to `retire=ref`;
- changes o6's `members=4` to `members=1`;
- drops a publish under way;
- adds a name.

`pin_O_forget_refused` reads only the kept name's `retire`.

This matters because forget rewrites the record. A save from a stale copy that writes the
publishes under way out of the record is the class of bug that Codex's P2 on #167 found
in `begin` (the comment at `crates/skyzfs-agent/src/program.rs:1795-1800`).

On the kernel, the record after the forget is exactly the record before it less t1's
`published` line (`forgotten-dump.txt` against `stopped-dump.txt`, runs.md). So an exact
comparison holds and is cheap: compare every line except t1's `published` line, the
`publish` lines included. Also add a fixture with a publish under way, and one with a
field changed.

### G2. `pin_O_run_after` finds t1 on standard error only between whitespace, `:` and parentheses (gap; high certainty)

`agent_retain_check.py:1002-1003`. The check is `t1 in re.split(r'[\s:()]+', ln)`. The
agent names a name in other forms too:

- `snap/T`, as in `retire refused other: snap/{name} names another commit...` (retain.rs:732);
- `POOL@T` and `ds@T`;
- in backticks, as in the record's errors.

Through the model, each of these lines on the last run's standard error passes:

- `report snap/o1 not-retired: ...`
- `zfs destroy skzcut@o1 failed`
- `names stopped: o1, o3`
- `report 'o1' ...`
- `stopped o1; ...`

On standard output, a line that the parser does not read as a kind and a name also
passes. Examples are `forgotten o1` and `stopped o1` without a reason. The description
says "no line ... names t1 as a word", and these lines do.

What is still caught:

- a retire of t1 asked again fails `pin_O_refused_other` (one retire line of t1 in the case);
- t1 left in the record fails the last part of `pin_O_run_after`.

So what passes is an agent that only says something about t1 after the forget.

Fix: on standard error and on every standard output line that is not a parsed
`round`/`retired`/`snap/` line, match
`re.search(rf'(?<![A-Za-z0-9_.-]){re.escape(t1)}(?![A-Za-z0-9_.-])', ln)`. Names are
`skz-YYYYMMDDTHHMMSSZ`, so a `/`, `@`, quote, backtick or comma on either side counts as
a boundary. Add tests for `snap/o1`, `pool@o1` and a backticked o1.

### R1. `pin_O_stopped`'s "once" can fail a correct agent after a restart (a false FAILED; mechanism certain, likelihood low)

`agent_retain_check.py:944-948` wants run2 and held each to say `stopped t1` exactly
once. The agent says it once per engine, not once per process:

- `Engine::restart` clears `retention.told` (`crates/skyzfs-agent/src/engine.rs:760`);
- `program.rs:1775-1781` and `1801-1807` restart the engine after a sync or begin error for which `restarts()` holds;
- the next round's retention then says `stopped t1` again (`say_other`, `retain.rs:721-737`).

So one such round in run2 or in held turns a correct agent into a FAILED labelled
`[server]`. Nothing else in O judges whether run2's or held's rounds were ok, so the
FAILED would carry no hint of the cause.

Fix: either make "every round of run2 and of held ok" a premise, or allow one more
`stopped t1` for each failed round before it. It did not happen on the kernel: run2 3/3
ok, held 2/2 ok.

### G3. run2's stopped text is checked by its prefix only (gap; high certainty)

`agent_retain_check.py:944`. The check is `startswith('retire refused other: ')`. Through
the model, a run2 line that reports another found commit passes, and so does one with
nothing after the prefix. The detail says "with the daemon's text".

The daemon's text is fixed: `snap/T names commit <hex>, not the request's; it is left as
it is`, where `T` is literal (`bins/skyzfsd/src/control.rs:114`). The kernel's run2 shows
it with found = t2's commit. So the check can want exactly
`retire refused other: snap/T names commit {pr[t2]}, not the request's; it is left as it is`.

The fixture's run2 text, `snap/o1 names commit c2, not c1`, is not that format; use the
daemon's. `pin_O_refused_other` already checks `found` in the request log, so what passes
here is only an agent that relays the text wrongly.

### G4. Branches of the judge that no unit test pins (gaps in the tests, not in the judge)

Each line below is one plant in a copy of the PR's tree. Every one leaves all 194 unit
tests green (plants.py, plants-py.out). The unmodified judge handles each case correctly;
nothing in the tests would notice if a later change loosened it.

- `judge_forgotten`: t looked for among `published` only (abandoned/stuck not read); a lost name looked for among `published` only.
- `premise_O_moved`: FROM unchecked; node B's read after the move checked only for absence, not for t2's commit.
- `pin_O_stopped`: held's text accepted with any `retire refused other: `; `retired` not looked for; `abandoned` and `unsettled` not looked for.
- `pin_O_kept_while_stopped`: t1's commit unchecked; `pool@t1` unchecked (near-equivalent to the members count).
- `pin_O_forget_held`: exit 1 accepted as well as 8.
- `pin_O_forget_refused`: output unchecked; any non-zero exit accepted.
- `pin_O_ref_untouched`: no row after the case accepted.
- `pin_Z_one_a_round`'s upper bound tightened from the rounds printed to the ok rounds before the TERM. No test has the round at the TERM ask one; that slack exists to allow it.

The other 48 of my 62 Python plants are caught, the TG1 and TG2 ones among them. The
description counts 35 plants of its own, all caught; mine overlap with them but are not the
same set.

### G5. The move-snap test's "and its row as it was" is vacuous (gap in a test; high certainty)

`bins/skyzfs-nodeb/src/main.rs:1838` and `1857-1864`. `put_small` writes no
`skyzfs/snap/t` row: a plant asserting `row.is_some()` fails (plants-rs2.out). So the
assertion compares None with None. A move that also deletes the row (the plant
`RefOp::MetaDelete` added to the transaction) passes all 27 tests.

Fix: write a row (a `MetaPut` of `skyzfs/snap/t`) before the move.

The CLI wrapper `move_snap` (lines 962-980) is not tested either. Exit 0 for `raced`, and
FROM and TO swapped in the printed line, both pass the tests. On the kernel either would
end as the rig's error (`read_moved` or `premise_O_moved`), not as a pass.

## Nits

- `agent-record.sh:160-162`: the header's list of rt's cases ends at A-members and does not name O.
- `agent_retain_check.py:975-976`: `premise_O_kept` returns early, so a run with no kept name hides `pin_O_forgotten`, `pin_O_ref_untouched` and `pin_O_run_after`, which do not depend on it. Judge the forget-kept part only under the premise.
- `FORGOTTEN_BY_A_PERSON` (`agent_retain_check.py:250`) is a copy of `program.rs:1079`. A change of wording shows only on a kernel run. A unit test in the agent crate, or a grep in `test_agent_retain_check.py`, would tie them.
- `ENDING` (`agent_retain_check.py:728`) is not in `test_the_tables` with `REFUSING`.
- `main.rs:263-264`: "node B only reads; the stand-in is the only writer of its volume" is no longer true with `move-snap`. It writes the refs object beside a running skyzfsd, safely by the conditional PUT.
- `agent-record.sh:1639-1640`: a `move-snap` that exits 3 (`snap/t1` absent after the agent printed it as published) is a rig error here, where it would be a finding about the server. Unlikely, and the stderr is kept.

## Point 2: move-snap's CAS and its race test

Correct on the object store's semantics.

- `move_snap_on` reads `snap/T` (value `now`, commit and generation) and the target ref.
- It refuses when they name the same commit.
- It sends one `RefOp::CasRef { expected: Some(now) }` through `ObjectRefStore::transact`.

`transact` reads the refs object, compares `snap/T` with `now` as a whole value, and
writes with `If-Match` on the etag. When the etag moved, it reads again, up to
`RACE_RETRIES`. Two cases follow:

- A write to another ref in between is merged, and the move goes through.
- A change to `snap/T` (commit or generation) gives `Conflict`. That is `Raced`: exit 6, nothing written.

The daemon uses a plain `ObjectRefStore` with no cache (`bins/skyzfsd/src/upload.rs:221`),
so its next retire reads the moved ref. The kernel shows this: one `refused other` with
found = t2's commit.

The race test really races. Its wrapper moves `snap/t` on the first conditional PUT of
the refs key, which is after transact's read and before its write. The test then checks
`Raced`, `snap/t` where the other writer put it, and `snap/u` untouched.

Rust plants (plants-rs.out, plants-rs2.out):

- Caught: guard dropped (`expected: None`); a lost race retried; a lost race said moved; no same-commit refusal; absent target named as `snap/T`; absent target moved to zero; another ref moved; a write of the old commit.
- Missed: re-read before the guard (equivalent); the row deleted too (G5); the wrapper's exit and line (G5).

## Point 3: TG1, the lower bound in `pin_Z_one_a_round`

It is real. Rounds are counted by the rig's stamps (`run2.rounds.tsv` against
`run2.term-at`, `agent_retain_check.py:731-748`). Each ok round before the TERM must have
asked at least one retire:

- the store is frozen before run2 starts and thawed after it ends (`agent-record.sh:1565-1574`);
- nothing is retired while it is down;
- so the head of the queue stays due in every round.

A round whose line came before the TERM ran its retention with `go()` true. A
failure-note change would also stop retention, but no volume fails in Z.

The kernel shows it holds for a correct agent:

| Run | ok rounds before the TERM | retires | round after the TERM |
|---|---|---|---|
| #185's tip | 3 | 3 | — |
| this head | 3 | 3 | round 4, 61 ms, asked none |

On this head, round 3's stamp is 0.1 ms before the TERM.

Can it pass when a retire is skipped? Only by totals. It compares counts, not rounds, so
two retires asked in one round can make up for one skipped in another. The upper bound
(`len(down) > rounds2`) is also by totals and does not catch that either. Attributing
each retire line to a round by time would close it. As a gap it is small: the
negative-control agent of #185 asked 10 over 4 rounds, and both bounds see that.

Plants caught: off by one; no bound; failed rounds counted; every round counted; the
round at the TERM counted; the numbering of `rounds.tsv` unchecked.

## Point 4: the rest

- **`agent-record.sh`, O's sequence (`ret_forget`, 1629-1662).** The order is right: forget while held (exit 8); dump and snapshots after held ended; two refused forgets; the person's `zfs destroy -r`; the forget; the dump; the run after. Each failure has a rig error or a verdict.
- **`kept`.** `kept` is the newest `published ... retire=-`; the plant "kept any" is equivalent on any real run.
- **`rt_nth`, `aforget` and `rounds_then_term`.** All are tested in `test_agent_record.sh`. Shell plants (plants-sh.out): 22, of which 19 are caught. The three missed:
  - "kept any", equivalent as above;
  - `aforget` without its `timeout 60`: untested, and a forget that hangs would hold the job until its timeout;
  - `term-at` written before the SIGTERM with a pause: untested, but that only makes TG1's bound more lenient.
- **The EXIT trap.** `test_agent_record.sh` keeps its guard `trap '[ "$BASHPID" != '"$$"' ] || rm -rf "$T"' EXIT`. The PR adds no trap.
- **`EXPECTED` tables.** None changed. The rt summary's counts (131 ok, CAUGHT 3 for the three controls) are what the course gives.
- **TG2.** The premise rejects an answer outside `ENDING`, `retired` and `gone`. `refused no-answer` ends a round. Plants are caught.
- **TG3.** The guards are in place: `released.isdigit()` in `judge_s`, and `rc` read first in `judge_young`. Each has its test.
- **`publish_check.py`.** Docstring only.

## CI

All 63 pull-request checks are green; ci.md has the tables. Highlights:

| Job | Result |
|---|---|
| agent rt | ok 131, CAUGHT 3 |
| agent k | ok 1082 |
| daemon rig, three daemon jobs | 53 PASS, 1 NA, 1 WAITING (the known pin) |
| daemon rig, two stand-in jobs | 30 PASS, 25 WAITING |
| replay rig | 110/110 and 487/487 flush boundaries |

The 5 cancelled checks are the push runs that the pull request's runs replaced. There are
no reviews or comments yet, Codex's included.

## What I did not check

- I did not run the rig on a kernel myself.
- I did not read the agent rig's parts a1, a2, d, f, fz and r line by line. They are
  green, and they do not run O.
