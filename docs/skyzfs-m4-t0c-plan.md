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
- B is reported among the backlog's commits (`backlog_*`, as now). T gets lines of its own, INFO, never inside ratio_window: `tail_u`, `tail_l`, `tail_map`, `tail_groups` (T's parent's group + 1 .. T's group) and `tail_ratio`. Today c0 is only mapped (`one_commit "${CS[0]}" map`, `eff-record.sh:589`). For `tail_l`, T is also read back with `get` and checked with `zdb`, as the window's commits are. That adds one read-back to the 20 a job makes today.

**The pin `window_clear_of_catchup`** reads groups from node B's log. Its bound is exact: c0's parent is B. That is, c0's parent's group is past G and c0's grandparent's group is not. It keeps `window_after_catchup` (c0's group past G). Plants:

- c0 = B, a window that includes the tail: the parent's group is not past G, so the pin must FAIL.
- c0 = T's child, a window that skips two commits: the grandparent's group is past G, so the pin must FAIL.

**The window's first cuts, as INFO** (the lead's answer on this plan). One commit skipped is enough for now, and there is no adaptive rule. Every window prints the ratios of its first four cuts, c1..c4 (c2..c5 in #303's numbering, where c1 was the tail), as `window_first_cuts`. A window whose first cut, c1, is above 1.10 gets the line `window_first_cut_high`, with c1's hash and ratio. That line is INFO and not a failure. It is revisited once there is data.

**Rows already published** (the #303 description, plan §7 and §8's runs) describe a window that includes the tail. **M4 step 7's baseline is not taken from them.** Their "without c1" figures are ΣU / ΣL over c2..cK, 19 commits and not K = 20. They are information only.

## 2. A full store

**Evidence.** One filesystem holds MinIO's data (`WORK/minio-data`), the volume's image and the read-back copies: `/`. At the start, `disk.txt` shows 120,350,834,688 bytes (112.1 GiB) free on ubuntu-26.04 and 123,196,448,768 bytes (114.7 GiB) on ubuntu-26.04-arm. Main has no GC, so the bucket keeps every segment.

- **Completed jobs.** In the 21 jobs since 075018dd that completed (4 GiB, K = 20, 6 MiB/s, aging multiple 2), the bucket held **12.9 to 29.1 GB** at the end (bytes listed). The backlog alone was 7.6 to 23.9 GB, the window 0.2 to 0.6 GB and the seed 3.92 to 4.02 GB. At the window's opening the bucket held at most about 24.7 GB (23.0 GiB; 9648319a, arm, autotrim on).
- **Jobs that did not catch up within the 30-minute bound.** They PUT 72.7 GB (f00eacf8, all ok) and 117 GB (de86d53d).
- **The de86d53d job.** MinIO refused 81 segment PUTs with **507**. The daemon's free-space hold, at 1.5 GB free under its reserve, held the pool's writes, so the generator stopped.
- **The disk rule** (`eff-record.sh` `need_bytes`) budgets vol × (0.7 + multiple) + 1 GiB for the bucket: 11.8 GiB at 4 GiB, against the 29.1 GB seen. Today the read-back (vol plus the log device's copy, 4.25 GiB at vol 4) fits only in the daemon's reserve, which is freed when the serve stops. It passes only because the runners have about 120 GB.

**The reserve R is read, not assumed.** The daemon's free-space reserve is `FLOOR_MULTIPLE` (3) × `zfs_dirty_data_max` (`crates/skyzfs-local/src/inplace/bound.rs:29,54`, `inplace/space.rs:207`), so it follows the runner's RAM. The runs show 5,028,970,496 bytes on ubuntu-26.04 and 5,016,387,584 on ubuntu-26.04-arm (4.68 and 4.67 GiB). For a complete volume, `skyzfsd status` prints `cache_reserve` and `cache_fs_free`. The rig reads them at every poll, takes R from `cache_reserve`, and refuses 0 as the rig's error. There is no daemon change and no new key. Before the serve, the start check computes R the same way from `/sys/module/zfs/parameters/zfs_dirty_data_max`. Like `floor()` (`bound.rs:54-58`), it takes 3 × the parameter and rounds up to whole 4 MiB regions (`FLOOR_REGION`). Without the rounding, the comparison with `cache_reserve` would end in exit 2. At the window's open the rig checks that figure against `cache_reserve`, and a difference is the rig's error. The daemon's log line on the hold (`bins/skyzfsd/src/serve.rs:888`) appears only once free space is under the reserve. If present, it is copied as INFO.

**The bucket's cap C = 8 × vol** (32 GiB at 4 GiB, accepted by the lead) is a **run-time cap**:

- At every poll, the rig reads the bucket's bytes: the sum of the offered bytes of the ok PUTs in the PUT log so far. That over-counts a key PUT twice, so the cap errs closed.
- Until cK's swap, the cap leaves room only for what the window still needs, W:
  - the window, 2 GiB (three times the largest seen);
  - the ctl_lost phase's faulted and retried PUTs, at most four segments of 8 MiB, allowed 64 MiB. Its commits fall in the window's allowance.
- W is 2.06 GiB, so before cK the run is **store full** when the bucket passes C − W = 29.9 GiB at 4 GiB.
- The seed is not reserved for before cK: `ratio_seed` is an INFO line. After cK, the seed is stopped if the bucket would pass C, and `ratio_seed` reads NOT MEASURED (store full). The window stays measured.
- C rests on 21 jobs, all at 4 GiB and aging multiple 2. With another multiple, the rig refuses to start (the rig's error) until a run shows that multiple's bucket.
- **The largest bucket at a window's opening**, summed from the PUT log up to `catchup.txt`'s `put_lines`, for the runs that have one (de86d53d onward):
  - 26.04, autotrim off: 21.6 GiB (7303dac8, PR run 49694334842);
  - 26.04, autotrim on: 11.4 GiB (de86d53d, dispatch 49671923224);
  - 26.04-arm, autotrim off: 10.0 GiB (de86d53d, dispatch 49671923224; the only such run with `catchup.txt`);
  - 26.04-arm, autotrim on, which is not a baseline row: 23.0 GiB (9648319a, dispatch 49683698812).

  The new rule's window opens one commit later, so T (up to 0.27 GB seen) adds to these figures. The margin under the 29.9 GiB trip is 8.4 GiB on the largest baseline row and about 6.9 GiB on arm with autotrim on. The disk bound stays as tight.
- **A smaller K is not a lever.** Q1 needs K ≥ 20, and the window is only 0.2 to 0.6 GB of the bucket.

**The free-space floor.** F = R + RB + max(0, C − bucket) + S, where:

- RB is the read-back still to come, vol + 0.25 GiB;
- S is 4 GiB of slack;
- the max term is the bucket's remaining room under its cap.

At every poll the run is store full when `cache_fs_free` < F. With the start check below, this trips only when something besides the image and the bucket takes the disk.

**The start check.** It needs image + C + RB + R + S = vol + 8 × vol + (vol + 0.25 GiB) + R + 4 GiB:

| runner | free at the start | R | need at vol 4 | spare |
|---|---|---|---|---|
| ubuntu-26.04 | 112.1 GiB | 4.68 GiB | 4 + 32 + 4.25 + 4.68 + 4 = 48.9 GiB | 63.2 GiB |
| ubuntu-26.04-arm | 114.7 GiB | 4.67 GiB | 4 + 32 + 4.25 + 4.67 + 4 = 48.9 GiB | 65.8 GiB |

At vol 8 the need is 8 + 64 + 8.25 + 4.7 + 4 = 89.0 GiB, which still fits. vol 16 does not. `--need VOL MULT` gives this figure for multiple 2 and refuses any other multiple.

**A 507 before cK's swap** means the store is full whatever the counts say (MinIO keeps a free floor of its own). The window is then not read. Its 507s are the rig's store and not the daemon's cost. A 507 after cK's swap (in the ctl_lost phase or the seed) leaves the window measured, and `ratio_seed` reads NOT MEASURED (store full).

**Where it is recorded.**

- A store full in the catch-up wait ends it as the bound does. `catchup.txt` gets the state `store_full`, and `read_catchup` accepts it beside `opened` and `bound_hit`.
- A store full in the window wait leaves `catchup.txt` at `opened`, which `catchup_bound_hit` judges as now.
- Every case writes a new file, `store.txt`, with:
  - the state (`room` or `full`) and the phase (catch-up, window, after cK);
  - `cache_fs_free`, R, F, the bucket's bytes, C, W;
  - the count of 507s, and the PUT log's line at that moment.
- **The pin line `store_room`** reads `store.txt`. PASS when the state is `room` and no PUT before cK's swap got a 507. Otherwise **NOT MEASURED (store full)**, a cause of its own beside the catch-up bound. The pins that need a window read NOT MEASURED, as in `judge_hit`.

**Exits.** These follow the bound's rule, as the lead ruled on #303:

- 0 only when store full is the only cause and the pins that can be read pass (`u_total_match`, `refs_chain`).
- Upload errors whose refused PUTs are all 507 belong to that cause.
- A refs PUT refused 412 behind the uploader's own other write is no cause (added 2026-12-27). A cut's swap and the lease's renewal are two conditional writes of one object. When both start from one version, the store refuses the later one with 412, and the uploader reads the refs again and writes again. The judge accepts such a PUT only when the log and the bodies show all of it: an ok write of the other kind took the refs version it was built on, one winner accounts for one refusal, its retry is ok after it, and the refused PUT, its base, its winner and its retry name one holder of the lease at one epoch, with an expiry above 0 in each renewal (a release keeps the holder and the epoch and sets it to 0). A swap's retry moves head to the same commit with the same rows (the rule of `u_lost_attributed`, `docs/skyzfs-m4-t0-plan.md` §8). `stop_refs_races` gives the count and the bytes. The bodies are decoded when the store is full, before its cause is read.
- Any other upload error, any other refused status than 507 outside the ctl_lost phase (every other 412 included), a proxy fault or a missing counter: exit 2 at once, with the cause's words, as `eff_check.py bound` does now.
- A readable pin that fails: exit 1.

**Also.** The window wait still counts 900 polls (`eff-record.sh:447`), the fault that 7303dac8 fixed in the catch-up wait. It gets the same clock bound.

## 3. Tests first, then one dispatch per image

Each test fails on the wrong behaviour, and each pin has a planted fault:

1. **`window_clear_of_catchup`.** PASS on the base fixture (c0 = T). FAIL on c0 = B and on c0 = T's child (the two plants).
   `window_first_cuts` exact on a fixture. `window_first_cut_high` appears when c1 is above 1.10 and not at 1.10, and leaves the exit unchanged. A plant that drops the flag must fail its test.
2. **The tail's lines.** `tail_*` exact on a fixture. A mutation that puts T into the window's sums fails `ratio_window`'s exact value. The tail is never in `u_total`.
3. **The recording's waits.** A fixture of the loops with a stubbed log: the recording waits for T and then K commits above T, and c0.txt names T. Both waits are bounded by the clock; this fails on the 900-poll window wait.
4. **`store_room`.** One PASS fixture, and five NOT MEASURED (store full) cases:
   - the bucket past C − W (29.9 GiB) before cK: exit 0;
   - the bucket past C after cK: the seed stopped, the window measured, `ratio_seed` NOT MEASURED (store full);
   - `cache_fs_free` under F at a poll: exit 0;
   - the same with u_total disagreeing, or the refs chain broken: exit 1 (planted by fixing either pin at PASS);
   - a 507 before cK's swap, with upload errors all 507: exit 0;
   - `catchup.txt` at `store_full`: read, not refused.

   The cases that must not read store full, or must end otherwise:
   - a 507 after cK's swap: the window measured, `ratio_seed` NOT MEASURED;
   - a 500 refused before cK's swap, or upload errors with a non-507 refusal: exit 2;
   - `cache_reserve` 0, or one that differs from the start check's: exit 2.

   Plants: the cap ignored, W ignored, the seed reserved before cK (it must fail on a bucket between 23.9 and 29.9 GiB), F ignored, every 507 counted (it must fail on the 507 after cK).
5. **The start check.** `--need 4 2` gives 4 + 32 + 4.25 GiB + R + 4, with R from `EFF_TEST_DIRTY_MAX`. The test's parameter is chosen so that 3 × it is not a whole number of 4 MiB regions, so the test fails without the rounding up. `--check` refuses one byte under it, and refuses multiple 3.
6. **The free-space and bucket reads.** `EFF_TEST_STATUS` stands in for `skyzfsd status` in the fixture, and the bucket's bytes come from a fixture PUT log.

**Runs.** These runs verify M4.T0c and are not step 7 (§4). The PR's own run (26.04, both autotrim settings). Then one dispatch of `skyzfs-eff-rig.yml` with images `["ubuntu-26.04","ubuntu-26.04-arm"]` and autotrim both: four record jobs, 13 to 20 minutes each when the window opens and up to about 45 when the run stops at the bound or the floor. About an hour of wall time.

## 4. Decided, not done, and unsure

The lead's answers on this plan:

1. One commit skipped is enough for now. `window_first_cuts` and `window_first_cut_high` (§1) give the data to revisit it.
2. No daemon change. The rig takes R and the free space from `skyzfsd status` (`cache_reserve`, `cache_fs_free`), so nothing is hard-coded. This replaces the earlier answer of a 5.0 GB constant (§2).
3. 8 × vol (32 GiB) is accepted as a run-time cap. It rests on 21 jobs at 4 GiB and multiple 2, and the rig fails closed (§2).
4. **Step 7 takes its baseline from the rows that give one:** 26.04 with autotrim on and off, and arm with autotrim off. Arm with autotrim on opened a window in 1 run of 3. It stays NOT MEASURED until M4.4's GC or a decision on the load. No number is given for it.

**What step 7 and criterion 1 can claim.**

- **This PR's dispatch is not step 7.** It verifies M4.T0c. Step 7 (`docs/skyzfs-m4-t0-plan.md:252`) is two dispatches per image, each on one runner: one with the proxy and one without (§3 of that plan, `proxy_cost_*`, not built yet). The baseline is not taken until both have run, after M4.T0c merges.
- **Run counts.** In step 7 each baseline row (image × autotrim) rests on **one** window from the dispatch with the proxy. Runner noise between runs is not measured by it. If the lead wants more runs per row, step 7 says so before it runs.
- **4 KiB pages only.** Every figure is from runners with 4 KiB pages (`docs/skyzfs-m4-notes.md` line 13: 16 and 64 KiB pages are the owner's item 23, and hosted runners have 4 KiB only).
- **No judgment of criterion 1.** `RATIO_LIMIT` stays `None`, so every ratio is INFO and nothing here judges ≤ 1.5 ×.
- **G6.** Until M4.4, G6 has no arm row with autotrim on to judge.
5. The rig does no GC and deletes nothing from the bucket.

Not done: all of it. This PR is the plan only. The code, its tests and the runs follow in the M4.T0c PR.

Unsure:

- If T itself uploads slowly, T's child could carry a tail too. `window_first_cut_high` will show it, and the rule is revisited with that data.
- 8 × vol is not shown at sizes other than 4 GiB, nor at other aging multiples. The largest baseline row's bucket at a window's opening (21.6 GiB) is 8.4 GiB under the 29.9 GiB trip.

## 5. Step 7: the attempt rule (fixed before any step-7 run)

**Why.** The review of #310 (https://github.com/skyzfs/skyzfs/pull/310#issuecomment-7760152984) found that every "store full" in #310's runs was a failed catch-up, not a bucket that filled at a steady rate. The two full jobs lost 29.06 and 29.34 GB of cuts (`lost_cut_bytes`), uploaded 6 and 4 cuts, and abandoned 27 and 32. A failed catch-up gives no window, never a skewed one. So the ratio a window gives can be trusted, but whether a row gets one is chance.

In #310, 26.04 with autotrim off opened a window in 1 of 2 runs, and arm with autotrim on in 0 of 1. Before that, #303 had 1 of 3 for arm with autotrim on. The rule is fixed here so that the number of attempts is not chosen after seeing the results.

**An attempt** is one record job: one image × one autotrim setting, from one dispatch of `skyzfs-eff-rig.yml`.

- **Which attempts count.** Only attempts at one commit of the harness count. For this round that commit is bc183147, the head of #312 when its three dispatches ran (49734167078, 49734241585, 49740143792). Each dispatch runs `images ["ubuntu-26.04","ubuntu-26.04-arm"]` with autotrim `both`, so each row (image × autotrim) gets one attempt per dispatch. Runs from before that commit (#303, #310) are listed as history and are not counted, and so is the pull request's own run (26.04 only).
- **Later commits** keep those attempts counted only if they change no code the daemon runs (its non-test code) and no measuring code of the harness:
  - `eff-record.sh`;
  - `put_count.py` and `churn.py`;
  - `eff_check.py`'s judging, which is everything in it but the `attempts` table;
  - the workflow;
  - `skyzfs-nodeb`.

  Commits that change only docs, tests, or tools other than those listed qualify: `skyzfs-nodeb` is measuring code. So do merges of `main` whose changes are test-only. The merge of #311 into #312 is one: it touches the block contract's model and its conformance suite (the feature `conformance`, which only tests and `skyzfs-blkcheck` enable; the daemon does not use the model) and the in-place harness (`#[cfg(test)]`). Any other change ends the round, and its attempts are history.
- **How many.** Three dispatches, so three attempts per row. The count is fixed in advance and does not depend on outcomes: there are no extra dispatches to get a window, and none is skipped because a row already has one.
- **What each attempt is.** Its outcome is read from its own `summary.md` and `results.tsv`:
  - **opened:** exit 0 and `ratio_window` INFO. The window was measured. A store that fills after cK still counts here, with `ratio_seed` NOT MEASURED.
  - **catch-up failed (store full):** exit 0 and NOT MEASURED (store full) before cK, with its `lost_cut_bytes`.
  - **catch-up failed (bound):** exit 0 and NOT MEASURED, because the catch-up bound was hit.
  - **rig error:** exit 2. It is listed, but it is not in the rate's count. If rig errors leave a row with fewer than three counted attempts, one more dispatch of that image is made, once.
  - **verdict:** exit 1. Step 7 stops and the job goes to the lead. A verdict is never averaged away.
- **What a row reports.** `eff_check.py attempts` produces it from the artifacts, never by hand:
  - each attempt with its outcome, `ratio_window`, `tail_ratio`, c1's U / L and `lost_cut_bytes`;
  - the **window-open rate**: opened / counted attempts;
  - the **row's ratio**: the median `ratio_window` of its opened windows, with their count. A row with no window opened reads NOT MEASURED, with its rate.
- **What it can claim.** A row's ratio holds only for runs that caught up. The rate says how often that happens; it is a figure, not a verdict. `RATIO_LIMIT` stays `None`. Three attempts measure neither runner noise nor the rate with any precision: 1 of 3 and 3 of 3 differ, 2 of 3 and 3 of 3 may not.
- **Arm with autotrim on** keeps §4's answer for this round. It is listed with its rate, and no number is given for it, even if one of its attempts opens a window. `attempts` prints "not a baseline row (§4 item 4)" in its baseline column, and gives its windows and median only as an observation. The lead's ruling on #312 lifts §4 item 4 for the next fixed-count round, in which all four rows count under one rule.
- **A row with one window** (n = 1) has a figure but no spread. The table says so, and it is never set beside n = 3 rows without that word.
- **Without the proxy.** Step 7 also asks for a dispatch without the proxy (`proxy_cost_*`, M4.T0 plan §3). The recording has no such mode yet. The lead's ruling on #312: it runs once after #312 merges, and until then these rows, which are with the proxy, are a **provisional** baseline (§4: "the baseline is not taken until both have run"). At fae161b0 (#312 merged) neither `eff-record.sh` nor the workflow can run without the proxy, so that dispatch cannot run yet. It needs a recording mode of its own: the daemon uploading to MinIO directly, on the same runner and seed as a run with the proxy, and its commits per minute and mean upload time reported as `proxy_cost_*`. That mode changes the harness's measuring code, so it is a work package of its own, and the baseline stays provisional until it has run.
- **The failed catch-up** is the uploader's behaviour on an aged image with no holes (M2.4e: "abandoned at the bound again and again"), not the harness's. It is an item of its own for the lead. The rule only counts it.
- **How often it happens since** (read from the job logs on 2026-12-27, no attempts of this rule). From 2026-12-16 04:00 UTC to 2026-12-27 15:00 UTC, 25 of 234 record jobs that ran to an end stopped on a full store, all in the catch-up and all on the cap: 26.04 autotrim off 13 of 112, 26.04 autotrim on 11 of 113, arm autotrim on 1 of 4, arm autotrim off 0 of 5. By 2026-12-20 it was 12 of 114 on 26.04 and after it 12 of 111, so no product change in between shows in it. The bucket is always just over the limit, by 3 to 126 MB, because the recording stops at the first poll that finds it there: that figure is no margin. The distance that counts is `lost_cut_bytes`, 27.5 to 30.7 GB in every one of them: 4 to 8 cuts uploaded and 26 to 37 abandoned. A larger cap would store more cuts that are lost. 23 of the 25 ended with exit 0, NOT MEASURED. The other two (runs 51933785638 and 52115486283) held one swap refused 412 behind a lease renewal, which the judge then took for a cause beside the store (§2, Exits).
