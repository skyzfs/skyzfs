## Design 41f8114a: §5.4 after the rulings on #230 and dede11ae

This note reviews commit 41f8114af162053fcfbc375e9416452f8bea0be3 on `zfs-topology`. It covers the design §5.4 text as the commit leaves it, and the M3 notes' entry of rulings. The questions were:
- does every claim name the measure that carries it;
- does any sentence claim more than holds without a user namespace of the tool's own (S2) or seccomp (S3);
- is the order of the space properties stated so that it works in every case, `refreservation` included;
- are the descriptor rule and the parent-death rule exact;
- does the text say what is not claimed.

I ran two small checks here on the parent-death rule (below). Nothing else was run: there is no ZFS here.

**Verdict.** The text has taken in what it says it took in, with two exceptions, S7 and S8. It does not over-claim.
- **Three points block, each fixed by a clause.**
  - **B1:** the parent-death rule, as the notes word it, cannot work. Combined with "a user id of its own", it fails silently in two ways, both reproduced here.
  - **B2:** the descriptor rule is a deny-list, and lets a block device through.
  - **B3:** the space properties are set "after the rollback", which must mean after every member's rollback. A reservation can also fail until the pool has freed what the rollback released.
- **A fourth defect sits next to D3 and should go in with it (D1).** The rule "cleared with `zfs inherit`" fails for the two limits, which cannot be inherited.
- **Two defects in the record.** S7 and S8 are in the notes' list of what the text now says, but the text does not say them (D2). The sequence diagram still imports with `-f` (D3).

**A correction to my own earlier advice.** My note on dede11ae and my review of #230 (its N4) both said to check `getppid()` after the `prctl`. That does not work in the tool's PID namespace. B1 below gives a check that does.

### Blocking

**B1. The tool's life and its launcher's.** The text: "Its life ends with its launcher's (the launcher makes the death signal its parent's and checks for a parent already gone)". The notes: "parent-death signal plus the getppid check after it". The parenthesis is garbled; what is meant is that the tool asks for `SIGKILL` at its parent's death. Beyond that, three things make the rule as written fail.
- **`getppid()` cannot see the parent.** The tool is PID 1 of its own namespace, and its parent is outside it, so `getppid()` returns 0 whether the launcher lives or not.
  - I ran this here: a child in a new PID namespace read 0 while its parent lived, and 0 after it had gone.
  - The usual check, "`getppid()` is no longer the PID it was", then either never fires, or, compared with the launcher's host PID, always fires.
  - What does work, also run here: a pipe made before the fork whose write end only the launcher holds. The child closes its copy of the write end, asks for the death signal, then polls the read end with no wait. A hang-up means the launcher is gone, and the child exits. The read end is close-on-exec, so the descriptor rule holds. A pidfd of the launcher, polled the same way, would also do.
- **A change of user id clears the death signal.** The kernel clears it on any change of the effective user or group id (`commit_creds`).
  - If the tool's uid is set after the `prctl`, the death signal reads 0 afterwards, and the tool outlives its launcher. I ran this here: the signal read 9 before the `setresuid` and 0 after it.
- **The death signal is sent with the dying launcher's credentials, and is checked like a `kill`.**
  - A launcher that has dropped every capability, as #230's does before the fork, can signal only a process of its own uid.
  - With the tool under a uid of its own, the signal is refused, and nothing says so.
  - I ran this here. A child of another uid, which had asked for `SIGKILL` after its uid change, was still running when its parent had died with no capability. The same child was killed when the parent kept its capabilities, and a uid-0 child was killed when the parent had none.
- **The text should say:**
  - The tool's uid is changed before it asks for the death signal.
  - When the launcher dies it must be able to signal the tool: it runs under the tool's uid by then, or it keeps `CAP_KILL`.
  - The launcher checks for a parent already gone with a pipe or a pidfd, not with `getppid()`.
  - The fork is made by the launcher's only thread. The death signal follows the thread that forked, not the process.
- Confidence: high; each part was reproduced here except the thread point, which is the documented behaviour.

**B2. The descriptors: allow, do not deny.** The text: "It gets file descriptors 0 to 2 and no others, none of them a directory or a socket: the launcher closes everything above 2 and checks the three."
- **What gets through.** A deny-list lets through a block device, and character devices other than the null device or a terminal.
  - **Scenario.** A caller starts the agent, or the launcher, with standard output on a device of the original pool. A redirection to the wrong name is the kind of mistake the bullet guards against.
  - The tool then writes its report into that device: the one thing the bullet exists to prevent, through a descriptor no resolver sees.
- **The rule says nothing of a descriptor that is not open.** If 1 is closed, the tool's first open takes it, and its report lines go into that file. If it is `/dev/clone`, they go into the clone.
- **The text should say:** each of 0 to 2 is open, and is a pipe or the null device (a terminal too, if a person may run it). Anything else is refused.
- Confidence: high on the rule; the scenario needs a caller's mistake.

**B3. The space properties: after every rollback, and after the frees.** The text: "set to `none` before the rollback and to the manifest's values after it, the quotas before the reservations (a reservation above a quota is refused), and nothing is mounted between".
- **"After it" must mean after every member's rollback, not after each dataset's own.**
  - A `quota` counts the dataset's descendants. Set on a parent before its children are rolled back, it is checked against the children's usage at the cut, and can be refused with `ENOSPC`.
  - The notes' "before the `canmount` step" implies it, but the design text does not say so. Its "rolls each back" reads naturally as a loop that a coder may put the set inside.
- **A reservation can be refused until the pool has finished freeing.**
  - A rollback swaps in a clone of `@t` and destroys the old head, and the destroys of datasets made after *t* free in the same way. With `async_destroy`, which every pool has, those blocks are freed over the following transaction groups. Until then they still count against the pool's space. OpenZFS's own rollback check says so: "the freeing happens over many txg's".
  - So `reservation` or `refreservation` set straight after the rollback can fail with `ENOSPC`, though *t*'s values fit at *t*.
  - **Scenario.** At *t* a dataset holds a `refreservation` that leaves little free space. After *t*, data is written and the reservation lowered, and the cut is taken.
- **The text should say:**
  - The manifest's values are set once every member has been rolled back.
  - The reservations are set once the pool has nothing left to free (`zpool wait -t free`), or else are retried until it has.
  - The quotas need no wait: they compare with usage, which falls at once.
- **Shown correctly by the text:**
  - Setting all four to `none` always succeeds.
  - *t*'s values held together at *t*, and after the rollbacks and destroys the members use no more than they did at *t*.
  - Quotas before reservations is safe. Since the reservations are `none` while the quotas are set, either order would pass; the reason given, "a reservation above a quota is refused", is true but is not why the order works.
- **A second reason worth giving.** The text gives one reason for the exception: a cut's limit can refuse the rollback. The other is that *t*'s values can be below what the clone holds at the cut, as in a quota raised and then filled after *t*. Without it, a reader may move the set before the rollback again.
- Confidence: high that the per-dataset order fails. Medium-high on the frees, from my reading of OpenZFS 2.4; not run.

### Defects that do not block

**D1. `zfs inherit` cannot clear a property that is not inheritable.** The text: "a property that is set locally on the clone and that the manifest does not have is cleared with `zfs inherit`".
- **The commands refuse.** `zfs inherit` refuses `quota`, `refquota`, `reservation`, `refreservation`, `filesystem_limit`, `snapshot_limit`, `canmount` and `volsize` ("property cannot be inherited"). For the first four it suggests `zfs set ...=none` instead.
- **What is covered.** The space exception now covers the four, and `canmount` has its own step.
- **What is not.** `filesystem_limit` or `snapshot_limit` set after *t* makes the restore fail at its properties step, after the renames. That is the neighbour of #230's D2, the read-only counters.
- **The text should say:**
  - A property that cannot be inherited is set to its default (`none` for the two limits).
  - The read-only counters are not touched.
- Confidence: high on `zfs inherit`'s refusal, from my memory of the `zfs` command's source and of which properties are registered as not inheritable. Not run.

**D2. S6, S7 and S8 are not in the text, though the notes say they are.**
- **What the notes say.** "the text says why UTS, cgroup and time namespaces are not needed and which measure carries each claim".
- **What the text does.** §5.4 names neither UTS, cgroup nor time. The three claims are still joined to all the measures at once ("…, so that it can neither reach a host process nor load a module nor open anything by a path of its own").
- **S6 is missing too.** The notes have the reguid rig run the real tool with no capability. The text's test sentence ("M3 tests this on one host …") does not say that the tool runs through the launcher, or with no capability.
- **The fix.** Either add the sentences, or change the notes.
  - For S8, one sentence: the PID namespace carries "no host process", the capability set "no module", the mount namespace with the descriptor rule "no path of its own", and the network and IPC namespaces the sockets and IPC.

**D3. The sequence diagram still says `zpool import -f -N -R …`**, which the retitled bullet "No `-m`, and no `-f`" now forbids.

### Over-claiming, and what is not claimed

- **The three claims hold without S2 and S3**, against a tool that errs, and largely against one that does not.
  - A user namespace the tool makes gives it capabilities only over namespaces it made.
  - Module loading is checked in the initial namespace.
  - `proc` and `sysfs` cannot be mounted where none is visible.
  - No host path or host-side descriptor reaches it once B2 holds.
  - I found no sentence that claims more than that, and the sentence "The guard is against mistakes and not against exploits" sets the right scope.
- **Suggestion: "an empty capability set" reads as lasting.** A tool can still make a user namespace and hold a full set inside it. "Starts with an empty capability set", plus a half sentence on why none of the three claims rests on the set staying empty, would be exact.
- **Suggestion: say what remains open.** The text says that seccomp and the tool's own user namespace are not built. It does not say what that leaves:
  - the kernel's interfaces open to any unprivileged process: user namespaces, `io_uring`, and `bpf` and `perf_event_open` as far as the host's sysctls allow;
  - `AF_VSOCK`, which no namespace here isolates, and which on a VM reaches the hypervisor's side.

  One sentence would make "not against exploits" concrete, and none of these reaches the original's devices.
- **Suggestion: define "a user id of its own".**
  - It should be a uid and gid that no host process or file uses: not 0 and not `nobody`.
  - Its supplementary groups should be cleared.
  - `/dev/clone`, `/reguid` and `/config` should be owned by it. Otherwise a tool with no capability cannot open the 0600 node, and the run fails.
  - The order is in B1.

### Checked and sound

- **No `-f`.** The bullet "No `-m`, and no `-f`" states the reason (the offline session exports the pool) and the consequence (ZFS's refusal of a pool in use stands, and fails the restore).
- **"Its root is a size-limited tmpfs."**
- **The notes record S2 and S3 as deliberately not built**, with the reason and where they would return.
- **D3's other half.** The four set to `none` before the rollback, and nothing mounted between, are right.

### Not checked

- Nothing ran on ZFS. B3's point on frees rests on my reading of OpenZFS 2.4.
- The parent-death checks ran on this container's kernel (6.18) as root with small C programs, not through the launcher.

---
_Generated by [Claude Code](https://claude.ai/code)_
