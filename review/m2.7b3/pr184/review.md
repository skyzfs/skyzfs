# Review of #184 (M2.7b-3, `skyzfs-agent forget --name T --dir DIR`)

Head at the start and the end: 748d57a (one commit on 5adeee1). The
base `zfs-topology` has moved since, by two commits that change lines
of `docs/skyzfs-impl-notes.md` only: 6a32bbc (the follow-ups of
M2.7b-2 and the review record) and eeb3562 (the retire loop with the
store down). Neither touches a file of this PR, and the head merges
with eeb3562 without a conflict.

Line numbers are at 748d57a. The view below was formed from the diff,
`engine/retain.rs`, `record.rs`, `program.rs`, `fs.rs`, the engine's
`fresh_name`, `sweep` and `loaded`, and the daemon's `retire`, before
the description was read. The PR had no comments, review threads or
reviews (Codex's included) when it was read, and none at the end.

## Verdict

It can merge; nothing blocks. The gates are clean at 748d57a, CI is
green there, and the agent rig shows 0 FAIL and exit 0 in each of its
eight parts. The answers to the four questions are below; they agree
with the author's.

Findings, none of which blocks:
- Two low findings on the product. L1 is a question for the lead:
  in the "drop" case, the agent's own local snapshot is left
  untracked. L2: the line printed does not name the dropped commit.
- One test defect, T1: the PR's new tests can fail at random (seen
  once in about 60 runs). It is cheap to fix, and I would fix it
  before the merge so that it does not turn CI red later on
  unrelated pull requests.
- Five test gaps and five nits.

## The four questions

### (1) Only `Retire::Other` is forgotten, and nothing the agent still needs

`Record::forget` (record.rs:617-634) looks in `published` first and
removes only `Some(Retire::Other)`. `Ref` and `Members` are refused as
"being retired", `None` as "kept". Then it looks under way (every phase,
`Abandoning` and a person's `Stopped` or `GiveUp` included), given up,
and stuck, and refuses each with words of its own. Anything else is
"not in the record". `check()` keeps a published name out of the lists
under way and stuck, so the order of the looks cannot hide a place.
The record test `only_a_name_stopped_other_is_forgotten` covers every
list and phase of the fixture `full()`.

What a later `run` does with the name gone, read in the code and shown
by the scratch test `review184_after_forget_the_next_run_leaves_the_name_alone`
(four rounds of begin, settle and retain after the forget):

- **It publishes nothing under `t` again while `pool@t` is there.**
  `fresh_name` (engine.rs:2050-2066) skips a name the pool has a
  `pool@t` of, whether or not the record names it.
- **It destroys nothing of `t`.** Retention destroys only members of
  names in the record's lists, by GUID. The sweep releases holds of the
  tag on names not under way, and a published name holds none: the
  hold is released before a publish leaves the list under way.
- **It leaves `snap/t` as it is.** No `retire` is asked for a name not
  in the record.
- **A manifest is not left behind.** `loaded` removes every manifest of
  a name not under way, so a published name has none.
- **What is lost is the commit H** that this agent published under `t`
  (finding L2), and, in the "drop" case, any trace of the local
  snapshot (finding L1).

`other` is the agent's state alone. The daemon's `retire` answered
`refused other` deletes nothing and records nothing for it
(`bins/skyzfsd/src/control.rs:127-135`). Its publish outcome for `t`
is cleared only on `retired` or `gone`
(`crates/skyzfs-upload/src/publish.rs:747`), so a daemon may still hold
`t`'s `done` outcome in memory. Nothing asks after it once the name is
forgotten, and it ends with the daemon. `forget` leaves the daemon in
no state it did not have.

### (2) A name not in the record exits 1, one forgotten already included

That matches the program's convention: `recover` of a name not under
way exits 1 too (`exit::ERROR`'s docs, program.rs:465). A script that
forgets twice reads exit 1 the second time and tells it apart from an
I/O error only by standard error ("not in the record"), or by
`skyzfs-agent record`. No rig runs `forget`, and no rig reads the usage
text (searched `tests/`). I agree with the author's reading; a code of
its own for "not in the record" is the lead's call if wanted.

### (3) The lock, and a crash between the steps

- **The same lock as `run`.** `forget` takes `Store::open(dir)`
  (program.rs:1092), which takes `Fs::lock(dir/lock)`, `File::try_lock`
  on Linux (an exclusive `flock`, not blocking). `run`, `publish`,
  `settle` and `recover` take the same through `agent()` in
  `bins/skyzfs-agent/src/main.rs`, and the engine holds that store for
  its whole life. An `flock` is held per open file, so two stores in
  one process exclude each other too, which the program test relies on.
- **Held through the whole read, change and save.** The store lives
  until `forget` returns: the load, the change and the save are all
  under it.
- **A crash leaves a valid record.** `Store::save` encodes and checks
  the record, reads the file there again to refuse a corrupt one,
  writes the marker if it is missing, then writes the record beside
  it, syncs it, renames it over and syncs the directory
  (record.rs:954-964, 1125-1131). A crash leaves the old record or the
  new one; a stray `.record.tmp` is written over at the next save. This
  is the writer `run` uses (`Keep::save` is `Store::save`), and its
  crash matrix is tested in `record/crash.rs`.

### (4) Exit codes, the save path, the text, the name

- Exit codes: 0 forgotten, 1 refused or no record or not a directory
  or an I/O error, 6 corrupt (from the load; `SaveError::Corrupt` also
  maps to 6, though under the lock it cannot follow a good load), 8
  held. These match the usage line and the module docs.
- The format is untouched: `Record` gains no field, `NotForgotten` is
  not serialized, and a refusal saves nothing (the scratch test
  `review184_a_refusal_writes_nothing_to_a_version_2_record` shows a
  record of version 2 left as version 2 wrote it). No `unwrap` outside
  tests.
- The name: `--name` with an empty value is a usage error (exit 2).
  Any other string is taken, and only an exact match in the record's
  lists is removed. A name in the record has passed `file_name` (the
  protocol's names, no leading dot), and the name is never used as a
  path. A path-like name or a GUID is "not in the record".
- Wider scope than the record: `forget` makes the file `lock` in any
  directory it is pointed at, and writes a missing marker (N1).

## Findings

None blocks. Most severe first.

### L1. In the "drop" case the agent's own local snapshot is left untracked (low; certain about the behaviour; a question for the lead)

**Where.** `engine/retain.rs:131-139` (module docs), the line's words
`FORGOTTEN_BY_A_PERSON` (program.rs:1072-1073), and the description's
two choices.

**Scenario.** A name `t` is stopped `other`. The person chooses to drop
the other `snap/t` and deletes it in object storage, as the docs say,
then runs `forget`. The agent's `pool@t` and its members' `@t`, past
`--keep`, stay on the pool for good. No round retires them, nothing is
said, and the record entry that held their GUIDs is gone. The docs say
to destroy the local snapshots by hand only in the "keep" case. The
line printed says the person "settled snap/t and the local snapshot",
which the docs did not ask them to do.

`skyzfs-agent record` prints `members=N` for a published name, not the
GUIDs, so a person cannot destroy by GUID from what the agent shows.

**Options.**
- (a) Docs only: in both cases destroy the local `@t` where it is not
  wanted, then forget.
- (b) A second way out for a name stopped `other`: put it back at
  `Retire::Ref` (like `recover --retry`). The next round's retire then
  reads `gone` and destroys the members by GUID, as retention does for
  any name. That is beyond the ruling, so it is for the lead.

### L2. The line does not name the commit it drops (low; certain)

**Where.** program.rs:1122. `Record::forget` returns the `Published`
it removed, and `program::forget` discards it (only the tests read
it).

**Scenario.** After `forget`, the commit H that this agent published
under `t` is in no record of the agent. It is only in the daemon's
request log line `t refused other commit=H found=H2`, if that log is
kept. The `stopped` line printed by `run` carries the daemon's text,
which names H2 and not H. A person who later wants to know which
commit the agent had made has nothing to read in the agent's own
output.

**Fix.** Add `commit=<H>` to the line, or print it on standard error.

### T1. The new forget tests can fail at random (a test defect; low, but worth fixing before the merge; certain about the mechanism, seen once)

**Where.** Three places in `crates/skyzfs-agent/src/program/tests.rs`,
`mod forget`, where a store is dropped and then opened again right
away:
- `saved()` (4179-4186), followed by `forget`, which opens the store
  again;
- `forget` followed by `Store::open(&dir)` at 4209;
- `drop(held)` followed by `forget` at 4255-4256.

These are the first such reopenings in the program tests; at 5adeee1
that file had no `Store::open`.

**Mechanism.** The lock is a `flock` on an open file. The same test
binary runs, on other threads, the tests of `host.rs`, which spawn
`sh` and `zfs` stand-ins (`Command::spawn`, host.rs:209-220). A child
forked at that moment holds a copy of every open descriptor until it
execs, the lock's included: `O_CLOEXEC` closes it only at the exec.
So for a few microseconds after a store is dropped, the lock can still
be held, and the next `Store::open` reads `Held`. The test then fails
on "opened: Held" (at 4209), or `forget` exits 8 where 0 was expected.

**Seen.** Once in about 60 runs of the crate's tests: the first run
of plant R2 failed at 4209 with `opened: Held`, and R2 alone survived
three runs after that. 30 baseline runs with nothing planted all
passed (`flake-30-runs.txt`). The scratch test
`review184_a_lock_held_by_a_child_between_spawn_and_exec` (3 threads
spawning `sh -c true` while 3000 stores are opened and dropped)
counted 15 of 3000 opens held.

**No effect on the program.** `run` holds its store for its whole
life, `forget` is a process of its own, and a child of `run` drops
its copy when it execs.

**Fix.** In the tests only, either of:
- read with `record::peek` (record.rs:1081), which takes no lock;
- retry an open that is meant to succeed a bounded number of times
  while it reads `Held`.

Not by weakening what the held test asserts.

### Nits

- **N1. More than the record is written.** `Store::open` makes the
  file `lock` in a directory with no record, which is then refused
  "no record" (the test says "nothing is made there" but checks only
  `record`). A record whose marker a person removed gets the marker back
  from the save, as with `recover`. Scratch tests
  `review184_forget_on_a_directory_with_no_record_leaves_a_lock_file`
  and `review184_forget_writes_a_missing_marker` show both (they pass at
  the head). A `peek` before the open would avoid the first; the docs
  could say the second.
- **N2. Docs not updated for the new line.** The output table
  (program.rs:368-369) still says `forgotten <t> (<why>)` is "let go
  by `run`'s retention". `exit::ERROR`'s docs (program.rs:462-465)
  list `recover`'s refusal and not `forget`'s.
- **N3. The refusals' words.**
  - `Stuck` (record.rs:862) says "tries it again each round": at most
    `STUCK_STEPS` (8) a round, in turn.
  - `GivenUp` (record.rs:859) says "after --abandoned-keep-s": the early
    leave can let it go sooner (the same nit as `NoGuids` on #179).
  - `UnderWay` (record.rs:856) points to `recover`, which is for a
    publish stopped for a person; one that is not stopped settles by
    itself.
  - `Kept` covers a name past `--keep` that is not yet marked because
    `RETIRING_MAX` names are being retired.
- **N4.** A refusal echoes the name as given on standard error, so a
  name with a newline makes two lines. It is the person's own input.
- **N5.** The description names the base as 5adeee1. The base is now
  eeb3562 (two commits since, docs only, no conflict).

## Test gaps

Plants are one textual mutant at a time (`plant.py`, `plants.json`
from `mk.py`, `runplants.sh`), run in a clean worktree of 748d57a with
`cargo test -p skyzfs-agent -p skyzfs-agent-cli`, the files restored
after each. The baseline passed 378 tests. Results are in
`plants.out`.

- **The author's 14 (A1-A14):** all killed, each by the test the
  description names.
- **My 12 (R1-R12):** R8, R10, R11 and R12 are killed by the PR's
  tests. R2's first run failed at random (T1, not the plant), and it
  survived three runs after that.

| plant | what | PR's tests | with the scratch tests |
|---|---|---|---|
| R1 | every name stopped `other` dropped, not only the one named | survived | killed |
| R2 | the record saved on a refusal too | survived | killed (version 2 record) |
| R3 | the line printed before the save | survived | survived |
| R4 | the binary passes stderr as stdout and stdout as stderr | survived | killed |
| R5 | the binary's `forget` runs `record` instead | survived | killed |
| R6 | the usage loses the line `forget` | survived | survived |
| R7 | the usage loses the exit codes of `forget` | survived | survived |
| R9 | `SaveError::Corrupt` mapped to 1 | survived | survived (equivalent under the lock) |

The gaps, from these:

- **G1. Every fixture has one name stopped `other`** (R1). Removing
  all of them passes. A record with two such names, forgetting one,
  kills it (`review184_one_name_stopped_other_leaves_and_no_other`).
- **G2. That a refusal saves nothing is shown only by bytes of a
  version 3 record** (R2). The save writes the same bytes back, so a
  save on refusal passes. A record of version 2 shows it: the save
  would write version 3
  (`review184_a_refusal_writes_nothing_to_a_version_2_record`).
- **G3. The binary's `forget` arm is not tested** (R4, R5).
  `bins/skyzfs-agent/tests/program.rs` has no forget test. The
  scratch test `review184_forget_through_the_binary` checks:
  - exit 8 while held;
  - exit 0, with the line on standard output and nothing on standard
    error;
  - exit 1 with "not in the record" the second time.
- **G4. No test of what `run` does after a forget.** The scratch
  retain tests show the next rounds leave `t` alone:
  - no outcome for `t` (neither a stop nor a retire);
  - `t`'s snapshots and `snap/t` are kept;
  - other names still retire.

  They also show that a forget frees one of the `RETIRING_MAX` marks
  (`review184_after_forget_the_next_run_leaves_the_name_alone`,
  `review184_a_forget_frees_one_mark`).
- **G5. Untested, and minor:**
  - a save that fails, so the line is not printed (R3);
  - the usage's forget lines (R6, R7), as for the other commands.

All the scratch tests pass at the head (`scratch.out`). They are
review material, appended by `apply-scratch.sh` to a worktree, and are
not proposed as written.

## Gates

At 748d57a, after `rustup update stable` (rustc 1.100.1), with the
three apt packages.

| gate | result |
|---|---|
| `cargo fmt --check` | clean |
| clippy `-D warnings`, workspace, all targets | clean |
| the same, `-p skyzfsd --features test-hooks` | clean |
| the same, `-p skyzfs-local --features test-hooks` | clean |
| the same, `-p skyzfs-agent-cli --features test-hooks` | clean |
| the same, `-p skyzfs-ublk-sys --features control-test-program` | clean |
| `cargo test --workspace` | 2161 passed, 0 failed, 16 ignored (as the description says) |
| `cargo test -p skyzfs-agent-cli --features test-hooks` | 7 passed |
| `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps` | clean |
| `cargo test -p skyzfs-agent -p skyzfs-agent-cli`, 30 times | 30 of 30 passed (`flake-30-runs.txt`) |

The tests with `skyzfsd`'s or `skyzfs-local`'s hooks, or with
`control-test-program`, were not run. The PR touches none of those
crates, and clippy with each is clean.

## CI at 748d57a

Every check run at 748d57a is completed, and none failed:
- `ci`: test, lint, unit-arm64, s3-backends and chart-lint passed.
- `coverage` and `e2e` (e2e-tier-a) passed.
- The k3s smoke tests (UDS and install) passed.
- `skyzfs-ci`: gate passed. Its lint, test and unit-arm64 were
  skipped, as expected with a pull request open.

The agent rig (`skyzfs-agent-rig.yml`, run 46751273405) passed, and
"the check's logic (no kernel)" passed. Its table, read from each
job's log, on ubuntu-26.04:

| part | ok | FAIL | INFO | CAUGHT | worst exit |
|---|---|---|---|---|---|
| a1 | 150 | 0 | 39 | 1 | 0 |
| a2 | 149 | 0 | 39 | 1 | 0 |
| d | 96 | 0 | 15 | 1 | 0 |
| f | 21 | 0 | 7 | 0 | 0 |
| fz | 21 | 0 | 7 | 0 | 0 |
| k | 1066 | 0 | 112 | 1 | 0 |
| r | 99 | 0 | 10 | 1 | 0 |
| rt | 103 | 0 | 2 | 2 | 0 |

No rig drives `forget`: its rows say nothing about the command, only
that the rest of the agent is unchanged on a kernel. The daemon,
replay, control and kernel probe rigs did not run, since the diff
touches none of their paths. That is right for this diff.
