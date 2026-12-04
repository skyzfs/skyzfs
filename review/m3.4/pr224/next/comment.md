# Second look at #224, at d2b5778

**Subject.** Two commits since the review at ff9c219:

- **0acfe82**, the answers to the review. It changes the rig and its judge, the judge's tests, the rig's workflow, and one line each in `ci.yml` and `skyzfs-ci.yml`.
- **d2b5778**, Codex's P2. `zev` keeps the status of `zpool events`, and the judge's `capture()` makes a capture that failed or was cut ERROR. d2b5778 was pushed at 08:21 UTC, while I was on 0acfe82, so I took it in as well.

I formed my view from the diffs and the artifacts before reading [the answers](https://github.com/skyzfs/skyzfs/pull/224#issuecomment-7405321531).

**What I ran.**

- **The tests:** 72 OK at d2b5778 here, and in `ci`'s `lint` job on d2b5778 ("Ran 72 tests ... OK", 08:31 UTC).
- **The judge at d2b5778 on six artifacts:**

  | artifact | judge at d2b5778 |
  |---|---|
  | [run 47296921052](https://github.com/skyzfs/skyzfs/actions/runs/47296921052), the push of d2b5778, 26.04 | **exit 0** (figures below) |
  | [run 47293308680](https://github.com/skyzfs/skyzfs/actions/runs/47293308680), the push of 0acfe82 | exit 2. Only the two events lines are ERROR, since that rig wrote no status files for its captures |
  | 47281975636 (four images) and 47288008520, both from ff9c219's rig | exit 2. The same two events lines, plus `premise_isolation` (no `root-mount.txt` or `tool-caps.txt`) and `strace_fd_devices` (no `-yy`) |

  Each ERROR is right: those runs did not record what the line needs. Every other line is ok on all four images, `tool_opens` and `tool_resolver` included.
- **Data plants:** 36 on copies of the 0acfe82 artifact, one at a time. I ran them again on the d2b5778 artifact and got the same results. There are also 9 plants of the events captures, on the d2b5778 artifact.
- **Judge plants:** 31, each reverting or bending one new behaviour of 0acfe82, run against the tests and an artifact. The tests catch 29, both at 0acfe82 and at d2b5778. There are also 4 plants in `capture()`, and the tests catch all 4.
- **shellcheck 0.9.0 on `reguid-rig.sh` at d2b5778:** clean as CI runs it (with `lim.sh` and `blktrace.sh` as inputs) and with `-x`. The three workflows touched parse.
- I did not run the rig.

**Verdict.** No finding in the code blocks the merge.

- B1 is fixed.
- D1, D3 to D6 and S1 to S7 are fixed as the answers say; I checked each below.
- The D2 deferral is fine with me.
- d2b5778 is a real improvement, with one misreading of a harmed pool (D8, not blocking).

It is not ready to merge yet, for one reason of evidence: the head's rig has run on ubuntu-26.04 amd64 only.

- The isolation (`setpriv`, `nodev`), `-yy`, `-R`, `udevadm settle` and the captures' status files are new in these two commits.
- Every four-image artifact now gives exit 2 under the head's judge, as it should.
- So dispatch the rig at d2b5778 on the four images before the merge.

CI on d2b5778 is green on everything that ran (08:40 UTC). The author cancelled three rigs; whether that counts is the lead's call (see the end).

**Figures of 47296921052** (d2b5778, 26.04, exit 0):

- the premise: 1138 bios of the run's on the clone, from 228 threads; 179 903 trace lines, no lost events;
- the root `rw,nosuid,nodev`, and no CAP_MKNOD or CAP_SYS_ADMIN;
- `tool_identity` 7:6, `tool_lists_empty` 0/0/0;
- `tool_resolver`: 3 refused, all the original's;
- 0 calls naming the original, in 230 threads;
- `strace_fd_devices`: clone 7,6, 1278 calls, nothing else;
- `tool_opens`: `/config` 1, `/dev/clone` 2, `/dev/random` 1, `/dev/urandom` 1;
- the controls CAUGHT: named 18, 19 and 18; bios 13, 12 and 12.

## 1. Is the B1 premise sound now?

Yes, for what B1 was about. The table gives the same results on both pushes' artifacts.

| plant | judge |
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

- **N1. Only bios show that strace followed the threads** (`reguid_check.py:586`).
  - The "main thread alone" plant gives ERROR because that thread happens to queue no bio on the clone.
  - A tool whose main thread read the label would pass with its other 227 threads unfollowed.
  - Exact and cheap: require that every tid returned by `clone`, `clone3`, `fork` or `vfork` in the run's files has a file of its own. On the 26.04 and 24.04 artifacts this holds for 227 of 227.
- **N2. `after_exec` takes the lowest tid whose file has the exec** (`reguid_check.py:280`).
  - When two files have the exec and the lower tid is not the tool's (say a child that execs `/reguid` again and got a lower pid after a wrap), the judge reads chroot's part before its exec as the tool's (the last row above).
  - Every artifact has exactly one such file. Make two or more ERROR.
- **N3. A failed exec of `/reguid` reads as "the run was not traced"** (`reguid_check.py:580`).
  - Suppose a production build were not static. Its exec inside the root would fail with ENOENT for its interpreter. That is a fault of the tool's build, reported as the rig's.
  - The job is red either way. Still, when the exec's line is there with `-1`, say "the exec of /reguid failed: ERRNO".

## 2. Does `tool_opens` pin enough? What does `-yy` give?

Each plant adds lines to the run's strace after the exec, unless the row says otherwise. The results are the same on both pushes' artifacts.

| route | judge |
|---|---|
| a fifth open (`/etc/hostid`, success) | `tool_opens` FAILED |
| `/dev/clone2`, a prefix of an allowed name | `tool_opens` FAILED: the match is exact |
| `/config` opened `O_WRONLY\|O_CREAT\|O_TRUNC` | exit 0 |
| `mknodat` with the log's number, an open, a `pread64` | `tool_opens` FAILED (the mknodat and the open); `strace_fd_devices` FAILED on the log's number |
| an fd on the log, used but never opened in the trace (inherited) | `strace_names_original` and `strace_fd_devices` FAILED |
| `/dev/block/MAJ:MIN` of the log, opened by chroot before its exec | `strace_names_original` and `strace_fd_devices` FAILED. `tool_opens` does not look before the exec, rightly, since those are chroot's opens |
| a chroot escape (`mkdir`, `chroot`, `chdir ..`, `chroot .`), then the log's node | all three lines FAILED |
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
  - It pins by number, so it does not depend on any name.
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
  - The branch that does this has no test: removing it leaves all the tests OK.
  - It is rare. I would skip `= ?` lines and add a test.

## 3. Is `premise_isolation` the right evidence?

- **Same namespace: yes.**
  - `findmnt` runs in the namespace's `sh`, on the mountpoint that chroot then makes the tool's root.
  - Exec does not change the mount namespace.
  - On both pushes' runs it reads `rw,nosuid,nodev,relatime,mode=755,inode64`.
- **Same process: no.** `tool-caps.txt` comes from `grep`, started by a second `setpriv --bounding-set -mknod,-sys_admin` in the same shell.
  - The kernel makes the two equal today:
    - the bounding set is inherited and cannot be raised;
    - as root, after an exec, CapPrm = CapInh | CapBnd (plus the ambient set), so reading CapPrm also covers the inheritable set. On the runs, CapInh and CapAmb are 0.
  - But the evidence and the tool are two lines of the script. An edit to the exec line alone would leave the premise ok while the tool held both capabilities.
  - **N7** (`reguid-rig.sh:256-258`). Use one setpriv for both: `exec setpriv --bounding-set -mknod,-sys_admin -- sh -c 'grep ^Cap /proc/self/status > "$1"; shift; exec "$@"' sh "$out/tool-caps.txt" strace ...`. The process that reads its sets is then the one that becomes strace, the tool's parent.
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

### D7 (not blocking). The run's root is a chroot, not N4's pivot (`reguid-rig.sh:243-260`)

- N4 (M3 notes, "Isolation, and its proof") says the session "enters a new mount namespace, pivots into it, drops `CAP_MKNOD` and `CAP_SYS_ADMIN` … No `/dev`, `/proc` or `/sys` of the host is inside."
- The rig chroots inside a namespace that still holds the host's tree. Its bounding set keeps:
  - CAP_SYS_CHROOT (bit 18 is set in CapBnd `000001fff7dfffff`);
  - CAP_DAC_READ_SEARCH (bit 2).
- The classic chroot escape needs only the first. The tool would then open the original's own node in the host's `/dev`, with no mknod.
- The judge catches that: in the escape plant, `chroot` is in MAKES, and both the open's path and its `<block M:N>` fail. So the rig's verdicts hold.
- But the docstring's "the isolation of M3 notes N4", and the description, claim more than the rig has.
- **Change.** Either:
  - pivot, as N4 says: for example strace from outside the namespace, with the old root detached before the exec (`after_exec` already cuts the setup off);
  - or say "a chroot, `nodev` and two capabilities dropped" in the docstring, the header and the description.
- **How sure:** certain about the capabilities and the tree. I did not run an escape.

## 4. d2b5778: is `Judge.capture()` strict enough?

Plants on copies of 47296921052's artifact, with the status files as the rig wrote them (0).

| capture | judge |
|---|---|
| as recorded | ok, exit 0. The pool is quiet: `events-0` and `events-1` hold the same 53 events, and `events-2` adds 9 (the clone's import, history, its scrub) |
| `events-1` empty, status 0 | ERROR, "no header line"; exit 2 |
| `events-1.txt.rc` missing | ERROR, "not captured" |
| `events-1` cut at half, status 124 (`lim` abandoned it) | ERROR, "ended 124" |
| `events-2` cut by `head` at 200 000 lines, status 141, holding 25 000 `ereport.fs.zfs.io` of the original | **ERROR, exit 2** |
| the same ereport once, in a whole capture | FAILED, exit 1 |
| `events-1` the header alone, status 0 | **ok, "none"** |
| `events-1` cut mid-line, status 0 | ok |
| an error text after the records, status 0 | ok |

**Judge plants.** I turned off, one at a time:

- the status check;
- the header check;
- the bound check;
- reading a missing status file as ERROR.

Each fails one or both of the two new tests.

**Answers.**

- **Missing, empty, the status file missing, a non-zero status, cut by `head` (141, and the bound) or by `lim` (124): ERROR.** Yes.
- **A suspended pool.** `zpool events` reads the module's queue, not the pool, so I expect it to return. If it hangs, `lim` gives 124 and the line is ERROR. But see D8.
- **Cut mid-line, or carrying an error text, with status 0: ok.**
  - I do not see how `zpool events` would end 0 that way under `lim` with `pipefail`. Low.
  - A check that the text ends with a newline would cost one line.
- **A quiet pool reads ok.** Yes, on the run. But the judge never checks that the capture can see events, so a header-only `events-1` reads "none" (N9).

### D8 (not blocking). A cut capture that shows the original's vdev events is ERROR, not FAILED (`reguid_check.py:764-790`)

- CLAUDE.md says a pool whose device is in trouble posts tens of thousands of events a second. That is exactly when the capture is cut, by `head` or by `lim`.
- The judge then says "the rig's own error" over a capture full of the original's ereports (plant above).
- A cut capture is no evidence of no events, but it is evidence of some.
- **Change.**
  - When the "before" capture is whole and the "after" one was cut (124, 141 or the bound), judge what was read: new vdev events of the original are FAILED; none is ERROR.
  - When the "before" one was cut, ERROR.
- **Why it does not block:** the job is red either way. But exit 2 invites a rerun rather than a look at the tool.

### N9. A positive control for the captures

- Require `events-2` to hold the clone's `pool_import`, by its new GUID. Every run shows it, with the scrub's events.
- Require each "after" capture to hold the "before" capture's last eid. The queue keeps `zfs_zevent_len_max` events, and there are 53 here.
- Missing either is ERROR. A header-only or stale capture then reads ERROR, not "none".
- This shows that the capture sees new events. Nothing in the rig shows that an event of the original's vdevs would reach it; that would need a fault injected on the original, which is beyond this rig.

## The other findings, checked again

- **D2 (deferred): fine.**
  - `strace_fd_devices` now pins by number, so the probe is the second look.
  - The obstacle in the answer is smaller than it says. Exec keeps the pid, so `echo $$ > set_event_pid` from the namespace's `sh` before its exec, with `options/event-fork`, would follow strace, chroot, the tool and its threads. That is how I read ftrace's documentation; I did not try it.
  - The `LOST` handling works: a planted line makes `probe_lost` and `probe_original` ERROR, exit 2, and tests cover both.
- **D3.** `ctl_strace` needs `named()` now: 18, 19 and 18 hits on all seven artifacts. The judge plant fails a test.
- **D4.**
  - A rig error at step 4 gives exit 2 (it was 1).
  - The device number's form is checked before the run; another form is a rig error.
  - An empty status after the tool is ERROR.
  - An exception gives a `judge` line and exit 2 (tested).
  - A wording nit: when the rig stopped before step 5, the controls say "the original was not exported (export None)". When `export.rc` is absent, say "the control did not run", as before (`reguid_check.py:795`).
- **D5.** `ci.yml`'s `lint` job ran the tests on 0acfe82 (70) and on d2b5778 (72), and `skyzfs-ci.yml` has the same line.
- **D6.** With `export.rc` 1 planted, both controls are ERROR, exit 2.
- **S1.** Dropping the cache's refusal gives `tool_resolver` FAILED, exit 1.
  - The description says "and every refused path is the original's".
  - The line does not require that: with all three refused, an extra refused path stays ok (as `test_resolver_refusing_another_path_is_counted_apart` shows).
  - Change either the description or the line.
- **S2.** Both status calls run under `lim 30`.
  - **N8.** If `lim` abandons a status after the tool (124), that is what a suspended original does, and the judge reads it as "no status", ERROR. This is D8's point for the status files.
  - I would keep `lim`'s return code and judge 124 as FAILED, or at least say it in the line.
- **S3.** A usage answer gives NA for the lines of step 2 and exit 2. Beside a failed trials run it gives exit 1.
- **S4.** The import has `-R ROOT`, and it imported on both runs.
- **S5.** `udevadm settle` runs before the names are read, and the `by-label` and `by-uuid` names are in the runs' tables. `\\x2f` matches (planted).
- **S6.** The four paths are in the push filter.
- **S7.** Done. One nit in the description: "Every image ran once at 8275434's judge". 8275434 is the tool's commit; the judge was f892d61's.

## CI on d2b5778 at 08:40 UTC

**Done and green, everything that ran:**

- `ci`: `shellcheck`, `lint` (with the 72 tests, to 08:32), `test` (08:23 to 08:36), `unit-arm64`, `s3-backends`, `chart-lint`;
- `coverage` (08:23 to 08:40);
- `e2e` (08:23 to 08:26);
- `skyzfs-reguid-trials`, green with nothing to try, since the merge commit has no `contrib/`;
- `skyzfs-reguid-rig`'s push run on 26.04 (08:22 to 08:25);
- `skyzfs-ci`'s push run (`gate`; its other jobs step aside for the pull request).

**Cancelled at 08:23, by the author:**

- `skyzfs-daemon-rig`;
- `skyzfs-replay-rig`;
- `skyzfs-kernel-probe`'s two kernel jobs ("kernel against flag" passed).

On 0acfe82 the same three were cancelled at 07:57, and everything else passed by 08:18.

**The author's grounds for cancelling hold.**

- I checked that no file outside this PR's own names `reguid-rig.sh`, `reguid_check.py` or the reguid workflows.
- Neither commit changes anything those rigs read.
- So the cancelled runs would have judged only the base's code.

Whether a cancelled run counts is the lead's call.

`zfs-topology` has moved to 15300fd since the pull request's base (158362d): #221's merge and a notes commit. GitHub reports the pull request mergeable.

## Could not verify

- I did not run the rig, so everything about the kernel comes from the artifacts.
- The isolation, `-yy`, `-R` and the captures' status files have run on ubuntu-26.04 amd64 only.
- The chroot escape, the io_uring route, the ftrace pid filter, and `zpool events` on a suspended pool are reasoned, not run.
- strace 6.19's form for an fd on a deleted node. I tried 6.8 only.

---
_Generated by [Claude Code](https://claude.ai/code)_
