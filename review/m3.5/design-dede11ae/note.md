## Design dede11ae: the offline session's namespaces and capabilities

This note reviews commit dede11aec6d44dfd368520f44f3fd30888422269 on `zfs-topology`. The commit changes one sentence of the design §5.4 bullet "The offline session can open the clone and nothing else".
- I read the new sentence against the launcher of #230 (`bins/skyzfs-reguid-launch`) at two heads:
  - 2032ae6, before the commit;
  - 6c0f3f7, whose f537b71 implements the commit.
- At each head I ran the launcher as root here, with small static probe programs in place of the tool.

**Verdict.** The sentence is sound for the three things it claims. It does not yet cover everything that "the session reaches nothing of the host but the clone" needs.
- **What it claims.** The tool can reach no host process, can load no module, and can open nothing by a path of its own. At 6c0f3f7 I saw each of these hold.
- **Two points block, B1 and B2.**
  - **B1 is a real gap, reproduced at both heads.** A descriptor that the launcher inherits reaches the tool. At 6c0f3f7 the probe ran with every capability set empty, and still read a host file through an inherited directory.
  - **B2 is now done in #230's code, bar one check.** It still blocks the text, which does not ask for it.
- **Everything else is a suggestion or a decision for the lead.** Two of these I reproduced at both heads:
  - S1: with every capability set empty and `no_new_privs`, the tool still read a key that root outside had put in its user keyring.
  - S2: the tool still made a user namespace and held a full capability set inside it.

### The launcher at both heads, and what the commit asks

| | #230 at 2032ae6 | #230 at 6c0f3f7 | dede11ae |
|---|---|---|---|
| Mount namespace, tmpfs root, `pivot_root`, old root detached | yes | yes | yes |
| PID namespace | the host's | its own; the tool is PID 1, a child | its own |
| Network namespace | the host's | its own | its own |
| IPC namespace | the host's | its own | its own |
| Capabilities | drops `CAP_MKNOD` and `CAP_SYS_ADMIN` by name, keeps the rest: 38 held, effective set `1fff6dfffff` | none in all five sets, read back before the start | none, in all five sets |
| `no_new_privs` | yes | yes | yes |
| Tool ends with the launcher | yes (`exec`) | `PR_SET_PDEATHSIG` `SIGKILL`, no check for a launcher already gone | not said |
| Descriptors given to the tool | whatever is inherited without `O_CLOEXEC`; not checked | the same | not said |
| User and group | 0 | 0 | not said, so 0 |
| seccomp | none | none | not said |
| Root tmpfs size | none (half of RAM) | none | not said |

At 2032ae6 the 38 capabilities included `CAP_SYS_MODULE`, and the tool, as uid 0, could write to its own tmpfs root. So a hostile tool could write a module file there and load it with `finit_module`. That alone justifies the commit. Further reasons:
- `CAP_SYS_PTRACE` with the host's PID namespace;
- `CAP_SYS_BOOT`;
- `CAP_NET_ADMIN` on the host's network;
- `CAP_DAC_READ_SEARCH` (B1).

**What I saw at 6c0f3f7.**
- The probe was PID 1 with parent 0, and `kill(-1, 0)` found no process.
- All five capability sets were empty and `no_new_privs` was 1. `mknod`, `mount` and `chroot` failed with `EPERM`.
- A host listener on an abstract Unix socket accepted from the host and refused the probe.
- A `SIGKILL` to the launcher alone ended the probe.

### Blocking

**B1. The descriptors that reach the tool.** With no capabilities, the mount namespace is what keeps every host path away. It holds only while no descriptor into the host reaches the tool.
- **A directory descriptor escapes with no capability at all.** `openat(fd, ...)` or `fchdir(fd)` works from outside the new root.
  - Reproduced at 6c0f3f7. I started the launcher with the host's `/` open on descriptor 3. The probe, PID 1 with every set empty and `no_new_privs` 1, found descriptor 3 to be a directory, and read the host's `/etc/hostname` with `openat(3, "etc/hostname")`.
  - The launcher uses `std::process::Command`, which closes nothing. Rust's own descriptors are `O_CLOEXEC`, but one inherited from the launcher's caller without that flag goes on to the tool.
- **A socket made in the host's network namespace keeps that namespace.** Through it the tool can connect to the host's abstract Unix sockets, or to the host's network, whatever namespace it runs in.
- **`open_by_handle_at` through any descriptor on a host file system needs `CAP_DAC_READ_SEARCH`.** 2032ae6 kept it, and the agent gives the launcher the host's `/dev/null` as standard input (`Stdio::null()`). So there a hostile tool could open other nodes of the host's devtmpfs by handle, though only by guessing a 32-bit generation for each. The empty capability set closes this part.
- **The text should say** that the tool receives no descriptor but 0, 1 and 2, and that none of them is a directory or a socket.
- **The launcher should:**
  - close everything above 2 (`close_range(3, ~0U, 0)`);
  - check 0 to 2 with `fstat`, accepting each only if it is open and is a pipe or the null device (a terminal too, if a person may run it), and refusing anything else, a block device above all;
  - have a test that starts it with an extra directory open.

**B2. The tool's lifetime once there is a fork.** `unshare(CLONE_NEWPID)` puts only the caller's later children in the new namespace. So the tool becomes PID 1 in a child, and a kill of the launcher is no longer a kill of the tool.
- **The agent's limit.** It sends `SIGKILL` to the launcher's process group (`abandon` in `host.rs`). That reaches the child, as long as neither the tool nor `libzpool` calls `setsid` or `setpgid`.
- **A kill of the launcher alone** would otherwise leave the tool running, with the clone open `O_EXCL` and still writing, while the agent reports Failed. Such kills include the agent's fallback `child.kill()`, an OOM kill, or an operator's `kill PID`.
- **At 6c0f3f7 the launcher does this.**
  - It sets `PR_SET_PDEATHSIG` to `SIGKILL` in `pre_exec`. `no_new_privs` keeps the death signal across the `exec`.
  - It waits for the child. It ends with the tool's code, or with 128 + N and a `launch\tfailed` line when a signal N ended the tool. The agent's reader turns that line into a failure.
  - It starts no thread before the fork.
  - I killed the launcher alone and the probe was gone a second later. I killed the probe and the launcher ended with 137 and its line.
- **One check is missing.** A launcher killed between the fork and the `prctl` would leave the tool running. The window is a few system calls, and the group kill covers the agent's own limit.
  - **Corrected after this note was first given.** I had advised checking `getppid()` after the `prctl`. That cannot work here. The tool's parent is outside its PID namespace, so `getppid()` is 0 whether the launcher lives or not; I saw 0 in both cases.
  - What works is a pipe made before the fork whose write end only the launcher holds. The child closes its copy of the write end, sets the death signal, then polls the read end with no wait, and exits on a hang-up. I ran this here.
  - The review of 41f8114 adds two rules for a tool with a uid of its own.
    - The uid must change before the `prctl`.
    - The dying launcher must be able to signal the tool.
- **The text should say** that the session ends with its launcher. As it stands, a launcher without the death signal meets the sentence.
- **Signals to PID 1.** The init of a PID namespace receives a signal only if it has a handler for it, from inside its namespace or from outside. The one exception is `SIGKILL` and `SIGSTOP` sent from an ancestor namespace, which always arrive.
  - So a `SIGTERM` or `SIGINT` to the tool from the host is dropped. I saw a `SIGTERM` dropped at 6c0f3f7.
  - The agent's `SIGKILL` still ends it.
  - This is worth one line in the launcher's docs.

### Suggestions and decisions for the lead

**S1. The tool is still uid 0, and some kernel checks go by uid, not by capability.** The sentence says nothing of the uid.
- **Keyrings.** The user keyring and user-session keyring of uid 0 in the initial user namespace are shared by every root process on the host, and `keyctl` needs no capability to use them.
- **Reproduced at both heads.** Root outside added a key to its user keyring before the run.
  - At 2032ae6 the probe dropped every capability itself, and at 6c0f3f7 the launcher did.
  - Either way the probe found the key with `KEYCTL_SEARCH` and read its 12 bytes with `KEYCTL_READ`.
- **What is at stake.** Keys there can be Kerberos tickets, fscrypt and ecryptfs keys, or tokens that host services keep. The tool could also link or revoke them.
- **What else goes by uid.** The PID namespace closes signals to uid-0 processes and `ptrace` of them. What remains is the keyrings, and the files that uid 0 owns in mounts the tool can see, which are only its own tmpfs.
- **Fix.** Run the tool under a uid and gid of its own, one the host does not use:
  - `setgroups(0, NULL)`, `setresgid` and `setresuid` before the capability drop;
  - `/dev/clone`, `/reguid` and `/config` owned by that uid.

  Or give it a user namespace that maps its 0 to such an id. Either way, nothing the host keeps by uid is then the tool's.

**S2. User namespaces give back a full capability set.** With no capability and with `no_new_privs`, `unshare(CLONE_NEWUSER)` still succeeds. It did at both heads. At 6c0f3f7 the probe's effective and permitted sets inside were full (`1ffffffffff`).
- **What it could then do.** At 2032ae6 the probe went on to make new mount and network namespaces and to mount a tmpfs. `proc` and `sysfs` could not be mounted (`EPERM`), since the tool's root holds no visible instance of either.
- **The three claims still hold.**
  - Modules and devices are checked in the initial namespace.
  - Mounts made inside are `nodev`.
  - Joining the host's namespaces needs capabilities there.
- **But "an empty capability set" is then not what the tool runs with.** The code behind unprivileged user namespaces is a large part of the kernel to expose.
- **Distributions differ.** Ubuntu 24.04 and later restrict unprivileged user namespaces through AppArmor by default; other distributions do not.
- **Decide:** forbid them, with a seccomp filter or with a user namespace of the tool's own and `user.max_user_namespaces` set to 0 inside it. Or say in the text why they do not matter.

**S3. With no seccomp filter, the tool reaches every system call that the kernel allows an unprivileged process.** Among them:
- `io_uring`;
- `bpf` and `perf_event_open`, as far as the host's sysctls allow;
- `userfaultfd`;
- `keyctl` (S1) and user namespaces (S2);
- `AF_ALG`;
- `AF_VSOCK`, which a network namespace does not isolate on the kernels I know. On a VM it reaches the hypervisor's side (CID 2).

An allow-list of what `libzpool` uses would close all of these: file I/O on the descriptors it opened, threads, `futex`, memory mapping, clocks, `getrandom`, and `ioctl` on the block device. It needs `no_new_privs`, which the text already has. The three claims do not need it, so this is the lead's call.

**S4. Resources.** At both heads the root tmpfs has no size, so the default is half of RAM, and uid 0 owns it. Only the agent's 300 s limit bounds the tool's memory. Give the root a size (it holds two small files), and consider a memory cgroup for the session.

**S5. The order of the drop, so that every step can be taken.**
1. Do all the `unshare` calls and all the mounts first: they need `CAP_SYS_ADMIN` and `CAP_MKNOD`.
2. Drop the bounding set with `PR_CAPBSET_DROP` for every capability up to the kernel's last. Loop until `EINVAL` rather than dropping a named list, so that a capability a newer kernel adds is dropped too.
3. Optionally, set the securebits: `SECBIT_NOROOT`, `SECBIT_NO_SETUID_FIXUP` and `SECBIT_NO_CAP_AMBIENT_RAISE`, each with its `_LOCKED` bit, and `SECBIT_KEEP_CAPS` off and locked. These need `CAP_SETPCAP`, so they come before the `capset`.
4. Clear the ambient set (`PR_CAP_AMBIENT_CLEAR_ALL`).
5. `capset` with the effective, permitted and inheritable sets all zero. This comes last of the capability steps, since it gives up `CAP_SETPCAP`.
6. Set `PR_SET_NO_NEW_PRIVS`.
7. Fork and `exec`.

With the bounding, inheritable and ambient sets empty, an `exec` as uid 0 gives empty permitted and effective sets. `SECBIT_NOROOT` would keep that true even if a bounding bit were missed.

f537b71 does steps 1, 2, 4, 5, 6 and 7 in that order, and reads every set back before the start. It sets no securebits, which the read-back makes less needed.

**S6. Whether the tool can still do its work with no capability.** I believe it can, but it has never run that way.
- No workflow runs the launcher yet: the trials use their own chroot, and the restore rig drives the stand-in.
- I could not test it here either: this container refuses every block-device open with `EPERM`, with or without capabilities.

The parts, one by one:
- **Opening the clone.** `/dev/clone` is 0600 and owned by uid 0. As uid 0 the owner bits let the tool open it `O_RDWR|O_EXCL|O_DIRECT`. `blkdev_open` checks the device cgroup and no capability.
- **Reading and writing it.**
  - `pread`, `pwrite`, `fsync`, `BLKGETSIZE64`, `BLKSSZGET` and `BLKPBSZGET` need no capability.
  - `BLKFLSBUF` and `BLKRRPART` need `CAP_SYS_ADMIN`. I know of no call to either in `libzpool`'s file vdev or in the tool's resolver.
- **The tool's own files.** `/reguid` (0500), `/config` (0400) and the random devices (0444) are reached by owner or other bits.
- **How the clone and its labels are reached.** The tool reaches the clone only through `/dev/clone`, a node made from the device number the daemon reported, and through the resolver. `libzpool` reads and writes the labels through that descriptor. With S1, the node and files must be owned by the tool's own uid.
- **Before the text is relied on**, the reguid rig should run the tool through the launcher. A row should pin, from inside, the five capability sets as empty and `no_new_privs` as 1. Read them with `capget` and `prctl`, since `/proc` is not mounted.

**S7. The other namespaces, so that the list reads as complete by choice.**
- A UTS namespace is not needed: `sethostname` needs `CAP_SYS_ADMIN`, and the tool reading the host's node name is harmless.
- A cgroup namespace is not needed while `/proc` is not mounted.
- A time namespace is not needed.
- One sentence saying so would stop a reader from asking.

**S8. Attribution.** The sentence joins three claims to all the measures at once. It reads more clearly if each claim names what carries it:
- the PID namespace carries "no host process": `kill`, `ptrace`, `process_vm_readv` and `pidfd_open` all name a PID;
- the empty capability set carries "no module", and raw I/O;
- the mount namespace with B1 carries "no path of its own";
- the network namespace carries abstract Unix sockets, netlink and the host's network, with B1 for sockets made outside it;
- the IPC namespace carries System V IPC and POSIX message queues.

### Not checked

- I did not open a socket of any family to anything outside the container.
- I did not try to load a module.
- The `AF_VSOCK` point rests on my knowledge of the kernel, not on a run.
- Nothing here ran the real tool through the launcher (S6).

---
_Generated by [Claude Code](https://claude.ai/code)_
