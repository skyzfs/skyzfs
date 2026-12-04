## Next look at #230, head 238b932

**Verdict: not ready to merge.**
- One finding, R1 (properties received with a send), blocks in my view. It needs the lead's ruling, because design §5.4 at afcc8a1 names plain `zfs inherit`, and the fix changes that wording.
- CI at this head was not complete at 17:14 UTC. Of 70 check runs, 9 were still running; none had failed. Testing's reruns of the restore rig (beside node A) and the reguid rig built the agent at 238b932, and both are green. Details are under CI.
- D1, D2, D4 and D5 are closed. I checked each against the code and planted a fault for each.
- Neither of the two clauses of design §5.4 at afcc8a1 that I was asked to judge is wrong or unsafe as built. Their limits are below. Clause (1) has the gap for received limits described in R1 (b).
- Codex's three findings at 1fa2b28 (r4801762567, r4801763003, r4801763394) are fixed for limits set locally.

**What I read:**
- the commits 6c0f3f7..238b932;
- design §5.4 at afcc8a1;
- the answers on the threads;
- the description.

Since 1fa2b28 only `crates/skyzfs-agent/src/restore/` changed. The base has since gained #225, #226, #229 and afcc8a1, with no change to `crates/`, `bins/` or the Cargo files.

### Defects

**R1. Received properties: the restore can report done with a value that t did not have, or fail half way.** Blocking in my view, pending the lead's ruling. Certainty is high on the OpenZFS behaviour, which I read in its source and man page. I did not run it on a kernel. This was not raised before, and it has been there since the properties step was written.

(a) **A received value overridden after t comes back wrong.**
- `crates/skyzfs-agent/src/restore/system.rs:854-855` runs `zfs inherit PROP DS` on every local property that the manifest lacks (`plan.rs:507`).
- On a dataset that holds received properties, plain `zfs inherit` does not go back to the received value. It removes the local value and writes an explicit "inherit" entry that hides the received one (`dsl_prop_set_sync`, case `ZPROP_SRC_INHERITED`). Only `zfs inherit -S` goes back to the received value.

Scenario:
1. `tank/r` was made by `zfs receive` from a `zfs send -R` stream and holds `mountpoint=/srv/r` and `readonly=on`, both with source `received`.
2. The node fails over and becomes the primary. After t, the operator runs `zfs set mountpoint=/data/r readonly=off tank/r`.
3. The manifest at t has neither property, since the publisher carries local values only.
4. The restore runs `zfs inherit mountpoint tank/r` and `zfs inherit readonly tank/r`. The mount point becomes the one inherited from `tank`, not `/srv/r`, and `readonly` becomes `off`.
5. No check compares a property that is not local, and the mount step mounts at the live value (`run.rs:700`). The restore says done with values the dataset did not have at t.

`filesystem_limit` and `snapshot_limit` (`plan.rs:504-505`, set to `none`) have the same problem: a received limit overridden after t comes back as a local `none`.

Fix: use `zfs inherit -S`. Where there is no received value it does what plain `inherit` does now. The man page: "or with the -S option reverted to the received value if one exists"; a property that cannot be inherited goes back to its default. `zfs inherit` refuses such a property only without `-S`, so `-S` also works for the two limits and for the four space properties. The design's "cleared with `zfs inherit`, so that it inherits or returns to its default as it did at *t*" needs `-S` to mean what it says, and its own sentence on received properties ("stays as the cut holds it") says why.

(b) **A received space limit is never cleared.**
- The members step reads the limits with `local()` (`run.rs:496`, which reads `zfs get -s local` at `system.rs:869`). A limit whose source is `received` is not seen, so it is not set to `none`.
- ZFS enforces a received limit as it enforces a local one: the effective value is the one in force.

Scenario:
1. `tank/r` was received with `quota=1G`. At t it held `tank/r/c`.
2. After t, `tank/r/c` was moved to `tank/c`, and `tank/r` filled up to nearly 1G.
3. The restore adds the log, releases the holds, moves the members aside and destroys.
4. The rename back to `tank/r/c` then fails with ENOSPC in `dsl_dir_transfer_possible`. This is exactly the case 238b932 fixes for a quota set locally.

Two more cases fail the same way:
- A received `refquota` lowered by a later incremental receive with `-p` refuses the rollback (EDQUOT in `dsl_dataset_rollback_check`).
- A received `refreservation` on a thick volume grows with `volsize`, which is r4801763003 again.

The restore is not reported done here. The agent ends with an error, and the next run is refused until the cleanup. Still, a pool with a received limit like this cannot be restored, and it fails after `zpool add`, which leads to R3.

The fix is the lead's call. Either:
- read the four limits with their source (`zfs get -H -p -o property,value,source quota,refquota,reservation,refreservation DS`); set a received one to `none` in the members step; and in the rollback step, after the frees and quotas first, return it with `zfs inherit -S`; or
- refuse, before the log is added, a member that holds a received space limit.

The fake has no received values, so no test can show (a) or (b). A rig would need a dataset made by `zfs receive`.

The browse has a related limit that no flag fixes. `places` (`plan.rs:595`) derives a place from local values only, so a mount point received at t is browsed at the inherited place. That is for the design to state.

**R2. The wait for the frees is limited to 900 s, and on a large clone it can fail every restore at its last step.** Not blocking. Certainty: high that a slow free fails the restore; low on how large a pool must be, since I did not measure it.
- `system.rs:898-900` runs `zpool wait -t free POOL` under `Limits::change` (900 s, `system.rs:104`). It runs after every member's rollback (`run.rs:657`).
- Freeing what the destroys and rollbacks released means reading every indirect block of it. On a clone served from object storage, those reads are fetches.

Scenario:
1. A dataset made after t holds a few TB, or dedup is on, and its free takes longer than 15 minutes.
2. `zpool wait` is stopped and the restore fails, with every limit at `none`.
3. A retry repeats the clone, the import and every step, and meets the same limit. There is no option to raise it.

Suggestions:
- Put no limit on this wait. The frees always end, and nothing is mounted in the meantime. Or keep a long limit and record the time the wait took as a fact, so the rigs show it.
- If a limit is kept, the quotas can be set before the wait. As I read `dsl_dir_set_quota_check`, a quota is checked against the dataset's own used bytes, which no longer count a destroyed dataset (its space moves to `$FREE` at once). Only the reservations need the free space.
- The fake refuses a quota set while frees are pending, which ZFS does not.

**R3. After a failure past the log step, the cleanup text leaves the log device labelled, and the next restore's `zpool add` refuses it.** Not blocking. Certainty high. This is what remains of D7.
- `system.rs:979-992` says "A log device added to the pool leaves with it". The export does take the device with the pool, but its labels stay those of the exported pool.
- `zpool add` without `-f` refuses a device that is part of an exported pool (libzfs `check_in_use`). The premises' own doc comment says so (`run.rs:401-403`).
- After any failure past the log step (R1 (b), R2, a rename, a rollback), an operator who follows the text retries, and the retry fails at `zpool add`, after a new clone and a new import.

Suggestion: the text adds `zpool labelclear -f DEVICE` after the export, or M3.5b's agent clears the device itself.

**R4. The in-use check reads only the main thread of each process, and skips a main thread that has exited while other threads still run.** Not blocking, since the guard is against mistakes. Certainty high on the code.
- `bins/skyzfs-reguid-launch/src/main.rs:514-529` reads `/proc/PID/status` once per process.
- `in_use` (`:481-484`) skips a status whose state is Z or X (`reaped_or_zombie`, `:467-472`).

Scenario: a service runs as 65533, and its main thread called `pthread_exit` while its workers go on (`ps` shows it as `Zl`). The status of its main thread reads `State: Z`, so `in_use` skips it, and the tool starts under a uid that a live process holds.

A thread that changed only its own ids (a raw `setuid` syscall rather than glibc's, which changes every thread) is not seen either.

Suggestion: read `/proc/PID/task/TID/status` for every thread, or treat a Z main thread whose `Threads:` count is above 1 as live. The design says "a uid that a live process holds", and the check falls short of that in these two cases.

### Suggestions

**S1. Add a test for a dataset beneath a renamed member.**

The plant that removes the branch of `renamed_one` for a dataset beneath a renamed one (`plan.rs:322-323`) passes every test. With that branch removed, the layout below is refused before the log with "depend on each other", although its destroys would succeed:
- `new/made/kid` has a snapshot `s`;
- `new/kid` is a clone of `new/made/kid@s`;
- `new/made/e/z` is not a member. It lies beneath the moved member `tank/e` (now `new/made/e`) and is a clone of `new/kid@x`.

The layout is built on `case()` in `run_tests.rs`. At the head it restores; with the plant it is refused, a false refusal. Here is the test as I ran it:

```rust
#[test]
fn a_non_member_beneath_a_moved_member_is_its_own_tree() {
    let mut f = case();
    let fs = Kind::Filesystem;
    f.ds.get_mut("new/made/kid").expect("made/kid").snaps = vec![("s".into(), 202, 47)];
    f.ds.get_mut("new/kid").expect("kid").origin = Some("new/made/kid@s".into());
    f.ds.insert("new/made/e/z".into(), ds(fs, &[], &[]));
    f.ds.get_mut("new/made/e/z").expect("z").origin = Some("new/kid@x".into());
    run::restore(&mut f, &options()).expect("restored");
    assert_eq!(steps(&f), RESTORE_STEPS);
}
```

A second scenario of mine also passes at the head: a cycle that exists only through a renamed origin.
- `new/a/x` is a clone of `new/kid@x`, and `new/kid/c` is a clone of `new/a/x@s2`.
- At the head it is refused before the log, and the test checks that no `add-log` call was made.
- With the plant that leaves origins unrenamed, it is refused only after `zpool add`, the outcome D7 is about.
- The second case of the existing cycle test catches that plant only as a false refusal, so this test pins the "before the log" property for origins.

**S2. The fake against OpenZFS 2.2 and 2.3** (item 3 of the request).
- **A rename beneath a tight quota.** This matches `dsl_dir_transfer_possible`, which checks the quotas from the new parent up to, but not including, the closest common ancestor.
  - The fake treats only the value `1K` as tight.
  - It ignores the moved dataset's own reservation; ZFS checks the larger of used and reserved.
  - Since the members step clears reservations too, this hides nothing today.
- **`volsize` on a volume that holds a refreservation, while frees are pending.** The fake is wider than ZFS in one way and narrower in another.
  - libzfs (`zfs_add_synthetic_resv`) grows the refreservation only for a thick volume, one whose refreservation equals the value derived from its old size, and only when `refreservation` is not in the same set. The fake treats any refreservation as thick, so it makes up a failure for a sparse volume with a smaller refreservation.
  - The kernel refuses the growth whenever space is short, frees pending or not. The fake refuses it only while frees are pending, so it hides the failure on a pool that is simply full.
  - Neither matters at the head, because the members step clears the refreservation first. A received one (R1 (b)) is the exception, and the fake cannot hold one.
- **A rename renames the origins of its datasets' clones.** This matches ZFS: an origin is a reference to an object, and its name follows the rename.
- **Elsewhere:**
  - The fake refuses a rollback under a tight `quota`. ZFS's rollback checks `refquota` and the refreservation's unique space, not `quota`. The made-up failure is harmless, since it only makes the tests stricter.
  - The fake refuses a quota set while frees are pending; ZFS does not (see R2).
  - The fake has no received values, which hides R1.
- The tests check the order of the calls directly, so the fake's new rules are not what catches a wrong order. The plants that remove the rename-quota rule or the volsize rule pass every test. That is acceptable, but the rules document ZFS more than they test the agent.

**S3. The tool's ids and two restores at once.**
- A second restore with the same ids is refused only when its launcher starts. By then its clone has been made in object storage, where it stays pinned until M3.7.
- Suggestion: the agent's help for `--reguid-ids` says that two restores at once need different ids.

**S4. For the lead: the design text.**
- Clause (1) gives one reason for clearing before the renames: a quota can refuse a rename.
- The code clears for a second reason, stated in `plan.rs:24-31`: a thick volume's refreservation grows with a `volsize` set in the properties step.
- Naming that reason in the design would stop a later change from moving the clearing after the properties step.

### The two clauses of design §5.4 at afcc8a1

**(1) The space limits are set to `none` before the renames, and the manifest's values after every rollback and the frees, quotas first.** Right, and built as written.
- **The members step** (`run.rs:483-505`) first sets `canmount=off`. It then sets each limit a member holds locally to `none` with `-u`, before the aside. A look `set:PROP:DATASET` follows each set, and the step ends with the fact `space_none`.
- **The properties step** sets to `none` any limit that is still held (`plan.rs:495-499`), as a second guard. That is why the plants that skip `refquota` or `reservation` in the members step pass. The plants that skip `quota` or `refreservation` there are caught.
- **The rollback step** (`run.rs:635-663`) runs every rollback, then `zpool wait -t free` (`:657`), then `space_plan` (`plan.rs:519-529`): `quota` for every member, then `refquota`, `reservation` and `refreservation`, each set with `-u`. A member whose manifest has no limit stays at `none`, which was its local value at t.
- **What is left.** At the head I found nothing that makes a rename or a `volsize` set fail because of a limit set locally. No member is left without its manifest limits after a run that ends done. What remains is the received limits (R1 (b)) and the limit on the wait (R2).
- **A crash midway** leaves the limits at `none`.
  - The restore is not reported complete: the agent ends with an error and no done line.
  - The next run is refused before any change: the work directory is not empty and the pool's name is imported.
  - Nothing is mounted until the mount step: the import uses `-N`, the filesystems have `canmount=off`, and every set uses `-u`.
  - One qualification: a volume member's device node exists from the import on (`system.rs:761-770` sets no `volmode`). Until its rollback it holds the cut's content, with no refreservation. Nothing announces it, but "not served" holds for filesystems and not for that node. A sentence in the design or the help would cover it.

**(2) The tool's ids.** Right as a guard against mistakes, and nothing in it is unsafe. On each point I was asked to check:
- **All four uid fields: yes.** `uids` (`main.rs:458-463`) takes the real, effective, saved and file-system ids, and refuses a line with more or fewer.
- **Every task: no.** It reads the main thread of each process only, and skips a main thread that has exited while other threads run (R4).
- **A PID namespace that hides host processes.** `own_ids` runs before the unshare (`main.rs:646`), so it reads the `/proc` of the namespace the agent runs in. An agent in a container sees that container's processes only. The design says "which the launcher reads from `/proc`", not every process on the host, so this is a limit, not a defect. The help or the design could say so.
- **A race between two restores: yes, a window.**
  - The window runs from the check (`main.rs:646`) to the change of ids: in the child's `pre_exec` (`:799-818`) and the launcher's own (`:824`). A second launcher can pass the same check inside it.
  - This is harmless for what the guard is for. Each tool is PID 1 of its own PID namespace, with a tmpfs root and no `/proc`, so neither can name the other; in the root test, `kill(-1, 0)` returns ESRCH.
  - The two launchers then share a uid in the host's namespace, but they signal nothing.
  - Outside the window, the second restore is refused, though late (S3).
- **Values the design refuses.**
  - The agent (`command.rs:55-72`) refuses 0, 65534, 65535 and 4294967295 for the uid, and separately for the gid. The launcher refuses the same values (`not_its_own`, `main.rs:172-179`).
  - The launcher also refuses a user named `nobody` with that uid, and a group named `nogroup` or `nobody` with that gid (`named`, `:432-454`). It reads them from `/etc/passwd` and `/etc/group` as text, not through NSS, so a `nobody` from LDAP is not seen; 65534 is refused by number anyway.
  - The gid is not checked for use. The design does not ask for that, and a group gives no access to the tool, since the node is mode 0600.
- **Files and node under other ids.** The root test runs the tool as 64101:64102 and checks that its three files and three nodes are owned by those ids. It passes here as root.
- **The default.** It is applied when the option is absent (`program.rs:940-943`). The program's test asserts 65533:65533 and an override.

### The premises (item 2 of the request)

**The prediction is right.**
- `run.rs:424-427` applies the aside's renames to the clone's datasets with `plan::renamed` (`plan.rs:333-345`), in the plan's order, as ZFS would. It renames:
  - each renamed dataset;
  - every dataset beneath one;
  - every origin, by its dataset part.
- It then runs `destroy_plan` on that layout, with the kept members under their new names.
- The destroys step (`run.rs:546-557`) runs the same planner on the live listing after the aside.
- Between the premises and the aside, nothing changes a name or an origin: the holds step only releases holds, and the members step only sets `canmount` and the limits.

I found no layout that passes the premises and is then refused by the destroys step's planner. My two scenarios give the same answer in both places at the head.

**What can still fail at a destroy after `zpool add`** is what the planner does not model. The main case is EBUSY on a volume made after t whose node a udev probe holds open just after the import. I have not seen this; certainty is low.

The branch for datasets beneath a renamed one has no test (S1).

### D1, D2, D4 and D5

All four are closed. I checked each against the code, and each has a planted fault that the tests catch.

| finding | where it is fixed | planted fault | caught by |
|---|---|---|---|
| D1 | `plan.rs:155-250`: snapshots that share a GUID are told apart by the member's dataset GUID; none or several matches refuse the restore | `.filter(\|_\| true).take(1)` | two tests |
| D2 | `plan.rs:487`, `:501`: the counters are neither set nor inherited | the counters inherited | one test |
| D4 | `system.rs:866-891`, `local_values` at `:409`: two passes, then one property at a time | a forged pass trusted | two tests |
| D5 | `main.rs:398`, `descriptors`: `close_range` above 2, and an allow-list for 0 to 2 | none; instead the four root tests pass here as root, including one with `/` inherited on descriptor 3 | |

The rest of the earlier review:
- D3 is built as the lead ruled; see clause (1).
- D6 and D7 I checked again through the premises above.
- The answers to D8, S1 to S5 and N1 to N6 I read, but did not plant faults for this round.

### Plants

Each plant was made alone in a scratch worktree at 238b932. Its pattern matched exactly once before the run, and the code was restored after it. The command was `cargo test -p skyzfs-agent --lib restore`.

| plant | result |
|---|---|
| members step does not clear `quota` | caught (`a_parents_quota_is_none_before_a_member_moves_back_beneath_it`) |
| members step does not clear `refquota` | passes (the properties step's second guard) |
| members step does not clear `reservation` | passes (the same guard) |
| members step does not clear `refreservation` | caught (`a_thick_volume_grown_back_holds_no_reservation_while_frees_are_pending`) |
| members step clears nothing | caught (both tests above) |
| `renamed` does not rename origins | caught (the cycle test's second case, as a false refusal) |
| no `destroy_plan` in the premises | caught (the cycle test) |
| premises plan on the layout before the aside | caught (the cycle test) |
| `renamed_one` without the branch for datasets beneath | **passes** (S1) |
| fake: no rename-quota rule | passes (the tests check the order directly) |
| fake: no volsize rule | passes (the same) |
| fake: a rename leaves origins as they were | caught (the cycle test) |
| `property_plan` keeps a space limit that is held | caught (two plan tests) |
| D1: `.filter(\|_\| true).take(1)` | caught (two tests) |
| D2: the counters inherited | caught |
| D4: a forged pass trusted | caught (two tests) |

My two scenario tests were added to the scratch copy only. Both pass at the head.
- The first fails under "origins not renamed": the restore is refused after the log.
- The second fails under "no branch for datasets beneath": a false refusal.

### Gates

After `rustup update stable`, rustc and clippy were 1.100.1, the current stable. I ran the gates on the three crates this pull request touches: `skyzfs-agent`, `skyzfs-agent-cli` and `skyzfs-reguid-launch`.

| gate | plain | with `skyzfs-agent-cli/test-hooks` |
|---|---|---|
| `cargo fmt --check` | clean | clean |
| `cargo clippy --all-targets -- -D warnings` | clean | clean |
| `cargo test` | 446, 8 and 7 passed; 0 failed; 4 ignored | the same |

- The 4 ignored tests are the launcher's root tests. Run as root, all 4 pass.
- The two features on the daemon side, `skyzfsd/test-hooks` and `skyzfs-ublk-sys/control-test-program`, do not reach these crates (`cargo tree`). I did not run the workspace with them here, for lack of disk. `unit-arm64` runs clippy and the tests with each of them, and it succeeded at this head.

### CI at 238b932, read at 17:14 UTC

Of 70 check runs, 57 had succeeded, 4 were skipped and 9 were in progress; none had failed. The skipped ones are `skyzfs-ci`'s lint, test and unit-arm64, which skip while a pull request is open, and coverage's badge publishing.

**Not green yet.** Still running at 17:14 UTC:

| workflow | jobs still running |
|---|---|
| `ci` | lint, test |
| daemon rig | daemon on 24.04, 26.04 and 26.04-arm; stand-in on 24.04 and 26.04 |
| agent rig | `k` and `rt` |

Done and green:
- the control rig on its three images;
- the restore rig on node B, ubuntu-26.04 and ubuntu-26.04-arm (run 47378807135);
- the replay rig, both layouts and the jobs through skyzfsd;
- the reguid trials, the node B rig and the cache rig;
- the cut-daemon and publish rigs' jobs through skyzfsd;
- the agent rig's other jobs;
- coverage, e2e-tier-a, the two k3s smokes, `unit-arm64` and shellcheck.

**Testing's dispatched reruns** on `skyzfs-testing-m35` at 3505862 built the agent from 238b932 (`AGENT_REF`), with the tool at 8275434. Both are green.
- **The restore rig beside node A** (run 47379279381) ended at 17:10 UTC.
  - Every `d_restore_*` and `d_browse_*` line is ok, and the restore ran 13 steps in order.
  - Every `rec_c` line about node A is ok: no device of node A was opened.
  - Every control was caught, including `ctl_rollback`.
  - Its recorder runs no `zfs receive`, so it says nothing about R1.
- **The reguid rig** (run 47379284688) passed with 512-byte and 4096-byte sectors, ending at 17:07 UTC.

**PR head at the end of this review:** 238b932dc42bd64d10f2183f11418ec3efab5824. It did not move.

---
_Generated by [Claude Code](https://claude.ai/code)_
