# M4.T0, the efficiency harness: plan (testing, 2026-12-15; for the lead's vet before any code)

M4.T0 measures criterion 1 of design §9's M4 row, *bytes uploaded per cut within 1.5 times the live bytes ZFS reports*, as `docs/skyzfs-m4-notes.md` defines it (entry M4.T0 at line 23; "How each criterion is shown", item 1, lines 55 and 56; Q1 at line 73). This note says how, part by part: what exists on `main` today (file:line, at cabce476) and what is new. Its first run on `main` as it is gives the baseline. Nothing here changes a criterion. Points that need the lead are marked **[Q-n]** and gathered in §9.

Terms, as the M4 note uses them:

- **Cut N**: the cut that commit N uploads. Commits are the uploaded cuts: cuts replaced before upload and abandoned cuts are folded into the next commit's map by design §5.2 (`docs/skyzfs-design.md` lines 314 and 318), so *K consecutive cuts* means K consecutive commits on head's chain **[Q-8]**.
- **U(N)**: the body bytes of every PUT the daemon sends while cut N is being uploaded (§3).
- **Map(N)**: the volume ranges whose content commit N changed (§5).
- **L(N)**: the bytes of Map(N) that ZFS holds allocated in pool state N (§6).
- **Ratio**: ΣU / ΣL over one window of K ≥ 20 consecutive commits (§7).

## 1. What exists, in short

| Piece | Where | Use here |
|---|---|---|
| Object store trait, one `put` per object, `put_if` for the refs object | `crates/skynbd-store/src/lib.rs:60`, `:62`, `:98` | where PUTs happen |
| The S3 client, `BehaviorVersion::latest()` (the SDK retries inside one `put`) | `crates/skynbd-store/src/s3.rs:37`, `:106` | why counting calls is not counting requests (§3) |
| The daemon's store is a concrete `Arc<S3Store>` | `bins/skyzfsd/src/upload.rs:147`, `:209` | where an in-process wrapper would have to sit |
| A wrapper precedent (`FaultStore`) | `crates/skynbd-store/src/fault.rs:63` | the shape of a test-only wrapper |
| Key scheme: `seg/`, `node/`, `commit/` | `crates/skynbd-engine/src/keys.rs:24`, `:42`, `:46` | classifying a PUT by its key |
| The refs object, one key per volume | `crates/skynbd-refs/src/object_store.rs:38` | head swap, cut row and lease share it |
| A commit PUTs its segments, rewrites every leaf of each touched 128 MiB shard, PUTs the index and the commit | `crates/skynbd-engine/src/lib.rs:1876`, `:1904`, `:1953`, `:2061`; `bins/skyzfsd/src/upload.rs:113` | U's kinds; nodes re-PUT under the same key, which a listing cannot see |
| Segments are raw bytes, 8 MiB at most, no header | `crates/skynbd-engine/src/lib.rs:518`, `:1533`, `:250` | Σ segment lengths bound Map(N)'s data bytes (§5) |
| A commit names the segments it introduced, with their lengths | `crates/skynbd-format/src/lib.rs:114`, `:126` | the map rule (§5) and the counter's check (§3) |
| A commit's extents, read from the public tree | `crates/skynbd-engine/src/maintenance.rs:568` (`commit_extents`, re-exported at `engine/src/lib.rs:49`) | the tree diff (§5) |
| A target diff rebased to each run's start | `crates/skynbd-stream/src/lib.rs:147` (`send`), `:132` (`same_reading`) | the map's cross-check (§5) |
| A read-only engine at any commit, hashes checked | `crates/skynbd-engine/src/lib.rs:983` (`open_at_commit`) | `get --commit` (§4) |
| `block_status` says only allocated or not | `crates/skynbd-engine/src/lib.rs:1710` | not enough for the map |
| node B: `get` by ref only; `log` prints head's chain | `bins/skyzfs-nodeb/src/main.rs:204`, `:244`, `:1208`, `:1304` | §4, §7 |
| The watcher reads `get --ref head` and can miss cuts | `tests/kernel/cut_watch.py:20`, `:184` | why a read by hash is needed |
| zdb on a copy from the bucket, with the log device beside it | `tests/kernel/nodeb_check.py:296`, `:385` | §6 |
| zdb's block list parsed, 4 MiB DVA offset | `tests/kernel/replay_check.py:595`, `:610`, `:637` | §6 |
| A daemon that uploads its own cuts to MinIO, its status, its drain | `tests/kernel/cut-record.sh:85`, `:795`, `:805`, `:1387` | the recording's skeleton (§2) |
| A pool with a log device; autotrim on with a short batch | `tests/kernel/cut-record.sh:1043`, `:1131` | §2 |
| MinIO on the runner, SigV4 by curl | `tests/bench/minio.sh:48`, `:71` | §3's listing |
| Status: cuts abandoned, replaced, and their balance | `crates/skyzfs-ublk/src/status.rs:239`, `:259` | the window's cut counts (§7) |
| No aged pool, no churn workload anywhere | (none in `tests/bench/topology-bench.sh` or `tests/kernel/`) | new (§2) |
| No GC runs in the daemon's path on `main` | `Engine::gc` (`engine/src/lib.rs:1395`) is called only from `crates/skynbd-api` | old commits stay readable (§7) |

## 2. The workload, on an aged pool

New: `tests/kernel/churn.py` (the generator), `tests/kernel/eff-record.sh` (the recording), both driven by `.github/workflows/skyzfs-eff-rig.yml`.

**Pool.** A volume of 4 GiB made by `skyzfsd create --endpoint --bucket --volume` (as `cut-record.sh:805`), sparse, served by a release build of `main` with default options. One data device on the volume and a 256 MiB log device on a loop file (design §6.1; as `cut-record.sh:1043`). `ashift=12`, `atime=off`, `compression=on` (lz4) with incompressible data, `recordsize=128K`, ZFS's trim tunables left at their defaults (the cut rig's batch of 4 at `cut-record.sh:1133` is not used: the harness measures the product). `autotrim=on` or `off` per job. On `main` a discard changes nothing in the store (design line 312), so the two arms should differ little; they are the baseline M4.2 is judged against.

**The generator** (`churn.py`, deterministic from a seed): files of log-uniform sizes from 4 KiB to 8 MiB in 64 directories; operations drawn as 50% partial overwrites (a random 4 KiB to 1 MiB range of an existing file), 30% new files, 20% deletes, the mix steered to keep the pool's fill between 65% and 75%; `fsync` after one operation in ten; a rate limit in MiB/s; a line per second to `churn.tsv` (bytes written, deleted, files, fill). A snapshotter beside it runs `zfs snapshot` on the dataset every S seconds and destroys the oldest beyond a keep count.

**Aging, before the window** (same pool, same daemon, uploading as it goes):

1. Fill to 70% with new files at full speed.
2. Churn at full speed, a snapshot every 2 s, keep 8, until the bytes written reach 2× the pool's size or 25 minutes pass. Fewer than 1.5× written is the rig's error (exit 2), since the pool would not be aged.
3. Record `zpool list -Hp -o size,alloc,free,frag`, the snapshot count and `churn.tsv`'s totals as INFO lines (`aged_*`).

**The window's load:** the generator at 6 MiB/s, a snapshot every 5 s, keep 12, for a settling minute and then until the window holds K commits (§7). Defaults: `K=20`, `S=5`, rate 6 MiB/s; all three are dispatch inputs **[Q-5]**.

**Within a job limit.** Estimates for one job, to be replaced by the first run's figures: build (cached) 10 min, aging 15 to 25 min (about 11 GiB through the daemon and to MinIO), window 3 to 6 min, export and drain (as `cut-record.sh:795`, 300 s limit) 5 min, read-back and zdb (§6) 20 to 40 min, judge 2 min: about 90 minutes; `timeout-minutes: 180`. Disk: the bucket keeps every object (no GC), so about 15 GiB of MinIO data, the 4 GiB image and the read-back image. The recording puts MinIO's data and the volume on the filesystem with the most free space, records `df` in the summary, and refuses to start below 30 GiB free (exit 2). Whether the arm64 image has that much is not known yet **[Q-9]**.

## 3. U: counting every PUT's size

**Choice: a counting proxy in front of MinIO** (`tests/kernel/put_count.py`), not an in-process wrapper of `ObjectStore` **[Q-1]**. The daemon's `remote` file names the proxy's port as the endpoint; node B's reads go to MinIO directly and are not counted.

Reasons:

- It counts **HTTP requests**, not trait calls. The S3 client retries inside one `put` (`s3.rs:37`, the SDK's standard retry mode). A wrapper of the trait sees one call per object, so it misses the bytes of retried attempts, which U must include.
- It measures **the build under test as shipped**: a release build of `main`, unchanged. A wrapper would need `Objects` (`upload.rs:147`) to change type under a feature, so the measured daemon would be a test-hooks build.
- Its count does not come from the code being measured, so it can later check M4.1's counters. Those count calls, so the two should differ by the retried attempts, and the comparison must allow for that.

Costs:

- An extra local hop with Python copying the bodies. Expected to cost well under the uploader's own pace, but it can slow uploads, and slower uploads mean more replaced cuts. The first run also measures one window without the proxy, on the same runner and same seed. It compares commits per minute and the mean upload time from the status, reported as INFO (`proxy_cost_*`).
- It cannot tell what a refs-object PUT carried. The head swap with the cut row, and a lease renewal, are PUTs of the same key (`object_store.rs:38`). All refs PUTs are counted in U as kind `refs` **[Q-2]**.
- About 300 lines of HTTP/1.1 handling: keep-alive, `Content-Length`, `Transfer-Encoding: chunked`, `aws-chunked` bodies, and `Expect: 100-continue`. Anything else is answered 502 and logged `unsupported`, which is the rig's error.

Rejected as well: `mc admin trace`, a debugging stream with no delivery promise whose format changes between releases.

**What it records**, one line per request to `put-log.tsv`: `ns_begin ns_end method key body_bytes decoded_bytes status outcome`. Here `decoded_bytes` is `x-amz-decoded-content-length` where the body is `aws-chunked`, else equal to `body_bytes`. `outcome` is `ok` (2xx), `refused` (HTTP error) or `aborted` (the client or MinIO closed the connection mid-request; `body_bytes` is then what was forwarded). Every method is logged; U counts PUTs. At SIGTERM it writes a `total` line, and the judge recomputes it.

**Kinds**, by key: `segment` (`seg/`), `node` (`node/`), `commit` (`commit/`), `refs` (`refs`), `other` (`sb/`, `emap/`, `skyzfs/manifest/`, anything else, named in the summary). Two more classes cut across kind: **lost**, the bytes of every PUT whose outcome is not `ok`; and **orphan**, the bytes of successful segment PUTs whose segment no commit of the run names (an abandoned cut's segments, a lost attempt's early PUTs; `engine/src/lib.rs:1771`).

**Attribution to cuts**, by key and order, not by clock. Cut N's PUTs run from the request after commit N−1's swap to commit N's swap inclusive. Commit N's swap is the first successful `refs` PUT after the successful PUT of `commit/<N>`. The uploader takes one step at a time, so its PUTs do not interleave across commits. The judge refuses (exit 2) a log in which a segment of commit N was PUT after `commit/<N>`.

**Checks of the counter** (pins, §8):

- `u_segments_match`: for every commit in the window, each segment it names has a successful PUT whose `decoded_bytes` equals the commit's recorded length (`format/src/lib.rs:114`).
- `u_listing_match`: after the drain, a ListObjectsV2 of the volume's prefix (curl with SigV4, as `minio.sh:71`, paged) shows each key's size equal to the last successful PUT of that key; no listed key written in this run lacks a PUT line; the listing's sum is at most the successful PUT bytes. The listing checks retained bytes only; U is not read from it (M4 note, line 55).
- `u_total_match`: the proxy's `total` line equals the judge's sums.

## 4. `skyzfs-nodeb get --commit HEX`

Today `get` needs `--ref` (`main.rs:244`) and reads through `Engine::open_ref` (`main.rs:1222`). New:

- `parse` (`main.rs:204`) takes `--commit HEX` (64 hex digits, read with `unhex`, `main.rs:800`). `get` needs exactly one of `--ref` and `--commit`; both, neither, or a bad hash is a usage error (exit 2).
- `get_commit<S>` opens `Engine::open_at_commit` (`engine/src/lib.rs:983`; the resolver checks that the commit and every node hash to their names, `engine/src/lib.rs:374`) and writes the same image as `get_ref` (`main.rs:1208`): a file of the volume's size, sparse where the content is zeros. It is the throwaway copy that §6 reads.
- Output `read commit HEX SIZE`. Exit 3 where the commit object is not in the bucket (`commit none HEX`). Exit 4 where the commit is there and its content is not (a segment or node missing, a hash that does not match), as for `--ref` (`main.rs:1187`).
- **Tests first**, in `main.rs`'s test module (`:1599`) on `MemoryStore`. They come in this order and must fail before the code:
  1. Three commits writing one block differently each time: `--commit` of the middle one reads the middle content, not head's.
  2. An unknown hash gives 3.
  3. A commit object whose bytes were altered gives 4.
  4. A missing segment below the commit gives 4.
  5. The parse errors above.

## 5. The tree diff: Map(N)

The engine's committed index is private, but the tree is public: `commit_extents` (`maintenance.rs:568`) returns a commit's extents from its nodes. New subcommand **`skyzfs-nodeb map --commit HEX`**, read-only, refusing a clone (a volume with a base) as out of scope.

- **Rule A, the map:** the extents of commit N whose target is `Data(Seg{segment})` with `segment` among the segments commit N introduced (`format/src/lib.rs:126`). Added to them are the runs where N reads `Zero` and N−1 read data (no bytes uploaded, reported apart).
- **Rule B, the cross-check:** the boundary-walk diff of N−1 against N with each target rebased to the run's start and zero equal to a hole, as `skynbd-stream` computes it (`stream/src/lib.rs:163` to `:215`).
- For the uploader's commits the two must give the same runs: a commit writes only new data into new segments. A disagreement is exit 4 (`map_rules_agree` fails).
- Output: `extent OFF LEN data|zero` lines, sorted and merged; then `parent HEX`, `segments COUNT BYTES` (from the commit) and `map_data_bytes`.
- Invariant used by the judge: `map_data_bytes ≤ segments BYTES`. The difference is dead slices within N's own segments, reported as `u_dead_in_commit`.

**Unit tests, written first** (in `bins/skyzfs-nodeb`, `skynbd-stream` as a dev-dependency):

1. Random writes over three commits: rule A's runs of N equal the runs where `Engine::read` at N differs from N−1, and rule A's data bytes equal `skynbd_stream::send(N−1→N).data_bytes`.
2. A write that straddles a 128 MiB shard boundary appears as two extents summing to the write.
3. A block rewritten with the same content is in the map (new segment).
4. A zero run over data at N is in the map as `zero`; a zero run over a hole is not.
5. **Planted faults**, each a variant of the rule run by the test and required to be caught:
   - the map including N−1's segments (rule A ≠ B, and `map_data_bytes > segments BYTES`);
   - a commit built by hand that re-references an old segment at a new place (rule A ≠ B, exit 4);
   - a diff without rebasing (rule B on a run split mid-extent gives a false change).

## 6. L: zdb on the copy read back by hash

For each commit N of the window, after the window has closed, the live pool has been exported and the daemon has drained:

1. `skyzfs-nodeb get --commit N --out IMG` from MinIO directly. **A copy of the cut, never a held cut**: the uploader lets a cut go at commit and refuses `release`, so the daemon's own state is never read.
2. `zdb -e -p DIR -bbbbb POOL`, with DIR holding IMG and a copy of the log device as created, as `nodeb_check.py:296` to `:307` and `:385` do (zdb has no `-m`). The live pool is exported first, so zdb never sees two pools of one GUID. Timeout 600 s, under `lim` (`tests/lib/lim.sh`).
3. Parse the list with `replay_check.zdb_blocks` (`replay_check.py:637`). Every DVA gives a device range `[off + 4 MiB, off + 4 MiB + asize)` (`DVA_OFFSET`, `replay_check.py:610`), each copy counted. Embedded pointers have no bytes. A ganged block, an unreadable line or an incomplete list is the rig's error, as in the every-copy check **[Q-6]**.
4. **"Allocated" is zdb's traversal from uberblock N** (every dataset and snapshot), which zdb's leak check (on by default without `-L`, `replay_check.py:595`) holds equal to the space maps. An exit for a leak or a double allocation is a verdict line, not a silent pass. Parsing the space-map records themselves (`zdb -mmmm`, with log space maps to replay) is not done **[Q-4]**.
5. **L(N)** = the bytes of Map(N) ∩ allocated(N), by a sweep of the two sorted range lists. Also recorded: `alloc(N)`, the whole allocated space; `map(N)`; and `label(N)`, the map's bytes in `[0, 4 MiB)` and the last 512 KiB (labels, uberblocks, boot block). Those bytes are in U and never in L, and the figures say so.
6. IMG is deleted before the next commit.

**Userland.** The harness runs on Ubuntu 26.04 and 26.04-arm, whose zdb is of the module's release. The recording prints `zfs version` (userland and kmod). A difference in major.minor is the rig's error (exit 64 for a missing feature, as the cut rig). Ubuntu 24.04 (zdb 2.2 beside a 2.4.1 module) is not in M4.T0. It would need the pool created with `compatibility=openzfs-2.2-linux`, which changes what is measured **[Q-9]**.

## 7. The window

- **Opening:** after the aging and the settling minute, `skyzfs-nodeb row` gives head's commit **c0**, and the status file is read (`cut-record.sh:1387`).
- **Closing:** `row` is polled every 2 s until head's chain holds K commits above c0. `skyzfs-nodeb log` (`main.rs:1304`; one line per commit, `commit HEX PARENT GROUP EPOCH`, `main.rs:1289`) then gives c1 … cK, which are the window. After that the status is read again, the generator and the snapshotter stop, and the pool is exported. The drain follows, and the proxy is stopped.
- **Same cuts for U and L:**
  - The list from `log` (c1 … cK, each one's parent the one before, all of one epoch) must equal the list of successful `commit/` PUTs between c0's swap and cK's swap in `put-log.tsv`, and the list §6 read.
  - `window_same_cuts` fails otherwise.
  - A change of epoch inside the window (a restart, a take-over) is the rig's error.
- **GC.** None runs on `main` (§1). A commit of the window that `get --commit` cannot find (exit 3) is the rig's error and names GC. Once M4.4 exists, the rig either runs with its sweep off, or reads each commit as it lands (with `log` polled in place of `row`). That choice is M4.4's to make.
- **The cuts behind the commits**, from the two status reads: `cuts_replaced` and `cuts_abandoned` in the window (`status.rs:239`, `:259`), INFO. A replaced or abandoned cut's map is in the next commit, and an abandoned cut's segments are in U as orphan bytes.
- **The seed.** The ratio of the volume's first commit (the state's first cut, which maps the whole image but its holes) is reported as `ratio_seed`, INFO. On a volume created sparse just before `zpool create` that cut is small **[Q-3]**.

## 8. Verdict shape and controls

**Lines** (`results.tsv`, the summary's table):

- `u_total` and `u_<kind>` for kind in segment, node, commit, refs, other; `u_lost`, `u_orphan`, `u_dead_in_commit`; `l_total`, `map_total`, `alloc_mean`, `label_total`.
- `ratio_window` = ΣU / ΣL.
- `ratio_no_lost` = (ΣU − lost − orphan) / ΣL.
- `ratio_alloc` = ΣU / Σalloc. This is the trivial ratio, shown so that it is not mistaken for the criterion.
- `ratio_seed`.
- `cuts.tsv`, one line per commit: commit, parent, group, U by kind, map, L, alloc, label.

**On `main` now:** every ratio is **INFO** (the baseline). The judge holds a table `RATIO_LIMIT = None`. Gate G6 (M4 note, line 29) sets it to 1.5, after which `ratio_window` PASSes at or under the limit and FAILs over it. That is a change to the table on purpose, as `EXPECTED` is in the other rigs.

**Pins** (each PASS or FAIL now):

| Pin | Holds when | Catches |
|---|---|---|
| `u_segments_match` | every segment of every window commit was PUT with its recorded length | a counter that drops or miscounts a PUT |
| `u_listing_match` | listed sizes = last successful PUT per key; no listed key without a PUT | a counter that misses a key or counts headers |
| `u_total_match` | the proxy's total = the judge's sums | a counter that loses lines |
| `map_rules_agree` | rule A = rule B for every commit | a tree diff wrong in either rule |
| `map_within_segments` | `map_data_bytes ≤ segments BYTES`, every data extent in one of N's segments | a map that includes the old map |
| `l_within_map` | L(N) ≤ map(N) for every N | an L taken over the whole allocated space |
| `window_same_cuts` | U's commits = `log`'s c1…cK = L's commits | a window of mismatched cuts |
| `l_from_bucket` | each zdb image is the `get --commit` output naming that commit | a read of anything but the copy |

**Controls**, run by the judge on altered copies of the run's own files. Each must make its pin FAIL, or the run fails:

| Control | Alteration | Pin that must catch it |
|---|---|---|
| `ctl_miscount` | one segment PUT line removed, one size changed | `u_segments_match`, `u_listing_match` |
| `ctl_oldmap` | Map(N) replaced by Map(N) ∪ Map(N−1) | `map_within_segments` |
| `ctl_whole` | L(N) replaced by alloc(N) | `l_within_map` |
| `ctl_shift` | L's commit list shifted by one | `window_same_cuts` |
| `ctl_lost` | a short separate phase after the window, MinIO paused 20 s mid-upload (`minio.sh pause`) | `u_lost > 0` and its bytes attributed to the cut in progress (a runtime control, not a file alteration) |

The same alterations are unit tests of `eff_check.py` on small fixtures. The planted faults of §5 are unit tests of the map.

**Exit codes**, as the other rigs: 0, every pin PASS and every control CAUGHT (ratios INFO); 1, a pin FAIL or a control MISSED (a verdict); 2, the rig's own error; 64, a missing kernel feature.

## 9. Images, artifacts, order of work, open questions

**Images and jobs.** Matrix: `ubuntu-26.04` and `ubuntu-26.04-arm` × `autotrim` on and off, four jobs, each aging its own pool from the same seed. Triggers: by dispatch (inputs `images`, `autotrim`, `k`, `rate_mib`, `snap_s`, `daemon_ref`), and on a pull request that touches the harness's files (26.04 only, both arms). The workflow follows the house rules: `tests/lib/apt-fallback.sh` after checkout, and summary lines that say which lines rest on the kernel. Artifacts are named `eff-rig-<image>-autotrim-<on|off>`: `put-log.tsv.gz`, `cuts.tsv`, `map-<N>.tsv.gz`, `zdb-<N>.txt.gz`, `churn.tsv`, the status reads, `results.tsv`, and the daemon's log.

**Order of work, test-first** (size in lines of code plus tests):

| Step | What | Size |
|---|---|---|
| 1 | `get --commit` (§4): tests, then the code | ~120 + 150 |
| 2 | `map --commit` (§5): tests with the planted faults, then the code | ~250 + 300 |
| 3 | `put_count.py` (§3) and `test_put_count.py`, against a fake upstream: plain, `aws-chunked`, chunked, keep-alive, `100-continue`, a client abort mid-body, an upstream 500 | ~300 + 250 |
| 4 | `churn.py` and `test_churn.py`: seeded repeatability, the op mix, the fill band, the rate limit | ~250 + 150 |
| 5 | `eff_check.py` and `test_eff_check.py`: attribution, the sweep, every pin and control on fixtures | ~450 + 450 |
| 6 | `eff-record.sh` (shellcheck clean, `test_eff_record.sh` for its argument and disk checks), the workflow; one dispatch on 26.04, then all four | ~450 + 150 |
| 7 | The baseline: two dispatches per image on one runner each (with and without the proxy, §3), figures to the lead for the notes | runs only |

Steps 1 and 2 touch only `bins/skyzfs-nodeb` (a rig tool). No product crate changes. Steps 3 to 6 are under `tests/` and `.github/workflows/`. Packaging: one pull request for steps 1 and 2, one for steps 3 to 6 **[Q-7]**.

**Open questions for the lead** (none could be settled from the code):

- **[Q-1]** A counting proxy (chosen above) or an in-process wrapper of `ObjectStore`? M4.1's counters, once built, count calls, so they will be checked against the proxy with the SDK's retried attempts as the expected difference.
- **[Q-2]** Lease renewals are PUTs of the refs object, the same key as the head swap. The proxy counts them all in U as `refs`. Accept, or exclude renewals? Excluding them needs the in-process wrapper or a decode of the refs object's body.
- **[Q-3]** What is "the seed's ratio"? The volume's first commit on a fresh sparse volume is nearly empty. A whole cut of the aged pool needs a start that begins a new state on an aged volume, and which start does that (if any but `--acknowledge-failure` after a failure) is not established here.
- **[Q-4]** Is "allocated" as zdb's traversal from uberblock N, held equal to the space maps by zdb's leak check, acceptable for "the blocks that zdb's space maps show allocated"?
- **[Q-5]** The workload's parameters (6 MiB/s, a snapshot every 5 s with 12 kept, files of 4 KiB to 8 MiB, incompressible data, log device present, default trim batch). Is this the load criterion 1 is judged on, or does the owner want another (postgres, as in the benchmark)?
- **[Q-6]** A gang block makes the read-back a rig error, as in the every-copy check. On an aged pool at 70% this is unlikely but possible. Is that acceptable, or should L count gang headers and members?
- **[Q-7]** Two pull requests (the node B tools, then the rig), or one?
- **[Q-8]** Is "K consecutive cuts" K consecutive commits, with replaced and abandoned cuts folded into the next commit's map and their bytes in its U?
- **[Q-9]** Ubuntu 24.04 is out of M4.T0 (its zdb is 2.2). Whether the arm64 runner has the 30 GiB this needs is to be found in step 6. If it does not, the pool shrinks and the summary says so.
