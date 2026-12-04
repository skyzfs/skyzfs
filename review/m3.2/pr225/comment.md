## Review of #225 (M3.2f: the clone rig, refusals before anything is placed) at 09a4b96

I read `git diff origin/zfs-topology...09a4b96` (five files, all under `tests/kernel/`) and formed my view before reading the description. 09a4b96 merges the tip of `zfs-topology` (15300fd, with #221), so the daemon this pull request drives is the one with #221's F1 and F2.

**Verdict: two findings block the merge, B1 and B2. Both are small.**
- **B1.** CI's `shellcheck` job fails at the head, on `clone-record.sh:156` (SC2015).
- **B2.** `KEPT_SAID` never matches the daemon's own sentence, so the pin "does not say the clone is kept in object storage" can never fire on the kernel. The unit tests pass only because they give the judge a sentence the daemon never writes.

**CI at 09a4b96** (details at the end):
- The cache rig is green on both 26.04 images. Every clone line is ok there, the new ones included.
- `ci`'s `shellcheck` job fails (B1).
- So this cannot merge yet. B1 and B2 need fixing first, and then CI must be green on the new head.

Everything else holds:
- Each case is refused for the reason it is named for, and nothing a case leaves behind gets in the next one's way.
- The reason patterns are the daemon's words, at the tip of `zfs-topology`.
- `kept_record`'s byte-for-byte rule is right for #221, and I found no way for it to fail on a correct daemon (point 2).
- Each plant in the description fails the tests it names, and so do 29 of my 34. Of the five that survive, three matter (S3), and two are harmless.

On point 1: `here_dremote` does tell a daemon without the look from one with it, but only by the words of the refusal. Its pins on effects cannot fail on the old behaviour in this setup (S1).

### Defects

**B1 (blocks; sure). CI's shellcheck fails at the head.**

The job `shellcheck` of `ci` ([job](https://github.com/skyzfs/skyzfs/actions/runs/47289951422/job/144895671958)) runs `git ls-files '*.sh' | xargs -r shellcheck` at the default severity. It fails on one line, `tests/kernel/clone-record.sh:156`:

```
grep -qx "volume $1" "$3/clone" && grep -qx "volume-id $id" "$3/clone" \
                                ^-- SC2015 (info): Note that A && B || C is not if-then-else. C may run when A is true.
```

The description says "`shellcheck -x -S warning`: clean". `-S warning` hides info-level notes, and CI's job does not. Local shellcheck 0.9.0 gives the same note without `-S`.

Fix, checked with shellcheck 0.9.0:

```bash
if ! grep -qx "volume $1" "$3/clone" || ! grep -qx "volume-id $id" "$3/clone"; then
    rig_error "the record written for $1 does not name it"
fi
```

**B2 (blocks; low severity, one line; sure, probe and plant J15). `KEPT_SAID` cannot match what the daemon says.**

Code: `tests/kernel/clone_check.py:181`, used at `:389` (`judge_here`) and `:428` (`judge_remote`). The tests that pin it are at `tests/kernel/test_clone_check.py:702` and `:740`.

The pattern is `The clone \S+ is in object storage`. The daemon's sentences are built with `{remote}` (`bins/skyzfsd/src/commands.rs:645`, `:1071` and `:1075` at 15300fd), and `Remote`'s `Display` (`bins/skyzfsd/src/remote.rs:201-208`) gives `volume NAME (ID) in bucket B at E`. So what the daemon writes is:

> The clone volume clr-mb-clrefuse (01KB…) in bucket skyzfs-cache-… at http://127.0.0.1:9000 is in object storage, and the same command takes it again

or "…, pinned, and the same clone into another directory takes it". `\S+` cannot span that.

What I ran:
- **Probe.** I built both sentences in the daemon's format and ran `KEPT_SAID.search` on them. Neither matched.
- **The tests' wording.** The tests' `kept` strings are "The clone clr-x-clrefuse is in object storage…" and "The clone clr-mb-clrefuse is in object storage…". The daemon never says that.
- **Plant J15.** I set the pattern to the daemon's real words: `The clone volume \S+ \(\S+\) in bucket \S+ at \S+ is in object storage`. That made `test_each_refusal_before_anything_is_placed` and `test_a_finished_clone_asked_of_another_place` fail. So the tests pin the wrong words.

Two scenarios the line passes although it should fail:
1. A daemon whose refusals at the look gain the kept sentence. For example, one of them is routed through `with_kept`, or `placed`'s `kept` is added to the write-unit refusal. Every `here_*` line stays ok, although the operator is told that a clone is in object storage, pinned, when nothing was placed. The description names this as one of the things each case must do ("say that nothing was done, not the sentence of a kept clone"), and nothing else in the rig sees it.
2. For `here_dremote`: a refusal from `finish_found` after `place`. It gives the same words as `other_place`, then the "…pinned, and the same clone into another directory takes it" sentence. It matches `REMOTE_WHY` and contains "Nothing was done", so only `KEPT_SAID` could tell it apart. With the missing bucket that path cannot be reached today. It can with S1's endpoint.

Fix:
- `KEPT_SAID = re.compile(r'The clone volume \S+ \(\S+\) in bucket \S+ at \S+ is in object storage')`, or just `is in object storage`.
- Change the two tests' `kept` strings to the daemon's form.
- In addition, `REMOTE_WHY` could be anchored at its end (`Nothing was done$` on the flattened stderr). It would then refuse an appended sentence by itself.

### Suggestions (none blocks)

**S1. Let `here_dremote` see F1 by an effect, not only by its words (point 1).**

Code: `clone-record.sh:469-474` and `judge_remote` (`clone_check.py:407-442`).

The case asks the clone of `$S3_BUCKET-elsewhere`, a bucket that does not exist, and passes no `--manifest-out`. So all three old behaviours you list end the same way:
- A daemon without the look places in a bucket that is not there. Nothing can be made or pinned in it, and the judge reads only the course's bucket, which neither daemon touches.
- `--manifest-out` is not asked for.
- So the bucket, directory and `remote` pins pass on the old behaviour too. Only the reason tells them apart.

The reason does tell them apart:
- At 6c6a297, before F1, the look takes the volume and `place` is refused by the missing bucket ("…: not cloned: volume clr-mb-… in bucket …-elsewhere at …: <the store's error>. Nothing was made in DIR"). `REMOTE_WHY` fails, and so does "Nothing was done".
- At the tip, `other_place` refuses first, in words `REMOTE_WHY` matches with two different places. My probe on the daemon's format matched, with group 2 ≠ group 3.

So the line passes on the new daemon for the right reasons and fails on the old one, but on one signal.

To make an effect carry it, ask the same store under another endpoint name, with `--manifest-out`. The course's endpoint is `http://127.0.0.1:9000`, so use `http://localhost:9000`. `Remote` compares the endpoint as text, so the tip refuses at the look. A daemon that places first finds clr-mb in the same bucket, writes `--manifest-out`, and is refused late with the kept sentence. Then "`--manifest-out` not written" (and B2's fixed `KEPT_SAID`) fail it by what it did.

The description says another endpoint "takes the same path in `other_place`". At the tip it does. On a daemon without the look it does not, and that is where the two differ by an effect. This is probe C of the first review of #221.

Two cheap additions:
- `judge_remote` checks only that the two places differ (`:424`). It could hold group 2 to the place in `remote-dremote.before`, which the course already keeps.
- A control: after the refusal, the same command with the course's bucket into `k-r-mb` must end 0 with "its volume on this node found as the same command left it". The pair then differs in the bucket alone.

**S2. The write-unit premise drops the lines after it** (`clone_check.py:374-376`; `HERE_REFUSED` order at `:166`).

When `wunit-bsize.txt` is not 131072, `judge_here` raises `RigError` from inside the loop. That leaves `here_dnoplace`, `here_dremote`, `wunit_made_after`, `empty_refused` and `empty_best_effort` unjudged, and the job exits 2 even if one of them would have FAILED. Put `here_wunit ERROR …` and go on.

**S3. "The directory as it was" is compared by name only, and the order inside `clone_refused_here` is not pinned.**
- **By name.** `ls -A` names only. `dother`, `dremote` and `dnoplace` run in directories that hold a record, which a daemon could write over in place without a new name.
  - `clone_run` already copies `clone` after each run (`clone-record.sh:134`). The judge could hold `record-dother.txt` and `record-dremote.txt` to `record-manback.txt`.
  - The course could keep the record `clone_noplace_record` wrote, for `dnoplace`.
  - Astra's P2 on `clone_check.py:392` is the same point for `dnoplace`, and I agree with it.
- **Three plants of mine survive `test_clone_record.sh`:**
  - R6: no `clone_facts` after the run. On the kernel the judge then raises `RigError` (no `of-dother.txt`), which is visible.
  - R7: the listing taken after the run rather than before (`:142` moved below `:143`). That one is silent on the kernel: "before" then equals "after", and the pin can never fail.
  - R9: `WUNIT_UP=1` dropped from `clone_wunit_pool`, so the new cleanup line never fires. Only a course that ends while the pool exists would show it, as a pool left behind.
- A run of `clone_refused_here` against the fake daemon, with the fake adding a file to DIR, would pin R6 and R7. A check that `clone_wunit_pool` sets `WUNIT_UP` would pin R9.

**S4. "At record the volume it makes has the identity the record names" rests on the daemon's line** (`clone_check.py:552-567`, `:313`, `:640`).

`kept_record` compares the two records. `shape_record` compares the record's `local-volume` with the `volume ID` the re-run prints, and the re-run prints `record.local` by construction (`commands.rs` `clone_with_blocks`, `Ok((cloned, made, record.local, ""))`). A re-run that made its volume under another id would pass both.

Fix: a third run of the same command at `record`, which must end 0 with `FOUND_HERE`. The daemon's own look compares the volume file's id with the record's (`look_here`, "the volume beside it is …, not …"), so this pins the identity from the disk.

**S5. Two premises that are the daemon's fault are called the rig's error.**
- `clone-record.sh:470`: a finished clone (manback ended 0) with no `remote` is the daemon's fault. Like manback's own check above it, it could be `cache_verdict` and then `rig_error`, so that the recording ends 1. That is the rule the publish rig follows (M2.T7b in the implementation notes): a fault of the daemon is a verdict, not the rig's error.
- `clone-record.sh:150`: with `set -e` and `pipefail`, a node B that exits non-zero ends the course at the assignment `id=$(nodeb … | awk …)`. That still ends as the rig's error, through the cleanup's hook ("a command failed (status 1)"), but `rig_error "node B gave no volume id …"` is never reached in that case. Only a node B that exits 0 with no id reaches it. `|| true` on the assignment, or an `if !` form, would keep the message.

**S6. Stale words.**
- `clone-record.sh:43-45` still says that the check says WAITING for the kills where the job built another commit's daemon. Since d52dda5 they are FAILED.
- `skyzfs-cache-rig.yml:30-35`, not touched here, still says that clkill is WAITING without the hook, and lists clrefuse's refusals without the ones this package adds.
- Take these the next time the workflow is touched, so that no extra rigs run for a comment.

**S7. A help that fails but prints a clone block is taken** (`clone-record.sh:311-312`). Astra's second P2 is right; I checked it against the code.
- `clone_usage > … || true` drops the status of `help`. A non-empty `clone-usage.txt` then returns 0 before the second `help` at `:318`, which is the only place the status is read.
- So a `skyzfsd help` that prints the clone usage and exits 1 gives `clone-cmd.txt` "yes" and the course goes on. The description says a help that fails is the rig's error.
- It changes no verdict on a clone: each clone run is judged by its own exit and words. So it does not block.
- Fix: run `help` once into `help.txt` with its status, as at `:318`, check the status first, and then take the clone block from that file with the same `awk`.

### The points asked

**1. `judge_remote` against the old and the new daemon.**
- **The new daemon (15300fd).** `look_here` reads `remote` in its `Volume` arm (`other_place`). That is before `parent_there`, the write unit, `place` and `--manifest-out`, and before any request to the store (`main.rs` calls `clone_placed`, and the look is its first step). The refusal is one line: "DIR holds this clone's volume, but its place in object storage (DIR/remote) names volume clr-mb-… (ID) in bucket B at E, not volume clr-mb-… (ID) in bucket B-elsewhere at E. Nothing was done". `REMOTE_WHY` matches it with the two places different. The directory, `remote` and the course's bucket are untouched. So the line passes, for the right reasons.
- **The old daemon (6c6a297, and any daemon without the look).** It goes on to `place` in the missing bucket and is refused there in other words, ending "Nothing was made in DIR". The line fails twice: on the reason, and on "Nothing was done".
- **Old behaviour by effect** (a clone and pin in the other bucket, `--manifest-out` written first): this setup cannot show any of it. The bucket does not exist, and no `--manifest-out` is asked for. See S1.
- **The words.** `REMOTE_WHY` is the daemon's text (`commands.rs` `other_place`, and `Remote`'s `Display`). It is not anchored; S1 and B2 say why that matters.
- **`HERE_WHY`** is also the daemon's words for each case. The dispatch at d52dda5 against 356ffda ([run 47272450013](https://github.com/skyzfs/skyzfs/actions/runs/47272450013)) printed them for `dother`, `dcreate`, `dstray` and `wunit`. `dnoplace` is `place_as`'s `FindOnly` refusal with no head (`clone.rs:319-325`), which `placed` wraps as a `Refused`, with no kept sentence.
- **The premise.** `judge_remote` returns FAILED when clr-mb had no head or no pin before. That is a verdict on the daemon, which is right: manback ended 0.

**2. `kept_record` byte for byte.** I think the rule is right, and I see no flake.
- **At `record`.** The kill fires after the record is put (rename or link) and the directory synced. `left_record` shows `directory clone`, so no staging name is left. The re-run's look gives `Looked::Record`, and `place` only finds. `same_as_placed` returns the record. `make_here` with `there` set syncs DIR and writes nothing (`commands.rs` `make_here`, "taken as it is … and not written again"), so the file is the same bytes.
- **At `volume`.** `finish_volume` does not touch the record.
- **When it may legitimately differ.** Nowhere in a run of one build:
  - Staging files are never at `clone`, and `cp` reads `clone` only.
  - mtime and inode are not compared, rightly.
  - A bare `clone.new` can only come from the base's build (#221's D2). It would make the re-run refuse, which is judged as `rerun_record`.
  - `kept_*` is judged only after the re-run ended 0. A refusal never reaches the rule.
  - A record rewritten with the same bytes passes. That is harmless, and impossible for this daemon, since its put never replaces a record.
  - One rewritten with other bytes, a new local id for example (the behaviour before #221), fails. That is the point of the change. Plants J11 and J28 (the old rule back, and bytes ignored at `record`) fail `test_kept`.
- **What it does not see:** S4.

**3. Plants, tests and shellcheck.**
- `test_clone_check.py`: 63 tests, OK. `test_cache_check.py`: 70, OK. `test_clone_record.sh`, `test_cut_record.sh` and `test_cache_record.sh`: all passed. shellcheck: B1.
- The description's four shell plants fail as it says (R1 to R4 below). Its eight judge plants are not listed one by one. Mine cover each check in `judge_remote` and the per-label words, and each is caught.
- Each plant was applied alone, the suite run (`python3 -B -I test_clone_check.py` for J, `bash test_clone_record.sh` for R), and the file restored. The worktree was clean after.

| plant | caught by |
|---|---|
| J1 `judge_here` takes any reason | `test_each_refusal_before_anything_is_placed` |
| J2 no listing compare | that, and `test_a_record_of_a_clone_not_in_the_bucket_says_so_in_its_own_words` |
| J3 no pin check | `test_each_refusal_before_anything_is_placed` |
| J4 no bucket check | the same |
| J5 `remote`'s two places may be the same | `test_a_finished_clone_asked_of_another_place` |
| J6 `remote`'s bytes not compared | the same |
| J7 the bucket before and after not compared | the same |
| J8 no premise (no head or pin before) | the same |
| J9 any non-zero exit taken | the same |
| J10 no directory compare | the same |
| J11 `kept_record`'s old rule (local volume ignored) | `test_kept`, `test_the_volume_is_not_taken_back` |
| J12 pins after a kill only a superset | `test_exact_pins_after_each_kill` |
| J13 `dnoplace` held to "Nothing was done" | nine tests |
| J14 `KEPT_SAID` never matches | two tests (but see B2: J15, the right pattern, fails the same two) |
| J16 any block size in the refusal | `test_the_write_unit_case_rests_on_the_datasets_block` |
| J17 no 131072 premise | the same |
| J18 `wunit_made_after` always ok | `test_the_same_command_into_a_good_directory_makes_it` |
| J19 no `KEPT_SAID` check in `judge_here` | `test_each_refusal_before_anything_is_placed` |
| J20 no pin check after a kill | `test_exact_pins_after_each_kill` |
| J22 an absent directory read as empty | eight tests |
| J23 a case's facts read from the end of the course | nine tests |
| J26 `dnoplace` not judged | `test_a_record_of_a_clone_not_in_the_bucket_says_so_in_its_own_words` |
| J27 dremote's "after" is its "before" | `test_a_finished_clone_asked_of_another_place` |
| J28 bytes ignored at `record` | `test_kept` |
| R1 `\|\| true` after `clone_usage` removed (the description's) | "a help that fails is the rig's error" |
| R2 manback's check off (the description's) | the run of rec_clrefuse with clones that fail, and the order test |
| R3 clplain's verdict dropped (the description's) | two tests |
| R4 the unreadable-help check off (the description's) | "a help with clone where the rig cannot read it" |
| R5 dremote asked of the course's bucket | the order test and the dremote text test |
| R8 the volume id not replaced | the `clone_noplace_record` run test |
| R10 the cleanup line removed | "the recorder destroys the 128K pool" |
| R12 the pool not destroyed before wunitok | the order test |
| R14 dremote's facts taken after it | the dremote text test |
| **survive:** R6, R7 and R9 (S3 above); R11 (`wunit` into the mountpoint itself) and R13 (no check of the record written after the `sed`), both harmless: the look gives `Nothing` in an empty mountpoint too, and R8's test covers the `sed` | |

**The courses' set-up (the refusal is the one each case is named for).** The daemon decides in this order: `look_here` (the record, the volume, `not_for_a_volume`, then the arms, with `other_place` in the `Volume` arm), then `parent_there`, the write unit, and `place`.
- `dother`: manback's directory holds a record of another name and a volume, so the arm "holds the clone …, not this clone" refuses at the look. The write unit is never reached, and the directory is on the work disk in any case.
- `dremote`: the same directory, with a record of this name. The id and the policy pass, and `other_place` refuses.
- `dnoplace`: the record is manback's with the volume and `volume-id` lines replaced. `record::read` refuses a `volume-id` that is not the name's, and node B's id is the same derivation. With no volume, `not_for_a_volume` sees only `clone`, so the look gives `Record`. The write unit is 4096, and `place` with `FindOnly` reads the snapshot, finds no head, and refuses before `vacant` and the pin.
- `dcreate`: no record and a volume, so "a volume with no clone's record".
- `dstray`: no record and no volume, so `not_for_a_volume` names `stray`.
- `wunit`: `$WUNIT_MNT/k` does not exist, so the look gives `Nothing`. The parent is there, and `block_size_here` reads the parent's `statfs` `f_bsize` (`skyzfs-local` `fs.rs:211`). That is the value the course keeps with `stat -f -c %s`, and ZFS gives the recordsize there.

What each case leaves:
- No case passes `--manifest-out` (S1).
- Facts are taken right after each run, so `wunitok`'s later clone of clr-wu cannot hide `wunit`'s.
- Nothing left breaks the next case. `dother` and `dremote` leave `k-r-mb` as it was, which `dnoplace` copies and the course serves at its end. `k-r-np`, `k-r-cr`, `k-r-st` and `k-r-wu` are removed. The pool is destroyed before `wunitok`, and by `cleanup` (in the recording's own subshell) if the course ends earlier. clr-wu's pin does not touch any `refused_*` holder.

**`RigError` and verdicts.**
- A node B, `zpool` or `create` failure in the set-up is the rig's error (exit 2), and a premise not met (the dataset's block) raises `RigError`. Both are right; S2 and S5 are about where.
- A refusal for another reason, the store not answering included, is FAILED, as the base's `REFUSED_WHY` cases already are.
- No `EXPECTED` table covers the clone courses. Each line is ok or FAILED, and the two controls (`ctl_labels_absent`, `ctl_first`) are CAUGHT or FAILED, so a line that differs fails either way. None of the new lines is a control; S1's second addition would give `here_dremote` one.
- A case the course did not reach would read FAILED ("the course did not run this clone"). That cannot turn the rig's error into a verdict: `rig_error` ends the recording before `end`, so the judge does not run, and the recording ends 2 unless `verdicts.tsv` holds one (`cache_judged`).

**Which rigs run these files, and the cancellations.**
- `tests/kernel/` starts the replay rig, the daemon rig and the kernel probe. None of them runs `cut-record.sh` or `clone-record.sh`.
- `cut-record.sh` starts the cut, cut-daemon, node B, publish, restore and agent rigs. In them, the change is:
  - the top-level `WUNIT_POOL=skzwu WUNIT_UP=""` of the sourced `clone-record.sh`;
  - new function definitions;
  - one cleanup line guarded by `${WUNIT_UP:-}`, which only `rec_clrefuse` sets. That is safe under `set -u`.
- The cache rig runs the same `cut-record.sh`, sourcing and cleanup included, on both 26.04 images. `test_cut_record.sh` and the clone tests run in `ci`'s lint job.
- So cancelling the others is fair, as for #141. The pushes' runs (cut, cut-daemon, node B, cache, `skyzfs-ci`) repeat the pull request's own or cover only the base's files, as the description says.

### CI at 09a4b96

Times are UTC on 4 December.

**The cache rig** ([run 47289951425](https://github.com/skyzfs/skyzfs/actions/runs/47289951425)) is the only rig that runs the clone courses. It succeeded.
- `cache volume, ubuntu-26.04`: success, 07:41 to 08:01 ([job](https://github.com/skyzfs/skyzfs/actions/runs/47289951425/job/144899174679)).
- `cache volume, ubuntu-26.04-arm`: success, 07:44 to 07:54 ([job](https://github.com/skyzfs/skyzfs/actions/runs/47289951425/job/144899174717)).
- On both images, every line of `clplain`, `clkill` and `clrefuse` is ok or CAUGHT, and the recording ends "worst exit 0".
- The new lines are there and ok on both:
  - `here_dother`, `here_dcreate`, `here_dstray` and `here_dnoplace`;
  - `here_wunit`, with "blocks of 131072 bytes";
  - `here_dremote`, in `other_place`'s words;
  - `wunit_made_after`;
  - `left_*` with the exact pins after each kill;
  - `kept_record` ("the record the kill left is the re-run's").
- B2's pin also reads ok there. It cannot read anything else.
- The job without a kernel succeeded at 07:44.

**`ci`** ([run 47289951422](https://github.com/skyzfs/skyzfs/actions/runs/47289951422)):
- `shellcheck`: failure at 07:34 (B1).
- These succeeded: `changes`; `chart-lint`; `lint` at 07:54, which runs the shell tests; `s3-backends`; `unit-arm64` at 08:00.
- `test`: success, 07:45 to 08:09.
- So `ci` ends failed on `shellcheck` alone.

**Other runs:**
- `coverage` ([run 47289951336](https://github.com/skyzfs/skyzfs/actions/runs/47289951336)): success at 07:58.
- `e2e` ([run 47289951455](https://github.com/skyzfs/skyzfs/actions/runs/47289951455)): success at 07:41.

**Cancelled by the author** between 07:31 and 07:33, which is fair as above:
- The pull request's runs of these rigs:
  - replay ([47289951428](https://github.com/skyzfs/skyzfs/actions/runs/47289951428));
  - daemon ([47289951294](https://github.com/skyzfs/skyzfs/actions/runs/47289951294));
  - kernel probe ([47289951340](https://github.com/skyzfs/skyzfs/actions/runs/47289951340));
  - cut ([47289951342](https://github.com/skyzfs/skyzfs/actions/runs/47289951342));
  - cut-daemon ([47289951513](https://github.com/skyzfs/skyzfs/actions/runs/47289951513));
  - node B ([47289951383](https://github.com/skyzfs/skyzfs/actions/runs/47289951383));
  - publish ([47289951515](https://github.com/skyzfs/skyzfs/actions/runs/47289951515));
  - restore ([47289951479](https://github.com/skyzfs/skyzfs/actions/runs/47289951479));
  - agent ([47289951462](https://github.com/skyzfs/skyzfs/actions/runs/47289951462)).
- The push of 09a4b96 also started runs of cut, cut-daemon, node B, the cache rig and `skyzfs-ci`. All were cancelled.

---
_Generated by [Claude Code](https://claude.ai/code)_
