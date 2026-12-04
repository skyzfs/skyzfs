# Second look at #224: 0acfe82 against the review at ff9c219

**Subject.** `git diff ff9c219 0acfe82`, one commit, six files:

- the rig and its judge;
- the judge's tests;
- the rig's workflow;
- one line each in `ci.yml` and `skyzfs-ci.yml`.

I formed my view from the diff and the artifacts before reading [the answers](https://github.com/skyzfs/skyzfs/pull/224#issuecomment-7405321531).

**What I ran.**

- **The 70 tests:** OK here. They are also OK in `ci`'s `lint` job on the head, at 08:08 UTC ("Ran 70 tests ... OK").
- **The head's judge on [run 47293308680](https://github.com/skyzfs/skyzfs/actions/runs/47293308680)**, the head's rig on 26.04: exit 0, with the figures in the answers.
- **The head's judge on the five artifacts of ff9c219's rig** (47281975636 on four images, and 47288008520):
  - Exit 2 on each. Exactly two lines are ERROR: `premise_isolation` (no `root-mount.txt` or `tool-caps.txt`) and `strace_fd_devices` (no `-yy`). That is right, since those runs did not record either.
  - Every other line is ok on all four images, including `tool_opens` (the same four opens) and `tool_resolver` (3 of 3).
- **36 data plants**, one at a time, on copies of 47293308680's artifact.
- **31 judge plants**, each reverting or bending one new behaviour, run against the tests and that artifact. The tests catch 29.
- **shellcheck 0.9.0 on `reguid-rig.sh`:** clean as CI runs it (with `lim.sh` and `blktrace.sh` as inputs) and with `-x`. The three workflows touched parse.
- I did not run the rig.

**Verdict.** No finding in the code blocks the merge. B1 is fixed. D1, D3 to D6 and S1 to S7 are fixed as the answers say; I checked each below. The D2 deferral is fine with me.

It is not ready to merge yet, for one reason of evidence: the head's rig has run on ubuntu-26.04 amd64 only.

- The isolation (`setpriv`, `nodev`), `-yy`, `-R` and `udevadm settle` are new in this commit.
- The four-image artifacts in the description no longer pass the head's judge. They give exit 2, as they should.
- So dispatch the rig at 0acfe82 on the four images before the merge.

Every CI run that finished is green; the author cancelled three rigs (see the end).

## 1. Is the B1 premise sound now?

Yes, for what B1 was about.

| plant (copy of 47293308680's artifact) | judge at 0acfe82 |
|---|---|
| `run.*` removed | exit 2. These nine lines are ERROR, "the run was not traced (0 files)": the premise, `tool_exit`, `tool_identity`, `tool_lists_empty`, `tool_resolver`, `strace_names_original`, `strace_fd_devices`, `tool_opens` and `probe_original` |
| the main thread's file alone | exit 2: the premise, "0 bios of the run's on the clone, from 1 threads" |
| the exec failed (`= -1 ENOENT`) | exit 2: the same nine lines are ERROR (228 files) |
| an exec of `/other` instead | exit 2, the same |
| the run's bios on the clone removed, `config`'s kept | exit 2: the premise, "0 bios of the run's on the clone" |
| the namespace's strace never started (`run.rc` 1, no `run.*`) | exit 2 (exit 1 at ff9c219) |
| a second file, with a lower tid, that also execs `/reguid` | **exit 1**: `tool_opens` FAILED on chroot's own opens before its exec (`/etc/ld.so.cache`, libc, ...) |

**The judge plants all fail tests:**

| plant in the judge | tests that fail |
|---|---|
| count `config`'s bios again | 3 |
| do not require the exec | 2 |
| accept the exec with any return value | 1 |
| accept the exec of any path | 23 |
| judge the tool's lines when untraced | 1 or 2 |

**Exit 2 rather than a verdict is right.** CLAUDE.md treats exit 2 as the rig's own error for the other rigs. With no trace of the run, the judge can say nothing about the tool, and the job is red either way.

**Three residuals, none blocking:**

- **N1. Only bios show that strace followed the threads** (`reguid_check.py:582`).
  - The "main thread alone" plant gives ERROR because that thread happens to queue no bio on the clone.
  - A tool whose main thread read the label would pass with its other 227 threads unfollowed.
  - Exact and cheap: require that every tid returned by `clone`, `clone3`, `fork` or `vfork` in the run's files has a file of its own. On 47293308680 and on 24.04's artifact this holds for 227 of 227.
- **N2. `after_exec` takes the lowest tid whose file has the exec** (`reguid_check.py:280`).
  - With two such files (a pid wrap, or a tool that re-execs in a child), the judge reads chroot's part before the exec as the tool's (the last row above).
  - Every artifact has exactly one. Make two or more ERROR.
- **N3. A failed exec of `/reguid` reads as "the run was not traced"** (`reguid_check.py:576`).
  - Suppose a production build were not static. Its exec inside the root would fail with ENOENT for its interpreter. That is a fault of the tool's build, reported as the rig's.
  - The job is red either way. Still, when the line is there with `-1`, say "the exec of /reguid failed: ERRNO".

## 2. Does `tool_opens` pin enough? What does `-yy` give?

Each plant adds lines to the run's strace after the exec, unless the row says otherwise.

| route | judge |
|---|---|
| a fifth open (`/etc/hostid`, success) | `tool_opens` FAILED |
| `/dev/clone2`, a prefix of an allowed name | `tool_opens` FAILED: the match is exact |
| `/config` opened `O_WRONLY\|O_CREAT\|O_TRUNC` | exit 0 |
| `mknodat` with the log's number, an open, a `pread64` | `tool_opens` FAILED (the mknodat and the open); `strace_fd_devices` FAILED, "log 7,1 2" |
| an fd on the log, used but never opened in the trace (inherited) | `strace_names_original` and `strace_fd_devices` FAILED |
| `/dev/block/7:1` opened by chroot before its exec | `strace_names_original` and `strace_fd_devices` FAILED. `tool_opens` does not look before the exec, rightly, since those are chroot's opens |
| a chroot escape (`mkdir`, `chroot`, `chdir ..`, `chroot .`), then `/dev/loop1` | all three lines FAILED |
| a failed attempt by the `by-loop-ref` name (`\\x2f`) | `strace_names_original` FAILED (S5 works) |
| an fd on another device (`/dev/sda<block 8:0>`) | `strace_fd_devices` FAILED, "other 8,0 1" |
| no `<block M:N>` anywhere | `strace_fd_devices` ERROR, exit 2 |
| `io_uring_setup` and `io_uring_enter` | **exit 0** |

**What the pin covers.**

- **Exact names, five or more fail.** The names are compared exactly, not as prefixes, and any open beyond the four fails.
- **Flags and modes are not pinned, and I think that is right.**
  - The four names are fixed objects inside the root, and none of them is the original.
  - MAKES stops anything else from being put under those names: rename, link, symlink and mknod all fail the line.
  - An unlink followed by `O_CREAT` makes only a regular file.
- **What `-yy` gives: `strace_fd_devices`.**
  - On the run there are 940 calls with an fd on 7:4 (the clone), and nothing else.
  - The line pins by number, so it does not depend on any name.
  - In my plants it catches every route that uses an fd in a system call.

**Gaps (suggestions).**

- **N4. io_uring** (`reguid_check.py:129`, MAKES).
  - An open and its reads inside a ring do not appear as system calls; strace shows only `io_uring_setup` and `io_uring_enter`.
  - The probe would see a bio issued inline from a traced thread. It would not see one from an io-wq worker, which strace never follows.
  - None of the four images' runs calls `io_uring_setup`. Add it to MAKES, so any success fails.
- **N5. A deleted node.**
  - strace 6.8 prints an fd on a deleted node as `</path>(deleted)`, without the device number (I tried it here with a char node).
  - The open, made while the node existed, carries the number. So this matters only for an fd inherited on a deleted node, and the rig passes none.
  - No change needed. It is a limit of the line, worth a word in the docstring.
- **N6. An open that never returned** (`reguid_check.py:311`).
  - strace shows such an open as `= ?` (a thread killed in the call by `exit_group`). It fails `tool_opens` as "not allowed".
  - The branch that does this has no test: removing it leaves the 70 tests OK.
  - It is rare. I would skip `= ?` lines and add a test.

## 3. Is `premise_isolation` the right evidence?

- **Same namespace: yes.**
  - `findmnt` runs in the namespace's `sh`, on the mountpoint that chroot then makes the tool's root.
  - Exec does not change the mount namespace.
  - On the run it reads `rw,nosuid,nodev,relatime,mode=755,inode64`.
- **Same process: no.** `tool-caps.txt` comes from `grep`, started by a second `setpriv --bounding-set -mknod,-sys_admin` in the same shell.
  - The kernel makes the two equal today:
    - the bounding set is inherited and cannot be raised;
    - as root, after an exec, CapPrm = CapInh | CapBnd (plus the ambient set), so reading CapPrm also covers the inheritable set. On the run, CapInh and CapAmb are 0.
  - But the evidence and the tool are two lines of the script. An edit to the exec line alone would leave the premise ok while the tool held both capabilities.
  - **N7** (`reguid-rig.sh:251-253`). Use one setpriv for both: `exec setpriv --bounding-set -mknod,-sys_admin -- sh -c 'grep ^Cap /proc/self/status > "$1"; shift; exec "$@"' sh "$out/tool-caps.txt" strace ...`. The process that reads its sets is then the one that becomes strace, the tool's parent.
- **Can it hold while the tool still has the capability?** I see no way through the kernel, only through the script edit above.
  - File capabilities are bounded by the bounding set. The root is `nosuid`, and `cp` drops extended attributes anyway.
  - A new user namespace gives CAP_MKNOD only inside it, and mknod of a device needs it in the initial namespace.
- **Missing evidence is ERROR, not ok.** I planted each of these and each gave ERROR with exit 2:
  - `tool-caps.txt` missing, or without the three sets;
  - `root-mount.txt` missing, empty, or without `nodev`;
  - CapPrm and CapEff holding bits 27 and 21.

  The judge plants each fail a test: CapBnd only, the capabilities ignored, the `nodev` check off, missing files read as ok, the line off.
- **Is it evidence that the tool cannot make and use a node? Yes.**
  - Without CAP_MKNOD in the initial namespace, mknod of a device fails.
  - `nodev` keeps a node on the root from opening.

### D7 (not blocking). The run's root is a chroot, not N4's pivot (`reguid-rig.sh:238-255`)

- N4 (M3 notes, "Isolation, and its proof") says the session "enters a new mount namespace, pivots into it, drops `CAP_MKNOD` and `CAP_SYS_ADMIN` … No `/dev`, `/proc` or `/sys` of the host is inside."
- The rig chroots inside a namespace that still holds the host's tree. Its bounding set keeps:
  - CAP_SYS_CHROOT (bit 18 is set in CapBnd `000001fff7dfffff`);
  - CAP_DAC_READ_SEARCH (bit 2).
- The classic chroot escape needs only the first. The tool would then open the original's own node in the host's `/dev`, with no mknod.
- The judge catches that: in the escape plant, `chroot` is in MAKES, and both the open's path and its `<block 7:1>` fail. So the rig's verdicts hold.
- But the docstring's "the isolation of M3 notes N4", and the description, claim more than the rig has.
- **Change.** Either:
  - pivot, as N4 says: for example strace from outside the namespace, with the old root detached before the exec (`after_exec` already cuts the setup off);
  - or say "a chroot, `nodev` and two capabilities dropped" in the docstring, the header and the description.
- **How sure:** certain about the capabilities and the tree. I did not run an escape.

## The other findings, checked again

- **D2 (deferred): fine.**
  - `strace_fd_devices` now pins by number, so the probe is the second look.
  - The obstacle in the answer is smaller than it says. Exec keeps the pid, so `echo $$ > set_event_pid` from the namespace's `sh` before its exec, with `options/event-fork`, would follow strace, chroot, the tool and its threads. That is how I read ftrace's documentation; I did not try it.
  - The `LOST` handling works: a planted line makes `probe_lost` and `probe_original` ERROR, exit 2, and tests cover both.
- **D3.** `ctl_strace` needs `named()` now: 18, 19 and 18 hits on all six artifacts. The judge plant fails a test.
- **D4.**
  - A rig error at step 4 gives exit 2 (it was 1).
  - The device number's form is checked before the run; another form is a rig error.
  - An empty status after the tool is ERROR.
  - An exception gives a `judge` line and exit 2 (tested).
  - A wording nit: when the rig stopped before step 5, the controls say "the original was not exported (export None)". When `export.rc` is absent, say "the control did not run", as before (`reguid_check.py:774`).
- **D5.** `ci.yml`'s `lint` job ran the 70 tests on the head, and `skyzfs-ci.yml` has the same line.
- **D6.** With `export.rc` 1 planted, both controls are ERROR, exit 2.
- **S1.** Dropping the cache's refusal gives `tool_resolver` FAILED, exit 1.
  - The description says "and every refused path is the original's".
  - The line does not require that: with all three refused, an extra refused path stays ok (as `test_resolver_refusing_another_path_is_counted_apart` shows).
  - Change either the description or the line.
- **S2.** Both status calls run under `lim 30`.
  - **N8.** If `lim` abandons a status after the tool (124), that is what a suspended original does, and the judge reads it as "no status", ERROR.
  - I would keep `lim`'s return code and judge 124 as FAILED, or at least say it in the line.
- **S3.** A usage answer gives NA for the lines of step 2 and exit 2. Beside a failed trials run it gives exit 1.
- **S4.** The import has `-R ROOT`, and it imported on the run.
- **S5.** `udevadm settle` runs before the names are read, and the `by-label` and `by-uuid` names are in the run's table. `\\x2f` matches (planted).
- **S6.** The four paths are in the push filter.
- **S7.** Done. One nit in the description: "Every image ran once at 8275434's judge". 8275434 is the tool's commit; the judge was f892d61's.

## CI on 0acfe82 at 08:20 UTC

**Green, everything that ran:**

- `ci`: `shellcheck`, `lint` (with the 70 tests), `test` (07:58 to 08:18), `unit-arm64`, `s3-backends`, `chart-lint`.
- `coverage` (08:00 to 08:14) and `e2e`.
- `skyzfs-reguid-trials`: green with nothing to try, since the merge commit has no `contrib/`.
- `skyzfs-reguid-rig`'s push run on 26.04 (07:57 to 08:00).

**Cancelled at 07:57, by the author:**

- `skyzfs-daemon-rig`;
- `skyzfs-kernel-probe`'s two kernel jobs ("kernel against flag" passed);
- `skyzfs-replay-rig`.

`skyzfs-ci`'s push run was also cancelled at 07:57; its jobs ran in `ci` on the pull request.

**The author's grounds for cancelling hold.** I checked that no file outside this PR's own names `reguid-rig.sh`, `reguid_check.py` or the reguid workflows, and this PR changes nothing those rigs read. So the cancelled runs would have judged only the base's code. Whether a cancelled run counts is the lead's call.

`zfs-topology` has moved to 15300fd since the pull request's base (158362d): #221's merge and a notes commit. GitHub reports the pull request mergeable.

## Could not verify

- I did not run the rig, so everything about the kernel comes from the artifacts.
- The isolation (`setpriv`, `nodev`), `-yy` and `-R` have run on ubuntu-26.04 amd64 only.
- The chroot escape, the io_uring route and the ftrace pid filter are reasoned, not run.
- strace 6.19's form for an fd on a deleted node. I tried 6.8 only.

---
_Generated by [Claude Code](https://claude.ai/code)_
