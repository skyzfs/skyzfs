# Review of skyzfs/skyzfs#182 (M2.7b-2 follow-up), head a034d39

| | |
|---|---|
| pull request | skyzfs/skyzfs#182, `skyzfs-coding` into `zfs-topology` |
| head at the start and at the end | `a034d39fb5bfc623220de973bcde610767b315c1` (unchanged) |
| base | `2ac268d`; `zfs-topology` is now at `4223317` (#181, the agent rig's retention course, `tests/kernel/` and the workflow only). `git merge-tree` of the head with it is clean |
| commits | `4ac16e7` usage `--keep` N+1; `2513490` N2, T1, nits; `859ffe0` N1; `a034d39` G1, G3, G6, G12 |
| what I read first | the diff `2ac268d...a034d39` and the code around it, against my next look at #179 (`../next_look/next_look.md`); then the description and the comments |
| paths and lines | under `crates/skyzfs-agent/src/`, at a034d39 |

## Verdict

**Ready to merge in my reading: no finding blocks.** CI is green at
a034d39 (tables below, read from the rig's results and not the
colour). Codex reviewed a034d39 and found nothing. The gates are clean
plain and with each feature set. Every claim of the description that I
checked holds: N1 is fixed as the author describes the lead's option
(a), N2 reads only ZFS's two "it is not there" answers as destroyed,
the new tests kill the plants they name, and the usage's N+1 is what
the code does.

What I would still take, none blocking:

- **TG1**: the members' destroys of a name whose ref is already
  retired are not pinned to go on after a retire refused `stopped` or
  not answered (my plant N1-f and the next look's T2 survive). A
  scratch test kills both (`scratch-retain-tests.rs`); it can be taken
  as it is.
- Two nits (below).

And two points of information for the lead (I1, I2).

## Findings, most severe first

No defect found.

### I1. "could not find any snapshots to destroy" is not proof that the `@t` is gone (information; not new)

`zfs/cli.rs:1549`. N2 reads the line as destroyed, as `destroy_r`
does (line 1086). In OpenZFS 2.4.1 the line comes when the list of
snapshots to destroy is empty, and a snapshot is left out of it when
`make_dataset_handle(DATASET@T)` returns NULL
(`lib/libzfs/libzfs_iter.c:472-476`), which it does for any error of
the `OBJSET_STATS` ioctl, not only `ENOENT`
(`lib/libzfs/libzfs_dataset.c:331-343, 492-495`). So where that stat
fails with `EIO` while the dataset's own open succeeded (a pool with
`failmode=continue` whose reads fail), the member reads as destroyed:
the name is told `retired` and leaves the record, and its `@t` stays
with no line about it.

- **Likelihood: low.** With the default `failmode=wait` the ioctl
  blocks and the host kills it at `Limits::change` (`NotRun`, the name
  stays); the dataset's own open must succeed first; and retention asks
  the failure note before each call to ZFS (M2).
- **Not new:** `destroy_r` has read the line so since M2.6, and its
  doc records it. N2 brings `destroy_one` to the same reading, as my
  next look asked.
- **Certainty:** high on the code path (OpenZFS source), low that it
  happens. No change asked; noted for the record the lead keeps.

### I2. The author's open question: a retire refused `store` again and again (information, for the lead)

The description asks whether retires refused `store` could starve the
early leave as `stopped` did. My reading: only in a partial outage.
A `look` is answered from object storage directly
(`bins/skyzfsd/src/control/handler.rs:193, 213-226`), so where object
storage does not answer at all, the looks of the early leave fail too
(`refused store`, a step each, the name stays) and the early leave
cannot go on whatever the retires do. The starvation needs object
storage that refuses writes (the retire's transaction, the uploads, so
the publishes are given up) and answers reads (the looks): credentials
that lost write access, say. Then up to eight retires refused `store`
take the round's steps as before N1's fix. Low, and the lead ruled
`stopped` only; extending the flag to `store` would be a one-line
change and a test like `a_retire_refused_stopped_ends_the_round_s_retires`.

### Note for the lead: the rig's retention course

#181 merged after this pull request was pushed, so its agent rig ran
without the course `rt` (the run built the pull request merged with
`2ac268d`). Every part that ran lists `retiring`, `retire`, `retired`,
`destroy-member` and `retain` among its points not reached, as at
#179. A dispatch of the agent rig on `zfs-topology` after the merge
would drive N1's and N2's code through the kernel for the first time.

## Test gaps

- **TG1. The members' destroys after a retire refused `stopped` or
  not answered** (`engine/retain.rs:316`). The flag skips only
  `Retire::Ref`; a name at `Retire::Members` asks nothing of the daemon
  and its destroy goes on. No test has such a name behind a refused
  retire in the same round:
  - N1-f (`stopped` also skips the members' destroys) survives;
  - T2 of the next look (`silent` or `stopped` skips them) survives.

  Effect of either plant: while the uploader is stopped, or the daemon
  is silent, the snapshots of names whose ref is already retired stay
  longer; the room is reserved for them (`RETIRING_MAX` within
  `PUBLISHED_MAX`), so the publishes are not touched. The scratch test
  `review182_a_stopped_or_silent_retire_leaves_the_members_destroys_on`
  (`scratch-retain-tests.rs`, appended after the head's
  `RetireRefused`) passes at the head and kills both
  (`scratch-plants.out`). Not blocking.
- **G12b: a new note does not reset `since_cap`** (`program.rs:1533`)
  survives. `another_note_starts_the_cap_and_the_quick_retries_again`
  ends about two minutes after the new note, long before that note
  could meet the cap again, so the phase of its held rounds is not
  seen: with the plant, the first reopen after a second cap comes
  `10 - (since_cap mod 10)` rounds after it instead of 10. Low; the
  description claims the other two halves (`reopens`, `quick`), which
  are caught (G12a, G12c).
- **G1b: a reopen whose pool reads not imported after it (verdict
  `failed`) counted toward the cap** (`program.rs:1558`) survives. It
  is beyond what G1 named (every `retry` counted, now caught); the cap
  would then hold back reopens of a pool that left between rounds.
  Low.
- **T3 and T4 of the next look still survive** (the stuck names' turn
  after a `NotRun`; a give-up past its keep among the oldest over
  room). Their code is not touched by this pull request; neither
  blocks. T2 is TG1 above.

## Nits

- `engine/retain.rs:113` is 93 columns in a paragraph wrapped at about
  72: the sentence added by `859ffe0` ("A `retire` refused `stopped`
  ends the round's retires the same way, but not its looks (N1).") was
  not rewrapped.
- My next look's first nit is not done: #179's description (merged)
  still has the placeholder "**PLANTFIX** (`LASTSHA`)". Cosmetic.

## The questions, answered

### (1) N1's fix

`859ffe0` adds `Retention::stopped`, set where a `retire` is refused
`stopped` (`engine/retain.rs:387-392`), cleared at the start of each
round with `silent` and `halted` (line 283), and read only where a
marked name at `Retire::Ref` is skipped (line 316). That is option (a)
as the description gives it: the first retire refused `stopped` ends
the round's further retires; looks and members' destroys go on; the
flag clears at the next round.

- **Starvation:** none I can build. The refused retire costs one step;
  the skipped ones cost none; the names at `Retire::Members` take a
  step each as before (bounded: they leave, move to the names stuck, or
  stay only on `NotRun`); the early leave gets the rest. The program
  test shows every round of five hours stopped begins, with eleven
  names marked.
- **A failure hidden:** no. `Publishing::stop` is for good in the
  daemon's process (`crates/skyzfs-upload/src/publish.rs:595-607`; the
  retire path refuses `stopped` on it, `uploader.rs:510-512`), so every
  retire skipped would be refused the same way. The first name's
  `not-retired ... retire refused stopped` line is still told (once in
  a process, as before); the names skipped get no line of their own,
  which is no loss with the uploader stopped. No rig reads per-name
  `not-retired` lines.
- **Never reset:** it is reset in `retain_while`, the only caller of
  `retain_steps`. N1-b (no reset) is caught.
- **Another code:** only `Code::Stopped` sets it; `store`, `asked`,
  `ended` and other refusals do not (N1-c caught; the unit test checks
  `store` and `asked`). A daemon restarted in mid-round would only see
  its retires asked a round later.
- **Docs:** the module docs (lines 98-102, 112-113) and the field's doc
  say what the code does. "So they cost the round one step" is exact
  where no name is at `Retire::Members`.

### (2) The tests for G1, G3, G6, G12

Each pins what the plant broke, and each plant is caught by the test
the description names (`plants.out`):

- **G1** (`a_step_that_failed_before_its_reopen_counts_for_no_cap`,
  `program/tests.rs:3474`): ten rounds whose step fails at its first
  look (`step=failed reopen=-`, verdict `retry`) count for nothing; the
  eleventh reopens, and the cap is never said. With G1 the tenth
  failed round meets the cap and the eleventh is `held`. The comment's
  timeline (0, 5, 10, 15 s, then 60 to 360 s, the eleventh at 420 s)
  is right: a failed step takes no time, `QUICK_RETRY` is 5 s.
- **G3** (`reopens_that_leave_the_pool_online_are_capped`, line 2896):
  30 rounds now, held rounds 11 to 19 and 21 to 29, reopens at rounds
  20 and 30, 12 reopens. G3 (`== REOPEN_CAP`) and my G3b
  (`>= REOPEN_CAP`) are both caught. The comment's timeline adds up.
- **G6** (`another_verdict_renews_the_quick_retries`, line 3511): the
  pool exported from 100 to 150 s, so the round at 120 s is `failed`;
  the round at 180 s has quick retries at 195, 210 and 225 s; 10 rounds
  and 9 reopens, as its comment says.
- **G12** (`another_note_starts_the_cap_and_the_quick_retries_again`,
  line 3559): past the cap, a note of another identity at 400 s is
  reopened at once and has a quick retry. G12, G12a (`reopens` kept)
  and G12c (`quick` kept) are caught; G12b (`since_cap` kept) survives
  (test gap above).

### (3) N2 and T1

`destroy_one` (`zfs/cli.rs:1523-1557`) reads as destroyed exit 0,
"could not find any snapshots to destroy" (the `@t` gone: OpenZFS's
`zfs_do_destroy`, `@` branch, empty list), and `dataset does not exist`
through `failure` (`NoSnapshot`: the dataset or its pool gone, as
`destroy_r` reads it). Anything else ZFS answers is an error naming the
command; a command the host did not run to its end is `NotRun`; the
guard runs before any command. Right where ZFS says the snapshot is not
there, with the residual of I1.

`the_destroy_of_one_member_is_zfs_destroy_without_r`
(`zfs/cli/tests.rs:1377`) kills the three plants I named and six more,
each alone (`plants.out`):

| plant | what it plants | result |
|---|---|---|
| C1-other | a destroy not run rewrapped as `Other` (B-cli-one-other) | caught |
| C2-gone | `dataset does not exist` taken as an error (B-cli-one-gone) | caught |
| C3-guard | the guard's `||` made `&&` (B-cli-one-guard) | caught |
| C4-notfound | "could not find any snapshots" read as an error (N2 undone) | caught |
| C5-anyok | any failure read as destroyed | caught |
| C6-nounder | no check that the dataset is under the pool | caught |
| C7-noat | no check of an `@` in the dataset | caught |
| C8-novalid | no check that `t` is a snapshot's name | caught |
| C9-notfound-any | any exit 1 read as destroyed | caught |

### (4) The usage's `--keep N` and N+1

True against the code. A round begins, retains, then settles
(`program.rs:1659-1701`); `mark_retiring` marks the oldest past
`keep` among the names not marked (`engine/retain.rs:335-357`), and a
name enters `published` when its publish lands at the settle. So the
round's own publish counts from the next round, and after the settle
there are N+1. A scratch run (`scratch-program-tests.rs`, results in
`scratch-tests.out`) shows `(published, marked)` after each round:
with `--keep 1`, `(1,0) (2,0) (2,0) ...`; with `--keep 3`,
`(1,0) (2,0) (3,0) (4,0) (4,0) ...`. The bounds the usage names
(1 to 1000, 60 by default) are `KEEP_MAX` and `KEEP_DEFAULT`, and the
new assertion in `run_is_parsed_with_its_options` ties them (K1, the
text made "N", is caught). One reading: N+1 is the steady state of one
publish landing a settle; a settle that lands k publishes under way at
once leaves N+k until the next round retires them. The text is right
as written; no change asked.

### (5) My nits of the next look

| nit | state |
|---|---|
| #179's description placeholder "PLANTFIX (LASTSHA)" | not done (merged pull request; cosmetic) |
| `engine/retain.rs` citing ?1 to ?4 without saying what they are | done, lines 6-11 |
| `program.rs:286`, a doc line of 123 columns | done, rewrapped (278-291, at most 74) |
| `program.rs:280-284` not listing retention's asks | done, "and in retention before each ask of the daemon and each read or destroy of a name's members" (accurate: also before each step, which those cover) |
| `Report::NoGuids` saying only "after --abandoned-keep-s" | done, "or sooner when the names given up alone fill the room" (`program.rs:985`): true, a `Left::Unknown` among the oldest over room leaves as `Due::Forget`) |
| `engine/retain.rs:95-96` true only without marked names (N1) | done with N1 (lines 98-102) |

New: the 93-column line at `engine/retain.rs:113` (nits above).

### T2 to T4 of the next look

Not taken; the description offers to add them. None blocks: T3 and
T4 are in code this pull request does not touch, and their effects are
a late destroy (T3) or a local snapshot kept for a person where it
could have gone (T4). T2 is now next to N1's line, and with N1-f it is
the one I would take (TG1); its scratch test is ready.

## Plants

`mk.py` writes `plants.json`; `runplants.sh` plants each alone in a
clean worktree of the head with `../plant.py` and `cargo test -p
skyzfs-agent --lib`, restoring after each; results in `plants.out`.
Baseline 362 passed. 32 plants: 26 caught, 6 survive (N1-f, T2, T3,
T4, G1b, G12b). Then N1-f and T2 again
with the scratch test appended: both caught (`scratch-plants.out`). The
tree was clean after each run.

| group | plants | caught | survive |
|---|---|---|---|
| `destroy_one` (N2, T1) | C1 to C9 | 9 | none |
| N1 | N1-a to N1-j | 9 (N1-a and N1-e by both new tests, N1-b and N1-c by the unit test, N1-d, g, h, i by the program test, N1-j by the earlier `silent` tests) | N1-f |
| the next look's T2 to T4 | 3 | none | T2, T3, T4 |
| reopen cap and quick retries | G1, G1b, G3, G3b, G6, G12, G12a, G12b, G12c | 7 | G1b, G12b |
| usage | K1 | 1 | none |

The description's own plant counts (6 of 6 for `destroy_one`, 5 of 5
for N1, 6 of 6 for the counts in `run`) are consistent with mine: each
of its named plants has a counterpart here that is caught.

## Gates

At a034d39, rustc 1.100.0 (current stable after `rustup update
stable`), the three system packages installed, `gates.sh`, results in
`gates.out`:

| features | clippy `-D warnings` | `cargo test --workspace` | `cargo doc`, `-D warnings` |
|---|---|---|---|
| none | clean | 2152 passed, 0 failed, 16 ignored | clean |
| `skyzfsd/test-hooks,skyzfs-local/test-hooks` | clean | 2211 passed, 0 failed, 16 ignored | clean |
| `skyzfs-agent-cli/test-hooks` | clean | 2152 passed, 0 failed, 16 ignored | clean |
| `skyzfs-ublk-sys/control-test-program` | clean | 2176 passed, 0 failed, 18 ignored | clean |

`cargo fmt --all -- --check` is clean. The agent's two crates passed
five more times, 369 of 369 each. The figures are the description's.

## CI at a034d39

`gh api repos/skyzfs/skyzfs/commits/a034d39/check-runs` (26 runs) and
the agent rig's artifacts:

| workflow | result |
|---|---|
| `ci` (lint, test, unit-arm64, s3-backends, chart-lint), `coverage`, `e2e`, `k3s-smoke`, `skyzfs-ci` (gate, lint, test, unit-arm64) | success |
| agent rig, parts a1, a2, d, k, r (26.04) | every check `ok` or `INFO`; the three controls (`ctl_early`, `ctl_files`, `ctl_manifest`) caught, as they must be |
| agent rig, parts f, fz | 21 `ok`, 7 `INFO` each |

The pull request touches only `crates/skyzfs-agent/`, so no other
kernel rig ran. Retention's points are not reached by any part (note
above).
