## Review of #197 at b47095b (base `zfs-topology` 9666ce1)

I read the diff cold first, then the description and the earlier automated review. The scope is as stated: six files (two workflows, `tests/bench/minio.sh`, `store_delay_check.py` and its test, `tests/obs/held-pool-obs.sh`), with no product code and no `tests/kernel` file. `bash -n` and `shellcheck -x` (0.9.0) are clean on both scripts. The judge's 10 tests pass locally.

**Verdict: one finding blocks the merge (B1).** It is about the held-request course, and one of this head's own runs shows it. N1 can merge once B1 is fixed. D1 to D3 below are better done in this pull request but do not block.

### Blocking

**B1. `held-pool-obs.sh:115`, `:263-271`: `held` counts every request in flight, not the held one. In the arm run, the write course stopped sampling before its hold began.** The status key `held` is `c.in_flight` (`crates/skyzfs-ublk/src/status.rs:2045`), which is "requests fetched and not committed yet" (`pump.rs:351`) plus the commits the test build keeps back (`serve.rs:706`). With the writer running, a sample can see ordinary I/O. The earlier automated review reached the same reading. Here is what this head's runs show:

| image (run) | write timeline | `write_held` | writer's longest gap | deadman ereports in `write_events` |
|---|---|---|---|---|
| 26.04 (46980223095) | held 0, 0, then 1 from t=30 | 30 s to 687 s | 660 s | 7 |
| 24.04 (46980419734) | held 0, then 1 from t=15 | 15 s to 685 s | 660 s | 7 |
| 26.04-arm (46980419734) | **t=0 held 10, t=15 held 0 at txg 38, then the loop ended** | **"0 s to 15 s"** | **1 s** | **0** (5 events) |

On arm, group 39's uberblock write was held after the sampling had ended. The hold shows only in `write_scrub` ("in 00:11:01") and in the kernel log (`txg_sync` blocked 122 s and 245 s). The arm row of results therefore says the writer did not stall and ZFS posted no deadman event. That is false, and it is the line that would go into the notes for M3.1b. The same flaw also defeats the course's own guard against a wrong byte, "never held in 300 s", in both courses: ordinary I/O at one sample and none at the next produce a "held" record with nothing held.

Suggested fix:
- In the write course, take `held_at` only once the pool's txg (kstat) has reached group `txg + AHEAD − 1` and `held` is still at least 1 one sample later.
- In both courses, do not accept a release before `held_at + HOLD_S − SAMPLE_S`.
- In the read course, take `held_at` only while the reader is still running.
- Rerun the arm write course before its figures go to the lead.

### Defects and gaps, not blocking

**D1. `store_delay_check.py:22-24`, `:34`, `:118-119`, `:132`: `ctl_no_delay` cannot fail by itself.** If `premise_store_fast` holds, the median "before" wait is under MS/2. Then at least one "before" GET waited under MS, so the control reads CAUGHT. It reads CAUGHT in every run that gets judged, and SAME only together with exit 2. The documented path "Exit 1: … or the control does not" cannot happen:
- Plant: dropping `'SAME'` from the exit-1 test at line 132 leaves all 10 tests passing.
- `test_the_control_alone_cannot_pass_a_slow_store` already says as much.
- I fed the judge five variants of this PR's 26.04 artifact: as is (exit 0), the delay absent (exit 1), the host delayed (exit 1), the delay doubled (exit 0) and the delay ten times over (exit 0). `ctl_no_delay` read CAUGHT in all five.

What the control says is true, but it is not a control in this repository's sense: a line that would read otherwise if what it guards broke. Either drop it and say that `premise_store_fast` is what shows the rule rejects an undelayed store, or replace it with one that can fail. For example, a fourth phase at `delay $((MS/2))`, judged against MS, must be caught. That shows the pin measures the delay's size and not merely the presence of some delay. The description's "Control: … CAUGHT" needs the same change.

**D2. No ceiling: a doubled or tenfold delay passes with exit 0** (the variants above, on the run's own data). The job is said to "hold it to" the 10 ms origin. The error would be on the conservative side for M3 (the daemon would look worse, not better), but a ceiling is cheap. The kept-connection medians were 10.46, 10.78 and 10.57 ms. A pin such as "kept-connection median under 1.5 × MS" would catch a delay applied twice and leave the runs' margin. New connections read about 2 × MS because of docker's proxy (next point), so the ceiling belongs on the kept series.

**D3. The tests do not pin which GETs the pin looks at.** I planted 23 changes, one at a time, on copies of the judge, and pasted the results from the output file. These survived all 10 tests:
- `every_get_waits` skipping the 4 MiB GETs;
- `every_get_waits` skipping the new-connection GETs (only skipping the kept series is caught);
- the host pin's bound moved from MS/2 to MS;
- `premise_store_fast`'s bound moved from MS/2 to MS;
- `premise_reuse` changed from `!= 1` to `> 1`;
- the control removed from exit 1 (D1).

Removing a kind from the `STORE` tuple is "caught" only by a KeyError in the fixture, which builds its data from `sdc.STORE`. The other 17 plants were caught. Tests with one short 4 MiB GET, one short new-connection GET, and values at 0.5 × MS would close these.

**D4. `held-pool-obs.sh:205`: a bare `sync` (all file systems, no limit) in `prepare`.** Suppose the read course's export fails. Line 293 records that and carries on, and `unserve` deletes the device under a pool that is still imported. The write course's `sync` then walks that pool's datasets too. The repository bounds this call elsewhere: `lim 60 sync -f` in `daemon-rig.sh:2691`, `failed-volume-obs.sh:287` and `hole-rig.sh:199`. CLAUDE.md asks for `lim` on commands that may meet a failed pool. `lim 120 sync -f "$WORK/mnt/$POOL/data/target"` covers it. How likely the hang is depends on the state of the pool left behind (medium certainty); the fix is one line.

**D5. `held-pool-obs.sh:157` vs `:137`: nothing reads `stop-all`**, so on an abnormal exit the writer keeps writing. This was already raised on the PR; I agree with it.

**D6. `held-pool-obs.sh:7-8`, `:309`, `:323` and the workflow header: "exits 0 unless it could not set up".** A course whose own setup fails is recorded as "not run" and the script still exits 0. A run in which both courses fail their setup is green and observes nothing. Exit 2 when no course ran, or a summary heading that says so, would fix it.

**D7. `skyzfs-store-delay.yml:77-92`: a transport failure of `curl` inside `minio.sh probe` ends the step with curl's own code** (for example 7), and `set -e` gives no table. A failed `minio.sh up` also leaves no summary line. The header promises exit 2 for the rig's own error. This is low impact.

### Nits

- `store_delay_check.py:5-7`: the usage line leaves out the required `--count`, so the documented command fails in argparse.
- `store_delay_check.py:20-21`: `pin_removed` "waited MS at the median"; the code (line 116) requires under MS/2.
- `held-pool-obs.sh:22-27` says "a dozen transaction groups after the import". The code (`:84`) and the description count from the export, which is right: X+12, where X is the export's newest uberblock. The import itself used 6 of those groups on all three images (export 27, txg 33 after the import).
- `held-pool-obs.sh:81-83` cites `MAX(ashift, UBERBLOCK_SHIFT)`; the macro is `MIN(MAX(ashift, 10), 13)`. It gives the same 4 KiB at ashift 12.
- "A slot's write is the first write covering its first byte" holds only if group X+12 writes an uberblock. An empty group writes none (`vdev_config_sync` returns early when nothing changed), and the slot's next write is then group X+44's, while the record still names X+12. This did not happen in any run.
- `held-pool-obs.sh:226`: the `+ 4096` was raised already. My reading is that it is the second 4 KiB of the first L0 block, not a correction for sector size or ashift. zdb's offset is already in bytes (`DVA_GET_OFFSET` shifts the 512-byte field), and the block's asize is 0x20000 in all three runs (`L0 0:a4000:20000`). It is correct here; one line of comment on why would help.
- `held-pool-obs.sh:128`: `events_count` says "for the pool" but counts the events of all pools.
- `minio.sh:20-27`: "everything MinIO answers waits MS, on a new connection and on a kept one … as a store MS away would". In the artifact, `time_connect` is about 0.1 ms under the delay (docker's proxy accepts at once), and a new connection's first byte comes 2 × MS after the request. The total time matches a store MS away; the split between the connect and the first byte does not. The description says this; the script's comment does not.
- `test_store_delay_check.py` is not in `ci.yml` / `skyzfs-ci.yml` beside the other bench tests. It runs only in its own path-filtered workflow. That works, but it is inconsistent with the other bench tests.

### Checked, nothing found

- **The read byte.** First L0 DVA offset + 4 MiB + 4096. A DVA counts from the end of the two front labels and the boot area (`VDEV_LABEL_START_SIZE`, 4 MiB). libzfs does not take `/dev/ublkbN` for a whole disk, so it does not partition it; the other rigs add `0x400000` the same way. zdb at `-ddddd` prints one DVA, and the script checks that it is on vdev 0. The data is not read at import: the block's birth group is 11 against the export's 27, and `spa_load_verify` reads data only when rewinding. So the held read is the application's. Confirmed on all three images: the read ended after 660 s, exit 0, and the data matched. A gang block, raidz or a mirror cannot occur on this single-device pool.
- **The uberblock slot.** The ring of label 0 is at 128 KiB, a slot is 4 KiB at ashift 12, there are 32 slots, and the slot is `txg % 32` (equal to `txg & 31`; no multihost, no raidz expansion). Slot 7 = 39 % 32, at byte 159744 = 128 KiB + 7 × 4 KiB. The write to label 0 is one of four children of the zio that `vdev_uberblock_sync_list` waits on, so holding it holds the group's sync whichever label is written first. The `+12` is `AHEAD`, by design, not an off-by-one. `txg_sync` was blocked on all three images.
- **Limits and teardown.** Every `zpool`, `zfs`, `zdb` and status call is under `lim`. A command substitution of `lim` is safe, because `lim` writes to temporary files and a child left behind holds no pipe. The daemon's orderly stop releases the hold at once. A suspended pool is left behind on purpose, as the header says.
- **Workflows.** `contents: read`. The held-pool job has its `apt-fallback` step; the store-delay jobs install nothing. Inputs are checked by regex before use.
- **Exit codes.** Exit 2 for a failed premise is right by the repository's convention.

### CI at b47095b

Nothing was still running when I last read (22:28 UTC): 22 check runs succeeded and one was skipped (Publish badges). What I read:
- **Store delay** (runs 46980263965 on 26.04 and 26.04-arm, 46980223218 on 26.04): exit 0 on each, every premise holds, the least MinIO wait was 10.42, 10.70 and 10.50 ms, the host's median was 0.21 to 0.54 ms.
- **Held pool** (push run 46980223095 on 26.04, dispatch run 46980419734 on 24.04 and 26.04-arm): the `results.tsv` and timelines from the artifacts.
  - The read course on all three images: the application's read exited 0 after 660 s with its data intact; the writer went on (longest gap 1 s); 6 deadman ereports and 1 delay; the scrub was clean; no I/O error, timeout or abort in the kernel log.
  - The write course: see B1.
- `ci`, `skyzfs-ci`, `coverage` and `e2e`: green; I read only their conclusions.

---
_Generated by [Claude Code](https://claude.ai/code)_
