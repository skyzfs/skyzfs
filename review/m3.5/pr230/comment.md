## Review of #230 at 2032ae65e1a7eb667043902c0210bc23c7ceb0bf

This review covers the 13 commits from c2e5c93 to 2032ae6 (one of them a merge of `zfs-topology`), on `zfs-topology` at 6281974 (`git diff 6281974...2032ae6`). I formed my view from the code and design §5.4 before I read the description.

**Verdict: this cannot merge yet. Four findings block: D1, D2 and D4, and D3, which needs the lead's ruling first. CI was not complete at @@TIME@@ UTC.** The launcher, the reader of the tool's report, the label refusals and the follow-ups to #223 and #227 hold up. The four blocking findings are all in the restore's dataset steps. The other reviewer raised all four inline; I checked each against the code and agree, and for D3 and D4 the fix needs more than its finding says.

- **(a) Isolation.** The launcher does what the §5.4 bullet asks. This container does allow a private mount namespace, so I ran the launcher here with a static probe in place of the tool (below).
- **(b) Step order.** No crash leaves a state that the next run misjudges: every run refuses a work directory that is not empty, and a pool name that is imported. Refusals do come after changes, though: after the pin and the served clone (known and stated), and after the log device was added to the clone (D6, not stated).
- **(c) The clone line.** The reader is strict. Older line forms fail with a message that names an older `skyzfsd`. Two small gaps: a duplicated phrase is taken at its first occurrence, and the whole of stdout is searched (N1).
- **(d) Conservative readings.** No `-f`, the pool-name rule and holds are conservative, as stated. The reading of local properties is not conservative (D4). Refusing every restore on a node where any imported leaf is a file is conservative but not stated (N2).
- **Follow-ups to #223 (abbfe0d) and #227 (2761750).** All done as described.
- **Plants.** @@PLANTS_SUMMARY@@
- **Gates.** All clean on rustc 1.100.1 (details below).

### Defects, most severe first

**D1 (blocks). A received copy of a member's `@t` can take the member's place (`restore/plan.rs:117`).** This is the other reviewer's [r4800400906](https://github.com/skyzfs/skyzfs/pull/230#discussion_r4800400906), and I agree with it.
- `zfs send | zfs receive` keeps a snapshot's GUID: the received snapshot gets the stream's `toguid`, which is how an incremental receive finds its base. `by_guid` is collected from every snapshot of the pool, and a GUID found twice keeps the last one listed.
- **Scenario.** After *t*, someone runs `zfs send pool/a@t | zfs receive pool/zcopy`, and the cut is taken later. `zfs list` gives `pool/zcopy@t` after `pool/a@t`, so member `a` is found on `zcopy`. The restore moves `zcopy` aside and destroys the real `pool/a` (with `-r`, so its snapshots older than *t* go too). It then renames `zcopy` to `a`, rolls it back, and reports success. The content at *t* is the same bytes, but `a`'s own history and its dataset GUID are gone from the restored pool, and nothing says so.
- **Fix.** Refuse, before any change, when a member's `@t` GUID is on more than one snapshot, and name both. The manifest records each member's dataset GUID (`manifest.rs:84`), and the restore never reads it. Matching on that GUID alone is not enough, though: after `zfs promote` of a clone made after *t*, the member's `@t` really is on another dataset, and the restore handles that case correctly today. So use the dataset GUID to break a tie, if at all, and refuse what is still ambiguous.
- Confidence: high on the code path. The GUID that a receive keeps is ZFS's documented behaviour. I did not run ZFS here.

**D2 (blocks). The properties step inherits `filesystem_count` and `snapshot_count` (`restore/plan.rs:282-290`, read by `restore/system.rs:369`).** This is the other reviewer's [r4800401961](https://github.com/skyzfs/skyzfs/pull/230#discussion_r4800401961), and I agree with it.
- The publisher's own docs say that `zfs get -s local` lists both counters once a limit is set on the dataset or above it, since libzfs gives them the source `local` (`zfs/cli.rs:2063-2077`, `COUNTERS` and `carried`, from Codex on #157). The publisher therefore leaves them out of the manifest.
- The restore reads the clone with the same command and filters nothing. Each counter is then "local on the clone, not in the manifest", and is inherited. `zfs inherit` refuses a read-only property, so the restore of any pool that has a `filesystem_limit` or a `snapshot_limit` anywhere fails at the properties step. By then the aside, destroys and renames have run.
- The same gap means that `skyzfs:assist`, which the publisher also leaves out, is inherited on the restored pool's root. That is probably what is wanted, but the docs should say so.
- **Fix.** Filter the restore's reading through the publisher's `carried`, and test a dataset with a limit.
- Confidence: high on the code path. The premise that `-s local` lists the counters rests on the project's own reading of libzfs.

**D3 (blocks; needs the lead). The space limits of *t* are set before the rollback (`restore/run.rs:669-671`, `restore/plan.rs:276-291`).** This is the other reviewer's [r4800401272](https://github.com/skyzfs/skyzfs/pull/230#discussion_r4800401272). I agree with it, and the fix needs more than it says.
- The order follows design §5.4 ("makes their locally set properties those of the manifest, and only then rolls each back") and the ruling of 2026-12-03 in the M3 notes. So it is a question for the lead and not the author's error.
- In OpenZFS's set checks, `refquota` below the dataset's referenced bytes, or below its `refreservation`, is `ENOSPC` ("size is less than current used or reserved space"). The same holds for `quota` against the directory's used bytes or its `reservation`. A `reservation` or `refreservation` larger than the space available is `ENOSPC` too.
- **Scenario.** At *t* a file system has `refquota=1G`. After *t* the operator raises it to 4G and writes 2G, then the cut is taken. The restore's `zfs set -u refquota=1G` fails on the clone, which still references 2G. The run ends Failed after the aside, destroys and renames. A quota that was raised because it filled up, and then a restore to before the raise, is an ordinary sequence.
- **Moving the step after the rollback is not enough on its own.** Properties are not rolled back, so the clone still has the cut's `refreservation`. If that is 2G and *t*'s `refquota` is 1G, the set fails for that reason as well. Setting in key order (`quota`, `refquota`, `refreservation`, `reservation`) does not help.
- **A fix that works in every order.** In the properties step, set the four to `none`; that always succeeds, and mounts nothing. After the rollback, set *t*'s values, quotas before reservations. *t*'s own values held together at *t*, and after the rollback the datasets are as they were at *t*. A test should cover a quota raised and then filled between *t* and the cut, and a reservation lowered over the same span.
- Confidence: high that the order fails in the scenario, by my reading of OpenZFS 2.4's checks. Not run here.

**D4 (blocks). The clone's local properties are read one line at a time (`restore/system.rs:369-380`).** This is the other reviewer's [r4800402329](https://github.com/skyzfs/skyzfs/pull/230#discussion_r4800402329), and I agree with it. I also add the forged case, which is the worse of the two.
- **A value with a newline.** The publisher carries such a value: design §5.4 and `zfs/cli.rs:168-180` read it in two passes, with a fallback that reads one value at a time. The restore fails on the continuation line ("a value with a newline"), after the aside, destroys and renames. So a snapshot that published fine cannot be restored. The description's "A line with no tab fails" states the failure, but not that the publisher accepts these values.
- **A continuation line with a tab forges a property.** `local.insert` overwrites without a check, and user properties are listed after the native ones. Scenario: at *t*, `compression=lz4` and `com.x:note=a`. After *t*, someone sets `compression=gzip` and `com.x:note=$'a\ncompression\tlz4'`. On the clone the reader gets `compression=lz4` (forged over the real `gzip`) and `com.x:note=a`. Both equal the manifest, so neither is set, and the restore reports done with `compression=gzip` and the forged note left in place. That needs nothing more than write access to one user property. It is the class of forged line that N2 of #157's review closed for the publisher.
- **Fix.** Read the clone with the publisher's two-pass reader (`parse_pairs`, `match_values` and the one-value fallback), filtered as in D2.
- Confidence: high, from the code.

**D5. Removal in name order trips on clones (`restore/plan.rs:235-245`).** This is the other reviewer's [r4800401602](https://github.com/skyzfs/skyzfs/pull/230#discussion_r4800401602), and I agree with it. It does not block in my view: the run fails loudly, and the clone is scratch.
- **Scenario.** `pool/x`, `pool/x@s` and a clone `pool/y` of it are all made after *t*. `zfs destroy -r pool/x` refuses while `pool/y` depends on `x@s`, and `x` sorts first.
- A related case: a member that is a clone of a dataset whose `@t` was destroyed after *t*. That dataset is then not a member, and its removal fails the same way. `-R` is not the fix there, since it would destroy the member.
- **Fix.** Order the removals by origin as well as by depth. Before any change, refuse a kept member whose origin is a dataset to be destroyed.

**D6. The holds and members refusals come after `zpool add POOL log LOG` (`restore/run.rs:636-646`, `:414-426`).** It does not block.
- The description's table says the holds step refuses "before any change". By then, though, the log device on the host has been labelled as part of the clone pool, and the clone's own holds have been released.
- **Scenario.** A restore is refused for another tag's hold. The operator follows the cleanup text (export, stop the server, remove WORK) and retries another snapshot with the same LOG. `zpool add` without `-f` refuses a device that is part of an exported pool, so the second run fails at its log step, after a new clone and a new rewrite. The cleanup text says "A log device added to the pool leaves with it", but not that LOG needs `zpool labelclear` before it is used again.
- **Fix.** Run the reads and refusals of the holds and members steps (find the members, the blocking holds, the orphans, the root) before the log is added. Or else add `labelclear` to the cleanup text.
- Confidence: medium-high on `zpool add`'s refusal of an exported pool's device.

**D7. `skyzfsd clone`'s exit 1 is read as a refusal (`restore/system.rs:491-495`).** It does not block.
- `skyzfsd`'s 1 is "anything not named below" (`cli.rs:552-553`), which includes an object-storage or I/O error. The agent turns it into its own 5, "refused", with the comment "skyzfsd's refusals (status 1) say what to do". A transient error is then reported to automation as a premise refused.
- **Fix.** Map 1 to Failed. Or else say in the help that `restore`'s 5 includes `skyzfsd clone`'s errors.

### Suggestions and nits

- **S1. Test `restore::command::execute`.** No test calls it (`restore/command.rs:147`), and the restore rig still drives the stand-in. So its refusals of a work directory that is not empty, of a log that is not fully allocated, and of an imported pool name can each be removed with every test green. The first two need no kernel.
- **S2. Mount points under the altroot.** libzfs prints a mount point with the altroot in front even with `-p`. On a kernel, every member with a local `mountpoint` therefore reads as different from the manifest and gets a `zfs set -u mountpoint` of the same value. That is harmless (`-u`, and `canmount=off`), but the fake's `local` (`restore/fake.rs:393-396`) returns the stored value, so the unit tests count fewer sets than a kernel run will. `strip_altroot` (`restore/plan.rs:296`) is used only by tests. Either use it for `mountpoint` in `local`, or remove it and say why.
- **S3. A test of the launcher in a namespace.** The description says that this container has "no namespaces with mounts". Mine had them, and the launcher ran (below). An ignored test that runs the launcher with a probe in place of the tool, and checks what the probe sees, would pin the seven steps without the reguid rig.
- **N1. The clone line (`restore/system.rs:238-261`, `:497-498`).** `clone_line` searches all of stdout and takes the first occurrence of the phrase. Today `skyzfsd` prints one line on stdout, and its warnings go to stderr. Still, a `--dir` path that contains "the pool's transaction group 5" would be read first. Searching only the line that starts with `cloned ` and refusing a second occurrence would close that.
- **N2. Imported leaves (`restore/system.rs:595-605`, `:276-298`).** A leaf that is a file, a leaf whose path no longer exists, or a path with a space (cut at the first word) reads as `None`, and every restore on that node is refused. That is conservative, but it belongs in the description's list of conservative readings.
- **N3.** The isolation is of opens by path, which is what the bullet asks. The tool keeps root's other capabilities and shares the host's PID and network namespaces, so it is not a sandbox against the tool itself. That fits the threat (libzpool opening the original's devices by path), but one sentence in the launcher's docs would stop a reader from taking it for more.

### (a) The launcher, run here

I built `skyzfs-reguid-launch` at the head and ran it as root in this container, with a small static program in place of `skyzfs-reguid` that reports what it sees.
- **Files.** The probe saw exactly `/reguid`, `/config` and `/dev/{clone,random,urandom}`, with the major and minor numbers given and modes 0500, 0400, 0600, 0444 and 0444. It saw no `/proc`, `/sys`, `/etc` or host `/dev`, and only file descriptors 0 to 2.
- **Environment and privileges.** The environment was empty, `no_new_privs` was 1, and `CAP_SYS_ADMIN` and `CAP_MKNOD` were gone from every set. `mknod` and `mount` failed with `EPERM`.
- **What the tool can still do.** `chroot` succeeded, since `CAP_SYS_CHROOT` is kept, but with the old root detached and removed it reaches nothing more.
- **Effect on the host.** The launcher mounts its tmpfs over the temporary directory inside the namespace only. The host's own was untouched afterwards.
- **Failures.** Each of these gave exit 3 and a `launch\tfailed\tSTEP: ...` line:
  - a directory as the tool;
  - a symlink as the tool (`ELOOP` from the `O_NOFOLLOW` open);
  - a dynamically linked tool, whose loader is not in the new root.

  A relative CONFIG gave the usage line and exit 2.

That is the bullet "The offline session can open the clone and nothing else", for opens by path. The trials still run the tool in their chroot, as the description says.

### (b) Refusals after a change

- **The rewrite's refusals.** The cut inside a `reguid`, `attach` or `detach` (groups 20, 25 and 35), the clone among the imported leaves, and labels of another pool all come after `skyzfsd clone` has pinned and cloned the snapshot and `serve` is running. "Nothing was imported" is true. The cleanup text names the served clone and says it stays pinned until M3.7. Stated.
- **The holds and members refusals** come after the log is added (D6). Not stated.
- **Everything from the aside step on** changes only the clone. A failure there ends with the cleanup text, and the next run is refused by the work directory and by the pool name. I found no order in which a crash leaves a state that the next run takes for something else.

### Plants

Each plant was made alone in a scratch copy at the head, `cargo test -p skyzfs-agent --lib` was run, and the plant was then reverted.

@@PLANTS_TABLE@@

### Follow-ups

- **#223 (abbfe0d).**
  - The counts are pinned exactly (324 and 37).
  - `UnsyncedFirst`'s doc is reworded.
  - Trial X is in `trials.sh`: another process holds the device with `O_EXCL`, and the judge requires exit 1, every resolver line `open: Device or resource busy`, a failed import and the clone's hash unchanged. It passed on both 26.04 images.
  - The README names case O and case X.
  - The GUID is read as decimal, and case G checks `010` and `0008`.
- **#227 (2761750).**
  - S-a, S-b and N3 have their tests.
  - `staging_left` keeps regular files only, and a test has a directory of the staging name.
  - The doc changes of N1 are in.
  - The corrections N2 and N4 are in the description.

### Gates

These ran at the head, on rustc and clippy 1.100.1, the current stable.
- **fmt and clippy.** `cargo fmt --check` is clean. `cargo clippy --workspace --all-targets -- -D warnings` is clean plain, with `skyzfsd/test-hooks,skyzfs-local/test-hooks`, with `skyzfs-ublk-sys/control-test-program`, and for `skyzfs-agent-cli` with `test-hooks`.
- **Docs.** `cargo doc --no-deps` with `-D warnings` is clean for `skyzfs-agent` and `skyzfs-reguid-launch`.
- **Tests.**
  - `skyzfs-agent`: 426 passed.
  - `skyzfs-nvlist`: 38 passed and 1 ignored.
  - `skyzfs-reguid-launch`: 1 passed.
  - `skyzfs-agent-cli`: 8 passed.
  - `skyzfsd`'s library: 213 passed.
  - I did not run `skyzfsd`'s integration tests or the whole workspace here, for lack of disk; CI's `test` job runs them.
- **Unwrap and formats.** No `unwrap()`, `expect(` or `panic!` outside tests in the new code. The one index into a map (`restore/run.rs:702`) comes after a `contains_key` filter. The new formats are the tool's report and the clone line, and both are read strictly. The manifest's version is unchanged.

### CI at 2032ae6

@@CI@@

---
_Generated by [Claude Code](https://claude.ai/code)_
