# Review of #224 at ff9c219: the reguid rig, its judge and the trials' workflow

**Subject.** `git diff zfs-topology...ff9c219`, five files:

- `.github/workflows/skyzfs-reguid-rig.yml`
- `.github/workflows/skyzfs-reguid-trials.yml`
- `tests/kernel/reguid-rig.sh`
- `tests/kernel/reguid_check.py`
- `tests/kernel/test_reguid_check.py`

I read the tool at 8275434 only as far as the rig depends on it. #223's `contrib/skyzfs-reguid` is the same tree, and its C code belongs to #223's review. I read `trials.sh` because this PR's workflows run it. Its findings are at the end, for #223's author.

**What I ran.**

- The judge's tests at ff9c219: 49 OK.
- The judge at ff9c219 on five kernel artifacts: the four of run 47281975636 and the one of the head's push run 47288008520 (ubuntu-26.04). Exit 0 on each.
- 16 plants in the judge, one at a time. Each was run against the tests and the five artifacts, then restored.
- 7 plants in copies of the 26.04 artifact (the data, not the judge).
- shellcheck 0.9.0:
  - `reguid-rig.sh`, at default severity and with `-x`: clean.
  - The workflows' inline scripts: only SC2024 on the `sudo ... > file` lines, which is intended.
- I did not run the rig or the trials. This container has no loop devices, ZFS module or ftrace.

**Verdict.** Not ready to merge.

- One finding blocks: B1. It is a short change in the judge.
- CI on the head is not green yet (see the end).
- The figures in the description are right. I re-judged the four artifacts of 47281975636 with bc04c04's judge and got exit 0 on each:
  - `tool_identity`: 7:4, 7:4, 7:6, 7:4;
  - `tool_lists_empty`: 0/0/0;
  - three refused paths, all the original's.

## The three questions in short

### 1. Are the absences enough for "opens the clone and nothing else"?

Not as the judge reads them.

- **strace records everything.**
  - `-f -ff` follows threads and processes: 228 files for `run` on every image.
  - There is no `-e` filter, so every open, `openat2`, stat-family call and `mknodat` is in the files.
  - strace never cuts a path with `-s`.
- **The probe is not independent of strace.** It counts bios by strace's thread ids (`reguid_check.py:445`, `586-590`). The premise that is meant to show the probe saw the tool is met by `config` alone (B1).
- **In the namespace, `strace_names_original` catches only attempts by a host name**, which fail with ENOENT. Every successful open there shows a path under the tmpfs root, which is never a name in `devices.tsv` (D1).
- **The control's strace half takes another path.** It uses a different parser (`opened`) from the real line (`named`). It runs on the host, so it never exercises the namespace path (D3).
- **The control's probe half does take the same path.** It uses the same parser and the same attribution. Its bios on the original came from 15 worker threads and none from the main thread, on the two images I checked. So on the host it shows that strace follows libzpool's threads.
- **Other routes to the original.**
  - An inherited fd: caught. `-y` prints the fd's target on every read and write, and `named` matches `<PATH>`.
  - A symlink: on the host, caught by the fd's target. In the namespace, the open fails.
  - `/dev/disk/by-*` names: caught as attempts, except `by-loop-ref` (S5).
  - A node made with `mknod`, a bind mount or a devtmpfs inside the namespace: passes the strace line. It also passes the probe, unless a traced thread queues a bio (the plant in D1).

### 2. `tool_identity` and `tool_lists_empty`

- **`tool_identity`** asserts that run's check before the import passed with the number the rig passed.
  - The tool prints the number it was given, after its stat(2) matched it (`skyzfs-reguid.c:776`). The judge compares that number with `clone-devno.txt`.
  - The line does not identify the build. All three builds print it, since the check before `kernel_init` stays in each.
  - With the trials build or the unguarded build, the line stays ok. What fails is `strace_names_original`, which names their stats of the MOS paths. `tool_resolver` drops to 0 refused, but that line is INFO (S1).
- **`tool_lists_empty`** asserts the tool's own read-back of the MOS after the last sync.
  - It is FAILED when the line is missing, when it is garbled (spaces for tabs, a trailing character), when it says `failed`, or when any count is not 0.
  - Its independent counterpart is `clone_no_aux`, from the kernel's import.
- **Both directions.** The two controls in `EXPECTED` fail either way: a MISSED, or a swapped verdict. The pins have no expected-FAILED entry, which is right.

### 3. A usage answer

- It gives exit 2 and cannot read as a pass. The judge returns before step 2, so the summary has only `trials_exit` and `tool_args`.
- A trials verdict beside it still gives exit 1, and a test covers this.
- The lines it leaves unjudged are left out, not shown as NA (S3).
- A malformed argument that does not reach the usage does read as a verdict (D4).

## Blocking

### B1. `config` alone meets the premise, so a run that strace did not follow passes every absence line (`reguid_check.py:442-452`)

- `texts = strace_files(self.p('strace'))` takes both `config.*` and `run.*`.
- `premise_probe_sees_clone` counts the bios on the clone from all those threads.
- `config` (the trials build, on the host) reads the clone's labels and queues 4 bios on the clone on every image.
- So the premise holds whatever the run's strace holds.

**Plants on the 26.04 artifact of 47281975636:**

| change to the artifact | judge at ff9c219 |
|---|---|
| none | exit 0; the premise counts 1133 bios: 4 of `config`, 1129 of `run` in 16 threads |
| `strace/run.*` removed: the run was not traced, or `-ff` was dropped, so the file has no `.TID` and `strace_files` skips it | **exit 0, "every line holds"**; premise "4 bios of the tool's on the clone"; `strace_names_original` "0 calls in 2 threads"; `probe_original` ok |
| only the run's first file kept, which is what strace without `-f` gives | **exit 0**; the main thread queued 0 bios on the clone; "0 calls in 3 threads" |

All five runs split the same way: `config` 4 bios on the clone each time, `run` 1002 to 1276 in 16 threads.

**Why it blocks.**

- These two absences are the point of the rig.
- The premise is the one line meant to stop them from passing blind. In the judge's words, "A probe that sees nothing of the tool shows nothing." It does not stop them.
- The rig will be dispatched again on later changes of the tool and of the pin. It would pass a run whose strace missed `run`.

**Change.**

- Count the premise's bios from `run`'s threads only (`strace_files(..., 'run')`).
- Require `execve("/reguid", ...) = 0` in those files. Without it, the premise, `strace_names_original` and `probe_original` are ERROR.
- Add a unit test: a fixture trace with only `config`'s bio on the clone (tid 400) must give the premise ERROR. Today it gives ok.

**How sure:** certain. The plants are on the run's own artifacts.

## Defects, not blocking

### D1. `strace_names_original` sees attempts by a host name, not opens (`reguid_check.py:197-206`, `464-468`)

**What the line can see.**

- In the namespace, strace prints every successful open with a path under the tmpfs root. The clone's own open reads `openat(AT_FDCWD</mnt/skz-reguid/root>, "/dev/clone", O_RDWR|O_DIRECT) = 5</mnt/skz-reguid/root/dev/clone>`.
- No such path is in `devices.tsv`. So `named` can match only a failed attempt by a host name, such as the unguarded build's `newfstatat` of the MOS paths.

**Plant.**

- I added three calls to one of the run's strace files:
  - `mknodat(..., "/x", S_IFBLK|0600, makedev(0x7, 0x1)) = 0` (7,1 is the log);
  - `openat(..., "/x", O_RDWR|O_DIRECT) = 9</mnt/skz-reguid/root/x>`;
  - a `pread64` on fd 9.
- The judge: exit 0, `strace_names_original` ok.
- With one bio from that thread on 7,1 added to the trace: `probe_original` FAILED "log 1", exit 1.
- So such an open is caught only when a traced thread queues a bio for it.

**The route is open in the rig.**

- The tool runs as root with every capability, and the tmpfs is mounted without `nodev` (`reguid-rig.sh:222`, `231`).
- N4 drops `CAP_MKNOD` and `CAP_SYS_ADMIN`.
- The description says more than the lines do: "under any name", and "the controls show that the strace and the probe would have seen it".

**Change (cheap).** The data already supports a stronger line.

- On all five runs, the tool's successful opens after `execve("/reguid")` are exactly `/config`, `/dev/clone` (twice), `/dev/random` and `/dev/urandom`. Its failed attempts are `/etc/hostid` and `/proc/self/task/*/comm`.
- Pin that set: every successful open by the tool after its exec is one of those four. This is N4's planned item 1, "every path it opened, compared with an allowed list".
- Add `-yy` and fail on any original `MAJ:MIN` in the run's files.
  - strace 6.8 (24.04) and 6.19 (26.04) both print `<block 7:1>` on a device fd.
  - `named` then needs to accept `<PATH<` as well as `<PATH>`, and the `IO` pattern the same.
- In the rig's namespace, mount the tmpfs `nodev,nosuid` and drop the two capabilities (`setpriv --bounding-set -mknod,-sys_admin`). The rig then runs in the isolation N4 describes. If you keep it as it is, say so in the header.

**How sure:** certain for the judge, from the plant. That libzpool would make a node is very unlikely. The point is that the line does not pin what the description says.

### D2. The probe takes its threads from strace, and sees bios, not opens (`reguid_check.py:443-446`, `586-590`)

- **Attribution.** A thread strace does not see is not counted: an io_uring worker, or the kernel's writeback of a buffered write. B1's fix makes a strace that misses `run` visible. It does not make the probe independent.
- **What it sees.** A bio queued from one of the tool's threads. An open with no I/O is invisible to it. libzpool opens block devices with `O_DIRECT` (the strace shows it), so libzpool's own I/O is attributed. A buffered write without a sync would go out from a kworker.
- **Lost events are not checked.** `trace_pipe` writes `[LOST N EVENTS]` lines, and the judge ignores them. The five runs had none. Their trace windows of 1.7 to 3.2 s held 28 601 to 180 025 trace lines; 24.04 amd64 had the most.
- **Suggestions.**
  - Set ftrace's own process filter: `set_event_pid` on a subshell that runs `config` and `run`, with `options/event-fork`. The probe then stands apart from strace.
  - Or add N4's planned probe on the block device's open: a kprobe on the open, if the runners' kernels have kprobe events. I did not check that.
  - Make a `LOST` line inside the window ERROR.

### D3. The control does not exercise the real line's parser or its path (`reguid_check.py:576-585`)

- `ctl_strace` uses `opened()`, while `strace_names_original` uses `named()`.
  - I planted a `named()` that always returns nothing. Both controls stayed CAUGHT, and the judge gave exit 0 on all five artifacts.
  - Only the unit tests catch that plant, and they do.
- The control runs on the host, outside `unshare` and `chroot`. It never produces the `</mnt/skz-reguid/root/...>` form that the real run prints.
- **Change (one line).** Also require `named()` hits for each of log, cache and spare in `ctl_strace`. On each of the two images I checked, it matches 55 of the control's lines.

### D4. Failures of the rig read as verdicts on the tool (exit 1)

The header and the workflow say that exit 2 is the rig's own error. Four plants say otherwise:

| plant (copy of the 26.04 artifact) | judge |
|---|---|
| the rig stopped at step 4: `rig-error.txt` says "mknod", and the files of steps 4 and 5 are absent | exit 1: `orig_online_beside_clone` FAILED "no status". `healthy()` returns "no status" (`reguid_check.py:309-310`), and `pin` judges it (`510`) |
| the namespace's strace never started: `run.rc` 1, run.txt "strace: not found", no `run.*` | exit 1: `tool_exit`, `tool_identity` and `tool_lists_empty` FAILED; the premise is ok (B1) |
| `run` given a malformed device number: the rig's `majmin` gives `7,4`, and `run` wants `7:4` | exit 1: run prints `identity failed Invalid argument`, not the usage |
| `EXPECTED` without `ctl_probe` (a judge bug) | a KeyError and a traceback, exit 1, empty summary |

A job that is cancelled or times out in step 2 would land in the first row too, if the Judge step (`always()`) runs on the partial output.

**Change.**

- A missing status, events or iostat file is ERROR.
- With no `execve("/reguid") = 0` in the run's strace, the run is not judged (ERROR), and neither is `tool_exit`.
- The rig checks `D_CLONE` against `^[0-9]+:[0-9]+$` before the run.
- `main` maps an exception to exit 2 and a summary line.

### D5. No pull request runs the judge's tests once this merges

- The judge's tests run only in the rig's own workflow. That workflow has no `pull_request` trigger, and its push trigger is for `skyzfs-testing*` branches only.
- `ci.yml`'s `lint` job and `skyzfs-ci.yml` run the tests of most kernel judges (cut, agent, cache, clone, restore, nodeb, powercut). They do not list `test_reguid_check.py`.
- The rigs whose tests are not there (daemon, replay, control) run on pull requests that touch `tests/kernel/`.
- So once this merges, a pull request from any other branch that changes `reguid_check.py` runs none of its 49 tests.
- **Change.** Add `python3 tests/kernel/test_reguid_check.py` to both.

### D6. The control runs whatever the original's export gave (`reguid-rig.sh:265-276`)

- If `zpool export skzrgorig` fails (busy, or held past `lim 120`), the unguarded build still runs on the host.
- It then opens the live pool's log, cache and spare `O_RDWR` and writes their labels.
- `export.rc` reaches the summary only as INFO, in `ctl_exit`.
- **Change.** When `export.rc` is not 0, skip the control and make it ERROR.

## Suggestions

- **S1. Pin what shows that the guarded build ran.**
  - Make `tool_resolver` a pin: each of the original's log, cache and spare paths (from `devices.tsv`) is refused at least once.
  - With the trials build or the unguarded build, it reads 0 refused.
  - Together with `build.sh`'s check of the split, this asserts that the production build ran, which `tool_identity` does not.
- **S2. `lim` on the pool after the tool.**
  - `zpool status -v -P skzrgorig` at `reguid-rig.sh:238` and `254` runs without `lim`.
  - These are the two points where the original would be suspended if the tool had harmed it (CLAUDE.md).
  - Line `127` comes before the tool and is fine.
- **S3. NA for what a usage answer leaves unjudged.** List the step-2 keys as NA, with "not judged: the rig's error above". A reader then sees what the run does not show.
- **S4. The kernel's import as §5.4 has it.**
  - `zpool import -d DIR -f -N` at `246` has no `-R`.
  - Without it, `cachefile` is not `none`, and the clone sits in the runner's `zpool.cache` until its export.
  - §5.4's import is `-f -N -R <root>`.
- **S5. `devices.tsv`.**
  - The `by-loop-ref` names hold a literal `\x2f`. strace prints a backslash as `\\`, so `named` can never match them.
  - The table is read right after `zpool create`, with no `udevadm settle`. The `by-label` and `by-uuid` names come from that create's events. They were there on all four images, so this is about robustness.
  - Those two names are shared by every member of the pool. On 24.04-arm they point at the log, on the other images at the data device.
- **S6. The rig's push filter** leaves out what the rig sources: `tests/kernel/blktrace.sh`, and `lim.sh`, `net-try.sh` and `apt-fallback.sh` in `tests/lib/`.
- **S7. The description and the header.**
  - The 1006 to 1280 bios "of the tool's on the clone" include `config`'s 4.
  - The workflow header says the judge "says what each line rests on". The docstring marks the premises "(rig)", but the summary does not say it line by line.

## `trials.sh` (in #223's tree; for its author, since this PR's workflows run it)

### T1. E does not require the opens it claims (`trials.sh:230`, `256-264`)

- E's row says it shows the opens of the original's cache and spare.
- The trial only requires that something of the original was touched, and the log's open alone gives that.
- Suppose a change of the pinned release stopped opening cache and spare from the MOS during the load. E would still pass. G's, R's and P's "untouched" for cache and spare would then show nothing, and no line would say so.
- **Change.** In E, require `opened > 0` for cache and for spare. In A, require it for the log.

### T2. `second_import_opens` does not require the second import to have run (`trials.sh:241-252`)

- `again=0` is set whatever the second import's `config` and `run` returned.
- A second import that fails before `spa_load` reaches the aux lists reads as 0 opens, the passing value.
- In the five runs, every second import printed `import ok` through `export ok`.
- **Change.** Require `import\tok` in `again.txt`, or its exit 0.

### The other cases

They test what their rows say:

- G, R and P fail if the resolver lets an open through (`opens > 0`).
- I and L require their own refusal line before `spa_import`, with no `resolver` or `import` line.
- M requires two holes.

I checked this in the code and in the nine lines of each artifact's step 1. I could not run the trials here (no loop devices).

## The workflows

**Checked and found right.**

- In both jobs that install packages, `apt-fallback.sh` runs after the checkouts and before apt. The `unit` job installs none.
- Artifacts are named `reguid-rig-<image>` and `reguid-trials-<image>`.
- The 60- and 40-minute timeouts sit well above the 2 to 5 minutes the jobs take. The build took 66 s on 4 CPUs.
- A build that lacks one of its three binaries fails the build step.

**Notes.**

- **On this PR the trials job is green with nothing tried.** The merge commit has no `contrib/`, so on both images every step after "Is there a tool at this commit" was skipped. The description says so.
- **For the lead: #223 gets no trials run until this merges.** #223's `pull_request` run takes the workflow from #223's merge commit, which does not have it. Once this is in, #223 needs a push, or a dispatch of the trials on its head.
- **Duplicate runs.** After that, a push to a `skyzfs-*` branch with a pull request open runs the trials twice, once for the push and once for the pull request. `skyzfs-ci.yml` steps aside in that case; this workflow does not.
- **The default `tool_ref`** stays 8275434 until the tool merges, as the description says.

## What ran at which head

**Run 47281975636**: dispatch at f892d61 with `tool_ref` 8275434, 06:31-06:35 UTC, four images, success.

- Its summaries come from f892d61's judge, without bc04c04's two lines.
- `reguid-rig.sh` and the workflow's steps at f892d61 are those of ff9c219. Only the default `tool_ref` differs.
- I re-judged its four artifacts at ff9c219. Exit 0 on each, with the figures in the description:
  - the original's log took 1339, 4246, 5784 and 3377 write ops/s beside the clone;
  - the copy held the data device suspended 299, 291, 454 and 513 ms;
  - the controls saw 13 bios each on log, cache and spare.

**Run 47288008520**: the push of ff9c219, 07:21-07:24 UTC. The push carried bc04c04, so the path filter matched.

- `reguid, ubuntu-26.04`: success, with the head's judge in the job, exit 0:
  - the premise counted 1122 bios, 4 of them `config`'s;
  - `tool_identity` 7:4, lists 0/0/0, 3 refused paths;
  - 0 calls in 230 threads;
  - controls 13/13/13;
  - the log took 2162 write ops/s beside the clone.
- The check (no kernel): passed.

## CI on ff9c219 at 07:40 UTC

**Done.**

- `shellcheck`: success.
- `e2e`: success.
- `skyzfs-reguid-trials`: success, with nothing tried (above).
- `skyzfs-reguid-rig` (push): success.

**Cancelled.**

- `skyzfs-daemon-rig`: every job, ten seconds after it started (07:18), with no rerun.
- `skyzfs-kernel-probe`: its two kernel jobs (07:18).
- This PR touches `tests/kernel/`, so both rigs' filters require them. Whether a cancelled run counts is the lead's call.

**Still running.**

- `ci`: `lint`, `s3-backends` and `unit-arm64` in progress; `test` and `chart-lint` queued.
- `coverage`: in progress.
- `skyzfs-replay-rig`: its two jobs with no kernel passed; all six kernel jobs are in progress, the last of them started at 07:40.

So CI is not green on the head. Even without B1, the PR could not merge yet.

## Could not verify

- I did not run the rig or the trials, because this container has no loop devices, ZFS module or ftrace. Everything about the kernel's behaviour comes from the five artifacts.
- Whether the runners' kernels have kprobe events (D2).
- That `trace_pipe` prints a `LOST` line under overload on these kernels. ftrace's documentation says it does; I did not provoke it.
- shellcheck at CI's version. I have 0.9.0 here; CI's shellcheck job passed on the head.

---
_Generated by [Claude Code](https://claude.ai/code)_
