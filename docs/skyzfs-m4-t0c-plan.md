# M4.T0c, the efficiency harness: the catch-up's tail and a full store (testing, 2026-12-16)

M4.T0b (#303, merged at c63d3624) measures criterion 1 of design §9's M4 row as `docs/skyzfs-m4-t0-plan.md` defines it. Its runs showed two faults of the harness, and neither one is a fault of the daemon. First, the window's first commit still carries the catch-up (§1). Second, the store can fill the runner's disk (§2). This note says how M4.T0c fixes both. It changes no criterion, no definition of U, L or Map(N), and nothing in the daemon. Terms are those of the M4.T0 plan. **G** is the pool's last committed group at the aging's end, and **K** is the window's length.

## 1. The window starts one commit later

**Evidence** (review of #303, https://github.com/skyzfs/skyzfs/pull/303#issuecomment-7757211909, checked against each job's `cuts.tsv`). Today c0 is the first head whose group is past G, and c1 is its child. Every ratio_window above 1.07 comes from c1 alone:

| run | ratio_window | c1 U / L | c2..cK |
|---|---|---|---|
| 7303dac8 PR 49694334842, 26.04, autotrim off | 1.281 | 1.831 (265.9 / 145.2 MB) | 1.003 |
| de86d53d dispatch 49671923224, arm, autotrim off | 1.345 | 1.702 | 1.011 |
| 9648319a dispatch 49683698812, arm, autotrim on | 1.286 | 2.017 | 1.008 |

c0 is the catch-up's last commit. It maps the aging's backlog (7.6 to 23.9 GB) and takes minutes to upload. Meanwhile 24 to 28 groups of the window's load are taken and replaced, and they merge into c1. c1's map then holds blocks that were freed again before c1 (a map of 266 MB against an L of 145 MB). So c1 is the catch-up's tail and not a steady cut. In the 15 jobs judged since d6d1531e, c2..cK is 1.003 to 1.023.

**The rule.** On head's chain, oldest first:

- **B** is the first commit whose group is past G. Today's c0 is the head read at the poll that first saw a group past G. B is defined on the chain, so a commit that lands between two polls cannot move it.
- **T**, the tail, is B's child.
- The new **c0 is T**. The window c1..cK is the K commits after T, so K keeps its meaning (K commits whose maps hold only the window's load) and stays 20.
- The recording waits for head's group to pass G (as now). It then waits for T, and for K more commits.
- B is reported among the backlog's commits (`backlog_*`, as now). T gets lines of its own, INFO, never inside ratio_window: `tail_u`, `tail_l`, `tail_map`, `tail_groups` (T's parent's group + 1 .. T's group) and `tail_ratio`.

**The pin `window_clear_of_catchup`** reads groups from node B's log. Its bound is exact: c0's parent is B. That is, c0's parent's group is past G and c0's grandparent's group is not. It keeps `window_after_catchup` (c0's group past G). Plants:

- c0 = B, a window that includes the tail: the parent's group is not past G, so the pin must FAIL.
- c0 = T's child, a window that skips two commits: the grandparent's group is past G, so the pin must FAIL.

**Rows already published** (the #303 description, plan §7 and §8's runs) describe a window that includes the tail. **M4 step 7's baseline is not taken from them.** Their "without c1" figures are ΣU / ΣL over c2..cK, 19 commits and not K = 20. They are information only.

## 2. A full store

**Evidence.** One filesystem holds MinIO's data (`WORK/minio-data`), the volume's image and the read-back copies: `/`, about 120 GB free at the start on ubuntu-26.04 and 123 GB on ubuntu-26.04-arm (`df.txt`). Main has no GC, so the bucket keeps every segment. Figures:

- **Completed jobs.** In the 21 jobs since 075018dd that completed (4 GiB, K = 20, 6 MiB/s, aging multiple 2), the bucket held **12.9 to 29.1 GB** at the end (bytes listed). The backlog alone was 7.6 to 23.9 GB, and the window 0.2 to 0.6 GB.
- **Jobs that did not catch up within the 30-minute bound.** They PUT 72.7 GB (f00eacf8, all ok) and 117 GB (de86d53d).
- **The de86d53d job.** MinIO refused 81 segment PUTs with **507**. The daemon's free-space hold, at 1.5 GB free under its reserve of 5.0 GB (`serve-1.log`), held the pool's writes, so the generator stopped.
- **The disk rule** (`eff-record.sh` `need_bytes`) budgets vol × (0.7 + multiple) + 1 GiB for the bucket: 11.8 GiB at 4 GiB, against the 29.1 GB seen. It passes only because the runners have about 120 GB.

**Budget per job and image.** The bucket gets **8 × vol**: 32 GiB at 4 GiB, above the 29.1 GB seen. With 2 × vol for the image and the read-back and 4 GiB of slack, as now, a 4 GiB run then needs 44 GiB, which fits on both images. The workload is unchanged: vol 4 GiB, K 20, 6 MiB/s and aging multiple 2 stay as they are. The floor below stops a catch-up that would fill the disk before it fills, and a job stays within about 45 minutes. The rig deletes nothing from the bucket, because node B reads it.

**The floor.** F = R + W, where:

- R is the daemon's free-space reserve, as the daemon states it.
- W is the window's allowance: 2 GiB (three times the largest window seen), plus 1.5 × vol for the seed after the window, plus the ctl_lost phase.

The recording reads the free space of MinIO's filesystem at every poll of the catch-up wait and of the window wait. If the free space drops below F, the recording stops at once, as at the bound: it writes `catchup.txt` with state `store_full`, takes the counts, stops the load and the daemon, and runs the judge.

**A 507 before cK's swap** means the store is full whatever df says (MinIO keeps a free floor of its own). The judge then reads no ratio. Its 507s are the rig's store and not the daemon's cost.

**The pin line `store_room`.** PASS when free space stayed ≥ F at every poll through cK and no PUT before cK's swap got a 507. Otherwise **NOT MEASURED (store full)**, a cause of its own beside the catch-up bound. The line gives the free space, F, the bytes listed so far, the segment PUTs and the 507 count.

**Exits.** These follow the bound's rule, as the lead ruled on #303:

- 0 only when store full is the only cause and the pins that can be read pass (`u_total_match`, `refs_chain`).
- Upload errors whose refused PUTs are all 507 belong to that cause.
- Any other upload error, a refused status other than 507 outside the ctl_lost phase, a proxy fault or a missing counter: exit 2 at once, with the cause's words, as `eff_check.py bound` does now.
- A readable pin that fails: exit 1.

**Also.** The window wait still counts 900 polls (`eff-record.sh:447`), the fault that 7303dac8 fixed in the catch-up wait. It gets the same clock bound.

## 3. Tests first, then one dispatch per image

Each test fails on the wrong behaviour, and each pin has a planted fault:

1. **`window_clear_of_catchup`.** PASS on the base fixture (c0 = T). FAIL on c0 = B and on c0 = T's child (the two plants).
2. **The tail's lines.** `tail_*` exact on a fixture. A mutation that puts T into the window's sums fails `ratio_window`'s exact value. The tail is never in `u_total`.
3. **The recording's waits.** A fixture of the loops with a stubbed log: the recording waits for T and then K commits above T, and c0.txt names T. Both waits are bounded by the clock; this fails on the 900-poll window wait.
4. **`store_room`.** One PASS fixture, and three NOT MEASURED (store full) cases:
   - free space below F at a poll: exit 0;
   - the same with u_total disagreeing, or the refs chain broken: exit 1 (planted by fixing either pin at PASS);
   - a 507 before cK's swap, with upload errors all 507: exit 0.

   A 500 refused before cK's swap, or upload errors with a non-507 refusal, ends with exit 2. Plants: F ignored, the 507 count ignored.
5. **The disk rule.** `--need 4 2` gives 44 GiB, and `--check` refuses one byte under it.
6. **The free-space read.** `EFF_TEST_FREE` stands in for df in the fixture.

**Runs.** The PR's own run (26.04, both autotrim settings). Then one dispatch of `skyzfs-eff-rig.yml` with images `["ubuntu-26.04","ubuntu-26.04-arm"]` and autotrim both: four record jobs, 13 to 20 minutes each when the window opens and up to about 45 when the run stops at the bound or the floor. About an hour of wall time.

## 4. Not done, and unsure

- **Skipping one commit may not always be enough.** If T itself uploads slowly, T's child could carry a tail too. In every job seen, c2..cK is 1.003 to 1.023, so the rule skips one commit and no more. A rule by measure (open at the first commit whose span of groups is short) is not proposed.
- **R, the daemon's reserve,** appears in its log line but may not be in its status file. Should the rig parse the log, or should coding add a status key?
- **8 × vol rests on 21 completed jobs, all at 4 GiB.** Other sizes are not shown.
- **Arm with autotrim on opened a window in 1 run of 3.** With the floor, such a run ends store full or at the bound. Step 7 may get no baseline for that job unless the uploader catches up. That is a question for the lead (and for M4.4's GC), not one the harness can settle without lowering the load.
- **The rig deletes nothing from the bucket.** A rig-side GC of the orphan segments of replaced cuts would save disk, but it would change what node B can read. It is not proposed.
