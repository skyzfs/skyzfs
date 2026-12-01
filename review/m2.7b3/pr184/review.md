# Review of #184 (M2.7b-3, `skyzfs-agent forget --name T --dir DIR`)

Head at the start and the end: 748d57a (one commit on 5adeee1). The
base `zfs-topology` has moved to 6a32bbc since: one commit, lines of
`docs/skyzfs-impl-notes.md` only (the follow-ups of M2.7b-2 and the
review record). It touches no file of this PR.

Line numbers are at 748d57a. The view below was formed from the diff,
`engine/retain.rs`, `record.rs`, `program.rs`, `fs.rs`, the engine's
`fresh_name`, `sweep` and `loaded`, and the daemon's `retire`, before
the description was read. There were no comments on the PR when it was
read.

## Verdict

GATES_AND_CI_VERDICT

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
- **N5.** The description names the base as 5adeee1. It is 6a32bbc now
  (docs only, no conflict).

## Test gaps

PLANT_SUMMARY

## Gates

GATES_TABLE

## CI at 748d57a

CI_TABLE
