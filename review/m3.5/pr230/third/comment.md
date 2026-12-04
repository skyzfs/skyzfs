## Third look at #230, head a808d58

**Verdict: not ready to merge.**

**What blocks the merge:** F1 and F2, and F3 unless the lead rules otherwise. CI is green at this head, but this is not a "can merge".

- **F1 blocks in my view.** It is the bot's finding r4804669666, and it holds. A `quota` or `refquota` removed with `zfs set quota=none` before *t* fails every restore of that pool at its last step. It has been there since the space limits were set at the rollback step, before this commit. I missed it in the earlier looks.
- **F2 blocks in my view.** A member whose received mount point is hidden by an explicit inherit, which is what `zfs receive -x mountpoint` leaves, can never be restored. The restore ends with exit 1 at its last step, every time, and the browse mounts it elsewhere than *t*. F2 needs the lead's ruling, because design §5.4 at 3aba22c names the `received` column as the source of the place.
- **F3 is the lead's call, and I would block on it.** A member whose `canmount` was received as `off` or `noauto` ends the restore with a local `canmount=on`, and mounted, though *t* did not mount it.
- **F4, F5 and F6 are low.**
  - F4: a trailing slash on a mount point fails the restore at its last step.
  - F5: the refusal before the log that the design gives for a received count limit is not built.
  - F6: the bot's finding r4804670109 holds. A volume with a local value that is not text stops the browse.
- **The fixes of R1 to R4 and S1 to S3 are in.** I checked each claim of the answer against the code. Two do not hold in full: "`-S` never refuses these limits" (F5), and "the received column ... a local value set after *t* does not hide it". That one is true, but it does not cover an explicit inherit (F2).
- **CI at this head:** green. All 70 check runs had ended by 19:31 UTC: 66 succeeded, 4 were skipped by design, and none failed. Details are under CI.
- **Testing's restore rig with the agent at a808d58:**
  - Run 47401868700 is green.
  - Run 47405615872 ended with exit 1. Its received member has count limits. As I read the run, the failure is the rig's, but it needs testing's and the lead's look (see Testing's rigs).

**What I read:**
- the commit a808d58 on 238b932;
- design §5.4 on `zfs-topology` at e02b081, which includes the lead's 403792a, bf65f60, d8cd9e5, 2719104 and 3aba22c;
- the answer to the last look, and the bot's review of a808d58;
- OpenZFS 2.2.2 and 2.4.1:
  - `libzfs_util.c`, `libzfs_dataset.c`, `libzfs_sendrecv.c`, `libzfs_changelist.c` and `zfs_namecheck.c`;
  - in the module, `zfs_ioctl.c`, `dsl_prop.c`, `dsl_dir.c` and `spa.c`.

### Defects

**F1. A `quota` or `refquota` set to `none` locally at *t* fails every restore at its last step.** The bot's r4804669666.
- Blocking in my view: `zfs set quota=none` is the only way to remove a quota without `-S`, and it leaves a local value.
- Certainty is high on the source. On the fake, a manifest `quota` and `refquota` of `0` on `tank/a` gave the calls `set -u quota 0 new/a` and `set -u refquota 0 new/a`, which the fake accepted. Not run on a kernel.

*Where.* `plan.rs:113` puts the manifest's value as it is, `Put::Set(v)`, and `run.rs:717` runs `zfs set -u quota=V`.

*ZFS.*
- The take reads the local properties with `zfs get -H -p -s local` (`zfs/cli.rs:2095-2108`).
- With `-p`, libzfs prints a quota or reservation of 0 as `0`, not `none` (`zfs_prop_get`, `libzfs_dataset.c:2797-2807`), and keeps its source as local. A dataset whose quota was removed with `zfs set quota=none` therefore has `quota` `0` in the manifest.
- libzfs refuses `zfs set quota=0` and `refquota=0` with "use 'none' to disable quota/refquota". This is in `zprop_parse_value`, `libzfs_util.c:1826-1834` in 2.4.1 and `:1676-1681` in 2.2.2.
- A `reservation` or `refreservation` of 0 is accepted. A count limit with no limit reads `none`; a count limit of 0 is a real limit, and `zfs set` accepts it.

*Scenario.*
- At *t*, `tank/a` once had a quota, removed with `zfs set quota=none`. The manifest holds `quota` `0`.
- The restore runs every step, then the put `set quota=0` is refused. It ends with exit 1, "1 of the members' limits could not be put back after the rollback, each left at none: ...", and nothing is mounted. A retry ends the same way.
- The restore itself leaves such values. A limit set after *t* that the manifest lacks stays a local `none`, which reads `0`: the rig's `info_local_accepted` shows `skzr/a/b: ... quota=0` on a kernel. A snapshot published from a restored pool therefore carries `quota` `0`, and restoring that snapshot fails.
- The fake accepts `0`, so no test shows this.

*Fix.* Write `none` for a `quota` or `refquota` of `0` in `limit_plan`. Better, since the members step has already left it `none`, put nothing for it. Then add the rule to the fake.

**F2. A received mount point hidden by an explicit inherit is taken as the member's place.** Such a pool cannot be restored, and its browse mounts the member elsewhere than *t*.
- Blocking in my view, pending the lead's ruling.
- Certainty is high on the OpenZFS behaviour, from the sources above. I did not run it on a kernel. I showed the effect on the fake, with its `zfs_places` override standing in for the inherited mount point.
- New at a808d58: at 238b932 the restore used ZFS's own mount point.

*Where.* `plan.rs:736-739` takes `local.get("mountpoint").or_else(|| received.get(name))`. `received` comes from `Ops::received_mountpoint` (`system.rs:967`), which reads the `received` column alone. It is used by the restore's mount step (`run.rs:802-811`) and by the browse (`run.rs:964-976`).

*ZFS.*
- `zfs receive -x mountpoint` keeps the stream's value as the received value, then forces an explicit inherit.
  - For an inheritable property, libzfs leaves the value in `recvprops` and adds the name to the list of excluded properties. `zfs_setup_cmdline_props` says this is done by "forcing an explicit inherit on the destination so the effective value is not the one we received from the send stream". Only a property that cannot be inherited is taken out of `recvprops`.
  - The kernel (`zfs_ioc_recv_impl`) sets the received properties first, then the excluded ones with `ZPROP_SRC_INHERITED`. On a dataset with received properties, that writes the `$inherit` entry.
  - A plain `zfs inherit mountpoint` on a dataset with a received value does the same.
- The `received` column is read with `DSL_PROP_GET_RECEIVED`, which does not look at `$inherit`. It still shows the stream's value.
- ZFS mounts the dataset at its inherited place: the parent's mount point and its own name.
- `-x mountpoint` is the usual way to keep a received dataset from mounting over the sender's paths.

*Scenario: the restore.*
- Node A's `tank/c` was received with `-x mountpoint` from a stream that carried `/recv/c`. At *t* and at the cut, it mounted at `/tank/c`. The manifest has no local `mountpoint` for it.
- The restore runs every step through the rollback, the log device's step included.
- At the mount step, `member_places` gives `/recv/c` and `zfs get mountpoint` gives `/new/c`. The check at `run.rs:821` ends the restore with exit 1. On the fake, with the log device added and every step up to the rollback made, the message was:
  > 1 of the members would mount elsewhere than their place, and nothing was mounted: tank/c (its place /recv/c, ZFS's /new/c)
- Every retry ends the same way. Only a control (`--skip`) gets past the check.

*Scenario: the browse.*
- The same member's `@t` is mounted read-only at `<altroot>/recv/c`, not at `<altroot>/tank/c`, where *t* had it. On the fake, `new/c@t` was mounted at `/alt/recv/c`.
- Where `/recv/c` falls under another member's read-only snapshot mount, the browse fails as testing's first run did: "no place at ...: Read-only file system".

*Fix.*
- Read `zfs get -H -o value,received,source mountpoint`, and take the received value only where the source is `received`.
  - Take it also where the source is `local` and the manifest has no local value: a `zfs set` after *t* removed any `$inherit`, and the properties step's `inherit -S` returns the received value.
  - Where the source is `inherited` or `default` while a received value exists, the place is the parent's.
- In the restore, after the properties step, this is what ZFS will do, so the check agrees.
- The sentence in design §5.4 needs the same qualification.
- The fake has no `$inherit`, so its `value()` (`fake.rs:142`) and its received column cannot differ, and no test can show this. A set of explicitly inherited names in the fake would.
- Recording the source at the take, as well as the received value, would make *t*'s place exact. The design already defers recording the received `mountpoint` to after M3.

**F3. A received `canmount=off` or `noauto` becomes a local `canmount=on`, and the member is mounted though *t* did not mount it.**
- The lead's call. I would block, because the restore reports done with a property and a mount that *t* did not have.
- Certainty is high on the code. The fake shows it.

*Where.*
- `run.rs:788-798` takes the manifest's `canmount`, else `on`, and `run.rs:866` sets that value locally on every filesystem member.
- In the browse, `plan.rs:766-779` mounts a member where the manifest's `canmount` is `on` or absent.

*Scenario.*
- A replica's container dataset, `tank/data`, was received with `canmount=off` and `mountpoint=/data`. Its children mount at `/data/x`. At *t*, `tank/data` was not mounted.
- The members step sets `canmount=off` locally, as its guard. The mount step then sets `canmount=on` locally, because the manifest has none, and mounts the dataset at `/data`. The children mount beneath it.
- From then on:
  - new files in `/data` go into `tank/data`;
  - `zfs get canmount` reads `on`, `local`;
  - every later import mounts the dataset.
- The browse mounts `tank/data@t` as well.
- On the fake, `new/c`, with a received `canmount=off`, ended with a local `canmount=on` and mounted at `/alt/new/c`. The browse mounted `new/c@t` at `/alt/tank/c`.

*Against the design.*
- Design §5.4 makes the local properties those of the manifest "both ways", with `zfs inherit -S` for what the manifest lacks. What is mounted is "the snapshot's membership, at its names and with its properties of *t*".
- The design's limit, "recording the received `mountpoint` and `canmount` in the manifest at the take ... is not done in M3", is about a value changed between *t* and the cut. Here the cut holds the same received value as *t*, and the restore overrides it.
- The rig's `info_local_accepted` records the earlier ruling, which accepted a local `canmount=on` that *t* lacks. That ruling covered members whose value in force was `on`.

*Fix.*
- At the mount step, where the manifest has no `canmount`, run `zfs inherit -S canmount`. It returns the received value, else the default `on`. Then mount by the value in force.
- The browse reads the received `canmount` as it reads the received mount point, with F2's rule on the source.

**F4. A mount point with a trailing slash fails the restore at its last step.** Low. Certainty is high on the source. Not run on a kernel.
- *Where.* `plan.rs:750` joins a child's place as the parent's place, less its trailing `/`, then `/` and the child's name. ZFS joins it literally.
- *ZFS.*
  - `zfs set mountpoint=/srv/a/` is accepted, and nothing normalizes the value: `mountpoint_namecheck` says "Extra slashes are OK".
  - libzfs `zfs_prop_get` (`libzfs_dataset.c:2697-2756`) gives an inheriting child the source's value, a `/` and the relative path, with a special case only for a source of `/`. The child reads `/srv/a//b`.
- *Scenario.*
  - At *t*, `tank/a` has the local mount point `/srv/a/`, and `tank/a/b` inherits it.
  - At the mount step, the place of `tank/a/b` is `/srv/a/b` and ZFS's is `/srv/a//b`.
  - The restore ends with exit 1 after every step. On the fake, with the override: "tank/a/b (its place /srv/a/b, ZFS's /srv/a//b)".
  - The browse is not affected, since the kernel mounts either spelling at one directory.
- The fake derives the mount point with the same trimming, so it cannot show this.
- *Fix.* Compare the places after collapsing repeated slashes and dropping a trailing one.

**F5. The design's refusal before the log for a received count limit is not built, and one narrow case fails at the last step.** Low. Certainty is high on the source, and the case is uncommon.
- *Where.*
  - `plan.rs:106-122` returns every limit with a received value, whether or not the members step changed it.
  - Nothing before the log checks a received count limit. Design §5.4 says: "a member whose received count limit `-S` does not revert is refused before the log device is added".
- *ZFS.*
  - `zfs inherit -S filesystem_limit` reaches `zfs_prop_set_special` with the dummy value 0. That is not `UINT64_MAX`, so it calls `dsl_dir_activate_fs_ss_limit` (`zfs_ioctl.c:2574-2587`).
  - `dsl_dir_actv_fs_ss_limit_check` returns ENOTSUP where `feature@filesystem_limits` is not enabled (`dsl_dir.c:666`). Where the feature is enabled but not active, the call activates it.
- *Scenario.*
  - A pool was created with that feature disabled (`zpool create -d`, or a `compatibility` file without it).
  - It holds a member whose stream carried `filesystem_limit=none`. That is the only received count limit such a pool can hold.
  - The members step records it and the rollback step returns it. `inherit -S` fails with ENOTSUP, and the restore ends with exit 1 at its last step, every time.
- The answer says that by the source `-S` never refuses these limits. That holds except here.
- Testing's run 47405615872 showed `inherit -S` of two received count limits working on a pool where the feature is active.
- *Fix.* Do not return a count limit whose received value is itself no limit, since there is nothing to give back. Otherwise build the design's check.

**F6. A volume whose manifest holds a local value that is not text stops the browse.** The bot's r4804670109. Low: such values are rare.
- Certainty is high on the code. On the fake, a local `example:backup` of the single byte 0xff on `tank/v` made the browse refuse before any mount: "the local property example:backup of tank/v is not text: zfs set cannot write it".
- *Where.* `plan::places` (`plan.rs:772-779`) calls `text_locals` on every member, volumes included, before it reads `canmount`.
- At 238b932, `places` skipped volumes before reading their properties. `member_places` still skips them.
- The restore refuses such a member by design, since it cannot write the value back. The browse writes nothing.
- *Fix.* Skip volumes in `places`, as `member_places` does.

### Suggestions

- **A test for a received limit hidden by a local `none` set after *t*.**
  - The members step records a received limit through `l.received.is_some()` (`run.rs:530`). Restrict that record to limits whose value limits (plant 03), and no test fails.
  - I ran the case as a scenario on the fake, and the head is right: the quota came back as the received 5G, with no local value.
- **Start the fake's clock far from 0.**
  - With the stall counted from 0 instead of from the wait's start (plant 08), every test passes, because the fake's clock starts at 0 (`fake.rs:226`).
  - On a host, `now_ns` is `CLOCK_MONOTONIC`, which counts from boot. Such a bug would fail every restore at the first slice in which `freeing` did not fall.
  - A start at 10^15 ns would catch it.
- **A limit set locally after *t* that the cut never received stays as a local `none`.**
  - The rig's `info_local_accepted` shows `skzr/a/b quota=0`. On the fake, a `snapshot_limit` of 5 set after *t* ends as a local `none`.
  - Its value is *t*'s, but its source is not, and a `quota` or `refquota` left so feeds F1 at the next restore.
  - The earlier ruling rested on the count limits not being inheritable. With `-S` they are, as the answer shows, so `inherit -S` would leave no local value.
- **`$inherit` is not in the manifest.**
  - A plain `zfs inherit` of a received property between *t* and the cut is not undone.
  - A received property that was explicitly inherited at *t*, then set locally after *t*, comes back as the received value.
  - Both are limits the design could state next to F2.
- **The cleanup text and the log device's labels.**
  - The text says "if the log device X was added ... zpool labelclear -f X" (`system.rs:1063-1074`). The restore knows whether its add-log step ran.
  - Printing the line only when it ran would keep an operator from clearing a device whose `zpool add` was refused because it holds another pool's label.
- **Plant 07** (`>` for `>=` at 300 s) passes. Under the fake's clock it cannot be told apart from the head, so there is nothing to add.
- **Plant 15** (the parent's place joined without trimming) passes. No test has a trailing slash. With this plant the code would agree with ZFS (F4).

### What I was asked to judge

**1. R1, the limits.** Built as ruled, apart from F1 and F5.
- **`inherit -S`.** `Ops::inherit` (`system.rs:880`) runs `zfs inherit -S`. The properties step and the returns use it.
- **The six limits are read with one command** (`system.rs:884`), each with its value, its received value and its source.
  - `limit_lines` (`plan.rs:126`) refuses any of these: a line that is not four fields, a property or source it does not expect, a property read twice, or other than six properties.
- **The members step** sets each limit in force to `none` with `-u`, whether local or received. It records each limit that has a received value, by the manifest's name.
- **`limit_plan`'s order** is property by property: `quota`, `refquota`, `reservation`, `refreservation`, `filesystem_limit`, `snapshot_limit`, each over every member before the next. For each limit:
  - the manifest's value is set;
  - else the received value is returned;
  - else the limit stays `none`.
- **The refusal path.** Every put is tried, and each refused one is named, with what was tried and why. The step then ends with exit 1, and nothing is mounted.
- **Scenarios on the fake, each right at the head:**
  - a received quota with no local value;
  - a received quota hidden by a local `none` set after *t*, returned as 5G with no local value;
  - a received quota overridden locally, returned;
  - a limit both received and in the manifest, set to the manifest's value;
  - a returned quota below the space in use, named, with exit 1 (the author's test).
- **No restore reports done with a wrong limit in force** that I found. Where a later receive changed a received value, the limit is the cut's value and not *t*'s, which the design states. F1 ends with an error, not with done.
- **On a kernel.**
  - Testing's run 47401868700 shows `limits_received 1` and `limits_returned 1`, with `d_restore_local` ok.
  - Run 47405615872 shows `limits_received 3` and `limits_returned 3`, with the received member's limits as at *t*.

**2. R2, the wait for the frees.** Built as ruled.
- **The stall is measured on the value.** `fell` moves only on a read below the last one (`run.rs:757`). The step fails at 300 s from the last fall, or from the wait's start.
- **A failed read of `freeing`** fails the restore as itself, not as a stall. So does a read that is not a number followed by a newline (`system.rs:949`).
- **The edges, as scenarios:**
  - `freeing` at 0, with the wait done at once: one `zpool wait`, and `free_wait` is reported;
  - `freeing` that never changes: the restore fails after 30 slices (300 s);
  - `freeing` that rises: not counted as a fall (the author's test, which caught plant 06).
- **A slice killed at its time ends at once.** `zpool wait` sleeps in `cv_wait_sig` (`spa_wait_common`), so the slice is not left stuck.
- **What `zpool wait -t free` covers.** It waits for the free bpobj, `async_destroy` and pending livelist deletes (`spa_activity_in_progress`). `freeing` is the used bytes of `dp_free_dir`.
- **The clock tests pass,** but they do not pin where the stall is counted from (plant 08).

**3. The place rule, and the check before the first mount.**
- **One rule for both commands.** `member_places` and `places` serve the restore and the browse, and the check runs before any mount.
- **Cases that work:**
  - the lead's case, a received place under a local one set after *t*;
  - a received `none` beneath which a member received a path;
  - `legacy`;
  - a value that is not a path;
  - a member renamed after *t*;
  - `canmount=off`, which passes the place on;
  - the root's place, `/ROOT_NAME`;
  - the altroot taken off in both commands (plants 18, 20 and 27 are caught).
- **Cases that do not:** F2, a received value hidden by an explicit inherit, and F4, a trailing slash.
- **The check compares every filesystem member,** those whose manifest says `canmount=off` included. F2 and F4 therefore fail the restore even for a member that would not be mounted.

**4. R3, R4, S1, S2 and S3.** Each fix is in, and plants 23 to 26 aim at them.
- **R3.** `cleanup` takes `--log` (`command.rs:280`) and says to clear the device's labels after the export.
- **R4.** `statuses` (`main.rs:501-531`) reads `/proc/PID/task/TID/status` for every thread. It skips a process or thread that is gone.
- **S1.** The test for a non-member beneath a moved member is in. So is the test for a cycle through a renamed origin, refused before the log.
- **S2.** The fake's `volsize` rule now applies only to a thick volume.
- **S3.** The help says that two restores at once on one node need different ids (`program.rs:681`).

**5. The ZFS facts the code relies on, and where the fake hides failures.**
- **True as relied on:**
  - `inherit -S` reverts a property to its received value, else to its default, and refuses only `volsize` and `version`;
  - a returned `quota` or `refquota` below the space in use is refused (ENOSPC), and the code names it;
  - the received column reads `-` where there are no received properties, and is given under the altroot (plant 27);
  - `zpool wait` can be interrupted;
  - `freeing` falls as the frees go.
- **Not true as relied on:**
  - a manifest value can be written back as read (F1);
  - the received column says what is in force (F2);
  - `-S` never fails on a count limit (F5);
  - ZFS joins a mount point as the code does (F4).
- **Where the fake hides failures:**
  - it accepts `quota=0` (F1);
  - it has no `$inherit` (F2);
  - it derives mount points with the same trimming as the code (F4);
  - its `inherit -S` of a count limit always succeeds (F5);
  - its clock starts at 0 (plant 08).

### Plants

Each plant was made alone in a scratch worktree at a808d58. Its pattern matched exactly once before the run, and the file was restored and checked clean after it. The command was `cargo test -p skyzfs-agent --lib`, or `cargo test -p skyzfs-reguid-launch` for the launcher. Most are not in the author's list of 37. Plants 21 and 27 are close to two of theirs: "a refusal not reported" and "the altroot not taken off in the restore".

Of 27 plants, 23 were caught and 4 pass: 03 and 08 are gaps in the tests (Suggestions), 07 cannot be told apart from the head under the fake's clock, and 15 is a change that would make the code agree with ZFS (F4).

| # | plant | result |
|---|---|---|
| 01 | `LIMITS` with the reservations before the quotas | caught (3 tests) |
| 02 | `limit_plan`: a received value before the manifest's | caught |
| 03 | members step: a received value recorded only where the limit is in force | **passes** |
| 04 | `no_limit`: `-` (a property the type lacks) taken as a limit | caught |
| 05 | `no_limit`: the largest count taken as a limit | caught |
| 06 | the wait: an equal `freeing` counted as a fall | caught |
| 07 | the wait: `>` for `>=` at 300 s | passes |
| 08 | the wait: the stall counted from 0, not from the wait's start | **passes** |
| 09 | the wait: no first read of `freeing` | caught (2 tests) |
| 10 | `Ops::wait_free`: a failed `zpool wait` taken as a slice | caught |
| 11 | the rollback step: the limits put back before the wait | caught (8 tests) |
| 12 | the members step: the received limits recorded by dataset, not by manifest name | caught (2 tests) |
| 13 | `property_plan`: the manifest's count limits set at the properties step | caught |
| 14 | `Ops::limits`: the columns asked in another order | caught |
| 15 | `member_places`: the parent's place joined without trimming its slash | passes |
| 16 | `member_places`: a received `none` falls through to the parent | caught |
| 17 | `member_places`: a value that is not a path accepted | caught |
| 18 | the mount check: ZFS's place compared with the altroot on | caught (many tests) |
| 19 | the mount check: `--skip` no longer turns a difference into a fact | caught |
| 20 | the browse: the root's place from the restored pool's name | caught |
| 21 | the rollback step: a refused put ignored, the restore reports done | caught (`a_received_limit_that_cannot_be_returned_ends_the_restore_naming_it`) |
| 22 | `limit_lines`: a received `-` kept as a value | caught |
| 23 | `renamed_one` without the branch for datasets beneath (S1) | caught |
| 24 | the cleanup text: the labels cleared before the export (R3) | caught |
| 25 | the launcher: only the first thread listed of each process read (R4) | caught |
| 26 | the launcher: a process gone between the reads is an error, not skipped | caught |
| 27 | the restore: the received mount point not stripped of the altroot | caught |

A first form of plant 21, which dropped the push of a refusal, did not compile and is not counted. The form above leaves the refusals collected but never reported.

I also ran scenarios on the fake, in the scratch worktree only: those named under F1 to F6 and R1 to R2 above. Each ran as described there.

### Gates

`rustup update stable` left rustc and clippy at 1.100.1, the current stable. I ran the gates in a scratch worktree at a808d58, on the three crates this pull request touches: `skyzfs-agent`, `skyzfs-agent-cli` and `skyzfs-reguid-launch`.

| gate | plain | with `skyzfs-agent-cli/test-hooks` |
|---|---|---|
| `cargo fmt --all -- --check` | clean | (one check for both) |
| `cargo clippy --all-targets -- -D warnings` | clean | clean |
| `cargo test` | 460, 8 and 8 passed; 0 failed; 4 ignored | the same |

- The 4 ignored tests are the launcher's root tests (`tests/in_namespace.rs`). Run as root with `--ignored`, all 4 pass.
- The two features on the daemon side, `skyzfsd/test-hooks` and `skyzfs-ublk-sys/control-test-program`, do not reach these crates. `unit-arm64` runs the workspace with each of them, and it succeeded at this head.

### CI at a808d58

Read at 19:31 UTC. All 70 check runs had ended: 66 succeeded, 4 were skipped and none failed. The last ended at 19:30:59 UTC: the daemon rig's stand-in on ubuntu-26.04.

- **Skipped.** `skyzfs-ci`'s lint, test and unit-arm64, which skip while a pull request is open, and coverage's badge publishing.
- **Succeeded, by workflow:**
  - `ci`, 7 jobs: lint, test, unit-arm64, shellcheck, chart-lint, s3-backends and changes;
  - `skyzfs-ci`'s gate;
  - the agent rig, 12 jobs;
  - the restore rig on node B, on ubuntu-26.04 and ubuntu-26.04-arm;
  - the node B rig, the cache rig and the reguid trials;
  - the control rig, the cut-daemon rig and the publish rig;
  - the replay rig: both layouts and the jobs through skyzfsd;
  - the daemon rig: the daemon on 24.04, 26.04 and 26.04-arm, and the stand-in on 24.04 and 26.04;
  - coverage, e2e and the two k3s smokes.
- **What I read.** I read the tables of the restore and reguid rigs (below). The daemon, replay, cut-daemon and publish rigs drive `skyzfsd`, which this pull request does not change, so for those I went by their conclusions only.

### Testing's rigs

- **Run 47386033566** built the agent at 238b932, before this commit, and failed. `d_restore_mounts` failed on `skzr/rcv`, and the browse ended with exit 1.
- **Run 47401868700** (testing's a8112bf, `AGENT_REF` a808d58, the job "restore and browse beside node A, ubuntu-26.04") succeeded at 19:07 UTC.
  - The restore ran 13 steps in order, with exit 0.
  - Every `d_restore_*` line is ok, `d_restore_mounts` included, and `d_restore_content` compared 8 of 8 members.
  - Every `d_browse_*` line is ok, with exit 0, and every control was caught.
  - Facts: `limits_received 1`, `free_wait` 0.11 s, `limits_returned 1`, `places_received 1 skzcut/rcv`, and no `places_differ`.
  - The received member was made by `zfs send -p | zfs receive`, without `-x`, and nothing in the rig has a received `canmount`. The run says nothing on F2 or F3.
- **Run 47405615872** (testing's 312d22d, `AGENT_REF` a808d58, count limits on the received member) ended at 19:19 UTC with exit 1.
  - The restore and the browse ended with exit 0. `limits_received 3`, `limits_returned 3`, and `d_restore_mounts` and every `d_browse_*` line are ok.
  - `d_restore_local` FAILED only on `filesystem_count` and `snapshot_count`, which appear on `skzr/a`, `a/b`, `m`, `m/i`, `r` and `v`. The members' limits, the received ones included, are as at *t*.
  - `manifest_members`, `premise_pause_points` and the controls are ERROR, the rig's own bookkeeping.
  - My reading is that ZFS makes these counts, not the agent's puts. On a pool where `feature@filesystem_limits` is active, a rename initialises the counts of the renamed subtree. `dsl_dir_rename_check` (`dsl_dir.c:2024-2036`) does it "in case the new parent has limits set", and the restore renames every member except the root aside and back.
  - Every renamed member has the counts. The root, which is not renamed, is not in the list, and neither is `rcv`, which already had them on node A.
  - The agent's own take already leaves these counters out, because libzfs calls them local (`zfs.rs:521-529`).
  - In run 47401868700, which sets no count limit, `d_restore_local` is ok, and no member shows the counts.
  - So I read the failure as the rig's, not a verdict against the agent. Testing and the lead should still look: whether the restored pool may carry counts that *t* did not is a question for the lead.
- **A push of 312d22d** started run 47405539890 without `agent_ref`. It ended with the rig's own error (exit 2), not a verdict.
- **The reguid rig** (run 47401874771, the launcher at a808d58) succeeded with both sector sizes, ending at 19:02 UTC.

**PR head at the end of this review:** a808d583d0bde9242c6f8b0d13e7d35512418361, read at 19:31 UTC. It did not move from a808d58.

---
_Generated by [Claude Code](https://claude.ai/code)_
