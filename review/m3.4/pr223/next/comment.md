## Next look at #223 at b231bc79da1c4ac462eee941000fcc890a186667

**Verdict.** No defect blocks the merge on my side.

- The head is still b231bc7. It has not moved since this look was asked for.
- Both defects from my first look are fixed.
- The pair rule in `read_labels` is the lead's rule as written. Its test across all 324 recorded cuts caught every fault I planted in the rule, and every fault I planted in its oracle that changes a cut's result.
- The three identity-change cuts are listed in the description as known refusals. Each is a clean refusal, not a wrong accept, and the test pins exactly those three.
- Case O and the resolver's `O_EXCL` work as answered. Both have now run on a kernel runner at this head. A dispatch of the reguid rig with `tool_ref=b231bc7` is green on `ubuntu-26.04` and `ubuntu-24.04-arm`. Its strace shows the clone opened `O_RDWR|O_EXCL|O_DIRECT`.

Two new findings from the automated review at this head are valid. I confirmed each against its source; they are 1 and 2 below.

- **Finding 1 (transaction group 0)** is a real divergence from what OpenZFS reads. I found no ZFS write that reaches it. It is one line and one test to close. Because it amends the lead's rule, it should be fixed here or ruled on by the lead before the merge.
- **Finding 2 (the device number)** is minor.

**Not ready to merge yet.** CI at the head is far from done. At 09:28 UTC, of 55 check runs, 27 had completed (green, or skipped as expected), 11 were running and 17 were queued. Among the unfinished ones:

- `ci.yml`'s `test` and `unit-arm64`;
- the daemon rig;
- the agent rig, including the rerun of `rt`.

The trials workflow at this head is green on both images. The dispatched reguid rig's `ubuntu-24.04` and `ubuntu-26.04-arm` jobs have not finished. See "CI" at the end.

### What changed since my first look (ff46580..b231bc7)

- **a68af3a**: the tool, the trials and `build.sh`.
- **7c04eec**: `read_labels` by pairs.
- **56a6948**: a merge of `zfs-topology` at 15300fd.
- **f47c1b0**: the three inline findings.
- **b231bc7**: nine lines of doc comment on `OtherDevice`, and nothing else.

I read the whole diff, then the answer (issuecomment-7406924243) and the three inline threads.

### Defects

**1. `read_labels` takes the newer pair where OpenZFS takes a label at transaction group 0.** `crates/skyzfs-nvlist/src/lib.rs:447-454`, raised as [r4797824957](https://github.com/skyzfs/skyzfs/pull/223#discussion_r4797824957).

- **Severity:** low. **Certainty:** the divergence is certain; that ZFS can reach it is unlikely. **Blocking:** no, but it should be fixed here or ruled on by the lead.
- **What OpenZFS does.** I read 2.4.1's `vdev_label_read_config` (`module/zfs/vdev_label.c:838-855`). The first valid label that has no `txg`, or has `txg` 0, is taken as it is, and the loop stops. The comment there says "newly added vdevs may not have been completely initialized".
- **Why L0 decides.** `read_labels` requires all four labels to read, so the first valid label is always L0. Whenever the even pair is at txg 0, ZFS reads the even pair, whatever the odd pair says.
- **The scenario.** The even pair is at txg 0, the odd pair is at txg N (with N no higher than the group), and both name the same pool, vdev and top-level vdev. `read_labels(…, group)` passes the identity check and returns the odd pair at N. ZFS would load the txg-0 configuration. For a reader whose purpose is to read what ZFS reads, that is a wrong accept.
- **Can ZFS reach it?** I found no write path that does.
  - `vdev_label_init` writes txg 0 (`vdev_label.c:1184-1188`) only for a vdev whose guid was just generated (create, add, attach) or for an aux device. Any older labels left under the new ones therefore name another guid, and the identity check refuses them.
  - `vdev_config_sync` writes the even labels first. So the state that does occur is the reverse: even at N, odd at 0.
  - The recorded cuts confirm this. At group 4 in each of the nine recorded pools, the even pair is at 4 and the odd pair at 0. There `read_labels` and ZFS agree, because L0 comes first and is not at 0.
  - At none of the 324 cuts is the even pair at 0.
- **The fix.**
  - When the pairs differ and `even.txg == 0`, refuse. A variant of its own, or `Disagrees` at label 0, would do.
  - Add a unit test: even at 0 and odd at N is refused, and even at N with odd at 0 reads N.
  - Taking the even pair, as ZFS does, would also match. Refusing keeps the rule's shape and fails closed.

**2. An out-of-range device number passes the parse.** `contrib/skyzfs-reguid/skyzfs-reguid.c:789`, raised as [r4797825383](https://github.com/skyzfs/skyzfs/pull/223#discussion_r4797825383).

- **Severity:** low. **Certainty:** certain. **Blocking:** no.
- **What glibc does.** glibc's `%u` converts with `strtoul` and stores the low 32 bits. It also accepts a sign, leading blanks and `+`. With glibc 2.39, `sscanf(s, "%u:%u%c", …)` returns 2 for each of these:

  | input | read as |
  |---|---|
  | `4294967303:4` | `7:4` |
  | `-1:0` | `4294967295:0` |
  | `99999999999999999999999:4` | `4294967295:4` |
  | `" 7: 4"` | `7:4` |

- **The effect.**
  - A number that cannot be a device exits 1 with `identity failed …`, where the usage contract says exit 2.
  - A wrapped spelling of the clone's number is accepted.
  - Nothing else can be reached this way. The pre-check (832) and the wrapper (216) both compare against the node's own `st_rdev`.
- **The fix.** Parse each part with `strtoul`: digits only, `errno` and the end pointer checked. Then bound it, either to Linux's `major < 4096` and `minor < 1 << 20`, or at least to `UINT_MAX`.

### The pair rule and its test

**The rule as built** (`lib.rs:419-455`):

1. All four labels must read.
2. L0 must equal L2, and L1 must equal L3 (`Disagrees` at 2 or 3).
3. Pairs that differ must agree on `pool_guid`, `guid` and `top_guid` (`OtherDevice(field)` at 1). Pairs that differ must not share a txg (`Disagrees` at 1).
4. The pair with the highest txg not above the group is read (`AfterGroup`).

That is the lead's rule.

**Faults planted in the rule**, one at a time and restored after each. Every one was caught:

| plant | caught by |
|---|---|
| `<=` made `<` | `every_recorded_cut…`, `two_pairs…` |
| no filter by group | `every_recorded_cut…`, `two_pairs…` |
| lowest pair taken | `every_recorded_cut…`, `two_pairs…` |
| no identity check | `every_recorded_cut…`, `pairs_that_name…` |
| no `guid` check | `every_recorded_cut…`, `pairs_that_name…` |
| no `top_guid` check | `every_recorded_cut…`, `pairs_that_name…` |
| identity checked only when the even pair is older | `every_recorded_cut…`, `a_pair_whose…` |
| no check within a pair | `a_pair_whose_two_labels_differ…` |
| differing pairs at the same txg accepted | `a_pair_whose_two_labels_differ…` |
| even pair always taken | `two_pairs…` |

**Faults planted in the oracle of `every_recorded_cut_reads_its_labels`** (`tests.rs:925-978`), with the rule correct.

These made the test fail, as they should:

- `<` for `<=`;
- the lowest pair taken;
- no filter by group (the `rewind` and `rewindsync` cuts at group 39, where the odd pair is at 51, need it);
- every cut read at the record's end;
- the cut read two records late, which takes in the L1 write;
- one expected refusal dropped.

These did not fail it, and none matters:

- The oracle reads the even pair only. At every recorded cut that reads, the pair taken is the even one, so the odd-pair branch rests on `two_pairs…` (which caught the matching plant in the rule).
- The cut is read one record early or one late. The neighbouring records are the flush and an uberblock write, which do not change the labels.
- `cuts > 300` is loosened to `cuts > 0`. That is the suggestion below.

**The three identity-change cuts** (`config` at groups 20, 25 and 35):

- The description lists them under its known refusals, each with its field and its cause (reguid, attach, and the detach where the remaining disk takes the mirror's guid).
- Each refusal is an `Err` at label 1 with `OtherDevice(field)` and no configuration.
- The test asserts that the refused set is exactly these three (`tests.rs:968-975`). So a wrong accept of any of them fails it, and so does a new refusal anywhere else. The identity-check plants above were caught by this test as well as by the unit test.

### Case O and `O_EXCL`

**Case O** (`trials.sh:37`, `172`, `292`; the check at `skyzfs-reguid.c:292-299`; `ConfigError::Log` in the codec):

- Built here at the head, on file-backed devices, it exits 1 with `config failed the leaf is a log device`. The original's files are untouched and no resolver or import line is printed.
- On the runner (dispatched rig, `ubuntu-26.04`, step 1), its row reads `O exit=1` with nothing of the original opened or named.

**`O_EXCL`** (`skyzfs-reguid.c:205-216`):

- **What it adds.** A clone node that something holds exclusively is refused with EBUSY before any I/O. Such holders are kernel ZFS (an imported pool's leaf), a mount, dm and md. It does not see a non-exclusive opener, such as a plain `open` or a `dd`. The `stat` pre-check and the wrapper's `fstat` stay as they were.
- **Stale state.** None. The claim belongs to the open file and ends at its last close, a crash or `kill -9` included.
- **Races.** libzpool opens the clone twice, one open after the other: the untrusted load, then the trusted load. The runner's strace shows both opens with `O_RDWR|O_EXCL|O_DIRECT`, and both succeed.
  - If another exclusive opener takes the device between the two opens, the second open fails with EBUSY. The import then fails with exit 1, and the second load has written nothing. That fails closed.
  - While the tool holds the clone, a kernel `zpool import` of it is refused, which is what we want.
- **Error path.** `resolver refused PATH open: ERR` is printed, the error is returned, and the vdev's open fails, so the import fails with exit 1. The merged rig's judge reads the line's third field, so the new fourth field does not break it.
- **Regular files.** On Linux, `O_EXCL` without `O_CREAT` is ignored for a regular file, so the file-backed trials are unaffected.
- **For the agent's package.** The agent must not hold an exclusive open of the clone itself while the tool runs, or the tool refuses. That fails closed, but it is worth a line in the package's notes.

### My earlier findings

- **Defect 1** is fixed by the pair rule above.
- **Defect 2** is fixed: `run` keeps a `strdup` copy of the leaf's path (819), and `ENOMEM` has its own path.
- **S3 (`fstat` refusal never exercised): not done. I think that is acceptable.**
  - In production, the only device node in the namespace is the clone, made by the agent. The `stat` pre-check (832) catches every mismatch that is not a race. The `fstat` check stays as defence against a race that nothing inside the namespace can run.
  - A cheap row would test the wrapper's own refusal with no timing. Hold the clone with an exclusive open, for example `python3 -c 'import os,time; os.open("/dev/loopN", os.O_RDONLY|os.O_EXCL); time.sleep(120)' &`. Then expect `resolver refused /dev/clone open: Device or resource busy`, `import failed`, exit 1, and the original untouched.
  - That row covers the `O_EXCL` branch, not the `fstat` one. Neither branch is reached by any trial today.
- **S4** is done: the second import counts only with exit 0 and `lists ok log=0 cache=0 spare=0`.
- **S5** was passed to testing and is still open on `zfs-topology`. `tests/kernel/reguid-rig.sh` still gives the clone 512-byte loops and does not pass `ashift=12`. The only evidence for 4096-byte logical blocks is the author's local `losetup -b 4096` run of G, P and I. That does not block this pull request. It should be closed before the agent's package runs the tool on ublk devices.
- **S6** is done: `clearenv()` is the first call in `main` (926).
- **S7** is done. `build.sh` takes `DEBUG_CPPFLAGS` and `DEBUG_CFLAGS` from the tree's Makefile (`-UDEBUG -DNDEBUG`, empty), the same flags libzpool gets.
- **S8** is done. `run` is compiled out of the trials build, and `build.sh` checks that `skyzfs-reguid-trials run …` exits 2 with the usage and nothing on stdout.
- **S9** is done. I ran each point here:
  - a malformed `MAJOR:MINOR` exits 2;
  - a new GUID of 0, and one equal to the pool's own, each exits 1 with its own message;
  - `0x…` for a GUID exits 2;
  - the root's type is checked;
  - relative paths and paths with a NUL are refused in the codec.

**The three inline threads:**

- **The log leaf** is case O, above.
- **The aux list without its array:** `mos_aux_count` now returns the lookup's error when the object exists. I checked that by reading; no trial reaches it.
- **The name length:** `MAX_NAME` (32766) is enforced in `encode_size`, the encoder and the decoder, and the test covers both directions.

### Suggestions (none blocks)

1. **Pin the counts** in `every_recorded_cut_reads_its_labels` (`tests.rs:976-977`): exactly 324 cuts and 37 read between the pairs, not `> 300` and `> 0`. A fixture change, or a parse that drops cuts, would then show up as a changed number, not pass quietly.
2. **The `O_EXCL` row** described under S3 above.
3. **The README** (`contrib/skyzfs-reguid/README.md`) has not changed since 8275434. "What keeps the original's devices closed" names case L as the one-leaf refusal. One sentence each would cover the log-leaf refusal (case O) and the EBUSY refusal of a clone held exclusively.

### Gates I ran at the head

- `cargo fmt --all --check`: clean.
- `cargo clippy -p skyzfs-nvlist --all-targets -- -D warnings`: clean.
- `cargo test -p skyzfs-nvlist`: 37 passed, 1 ignored.
- `RUSTDOCFLAGS=-D warnings cargo doc -p skyzfs-nvlist`: clean.
- The toolchain was rustc 1.100.1, the current stable.
- The crate has no features, and nothing in the workspace depends on it.
- `bash contrib/skyzfs-reguid/build.sh`: exit 0, with both split checks.
- I did not run workspace-wide clippy and tests here. b231bc7 differs from f47c1b0, where the author ran them four ways, only in doc comments. `ci.yml`'s `test` and `unit-arm64` will cover the head.

### What I could not verify

- **Anything with a block device here.** This container has no loop, ublk or ZFS module. The `O_EXCL` and EBUSY behaviour above rests on the kernel's semantics and on the runner's strace, not on a run of my own.
- **The ignored cross-check** between the tool and the crate (`cargo test -p skyzfs-nvlist -- --ignored` with the tool built). I did not run it at this head; the author reports it passing.
- **4096-byte logical blocks** (S5), on any runner.
- **Whether ZFS can ever leave the even pair at txg 0 under an odd pair of the same identity** (defect 1). That rests on reading `vdev_label_init`'s callers, not on a recording.

### CI at the head (b231bc7, read at 09:28 UTC)

The pull request's own runs, 55 check runs in all:

- **Completed green (27, three of them skipped as expected):**
  - `skyzfs-ci`'s gate (its lint, test and `unit-arm64` skipped as expected with a pull request open);
  - `e2e-tier-a`;
  - `ci.yml`'s `shellcheck`;
  - the k3s UDS and install smokes;
  - the control rig on `ubuntu-24.04` and `ubuntu-26.04-arm`, with its table and judge;
  - the agent rig's `fz`;
  - node B's record and check on `ubuntu-26.04-arm`;
  - the no-kernel logic jobs of node B, the stand-in, the cache rig, the cut-daemon rig, the agent rig and the daemon rig;
  - the `changes` and `which …` jobs.
- **Running (11):**
  - `coverage`;
  - `ci.yml`'s `unit-arm64`;
  - the daemon rig (`ubuntu-24.04`, `ubuntu-26.04` and `ubuntu-26.04-arm`, daemon);
  - the agent rig's `rt` (the rerun the push brings);
  - the control rig on `ubuntu-26.04`;
  - node B's record and check, and restore, on `ubuntu-26.04`;
  - the cut-daemon record on `ubuntu-26.04-arm`;
  - the publish rig's no-kernel logic.
- **Queued (17):**
  - `ci.yml`'s `test`, `lint`, `chart-lint` and `s3-backends`;
  - the agent rig's a1, a2, b, bd, d, f, k and r;
  - the cut-daemon record on `ubuntu-26.04` and `ubuntu-26.04-upload`;
  - the publish rig on `ubuntu-26.04`;
  - restore on `ubuntu-26.04-arm`;
  - the cache rig's `which jobs`.
- **Nothing has failed so far.**

**The reguid workflows.** The trials workflow and the reguid rig were not on this pull request's base when b231bc7 was pushed: #224 merged about a minute later. So neither ran on the pull request itself. Both were dispatched on `zfs-topology` with `tool_ref=b231bc7`:

- **The rig** ([run 47305238820](https://github.com/skyzfs/skyzfs/actions/runs/47305238820)):
  - `ubuntu-26.04` is green. Every line holds, the trials pass (all ten cases, O among them), and the resolver refused the original's three devices.
  - `ubuntu-24.04-arm` is green.
  - `ubuntu-24.04` is running and `ubuntu-26.04-arm` is queued.
- **The trials workflow** ([run 47305234240](https://github.com/skyzfs/skyzfs/actions/runs/47305234240)) is green on `ubuntu-26.04` and `ubuntu-26.04-arm`.

**Base.** The pull request's base is 15300fd. `zfs-topology` is now at ebd46bd (#224, testing files only), and the pull request still merges (`mergeable_state` unstable).

**What the merge needs.**

- From me, nothing that blocks.
- Defect 1 should be fixed here or ruled on by the lead.
- The running and queued jobs should finish green, `rt` among them.
- The dispatched rig's two remaining images at this head should finish green.

---
_Generated by [Claude Code](https://claude.ai/code)_
