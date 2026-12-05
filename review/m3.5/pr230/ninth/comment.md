## Review, ninth look, head efbfe31 (a6ef908, 3a33f4f and efbfe31 since 1960f5b)

**Not mergeable: two findings block (B-1, B-2).** The B1 fix itself is sound: on a real kernel the check now lands where `mount(2)` lands.

### Blocking

**B-1. The private-directory bar is checked on D's resolved path, but ZFS is given the altroot as typed** (`system.rs:1096-1106`, `zpool import -R` with `o.altroot`; `private_dir` at `system.rs:811-847`). Reproduced on real directories as root. Codex raised the same point (comment 4808587362); it has no answer yet.
- A link on the typed path, in a directory another user can write, is never walked and never refused: `private_dir` follows it, makes D wherever it points and judges that place.
- Repro 1, the race returns: `B/bob` is owned by uid 1000 and holds `r -> B/rootside`. `private_dir(B/bob/r/d/alt)` returns OK with `B/rootside/d`. Swapping `r` to point at bob's own tree (as root standing in for bob), where `d/alt/srv/a/x -> /etc`, makes `real_path(ALT/srv/a/x)` give `/etc`: a swap between `through_links` and `zfs mount` mounts over `/etc`. That is D2 again for such an altroot.
- Repro 2, D is made where the link points: `B/bob2/p -> B/host_etc`; `private_dir(B/bob2/p/nologin/alt)` made `host_etc/nologin`, root 0700, and returned OK, before any check (`system.rs:818-829`).
- Fix: before making D, refuse an altroot whose typed path holds a link (the typed path differs from `real_path` of its existing part), or walk the typed path's ancestors with `lstat` as well; then import with, and browse under, the path that was checked. §5.4's "taken on the resolved path" needs the same change (the lead's).

**B-2. The restore checks where the mount lands, not the directories `zfs mount` makes on the way.** In libzfs 2.4.1 `zfs_mount_at` runs `lstat`, then `mkdirp(mountpoint, 0755)` (`libzfs_mount.c:465-466`); libspl's `mkdirp` does not simplify `.` or `..` and calls `mkdir` on each prefix of ZFS's raw string. So a `..` after a component that does not exist, reached after a link out, makes that component outside the altroot, while the final target comes back inside and passes every check.
- Scenario: altroot `/r/d/alt`; `tank/a` is mounted at `/r/d/alt/srv/a` and holds `l -> /etc` (or `l -> /data`, one of the original's datasets); `tank/a/x` has the mount point `/srv/a/l/nologin/../../r/d/alt/srv/a/x`. `real_path` gives `/r/d/alt/srv/a/x`, inside; `plan::under` passes; the place agrees with ZFS's value. `zfs mount` then creates `/etc/nologin`, root 0755, which makes pam_nologin refuse every non-root login; with `/data` it writes into the original's pool, against M3's "no device of the original written by the clone operation".
- Repro: real tmpfs mounts plus a line-for-line model of the 2.4.1 `mkdirp`: the check said inside, the kernel mounted inside, and `host/usr/share/newdir` (0755) appeared outside. Needs the same actor as B1: a mount point with `..` set in the pool by someone who knows the altroot path.
- Fix: have `real_path` also report the components it keeps as directories a mount would make, as they resolve, and refuse when one is not under `alt_real`; or refuse a `..` that follows a component that does not exist. The fake treats every path as existing, so this needs a real-filesystem test in `system.rs`. Whether a `mkdir` in the original's datasets breaks the M3 criterion is the lead's call.

### Smaller defects (none is a containment hole)
1. A regular file followed by `..` is accepted (`system.rs:452`): `/srv/a/file/../w` was judged inside, the kernel fails with ENOTDIR, after `canmount` has been set. Fails safe. Same as Codex's 4808587601.
2. An ACL over 1 KiB on an ancestor makes the run fail (`system.rs:780`, ERANGE): fails closed, usability only. Same as Codex's 4808587476.
3. D is made before its ancestors are walked, so a refused D is left behind (seen with D made inside a 0777 parent, then refused); adds to B-1's second effect.
4. What stays mounted is named only when the check refuses. A `zfs mount` that fails part way (item 1) ends without the `mounted_before_refusal` fact.

### Suggestions
- `mountpoint()` strips every trailing newline (`system.rs:1275`); strip exactly one (today `same_place` catches the difference).
- NFSv4 and CIFS ACLs (`system.nfs4_acl`) are not read: state that as a limit of the bar, or refuse such filesystems.
- The usage text (`program.rs:676`) does not say that ALT's parent must be missing or private; `--altroot /mnt/restore` is refused because `/mnt` is 0755.
- The browse places a `l/..` member lexically and the restore where the kernel resolves it. Each mounts where it checked, so it is safe, but the two places differ.

### Checked
- **B1 fix:** I compared `real_path` with where a real `mount(2)` landed after the `mkdirp` model on 17 paths; all agree except the file-then-`..` case (defect 1). `/srv/a/l/../../etc`, `/srv/a/l/../b` and an inherited-style `/srv/a/l/../child` are refused; `/..` and a relative link out to D resolve to D and are refused; trailing `/.`, `//`, `none/..` out and back in are allowed; a link as the last component is followed; a dangling link is an error in the check and in the mount. The fake now resolves `..` after a link where the link led, and the run tests depend on it (a lexical walk planted in the fake was caught).
- **The bar, on real directories (as root, with chown and setfacl):** D at 0755, D owned by uid 1000, D a link, D with an ACL granting `r-x` (shows as 0750), a 0777 non-sticky parent, a sticky parent whose next entry is uid 1000's, a parent owned by uid 1000, an ACL granting write: all refused. A masked ACL (no effective grant) and a default ACL on the parent correctly pass. D as the altroot's parent works when the root dataset mounts at the altroot (D is a strict ancestor). The check comes first, before resolve, import, add-log or any mount, in restore and browse. The walk uses `lstat` on the canonical path; the ACL is read with `lgetxattr` of `system.posix_acl_access`, NODATA or EOPNOTSUPP meaning none, other errors failing closed, an unparseable ACL counted as a grant. D is made 0700; an existing non-private D is refused, not changed.
- **efbfe31, `browse --head` skip: safe.** A `real_path` error (dangling link, ELOOP, ENOTDIR, I/O error) skips the member and mounts nothing; a missing path is kept as a directory to make and the mount fails on the read-only live parent; a place that leads out of the altroot still ends the run in both `--head` and the snapshot browse, and a failed walk still ends the snapshot browse.
- **Plants:** 39, one at a time, match count 1; 36 caught (every ordering, ancestor, sticky, ACL, D, S1, S2, B1, browse-containment and mount-step plant). 3 survived, test gaps: treating any `lgetxattr` error as "no ACL" (fail-open); the closing message reverted to a bare `zpool import POOL`; in `browse --head` `continue` changed to `break` after a skip (Codex 4808737080). The cases that need another user's directory run only as root; in CI as the runner user only the judge's test covers them.
- **Gates:** fmt clean; clippy `-D warnings` clean on `skyzfs-agent`, `skyzfs-agent-cli` (also `test-hooks`) and `skyzfs-reguid-launch`; tests 487 / 8 / 8, and the launcher's 4 root tests pass as root.

### CI at efbfe31
58 passed, 5 skipped by design, 4 still running (agent rig course k, daemon rig on three images), none failed or cancelled. **No rig exercises this code on a kernel at this head:** the restore rig (run 47471455369) is green on both images but, on a pull request, drives the Python stand-in `tests/kernel/restore_agent.py`, and the agent rig's courses are publish courses. The private-directory check and the `..`-after-link check are shown by unit tests and my scratch tmpfs mounts only. After the fix, the restore rig should be dispatched with `agent_ref` at the new head (as for run 47423744526) and should show the private directory made and refused cases.

### Verdict
B-1 and B-2 block; both need a new head. For the lead: the wording of §5.4's bar for B-1 ("the resolved path" is safe only if ZFS is given that same path); for B-2, refuse `missing/..` or check every directory the mount makes, and whether a `mkdir` into the original's datasets breaks "no device of the original written".

---
_Generated by [Claude Code](https://claude.ai/code)_
