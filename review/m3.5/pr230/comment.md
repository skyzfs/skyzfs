## Review of #230 at 6c0f3f718f687bd4720b0230b016c9251fa8e6f9

This review covers the branch from c2e5c93 to 6c0f3f7, on `zfs-topology` (`git diff origin/zfs-topology...6c0f3f7`). I formed my view from the code and design §5.4 before I read the description.

**Verdict: this cannot merge yet. Five findings block: D1, D2, D4 and D5, and D3, which needs the lead's ruling first. CI at 6c0f3f7 was not complete at 14:04 UTC, with nothing failed (below).**
- D1 to D4 are in the restore's dataset steps. The other reviewer raised all four inline; I checked each against the code and agree. For D3 and D4 the fix needs more than the finding says.
- D5 is in the launcher. A directory that the launcher inherits reaches the tool, and through it I read a host file with the tool holding no capability.
- The reader of the tool's report, the label refusals and the follow-ups to #223 and #227 hold up.

**The head moved during the review.** I began at 2032ae6. 6c0f3f7 adds f537b71, which gives the launcher its own PID, network and IPC namespaces and no capability (design dede11a). It also merges `zfs-topology` at dede11a.
- Between the two heads the restore code changed only in a module doc (`restore.rs`). So the findings on the restore, the plants and the gates on `skyzfs-agent`, all made at 2032ae6, hold at 6c0f3f7.
- I built and probed the launcher again at 6c0f3f7.

Answers to the four points the author asked about:
- **(a) Isolation.** At 6c0f3f7 the launcher does what dede11a's text asks, and I saw it do so here: the tool ran as PID 1 with every capability set empty and `no_new_privs`, could reach no host process and no host abstract socket, and was killed when the launcher alone was killed (below). Its one gap is the descriptors it passes on (D5).
- **(b) Step order.** No crash leaves a state that the next run misjudges: every run refuses a work directory that is not empty, and a pool name that is imported.
  - Refusals do come after changes, though. Those after the pin and the served clone are known and stated.
  - Those after the log device was added to the clone are not stated (D7).
- **(c) The clone line.** The reader is strict, and older line forms fail with a message that names an older `skyzfsd`. Two small gaps: a duplicated phrase is taken at its first occurrence, and the whole of stdout is searched (N1).
- **(d) Conservative readings.** No `-f`, the pool-name rule and holds are conservative, as stated.
  - No `-f` departs from the title of the design §5.4 bullet "`-f`, and no `-m`". The description states its reading, so it is the lead's to confirm or to write into the design.
  - The reading of local properties is not conservative (D4).
  - Refusing every restore on a node where any imported leaf is a file is conservative but not stated (N2).

Also:
- **Follow-ups to #223 (abbfe0d) and #227 (2761750).** All done as described.
- **Plants.** Of 25 plants in the restore, 21 are caught and 4 survive. One that survives is a restore that reads the labels at the wrong group (S2). No test calls `execute` at all (S1).
- **Gates.** All clean on rustc 1.100.1 (details below).

### Defects, most severe first

**D1 (blocks). A received copy of a member's `@t` can take the member's place (`restore/plan.rs:117`).** This is the other reviewer's [r4800400906](https://github.com/skyzfs/skyzfs/pull/230#discussion_r4800400906), and I agree with it.
- `zfs send | zfs receive` keeps a snapshot's GUID: the received snapshot gets the stream's `toguid`, which is how an incremental receive finds its base. `by_guid` is collected from every snapshot of the pool, and a GUID found twice keeps the last one listed.
- **Scenario.**
  1. After *t*, someone runs `zfs send pool/a@t | zfs receive pool/zcopy`, and the cut is taken later.
  2. `zfs list` gives `pool/zcopy@t` after `pool/a@t`, so member `a` is found on `zcopy`.
  3. The restore moves `zcopy` aside and destroys the real `pool/a`, with `-r`, so its snapshots older than *t* go too.
  4. It renames `zcopy` to `a`, rolls it back, and reports success.

  The content at *t* is the same bytes. But `a`'s own history and its dataset GUID are gone from the restored pool, and nothing says so.
- **Fix.** Refuse, before any change, when a member's `@t` GUID is on more than one snapshot, and name both.
  - The manifest records each member's dataset GUID (`manifest.rs:84`), and the restore never reads it.
  - Matching on that GUID alone is not enough. After `zfs promote` of a clone made after *t*, the member's `@t` really is on another dataset, and the restore handles that case correctly today.
  - So use the dataset GUID to break a tie, if at all, and refuse what is still ambiguous.
- Confidence: high on the code path. That a receive keeps the GUID is ZFS's documented behaviour. I did not run ZFS here.

**D2 (blocks). The properties step inherits `filesystem_count` and `snapshot_count` (`restore/plan.rs:282-290`, read by `restore/system.rs:369`).** This is the other reviewer's [r4800401961](https://github.com/skyzfs/skyzfs/pull/230#discussion_r4800401961), and I agree with it.
- The publisher's own docs say that `zfs get -s local` lists both counters once a limit is set on the dataset or above it, since libzfs gives them the source `local` (`zfs/cli.rs:2063-2077`, `COUNTERS` and `carried`, from Codex on #157). The publisher therefore leaves them out of the manifest.
- The restore reads the clone with the same command and filters nothing. Each counter is then "local on the clone, not in the manifest", and is inherited.
- `zfs inherit` refuses a read-only property. So the restore of any pool that has a `filesystem_limit` or a `snapshot_limit` anywhere fails at the properties step. By then the aside, destroys and renames have run.
- The same gap means that `skyzfs:assist`, which the publisher also leaves out, is inherited on the restored pool's root. That is probably what is wanted, but the docs should say so.
- **Fix.** Filter the restore's reading through the publisher's `carried`, and test a dataset with a limit.
- Confidence: high on the code path. The premise that `-s local` lists the counters rests on the project's own reading of libzfs.

**D3 (blocks; needs the lead). The space limits of *t* are set before the rollback (`restore/run.rs:669-671`, `restore/plan.rs:276-291`).** This is the other reviewer's [r4800401272](https://github.com/skyzfs/skyzfs/pull/230#discussion_r4800401272). I agree with it, and the fix needs more than it says.
- The order follows design §5.4 ("makes their locally set properties those of the manifest, and only then rolls each back") and the ruling of 2026-12-03 in the M3 notes. So it is a question for the lead and not the author's error.
- **What fails.** OpenZFS's set checks return `ENOSPC` ("size is less than current used or reserved space") for:
  - a `refquota` below the dataset's referenced bytes, or below its `refreservation`;
  - a `quota` below the directory's used bytes, or below its `reservation`;
  - a `reservation` or `refreservation` larger than the space available.
- **Scenario.** At *t* a file system has `refquota=1G`. After *t* the operator raises it to 4G and writes 2G, then the cut is taken.
  - The restore's `zfs set -u refquota=1G` fails on the clone, which still references 2G.
  - The run ends Failed after the aside, destroys and renames.
  - A quota raised because it filled up, then a restore to before the raise, is an ordinary sequence.
- **Moving the step after the rollback is not enough on its own.** Properties are not rolled back, so the clone still has the cut's `refreservation`. If that is 2G and *t*'s `refquota` is 1G, the set fails for that reason as well. Setting in key order (`quota`, `refquota`, `refreservation`, `reservation`) does not help.
- **A fix that works in every order.**
  - In the properties step, set the four to `none`. That always succeeds, and mounts nothing.
  - After the rollback, set *t*'s values, quotas before reservations. *t*'s own values held together at *t*, and after the rollback the datasets are as they were at *t*.
  - A test should cover a quota raised and then filled between *t* and the cut, and a reservation lowered over the same span.
- Confidence: high that the order fails in the scenario, by my reading of OpenZFS 2.4's checks. Not run here.

**D4 (blocks). The clone's local properties are read one line at a time (`restore/system.rs:369-380`).** This is the other reviewer's [r4800402329](https://github.com/skyzfs/skyzfs/pull/230#discussion_r4800402329), and I agree with it. I also add the forged case, which is the worse of the two.
- **A value with a newline.** The publisher carries such a value: design §5.4 and `zfs/cli.rs:168-180` read it in two passes, with a fallback that reads one value at a time.
  - The restore fails on the continuation line ("a value with a newline"), after the aside, destroys and renames. So a snapshot that published fine cannot be restored.
  - The description's "A line with no tab fails" states the failure, but not that the publisher accepts these values.
- **A continuation line with a tab forges a property.** `local.insert` overwrites without a check, and user properties are listed after the native ones.
  - At *t*, `compression=lz4` and `com.x:note=a`.
  - After *t*, someone sets `compression=gzip` and `com.x:note=$'a\ncompression\tlz4'`.
  - On the clone the reader gets `compression=lz4`, forged over the real `gzip`, and `com.x:note=a`.
  - Both equal the manifest, so neither is set. The restore reports done with `compression=gzip` and the forged note left in place.

  That needs nothing more than write access to one user property. It is the class of forged line that N2 of #157's review closed for the publisher.
- **Fix.** Read the clone with the publisher's two-pass reader (`parse_pairs`, `match_values` and the one-value fallback), filtered as in D2.
- Confidence: high, from the code.

**D5 (blocks). The launcher passes on every descriptor it inherited (`bins/skyzfs-reguid-launch/src/main.rs:426-441`).** With no capability, the mount namespace is what keeps host paths away from the tool. It holds only while no descriptor into the host's tree reaches the tool.
- The launcher starts the tool with `std::process::Command`, which closes nothing. Rust's own descriptors are `O_CLOEXEC`, but any descriptor the launcher inherited from its caller without that flag goes on to the tool.
- **Scenario, run here at 6c0f3f7.** I started the launcher with the host's `/` open on descriptor 3 (`3< /`), and a probe as the tool.
  - The probe ran as PID 1, with effective, permitted, inheritable, bounding and ambient sets all empty and `no_new_privs` 1.
  - It found descriptor 3, a directory, and read the host's `/etc/hostname` with `openat(3, "etc/hostname")`.
- The agent's own call gives the launcher only a null standard input and two pipes. But the agent's caller can leave descriptors open across `exec`: a shell script, a supervisor, a socket-activated unit. Nothing in the launcher stops them.
- **Fix.**
  - Close every descriptor above 2 before the tool starts: `close_range(3, ~0U, 0)` in the launcher before the fork, or in `pre_exec`.
  - Check 0 to 2 with `fstat`: the agent passes pipes and a character device. Refuse at least a directory and a socket. A socket made in the host's network namespace keeps that namespace, so through it the tool could reach the host's abstract sockets.
  - Pin the closing with a test that starts the launcher with an extra directory open.
- Confidence: high; seen here.

**D6. Removal in name order trips on clones (`restore/plan.rs:235-245`).** This is the other reviewer's [r4800401602](https://github.com/skyzfs/skyzfs/pull/230#discussion_r4800401602), and I agree with it. It does not block in my view: the run fails loudly, and the clone is scratch.
- **Scenario.** `pool/x`, `pool/x@s` and a clone `pool/y` of it are all made after *t*. `x` sorts first, and `zfs destroy -r pool/x` refuses while `pool/y` depends on `x@s`.
- **A related case.** A member is a clone of a dataset whose `@t` was destroyed after *t*. That dataset is then not a member, and its removal fails the same way. `-R` is not the fix there, since it would destroy the member.
- **Fix.** Order the removals by origin as well as by depth. Before any change, refuse a kept member whose origin is a dataset to be destroyed.

**D7. The holds and members refusals come after `zpool add POOL log LOG` (`restore/run.rs:636-646`, `:414-426`).** It does not block.
- The description's table says the holds step refuses "before any change". By then, though, the log device on the host has been labelled as part of the clone pool, and the clone's own holds have been released.
- **Scenario.**
  1. A restore is refused for another tag's hold.
  2. The operator follows the cleanup text (export, stop the server, remove WORK) and retries another snapshot with the same LOG.
  3. `zpool add` without `-f` refuses a device that is part of an exported pool. So the second run fails at its log step, after a new clone and a new rewrite.

  The cleanup text says "A log device added to the pool leaves with it", but not that LOG needs `zpool labelclear` before it is used again.
- **Fix.** Run the reads and refusals of the holds and members steps before the log is added: finding the members, the blocking holds, the orphans and the root. Or else add `labelclear` to the cleanup text.
- Confidence: medium-high on `zpool add`'s refusal of an exported pool's device.

**D8. `skyzfsd clone`'s exit 1 is read as a refusal (`restore/system.rs:491-495`).** It does not block.
- `skyzfsd`'s 1 is "anything not named below" (`cli.rs:552-553`), which includes an object-storage or I/O error.
- The agent turns it into its own 5, "refused", with the comment "skyzfsd's refusals (status 1) say what to do". A transient error is then reported to automation as a premise refused.
- **Fix.** Map 1 to Failed. Or else say in the help that `restore`'s 5 includes `skyzfsd clone`'s errors.

### Suggestions and nits

- **S1. Test `restore::command::execute`.** No test calls it (`restore/command.rs:147`), and the restore rig still drives the stand-in.
  - So any one of its refusals can be removed with every test green: a work directory that is not empty, a log that is not fully allocated, an imported pool name.
  - The first two need no kernel.
- **S2. Pin the group from the clone line to the labels.** The plant `labels::configuration(areas, u64::MAX)` in place of `r.group` (`restore/run.rs:320`) survives. So a restore that reads the labels at the wrong group passes every test.
  - The group is the input that decides the refusals at 20, 25 and 35.
  - A run test whose fake clone has labels that differ between two groups would pin it.
- **S3. Mount points under the altroot.** libzfs prints a mount point with the altroot in front, even with `-p`.
  - On a kernel, every member with a local `mountpoint` therefore reads as different from the manifest, and gets a `zfs set -u mountpoint` of the same value. That is harmless (`-u`, and `canmount=off`).
  - But the fake's `local` (`restore/fake.rs:393-396`) returns the stored value, so the unit tests count fewer sets than a kernel run will.
  - `strip_altroot` (`restore/plan.rs:296`) is used only by tests. Either use it for `mountpoint` in `local`, or remove it and say why.
- **S4. A test of the launcher in a namespace.** No workflow runs the launcher yet: the trials run the tool in their own chroot, and the restore rig drives the stand-in. The description says so under "Not done", and the reguid rig's switch to the launcher is testing's.
  - So the tool has never run with no capability. Its green trials at 6c0f3f7 say nothing about the launcher.
  - The description also says that this container has "no namespaces with mounts". Mine had them, and the launcher ran (below).
  - An ignored test that runs the launcher as root with a probe as the tool would pin the steps without the reguid rig: what the probe sees, its five capability sets and `no_new_privs`, PID 1, and D5's descriptor.
- **S5. The launcher's root tmpfs has no size** (`main.rs:363-368`, `mode=0755` only), so the default is half of RAM, and the tool is uid 0, its owner. It holds two small files; give it a size, as the base and staging tmpfs have.
- **N1. The clone line (`restore/system.rs:238-261`, `:497-498`).** `clone_line` searches all of stdout and takes the first occurrence of the phrase.
  - Today `skyzfsd` prints one line on stdout, and its warnings go to stderr. Still, a `--dir` path that contains "the pool's transaction group 5" would be read first.
  - Searching only the line that starts with `cloned `, and refusing a second occurrence, would close that.
- **N2. Imported leaves (`restore/system.rs:595-605`, `:276-298`).** Each of these reads as `None`, and then every restore on that node is refused:
  - a leaf that is a file;
  - a leaf whose path no longer exists;
  - a path with a space, which is cut at the first word.

  That is conservative, but it belongs in the description's list of conservative readings.
- **N3. Signals to the tool.** As PID 1 of its namespace, the tool receives from outside it only `SIGKILL`, `SIGSTOP` and signals it handles.
  - A `SIGTERM` that I sent to the tool's host PID was dropped here, and the tool went on.
  - The agent's limit sends `SIGKILL`, and a kill of the launcher reaches the tool through `PR_SET_PDEATHSIG`. So only a person's `kill PID` of the tool is affected.
  - One line in the module doc would say so.
- **N4. The death signal's race.** `pre_exec` sets `PR_SET_PDEATHSIG` but does not then check that `getppid()` is still the launcher. A launcher killed between the fork and that call leaves the tool running.
  - The window is a few system calls, and the agent's group kill covers it.
  - The usual pattern adds the check and exits.
- **N5. Two plants that survive are second guards.**
  - `zfs set` without `-u` in the properties step: `canmount=off` already keeps every member unmounted.
  - An `unmount_early` that unmounts nothing: it serves only the rig's early-mount control.

  Neither is a defect. The tests do not see either guard alone.
- **N6. The description predates f537b71.** Its list of the launcher's seven steps still says step 6 drops `CAP_MKNOD` and `CAP_SYS_ADMIN`, it names no PID, network or IPC namespace and no fork, and its test table gives the launcher 1 test where 6c0f3f7 has 5. A reader who reads it cold reads the old launcher.

### (a) The launcher at 6c0f3f7, run here

I built `skyzfs-reguid-launch` at 6c0f3f7 and ran it as root in this container, with small static programs in place of `skyzfs-reguid` that report what they see.
- **Files.** The probe saw exactly `/reguid`, `/config` and `/dev/{clone,random,urandom}`.
  - The nodes had the major and minor numbers given, and the modes were 0500, 0400, 0600, 0444 and 0444.
  - It saw no `/proc`, `/sys`, `/etc` or host `/dev`.
  - The environment was empty.
- **Privileges.** The tool was PID 1 (parent 0) and uid 0. Its effective, permitted, inheritable, bounding and ambient sets were all empty, and `no_new_privs` was 1. `mknod`, `mount` and `chroot` failed with `EPERM`.
- **Processes and sockets.**
  - `kill(-1, 0)` found no process.
  - A host listener on an abstract Unix socket accepted a connection from the host, and refused the same connection from the tool.
- **Lifetime.**
  - With `SIGKILL` sent to the launcher alone, the tool was gone a second later.
  - With `SIGKILL` sent to the tool, the launcher ended with 137 and printed `launch\tfailed\tthe tool: ended by signal 9`.
- **Failures.** A symlink as the tool gave exit 3 with the `launch\tfailed` line (`ELOOP`), and a relative CONFIG gave the usage line and exit 2.
- **The gap.** A descriptor inherited by the launcher reached the tool (D5).

So the tool can open the clone and nothing else by a path of its own, and it reaches no host process or abstract socket, except through an inherited descriptor. The trials still run the tool in their own chroot, as the README says.

### (b) Refusals after a change

- **The rewrite's refusals.** These come after `skyzfsd clone` has pinned and cloned the snapshot and `serve` is running:
  - the cut inside a `reguid`, `attach` or `detach` (groups 20, 25 and 35);
  - the clone among the imported leaves;
  - labels of another pool.

  "Nothing was imported" is true. The cleanup text names the served clone and says it stays pinned until M3.7. Stated.
- **The holds and members refusals** come after the log is added (D7). Not stated.
- **Everything from the aside step on** changes only the clone. A failure there ends with the cleanup text, and the next run is refused by the work directory and by the pool name. I found no order in which a crash leaves a state that the next run takes for something else.

### Plants

Each plant was made alone in a scratch copy at 2032ae6, whose restore code is that of 6c0f3f7. I ran `cargo test -p skyzfs-agent --lib` and then reverted the plant.

| plant | caught by |
|---|---|
| tool report: no check of `import`'s name | `a_run_of_the_tool_is_read_strictly` |
| tool report: no check of the new GUID | the same |
| tool report: any exit status accepted | the same |
| tool report: no check of the empty lists | the same |
| tool report: a log named and not removed accepted | the same |
| rewrite: the clone among imported leaves not refused | `a_restore_is_refused_before_the_import_where_the_clone_could_be_another_device` |
| rewrite: a leaf with no number not refused | the same |
| rewrite: labels of another pool not refused | `a_restore_is_refused_where_the_labels_are_of_another_pool` |
| rewrite: a new GUID equal to the pool's not refused | **survives** (the tool refuses it too) |
| rewrite: labels read at `u64::MAX`, not the cut's group | **survives** (S2) |
| members: no `canmount=off` | `a_restore_puts_the_pool_at_t_and_mounts_nothing_before_its_mount_step`, `each_control_of_the_rig_shows_in_the_result` |
| `unmount_early` unmounts nothing | **survives** (N5) |
| properties: `zfs set` without `-u` | **survives** (N5) |
| holds: an unknown held snapshot not blocking | `holds_of_other_tags_block_only_what_the_restore_destroys`, and a run test |
| holds: `@t` itself blocking (`>=`) | the same, and three run tests |
| properties: quota and the like inherited | `properties_are_made_those_of_the_manifest_both_ways`, and two run tests |
| properties: `canmount` not left to the mount step | `properties_are_made_those_of_the_manifest_both_ways` |
| aside: shallowest first | `members_go_aside_deepest_first_to_free_names`, and three run tests |
| destroys: a dataset beneath another destroyed again | `what_is_not_kept_is_destroyed_shallowest_first_once`, and a run test |
| renames: deepest first | `members_come_back_parents_first`, and three run tests |
| members: the root's `@t` off the pool's root accepted | `a_restore_without_the_roots_snapshot_on_the_root_is_refused` |
| members: orphans accepted in a restore | `a_member_whose_parent_is_missing_refuses_a_restore_and_not_a_browse` |
| mount order reversed | `the_mount_step_mounts_parents_first_after_those_that_do_not_mount` |
| clone line: `+812` or `812x` read as a number | `the_clone_line_names_its_group` |
| browse imported read-write | `the_commands_on_the_machine_are_those_the_restore_names` |

### Follow-ups

- **#223 (abbfe0d).**
  - The counts are pinned exactly (324 and 37).
  - `UnsyncedFirst`'s doc is reworded.
  - Trial X is in `trials.sh`. Another process holds the device with `O_EXCL`, and the judge requires exit 1, every resolver line `open: Device or resource busy`, a failed import and the clone's hash unchanged. It passed on both 26.04 images at 2032ae6.
  - The README names case O and case X.
  - The GUID is read as decimal, and case G checks `010` and `0008`.
- **#227 (2761750).**
  - S-a, S-b and N3 have their tests.
  - `staging_left` keeps regular files only, and a test has a directory of the staging name.
  - The doc changes of N1 are in.
  - The corrections N2 and N4 are in the description.

### Gates

These ran on rustc and clippy 1.100.1, the current stable.
- **fmt and clippy.**
  - At 2032ae6: `cargo fmt --check` is clean. `cargo clippy --workspace --all-targets -- -D warnings` is clean plain, with `skyzfsd/test-hooks,skyzfs-local/test-hooks`, with `skyzfs-ublk-sys/control-test-program`, and for `skyzfs-agent-cli` with `test-hooks`.
  - At 6c0f3f7: `cargo fmt --all --check` is clean, and clippy `-D warnings` is clean for `skyzfs-reguid-launch`, the only crate whose code changed.
- **Docs.** `cargo doc --no-deps` with `-D warnings` is clean for `skyzfs-agent` at 2032ae6, and for `skyzfs-reguid-launch` at both heads.
- **Tests.**
  - `skyzfs-agent`: 426 passed.
  - `skyzfs-nvlist`: 38 passed and 1 ignored.
  - `skyzfs-agent-cli`: 8 passed.
  - `skyzfsd`'s library: 213 passed.
  - `skyzfs-reguid-launch` at 6c0f3f7: 5 passed.
  - For lack of disk, I did not run `skyzfsd`'s integration tests or the whole workspace here. CI's `test` job runs them.
- **Unwrap and formats.** I found no `unwrap()`, `expect(` or `panic!` outside tests in the new code. The one index into a map (`restore/run.rs:702`) comes after a `contains_key` filter. The new formats are the tool's report and the clone line, and both are read strictly. The manifest's version is unchanged.

### CI

**At 6c0f3f7, as of 14:04 UTC: not complete.** The runs began at 13:50, and of 52 check runs, 21 had passed, 4 were skipped as designed, 8 were running and 19 were queued. None had failed. What I read:
- **The reguid trials** passed on 26.04 and 26.04-arm, both in the pull request's run ([47347768944](https://github.com/skyzfs/skyzfs/actions/runs/47347768944)) and in the push's.
  - On 26.04, cases A, E, G, N, R, P and M ended 0, and I, L, O and X ended 1, as the judge expects.
  - The trials run the tool in their own chroot, not through the launcher (S4).
- **The control rig** passed on 24.04 and 26.04-arm ([47347768975](https://github.com/skyzfs/skyzfs/actions/runs/47347768975)), and its table's judge passed with no kernel.
  - The binding's 11 kernel tests passed on each image.
  - The `ctl_` lines read FAIL, which is what a control should read.
  - 26.04 was still running.
- **Node B's record** on 26.04 passed.
- **The logic jobs with no kernel** passed: the agent rig's, the restore rig's stand-in, the cut daemon's and the cache rig's.
- **Still to come:** `ci`'s lint and test, `unit-arm64`, coverage, e2e and k3s; the daemon rig, the replay rig through `skyzfsd`, and the record through `skyzfsd`; and the restore rig on node B.
- **`skyzfs-ci` on the push** ran its gate and skipped lint, test and `unit-arm64`, since a pull request is open.

**At 2032ae6** the runs ended at 13:51, when the new push cancelled them.
- 59 had passed, 5 were skipped, and 5 were cancelled: the daemon rig on all three images, the agent rig's job k, and the replay rig through `skyzfsd` on 24.04. So the daemon rig never completed at 2032ae6.
- Before that, these had passed:
  - the trials on both 26.04 images, case X with them;
  - the control rig on three images;
  - node B's record and restore on the stand-in;
  - the record through `skyzfsd` on three images;
  - lint, test, `unit-arm64`, coverage, e2e and k3s.

The verdict does not wait on CI. The blocking findings stand whatever the rigs say, and "can merge" needs a green head after they are settled.

---
_Generated by [Claude Code](https://claude.ai/code)_
