## Fourth look at #210 (M3.2: `skyzfsd clone`, pins) at 7143c1d

Head 7143c1d (`skyzfs-coding-m3.2`). Base `zfs-topology` at ea25fd3, after #212 and the testing session's #213 to #216. The third look was at 54fbdee. Since then:

- 88c5846 answers N5, N6, N7 and S9 to S13.
- 2cd2d53 merges `zfs-topology`, with #212.
- 7143c1d takes S-1 and S-2 of #212's review: `Stopped` carries its reason, and `NoDescent` carries the pending record and head's row.

I formed my view from the diff, ran probes and plants, and only then read coding's answer.

### Verdict

**It can merge. Nothing I found blocks it.**

- **Closed.** N5, N6 and N7, each checked with plants that the tests now catch, and N6 also with probes of the race. S9 to S13 are done: S13's three plants that mattered are caught now.
- **S-1 and S-2 are right.**
  - The status keeps its version, which I think is correct (point 2).
  - "Another instance's swap" is said only where it should be (point 3).
- **The merge 2cd2d53** is the union of the two sides, and nothing else.
- **Gates** pass at the head. **CI**: all 14 runs at the head have ended, and every job's table is clean. The cut rig's job `ubuntu-26.04-upload`, which failed at 54fbdee on an apt outage, is green.

Two new defects, both low, and three suggestions. None blocks:

- **N8.** The race of two clones into one directory has a residue. One clone's record can land over a finished clone's record. The refusals then say "Nothing was done", and they tell the operator to remove the finished clone's directory.
- **N9.** What is left of N5: the write unit is checked after the record is written.
- **S14 to S16.** Two branches that no test pins, and one comment.

**For the lead:** the testing session's clone course reads the old ten-line record. It needs `local-volume` before it is dispatched against this head (below).

### Findings, most severe first

#### N8 (defect, low): a clone's record can still land over another clone's

`bins/skyzfsd/src/commands.rs:626` writes the record with `clone::record::write` (`clone/record.rs:243-256`). That write renames over any `clone` already in DIR. `left_here` (`:744`) looked earlier, but a second clone into the same DIR can pass its own look before the first clone's record lands.

**Probes** (scratch tests, not pushed). Two clones into one DIR: A (`pg-clone`, id `01…`) and B (`pg-other`, id `02…`). Each column "again" is that clone's command run once more, as its refusal says to.

| interleaving | A | B | A again | B again | DIR after |
|---|---|---|---|---|---|
| 1. B looks, A looks, A's record, B's record, A's volume, A re-reads, B's volume | refused at the re-read: "no longer this clone's … Remove DIR and clone it again" | refused: "DIR holds a volume already. Nothing was done" | refused: "holds the clone pg-other …, not this clone" | refused: "the volume beside it is 0101…, not 0202…, the one the record names … Remove DIR and clone it again" | A's volume, B's record, no `remote` |
| 2. B looks, A runs to its end, then B's record and B's volume | **Done** | refused: "DIR holds a volume already. Nothing was done" | refused: "holds the clone pg-other …, not this clone" | refused: "… Remove DIR and clone it again" | A's volume, A's `remote`, **B's record** |
| 3. the same command, twice at once | refused at the re-read | refused: "holds a volume already" | refused: "… another clone was made into DIR at the same time … Remove DIR and clone it again" | – | volume `01…`, a record that names `02…` |

**What N6 asked for holds.** In none of the three does either command take the other's volume. And no crash of a single command leaves something that its own command refuses:

- Killed after the record, run again with a new id: `Done`, and the record is rewritten with that id.
- Killed after the volume: `Done`, "found as the same command left it", with the first id.

My probe `probe_n6_crash_points_rerun` showed both. `a_clone_cut_off_at_each_step_here_is_finished_by_the_same_command` checks the same at every step.

**What is left, in row 2:**

- B's refusal says "Nothing was done", but B replaced A's record.
- A's clone is finished, and may be served. Its own command now refuses DIR as "not this clone".
- B's command, run again as B's refusal says, tells the operator to "Remove DIR and clone it again". DIR holds A's finished clone, so removing it loses A's data. S10 took the same advice out for a volume with no record.
- Row 3's refusal says "another clone was made into DIR". It was the same command, run twice.

**How sure.** High on the outputs: probes through `clone_with`. High that it is rare: the window runs from B's look to B's record. With `--manifest-out` that is the manifest's write and sync. It needs two clones into one DIR at the same moment.

**Fix.** Smallest first:

1. The refusal at `:796-805` should advise another directory, not removal, and should say that DIR may hold another clone, or another run of this command.
2. Optionally, where `left_here` found no record, rename `clone.new` to `clone` without replacing it (`renameat2` with `RENAME_NOREPLACE`). On `EEXIST`, refuse with nothing else written. Rows 1 and 2 then end with B refused and A untouched. Two writers of `clone.new` at the same instant would remain.

Row 2 as a test would pin either fix.

#### N9 (defect, low; what is left of N5): the write unit is checked after the record

- `commands.rs:923` (`make_clone`) checks the directory's block size (`write_unit_on`). That runs after the record was written at `:626`.
- On a file system whose block is larger than 64 KiB, or whose block size cannot be read, the clone is refused: "DIR is on a file system with blocks of N bytes … Nothing was done". The `clone` file stays in DIR.
- A DIR that the command made itself stays too. `unmake` (`:1013`) removes only the store's leftovers, so `remove_dir` then fails.
- My third look listed this among the store's checks after the record: "a stranger's file, a log-store volume, the lock and the write unit". 88c5846 moved the first two. The lock refuses only another instance making a volume in DIR at that moment, which is N8's race.

**How sure:** high, from the code. I did not probe it, because a test cannot fake a block size. Such file systems are rare, and the leftover does no harm: a clone into another DIR goes ahead, and the same command into this DIR is refused again in the same words.

**Fix:** compute the write unit in the closure at `:625`, before the record, and pass it to `make_clone`.

### Suggestions

**S14. Pin the re-read's whole compare** (`commands.rs:641`, `there == record`).

- The plant that compares with `same_clone` instead survives every test.
- With that plant, row 3 above ends `Done` for one run, with a record that names the other run's volume. Its own command then refuses that finished DIR and advises removing it.
- The fix: one more case in `a_record_written_over_as_the_volume_is_made_is_refused`. At `Step::Record`, write this same clone's record with another `local`, and expect the refusal.

**S15. Pin `on_head`'s filter** (`crates/skyzfs-upload/src/driver.rs:712`, coding's S2d).

- I agree with coding: without the filter, the reason would say "another instance's swap" where head is not that swap. The words would be wrong, and nothing else would change.
- A test is cheap: a row that names the pending cut under another token, then head moved without its row, and the reason expected to read "pending cut N group G".

**S16. The comment on an empty reason is not quite true** (`crates/skyzfs-ublk/src/status.rs:861-867`).

- It says: "A daemon from before M3.2 gives no reason: it stopped only for a cut the store kept."
- M3.1c's daemon also stopped for `BaseNotSynced` with no reason. That daemon is on `zfs-topology` (ea25fd3, `uploader.rs:694`) and writes the same version 23.
- So a new `status` would print "the store kept a committed cut" for that stop as well. That was already so before this pull request. It happens only where `status` is newer than the daemon that wrote the file, within one boot.
- Fix the comment, or make the sentence for an empty reason neutral: "stopped, and nothing more is uploaded by this instance".

### For the lead

**The clone course.** On `skyzfs-testing-m32` (8452a68), `clone_check.py`'s `read_record` accepts exactly ten lines: its `RECORD_KEYS` has nine keys. The record now has eleven, so a dispatch of the kill course against this head fails at its record check until the parser takes `local-volume`. Coding has told the testing session.

The kill course passed all eight kill points at 54fbdee. Since then, `left_here` and the record have changed.

- I would not hold the merge for it. The unit test checks each kill point with the ids, and my crash probe agrees.
- A rerun once the parser is updated, before or after the merge, is your call.

**N8.** Whether to close the race at the record (fix 2), or only to correct the advice (fix 1), is a question of how much code a misuse is worth.

### The three points asked

#### 1. N6: the id compare in `left_here`

**What identifies the volume.** It is `local-volume`.

- The command draws a random 16-byte id (`main.rs:53`, `random_id()`).
- It writes that id into its record, then makes the volume with it, and the volume file holds it. So the compare at `:796` is exact, and needs no read of the present map.
- The record's other lines identify the clone: `same_clone` covers the name, the source, the snapshot, its commit, the manifest and the base.
- The cache base alone could not tell apart two clones of the same snapshot. The test's two clones have the same base on purpose. Once the id matches, the base adds nothing: only a command that had this clone's base writes that id beside it.

**Crash points.**

- The record is rewritten, with the new run's id, only where there is no volume: the arm `(false, Some(same))` at `:769`, then `:626`. Where a volume is there, nothing rewrites the record. So crashes alone cannot make the record and the volume disagree.
- Killed after the record, or inside the store's make before the volume file: the same command makes the volume under its new id.
- Killed after the volume: the volume is found under its first id, and `remote` is written under the lock.

**Probes.** These are the three races in N8's table, and the crash probe.

**Can it take a stranger's volume?** No:

- a `create` volume has no record;
- another clone's record fails `same_clone`;
- another run's volume fails the id.

**Can it refuse its own volume?** Not after a crash. After a race it can (N8, rows 2 and 3).

#### 2. S-1: the status, and whether it needs a version

**The format.** Bytes 584 to 712 (`upload_why`) were already in the file. The daemon now fills them in the state `stopped`. The layout, the length and the magic are unchanged.

**The rule.** CONTRIBUTING.md asks for a new version when the serialized layout changes. The file already has a precedent of a new value with no new version: `upload_checked` 6 (F1), which an older reader shows as before.

**What `status` prints.**

| | `upload` | `upload_why` |
|---|---|---|
| before, any cause | `stopped: the store kept a committed cut, and nothing more is uploaded by this instance` | `none` |
| after, a kept cut | `stopped: the store kept cut N, and nothing more is uploaded by this instance` | `the store kept cut N` |
| after, the base | `stopped: cut N: the base not recorded: WHY, and nothing more is uploaded by this instance` | `cut N: the base not recorded: WHY` (cut at 128 bytes, on a character boundary) |

**An older reader.** An older `status` of version 23 reads this daemon's file without trouble. Its decoder reads `why` as text in every state (`status.rs:1492`) and does not check that it is empty in `stopped`. It prints its old `upload` sentence, and the reason under `upload_why`.

**Who reads the status.**

- In the code, only `skyzfsd status` (`UploadShown`).
- The rigs read the key `upload_state`, whose word `stopped` is unchanged: `cut-record.sh`, `cache-record.sh`, `bound-record.sh`, `cache_check.py`, `cut_daemon_check.py` and `topology-bench.sh`.
- `cut_daemon_check.py` quotes `upload_why` in a note for `unostore` alone, which is not a stop.
- No rig matches the `upload` sentence of a stop, or an empty `upload_why` in `stopped`.
- `agent_check.py`'s `stopped` is the agent's own output, not this status. `skz_time.py` does not read the status.

**So no version is needed.** S16 is the one inaccuracy.

**The fallback.** "the driver stopped" (`uploader.rs:684`) is not reached in practice. Once held, the lease goes only to held, unsure or lost, and lost is final. Back to none it goes only at the release on a clean stop. So a `Stopped(why)` is never overwritten and then set again.

#### 3. S-2: `NoDescent`'s pending record and `on_head`

**The filter is right.**

- `on_head` is head's row where it names the pending cut (state, number and group) with head as its commit.
- The reason says "another instance's swap" only where the tokens also differ (`uploader.rs:376-383`).
- `descent` (`check.rs:179-202`) takes head as this instance's own only where the tokens are equal, the commit is head and the parent is the base.
- So a `NoDescent` with equal tokens is this instance's own swap landing on a moved head (S2 of the M3.1c rulings). It reads "pending cut N group G", which is correct.

**After this instance's own crash.**

- The token is drawn once per upload. It is recorded and synced with the pending cut before the swap (`driver.rs:945-968`), and the row carries it.
- A restart reads the same token from the present map, so its own swap is `Descent::Pending`, not `NoDescent`.
- A retry within one upload keeps the token.
- A new upload of the same cut draws a new token only after `GaveUp`. `GaveUp` comes only where the row did not show the old token's swap.
- One way remains: an old commit that lands after the read that let it give up (a lost reply, and a write applied late).
  - Uploads then stop, as #212's rule says, and the reason calls this instance's own earlier try "another instance's swap".
  - The rule is #212's, and the words only follow it, so I would not act on this here.

**A stray pending cut.** An example is a swap that never landed, while the store moved on. Another writer's row names another cut, so `on_head` is `None`, and the reason reads "pending cut N group G". Only a row that names that very cut gives "another instance's swap", and only a copy of the volume (S1 of the rulings) writes one. Then the words are true.

**S1, two VMs cloned with their memory.**

- If they split after the token was drawn, they share it. `descent` then takes the other's swap as its own. That is the residue the M3 notes leave open. There is no `NoDescent`, so no reason is written.
- If they split before, the tokens differ, and the words are right.

**A pending record and a row, one without a token.** A pending record with no token under a row with one, or the other way round, reads "another instance's swap". That is right: this volume's daemon writes into its row the token it records, and a downgrade is unsupported.

**Length.** With every number at ten digits, the reason is 125 bytes (115 with the group). The test checks that it is at most 128.

**The seventh plant** (coding's S2d) changes only the words. See S15.

### The merge 2cd2d53

**Conflicts.** `git merge-tree` of 88c5846 and ea25fd3 conflicts in `crates/skyzfs-upload/src/lib.rs`, `src/remote.rs` and `tests/cache.rs`, and nowhere else. Every other file of 2cd2d53 equals merge-tree's result.

**Nothing lost or added.** In each of the ten files that both sides touched, I compared the lines each side changed against the merge base (5308098) with the lines the merge changed against the other parent (sorted `+`/`-` lines). They are the same.

**#212's own head 09c2938.**

- ea25fd3 differs from 09c2938 only in the testing session's files under `tests/kernel/`, node B's one line from #216, and the notes.
- The ten files under `crates/` and `bins/` that only the `zfs-topology` side touched, #212's among them, are byte for byte the same in 2cd2d53 and in ea25fd3.

**The resolutions.**

- `lib.rs`: the union of the use lists, `no_descent_why` from #210 and `Landed`, `Token` and `ROW_VERSION_TOKEN` from #212. 7143c1d adds `stopped_why`.
- `remote.rs`: both imports.
- `tests/cache.rs`:
  - from #212: the comment, and `put_row_on_head_with(pending.cut, pending.token)`;
  - from #210: the `eviction_at_release` assertion, and `.store.cache_pending()`;
  - both sides' new tests.

**Today's base.** ea25fd3 is an ancestor of the head, and the head merges cleanly into `zfs-topology`.

### Plants

I applied each plant alone to the tree at 7143c1d and ran the whole test suite of the crate it is in: `skyzfsd` with `test-hooks`, `skyzfs-upload`, `skyzfs-agent` or `skyzfs-ublk`. The two S-2 plants ran against both `skyzfs-upload` and `skyzfsd`. Then I restored the tree and checked that `git diff` was empty after each.

| plant | what it breaks | result |
|---|---|---|
| `n6_no_id_compare` | the volume's id not compared with `local-volume` | caught: `a_record_written_over_as_the_volume_is_made_is_refused` |
| `n6_rerun_needs_whole_record` | this clone's record with no volume taken only when equal whole, so a run after a kill at the record is refused | caught: `a_clone_cut_off_at_each_step_here_is_finished_by_the_same_command` |
| `n6_reread_same_clone` | the re-read after the volume compares with `same_clone` | **survives** (S14) |
| `n5_no_look` | `not_for_a_volume` not called | caught: `a_directory_of_somebody_else_is_refused_before_the_record` |
| `n5_no_legacy` | `log.super` not refused as a log store's | caught: the same |
| `n5_beside_strangers` | `clone` and `clone.new` taken for strangers | caught: the same, `a_clone_cut_off_at_each_step_here_is_finished_by_the_same_command`, `what_this_clone_did_not_leave_here_is_refused_and_left` |
| `n7_old_rule` | the pins named whenever the marks are full | caught: `the_names_held_by_pins_are_counted_and_a_full_record_says_so` |
| `n7_zero_says_clones` | the clone advice with none held | caught: `a_round_line_says_what_the_round_did`, and the same |
| `s1_why_not_shown` | the reason not put into `upload_why` | caught: `the_status_shows_the_uploader_as_it_is` |
| `s1_fallback_overwrites` | every turn at rest replaces the reason with "the driver stopped" | caught: `a_cut_kept_at_its_release_stops_the_uploader_which_rests`, `a_publish_whose_cut_the_store_kept_ends_refused` |
| `s1_text_ignores_why` | the old sentence whatever the reason | caught: `status_prints_the_uploader` |
| `s2_no_head_filter` | `on_head` kept whatever its commit | **survives** (S15; coding's S2d) |
| `s2_tokens_equal_said_another` | "another instance's swap" with equal tokens too | caught: `the_status_shows_why_a_cache_volumes_cut_waits_whole` (in `skyzfsd`; `skyzfs-upload`'s own tests let it through) |
| `s13_ended_never` | the end of the place's work never marked | caught: `how_far_a_place_went_is_kept_around_the_work` |
| `s13_begun_never` | its beginning never marked | caught: the same |
| `s13_found_no_policy` | a found volume of the clone's size taken whatever its policy | caught: `what_this_clone_did_not_leave_here_is_refused_and_left` |

These agree with coding's table where the two overlap.

### Gates at 7143c1d

I ran `rustup update stable` first; the toolchain is rustc 1.100.1.

| gate | result |
|---|---|
| `cargo fmt --all -- --check` | pass |
| clippy `-D warnings`, `--all-targets`: workspace; `skyzfs-ublk-sys --features control-test-program`; `skyzfsd --features test-hooks`; `skyzfs-agent-cli --features test-hooks`; `skyzfs-agent` | pass, all five |
| tests: the workspace (2403 passed), `skyzfsd --features test-hooks`, `skyzfs-ublk-sys --features control-test-program`, `skyzfs-agent-cli --features test-hooks`, `skyzfs-agent` | 3098 passed, 0 failed, 27 ignored over the five runs (the ignored are the kernel tests) |
| `RUSTDOCFLAGS=-D warnings cargo doc --no-deps`: the workspace, and `skyzfsd` with `test-hooks` | pass |

### CI at 7143c1d, job by job

The rigs built the pull request merged with ea25fd3, today's `zfs-topology`, so what they drove is what would merge.

| run | result |
|---|---|
| [ci](https://github.com/skyzfs/skyzfs/actions/runs/47242946958) | success: lint (fmt and the four clippy sets), test (2709 passed, 0 failed, 27 ignored), unit-arm64 (2709 passed, 0 failed), shellcheck, chart-lint, s3-backends |
| [skyzfs-ci](https://github.com/skyzfs/skyzfs/actions/runs/47243044996) (push) | the gate only, while the pull request is open |
| [coverage](https://github.com/skyzfs/skyzfs/actions/runs/47242946941), [e2e](https://github.com/skyzfs/skyzfs/actions/runs/47242946951), [k3s-smoke](https://github.com/skyzfs/skyzfs/actions/runs/47242946867) | success |
| [control rig](https://github.com/skyzfs/skyzfs/actions/runs/47242946938) | 3 images: 59 PASS each; the four controls FAIL, as `EXPECTED` says; the judge exits 0 |
| [daemon rig](https://github.com/skyzfs/skyzfs/actions/runs/47242946885) | The daemon on 24.04, 26.04 and 26.04-arm: 57 PASS each; 2 NA, in the expected table (`ctl_delay_before_apply`, and `pin_c_kill_with_applied_unacknowledged` for the in-place store); 1 WAITING (a failure with a request held); the six controls FAIL, as expected; the judge exits 0. The stand-in did not run, since the pull request no longer touches `tests/kernel/` against its base |
| [replay rig](https://github.com/skyzfs/skyzfs/actions/runs/47242947009) | Through skyzfsd, with the pull-request budget: 24.04 checked 121 of 2095 prefixes, and 26.04 122 of 2174. Each checked all 27 fsync marks, with 0 failed. `stuck` and `withheld` were caught, as `EXPECTED` says. As the summary says, this budget does not show design §9's criterion. Write into a hole, on 24.04 and 26.04: 0 violations; on the zero-filled images, 0 blocks on the disk but not in the file; `withheld` caught everywhere. The reference server's jobs were skipped (no change to `tests/kernel/`) |
| [agent rig](https://github.com/skyzfs/skyzfs/actions/runs/47242947176) | a1, a2, b, bd, d, f, fz, k, r and rt: worst exit 0 each, with no FAIL, ERROR or MISSED line, and every control caught. **bd passed**: `premise_one_group`, `premise_abandoned` and `pin_first_after` are ok, with #215 and #216 now in the base |
| [cut rig through skyzfsd](https://github.com/skyzfs/skyzfs/actions/runs/47242946923) | 26.04 and 26.04-arm: 160 PASS, 135 CAUGHT, 15 SAME (as expected), 108 INFO. **26.04-upload is green now**: worst exit 0, with 79 PASS, 72 CAUGHT, 8 SAME and 40 INFO. `apt-fallback.sh` found the image's mirrors resolving and changed nothing. (At 54fbdee, coding's rerun of that job was also green, as its answer says) |
| [publish rig](https://github.com/skyzfs/skyzfs/actions/runs/47242946990) | 26.04: worst exit 0; 127 ok, 3 CAUGHT, 25 INFO |
| [node B rig](https://github.com/skyzfs/skyzfs/actions/runs/47242946995) | 26.04 and 26.04-arm: worst exit 0; 2 PASS, 10 CAUGHT, 8 INFO |
| [cache rig](https://github.com/skyzfs/skyzfs/actions/runs/47242946952) | 26.04 and 26.04-arm: worst exit 0; 83 ok, 5 CAUGHT, 8 INFO |
| [restore rig](https://github.com/skyzfs/skyzfs/actions/runs/47242946912) | 26.04 and 26.04-arm: worst exit 0; 21 ok, 7 CAUGHT, 6 INFO, and 3 NA, which are the rig's own (`rlater`: no daemon under the clone yet) |

I read the job logs, not only the colours. Codex has posted no review comment on #210.

---
_Generated by [Claude Code](https://claude.ai/code)_
