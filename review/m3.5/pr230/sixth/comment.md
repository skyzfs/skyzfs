## Review, sixth look, head 898357b (ffcbcae and 898357b, against 87eacee)

**Two findings block (B1, B2); B3 needs the lead's word.** The D1 fix and the mechanics of 898357b are right.

### Blocking

**B1. The restore mounts a member whose mount point climbs out of the altroot with `..`; the browse refuses it.** The mount step (`run.rs:866-971`) has no altroot check. Places come from `plan::member_places` (`plan.rs:865`), which accepts any value that starts with `/`; only the browse calls `plan::under` (`run.rs:1117`, `plan.rs:959`).
- Scenario: the manifest's `tank/c` has `mountpoint=/../data`. The place and ZFS's value agree after the altroot is stripped, so `same_place` passes and `zfs mount new/c` runs. libzfs builds `/alt/../data` (its name check looks only at component length) and `mount(2)` resolves it to `/data`: on a node that holds the original, the clone mounts over the original's `/data`, against design §5.4 (the clone never mounts at the original's paths).
- In the fake (scratch test, removed): the restore returned `Ok` and called `mount new/c`; the browse returned `Refused("the place \"/../data\" is not under the altroot /alt")`.
- Certain on the agent's code path; high-moderate on the kernel's resolution (from the source, not run). Likelihood low. Fix: apply `under` to every member that mounts, before any mount, ideally before the log for manifest values, with the same "nothing was mounted" error.

**B2. `tidy_place` keeps `.` and `..` components, so `place_order` can still mount a child before its parent** (`plan.rs:756-783`; Codex's thread r4806433652 names `.`). A parent at `/srv/././data` counts 4 components, its child `/srv/data/db` 3: the child mounts first and the parent hides it (fake: `mount new/c` before `mount new/a`; also in the browse). `/srv/x/../data` does the same; I confirmed it. Certain. Fix: resolve `.` and `..` lexically in the one shared normalisation, as `under` already does with `Path::components`; B1 and B2 together make one function for comparison, order and the altroot check. Cover restore and browse with the parent/child case.

### Needs the lead's ruling

**B3 (Codex r4806754725; I reached it on my own). A received count limit of `none` whose source is already `received` is still "returned"** (`run.rs:591-608`: for a received `none` in force, `returned` is `!disabled` whatever the source). The members step changes nothing for it, yet the rollback step still runs `zfs inherit -S snapshot_limit` (fake: `inherit -S snapshot_limit new/a`, `limits_returned 1`). OpenZFS's `zfs_ioc_inherit_prop` calls `zfs_prop_set_special` with a dummy 0, which calls `dsl_dir_activate_fs_ss_limit`: on a pool with `feature@filesystem_limits` enabled but not active that activates the feature for good. Neither t nor the cut had it active. It arises when a replica received a stream with a local `snapshot_limit=none` on its source, as the rig's `nsrc` does; the rig's pool is already active, so it does not show. Suggested fix: return a received `none` only where `l.source == "local"` (a local value to remove). P2's case still gets its source back, and the feature is read only then. This narrows the ruling "like any other"; and even then a local `none` over a received `none` on an enabled pool activates the feature when returned, so §5.4 could say that a restore may activate `feature@filesystem_limits`.

### Suggestions
- **S1.** The members step reads the feature a second time (`run.rs:599`), after the log is added; `premises` already reads it before the log (`run.rs:482`). A failed second read ends the restore after the log and every member's `canmount` off. Erroring is right (treating a failed read as disabled would be silently wrong), but carrying the premise's value forward removes the failure and makes the two paths agree by construction.
- **T1 (test gap).** The state `enabled` is never exercised: the fake defaults to `active` and the tests set only `disabled`. Planting "enabled counts as disabled" in the members step (`!= "active"`) survived. Add a case with the feature `enabled`.
- Nits: the comment at `run_tests.rs:1385` ("A received none is not returned") reads like the old rule; the one at `run.rs:589-590` says "left local" where the source is `received`; design §5.4 still says a received count limit `-S` does not revert is refused before the log, without the ruled exception (a received `none` on a disabled pool is neither returned nor refused).

### Verified
- **ffcbcae (D1)** is right: `place_order` sorts by the component count of the tidied path, then by the path; restore (`mount_order`, `plan.rs:828`) and browse (`run.rs:1113`) both call it. The unmount order (`system.rs:406`) reads `/proc/self/mounts`, which is canonical. The `inherit -S canmount` assertion is pinned.
- **898357b:** the feature is read at most once in the members step, and only when a received `none` is first met; a failed read is an error. Both paths compare against `"disabled"`, so they agree on "enabled or active". A received 0 is a limit, cleared and returned as 0 (refused in the premise where disabled). Return order: quotas, reservations, count limits last.
- Gates at 898357b: fmt clean; clippy `-D warnings` clean on `skyzfs-agent`, `skyzfs-agent-cli` (also `test-hooks`), `skyzfs-reguid-launch`; `skyzfs-agent` 474 tests pass.
- Plants (15, each alone, match count 1): 13 caught (feature read per member, per use or eagerly; `none` returned when disabled or never; the premise refusing `none`; raw slashes in `place_order`, its tie-break, `mount_order` or the browse; `-S` dropped for canmount; `enabled` only). 2 survived: `active` only, in the premise and in the members step (T1).

### CI at 898357b (read 22:41 UTC)
54 success, 4 skipped, none failed on the PR, including the restore and browse rig jobs on 26.04 and 26.04-arm. Three runs of a separate dispatch of the agent rig were cancelled at 22:25 (not the PR's). Still running: ci lint and unit-arm64, the agent rig's part k, the daemon rig, the replay rig and "write into a hole" 26.04. B1 and B2 will need a new head, so these matter only for the next one.

### Verdict
Not mergeable: B1 and B2 block. B3 is for the lead. The fixes for B1 and B2 are small and share one normalisation.

---
_Generated by [Claude Code](https://claude.ai/code)_
