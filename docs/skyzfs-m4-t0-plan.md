# M4.T0, the efficiency harness: plan (testing, 2026-12-15; revised after the vet of #296)

M4.T0 measures criterion 1 of design §9's M4 row, *bytes uploaded per cut within 1.5 times the live bytes ZFS reports*, as `docs/skyzfs-m4-notes.md` defines it (entry M4.T0 at line 23; "How each criterion is shown", item 1, lines 55 and 56; Q1 at line 73). This note says how, part by part: what exists on `main` today (file:line, checked at c9b47a6a) and what is new. Its first run on `main` as it is gives the baseline. Nothing here changes a criterion. The vets (#296, comments 7727754997 and 7727925949) and the lead's rulings settled the open questions; §9 records each answer as **[Q-n]**.

Terms, as the M4 note uses them:

- **Cut N**: the cut that commit N uploads. Commits are the uploaded cuts: cuts replaced before upload and abandoned cuts are folded into the next commit's map by design §5.2 (`docs/skyzfs-design.md` lines 314 and 318), so *K consecutive cuts* means K consecutive commits on head's chain, all of one epoch **[Q-8]**.
- **U(N)**: the object bytes of every PUT the daemon sends *for* cut N, retried and lost attempts included; lease and publish PUTs are not in U (§3).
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
| The refs object's body: a framed, uncompressed postcard of refs, pins, meta and owner | `crates/skynbd-format/src/lib.rs:86`, `:377` | telling a swap from a renewal (§3) |
| The lease is renewed beside a cut's step, and each commit renews it too | `crates/skyzfs-upload/src/uploader.rs:927`; `crates/skyzfs-upload/src/lease.rs:19` | a renewal can fall between `commit/<N>` and its swap (§3) |
| Every refs write reads the object with its ETag, then PUTs with `If-Match` (or `If-None-Match: *` where there is none) | `crates/skynbd-refs/src/object_store.rs:293`, `:354`; `crates/skynbd-store/src/s3.rs:261` | the base a refs PUT was built on (§3) |
| Lease and publish PUTs are not in U (#295's ruling) | `docs/skyzfs-m4-metrics-plan.md:21`, `:51` | what U counts (§3) |
| A commit PUTs its segments, rewrites every leaf of each touched 128 MiB shard, PUTs the index and the commit | `crates/skynbd-engine/src/lib.rs:1876`, `:1904`, `:1953`, `:2061`; `bins/skyzfsd/src/upload.rs:113` | U's kinds; nodes re-PUT under the same key, which a listing cannot see |
| Segments are raw bytes, 8 MiB at most, no header; a commit's segment list is cleared only once it commits | `crates/skynbd-engine/src/lib.rs:518`, `:1533`, `:250`, `:2038` | Σ segment lengths bound Map(N)'s data bytes (§5) |
| A commit names the segments it introduced, with their lengths | `crates/skynbd-format/src/lib.rs:114`, `:126` | the map rule (§5) and the counter's check (§3) |
| A commit's extents, read from the public tree | `crates/skynbd-engine/src/maintenance.rs:568` (`commit_extents`, re-exported at `engine/src/lib.rs:49`) | the tree diff (§5) |
| A target diff rebased to each run's start | `crates/skynbd-stream/src/lib.rs:147` (`send`), `:132` (`same_reading`) | the map's cross-check (§5) |
| A read-only engine at any commit, hashes checked | `crates/skynbd-engine/src/lib.rs:983` (`open_at_commit`) | `get --commit` (§4) |
| `block_status` says only allocated or not | `crates/skynbd-engine/src/lib.rs:1710` | not enough for the map |
| node B: `get` by ref only; `log` prints head's chain | `bins/skyzfs-nodeb/src/main.rs:204`, `:244`, `:1208`, `:1304` | §4, §7 |
| The watcher reads `get --ref head` and can miss cuts | `tests/kernel/cut_watch.py:20`, `:184` | why a read by hash is needed |
| zdb on a copy from the bucket, with the log device beside it | `tests/kernel/nodeb_check.py:296`, `:385` | §6 |
| zdb's block list parsed, 4 MiB DVA offset, every copy's checksum read from the image | `tests/kernel/replay_check.py:595`, `:610`, `:637`, `:686` | §6 |
| A daemon that uploads its own cuts to MinIO, its status, its drain | `tests/kernel/cut-record.sh:85`, `:795`, `:805`, `:1387` | the recording's skeleton (§2) |
| A pool with a log device; autotrim on with a short batch | `tests/kernel/cut-record.sh:1043`, `:1131` | §2 |
| MinIO on the runner, SigV4 by curl | `tests/bench/minio.sh:48`, `:71` | §3's listing |
| amd64's root disk: about 14 GB free before the reclaim; no arm64 figure in the repository | `.github/workflows/topology-bench.yml:186` | §2's disk probe |
| A start that begins a new cut state says so, with its reason | `bins/skyzfsd/src/serve.rs:1764` | the seed (§7) |
| Status: cuts abandoned, replaced, and their balance | `crates/skyzfs-ublk/src/status.rs:239`, `:259` | the window's cut counts (§7) |
| No aged pool, no churn workload anywhere | (none in `tests/bench/topology-bench.sh` or `tests/kernel/`) | new (§2) |
| No GC runs in the daemon's path on `main` | `Engine::gc` (`engine/src/lib.rs:1395`) is called only from `crates/skynbd-api` | old commits stay readable (§7) |

## 2. The workload, on an aged pool

New: `tests/kernel/churn.py` (the generator), `tests/kernel/eff-record.sh` (the recording), both driven by `.github/workflows/skyzfs-eff-rig.yml`.

**Pool.** A volume of 4 GiB (dispatch input `vol_gib`; see the disk probe below) made by `skyzfsd create --endpoint --bucket --volume` with an explicit encryption choice, since a create with neither is refused (M4.5f10; as `cut-record.sh:805`), sparse, served by a release build of `main` with default options. One data device on the volume and a 256 MiB log device on a loop file (design §6.1; as `cut-record.sh:1043`). `ashift=12`, `atime=off`, `compression=on` (lz4) with incompressible data, `recordsize=128K`, ZFS's trim tunables left at their defaults (the cut rig's batch of 4 at `cut-record.sh:1133` is not used: the harness measures the product). `autotrim=on` or `off` per job. On `main` a discard changes nothing in the store (design line 312), so the two arms should differ little; they are the baseline M4.2 is judged against.

**The generator** (`churn.py`, deterministic from a seed): files of log-uniform sizes from 4 KiB to 8 MiB in 64 directories; operations drawn as 50% partial overwrites (a random 4 KiB to 1 MiB range of an existing file), 30% new files, 20% deletes, the mix steered to keep the pool's fill between 65% and 75%; `fsync` after one operation in ten; a rate limit in MiB/s; a line per second to `churn.tsv` (bytes written, deleted, files, fill). A snapshotter beside it runs `zfs snapshot` on the dataset every S seconds and destroys the oldest beyond a keep count.

**Aging, before the window** (same pool, same daemon, uploading as it goes):

1. Fill to 70% with new files at full speed.
2. Churn at full speed, a snapshot every 2 s, keep 8, until the bytes written reach 2× the pool's size or 25 minutes pass. Fewer than 1.5× written is the rig's error (exit 2), since the pool would not be aged.
3. Record `zpool list -Hp -o size,alloc,free,frag`, the snapshot count and `churn.tsv`'s totals as INFO lines (`aged_*`).

**The window's load:** the generator at 6 MiB/s, a snapshot every 5 s, keep 12, for a settling minute and then until the window holds K commits (§7). Defaults: `K=20`, `S=5`, rate 6 MiB/s; all three are dispatch inputs. Every parameter of the pool, the aging and the load is a line of the summary (`param_*`) **[Q-5]**.

**Within a job limit.** Estimates for one job, to be replaced by the first run's figures: build (cached) 10 min, aging 15 to 25 min (about 11 GiB through the daemon and to MinIO), window 3 to 6 min, export and drain (as `cut-record.sh:795`, 300 s limit) 5 min, read-back and zdb (§6) 20 to 40 min, judge 2 min: about 90 minutes; `timeout-minutes: 180`. Disk: the bucket keeps every object (no GC), so about 15 GiB of MinIO data, the 4 GiB image and the read-back image. Most of that is aging traffic that no GC removes.

**The disk probe, first.** The first dispatch of step 6 is a probe job on both images (input `probe: true`). After the same reclaim step as `topology-bench.yml:186`, it records `df -B1 --output=source,avail,target` for every mounted filesystem, and the free bytes of the largest, and runs nothing else. The disk a job needs is about `vol × (0.7 + aging multiple) + 1 GiB` for MinIO (the fill, the aging and the window's traffic, all kept), `2 × vol` for the image and the read-back, and 4 GiB of slack: about 24 GiB at 4 GiB and 2×. If either image has less, `vol_gib` drops to the largest power of two that fits **on both images**, so the figures of the two stay comparable, and the summary says so (`param_vol_gib`, `param_vol_why`). The aging multiple stays 2×. A pool under 4 GiB loses ZFS's deferral of reuse earlier (its reserve is 1/32 of the pool, at least 128 MiB; design §5.2), which the summary states beside the figures. In every run the recording puts MinIO's data and the volume on the filesystem with the most free space, records `df`, and refuses to start below the need for its `vol_gib` (exit 2) **[Q-9]**.

## 3. U: counting every PUT's size

**Choice: a counting proxy in front of MinIO** (`tests/kernel/put_count.py`), not an in-process wrapper of `ObjectStore` **[Q-1]**. The daemon's `remote` file names the proxy's port as the endpoint; node B's reads go to MinIO directly and are not counted. The proxy forwards `Host` unchanged, since SigV4 signs it (the client signs the proxy's address, which MinIO then receives).

Reasons:

- It counts **HTTP requests**, not trait calls. The S3 client retries inside one `put` (`s3.rs:37`, the SDK's standard retry mode). A wrapper of the trait sees one call per object, so it misses the bytes of retried attempts, which U must include.
- It measures **the build under test as shipped**: a release build of `main`, unchanged. A wrapper would need `Objects` (`upload.rs:147`) to change type under a feature, so the measured daemon would be a test-hooks build.
- Its count does not come from the code being measured, so it checks M4.1's counters once they exist. The comparison is exact while M4.1's `put_sdk_interceptor` reads 1, since #295 counts the SDK's extra attempts and tags them by view (`docs/skyzfs-m4-metrics-plan.md:59`). The two differ by the retried attempts only where it reads 0.

Costs:

- An extra local hop with Python copying the bodies. Expected to cost well under the uploader's own pace, but it can slow uploads, and slower uploads mean more replaced cuts. The first run also measures one window without the proxy, on the same runner and same seed. It compares commits per minute and the mean upload time from the status, reported as INFO (`proxy_cost_*`).
- It cannot tell a refs-object PUT's caller from its key: the head swap with the cut row, a lease renewal and a publish are PUTs of the same key (`object_store.rs:38`). It keeps their bodies, and the judge tells them apart by what each changed (below) **[Q-2]**.
- About 300 lines of HTTP/1.1 handling: keep-alive, `Content-Length`, `Transfer-Encoding: chunked`, `aws-chunked` bodies, and `Expect: 100-continue`. Anything else is answered 502 and logged `unsupported`, which is the rig's error.

Rejected as well: `mc admin trace`, a debugging stream with no delivery promise whose format changes between releases.

**What it records**, one line per request to `put-log.tsv`: `seq ns_begin ns_end method key offered received wire_received status outcome if_match etag`.

- `offered` is the object's length as the request declares it: `x-amz-decoded-content-length` where the body is `aws-chunked`, else `Content-Length`. These are the bytes the client handed over to send, the unit of #295's counters, which count "the bytes offered" (`docs/skyzfs-m4-metrics-plan.md:23`).
- `received` is the object's bytes the proxy actually read from the client before the request ended (the proxy parses the `aws-chunked` framing, which it needs anyway to find the body's end). On an `ok` or refused request it equals `offered`. On an aborted one it is less.
- `wire_received` is the bytes on the wire, chunk signatures included.
- `if_match` is the request's `If-Match` (`*none*` for `If-None-Match: *`, `-` for neither). `etag` is the response's `ETag` on an `ok` PUT or GET of the refs key (`-` otherwise).

**U is counted in offered bytes.** `received` and `wire_received` are columns of their own, summed beside U as INFO (`u_received_total`, `u_wire_total`). Every comparison is like for like: with M4.1's counters, offered against offered (exact while `put_sdk_interceptor` reads 1); `u_segments_match` and the listing use `received` of `ok` PUTs, which equals `offered` there. `outcome` is `ok` (2xx), `refused` (HTTP error) or `aborted` (the client or MinIO closed the connection mid-request). Every method is logged; U counts PUTs. The body of every PUT of the refs key, `ok` or not, is kept as `refs-bodies/<seq>.bin` (each is a few KiB). A body cut short (`received < offered`) is kept as received and marked incomplete. At SIGTERM the proxy writes a `total` line, and the judge recomputes it.

**Faults it can inject**, for `ctl_lost` only (§8), armed by a file the recording writes after the window: `--abort-put N` closes both connections after half the body of the Nth segment PUT after arming, and `--refuse-put M` reads the Mth segment PUT's body and answers 503 without forwarding it. Both are counted as they happened, and the SDK's retry of the same key follows.

**Kinds**, by key: `segment` (`seg/`), `node` (`node/`), `commit` (`commit/`), `refs` (the refs key, a cut's swap only, below), `other` (`sb/`, `emap/`, `skyzfs/manifest/`, anything else, named in the summary). Two more classes cut across kind: **lost**, the bytes of every PUT charged to a cut whose outcome is not `ok`; and **orphan**, the bytes of successful segment PUTs whose segment no commit of the run names (an abandoned cut's segments, a lost attempt's early PUTs; `engine/src/lib.rs:1771`).

**The refs PUTs, sorted by body** (the lead's ruling, after #295: lease and publish PUTs are "not part of a cut ... not in U", `docs/skyzfs-m4-metrics-plan.md:21`). A refused proposal's commit is read by hash with a new option of `log`, `--from HEX` (M4.T0a): the same lines and hash check as `log`, starting at HEX instead of head; the judge takes its first line. Such a commit always has an `ok` PUT, since the engine PUTs the commit object before the refs transaction; one with no `ok` PUT in the log, or that `log --from` cannot read, is unclassified. Each kept body is decoded by a new `skyzfs-nodeb decode-refs --file F` (M4.T0a; the engine's own codec, `format/src/lib.rs:86`; exempt from the `--endpoint --bucket --volume` that every other command needs, `main.rs:234`). It prints `ref NAME HEX GEN`, `pin NAME HOLDER`, `meta KEY LEN BLAKE3` and `owner HOLDER EPOCH EXPIRES` lines.

**The base of a refs PUT is the body it was built on**, not the last `ok` body before it in `seq` order. The keeper and the cut's step run at once (`uploader.rs:927`), and each reads, then PUTs with `If-Match` (`object_store.rs:293`, `:354`), so the one that arrives second gets 412 having been built on the state before the winner. The base is the latest `ok` body before it whose `ETag` equals its `If-Match`; a PUT with `If-None-Match: *` has the empty state as its base. MinIO's ETag of a single PUT is the body's MD5, so two `ok` bodies with one ETag are one body and the choice cannot change a classification. A PUT whose `If-Match` names no `ok` PUT body in the log is the **rig's error, exit 2**: a write that did not pass the proxy, or a log that lost a line, is the rig's fault and not the daemon's. A GET's ETag is never a base, since a GET's body is not kept; GETs are logged for information only. Among the `ok` PUTs the order is checked, not assumed: each one's `If-Match` is the ETag of the `ok` PUT before it in `seq` order (`refs_chain`, §8). The judge compares each body with its base:

- the `head` ref moves to commit N: **the swap of N**, in U as kind `refs`. The cut's row (meta `skyzfs/cut`, `crates/skyzfs-upload/src/row.rs:53`) moves in the same transaction, and a commit's own transaction also renews the lease (`lease.rs:19`); both changes are part of the swap;
- only `owner` changes: **a lease renewal**, in `not_a_cut_lease`, shown beside U and not in it;
- a `snap/*` ref, a pin, or a meta row under `skyzfs/snap/` or `skyzfs/pin/` (`crates/skyzfs-upload/src/publish.rs:145`, `:165`) changes, with `head` unmoved: **a publish** (or a retire), in `not_a_cut_publish`, which must read 0 here since no agent runs (otherwise the rig's error);
- a refused or aborted PUT is classified the same way against its own base: a refused swap of N is the lost race of the cut in progress (in U, as lost), and a refused renewal is the lease's (beside U). Both races can happen. In the first, a renewal takes the refs version that the swap was built on, the swap is refused 412, and the uploader reads the refs again and swaps (run 51789966933, 182 bytes); where it falls in the `ctl_lost` phase, `u_lost_attributed` expects its bytes beside the faults' (§8). In the reverse one, the swap of N wins and a renewal built on the state before it is refused. Against its base that renewal changes only `owner`; against the swap's body (the old rule) it would read as `head` moving from N back to N−1, a refused swap of N−1, and its bytes would land in U;
- a body marked incomplete, or one that `decode-refs` cannot decode, is **unclassifiable**. It cannot be a swap that counts: a swap only counts `ok`, and an `ok` body is whole. Its offered bytes go in U as lost, an upper bound, since it may have been a renewal's, and the line `refs_unclassifiable` gives their count and bytes. It does not fail `u_one_swap_per_commit`;
- anything else (no change at all, `head` moved together with a publish's rows, `head` moved to a commit that was never PUT) is **unclassified**, which fails `u_one_swap_per_commit`.

**Attribution to cuts**, by key and order, not by clock. Commit N's swap is **the first `ok` refs PUT whose `head` names N**. Cut N's PUTs run from the request after commit N−1's swap to commit N's swap inclusive, less the lease's and the publishes' refs PUTs. A renewal can fall between `commit/<N>` and the swap (`uploader.rs:927`), which the body rule tells apart. The uploader's cut steps do not interleave across commits. The judge refuses (exit 2) a log in which a segment of commit N was PUT after `commit/<N>`. A replaced or abandoned cut's PUTs, orphans included, fall in the next commit's U (§7).

**Checks of the counter** (pins, §8):

- `u_segments_match`: for every commit in the window, each segment it names has a successful PUT whose `received` (equal to `offered` on an `ok` PUT) equals the commit's recorded length (`format/src/lib.rs:114`).
- `u_listing_match`: after the drain, a ListObjectsV2 of the volume's prefix (curl with SigV4, as `minio.sh:71`, paged) shows each key's size equal to the last successful PUT of that key; no listed key written in this run lacks a PUT line; the listing's sum is at most the successful PUT bytes. The listing checks retained bytes only; U is not read from it (M4 note, line 55).
- `u_total_match`: the proxy's `total` line equals the judge's sums.
- `u_one_swap_per_commit`: every window commit has exactly one `ok` refs PUT that moves `head` to it; every refs PUT charged to a cut, `ok` or refused, moves `head` from its base's head to a commit whose parent is that head. The parent is read from **that commit's own object, by hash** (`skyzfs-nodeb log --from HEX`, below), not from `log`: `log` follows parents down from head (`main.rs:1304`), so a proposal whose swap was refused (an orphan commit, §7) is never on it; no refs PUT is unclassified. A swap that moves `head` backwards, which is what a refused renewal looks like against the wrong base, fails it.
- `refs_chain`: each `ok` refs PUT's `If-Match` is the ETag of the `ok` refs PUT before it in `seq` order. An `If-Match` that names no `ok` PUT at all is not this pin's: it is the rig's error, above.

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
2. A commit made after a failed commit: its `segments` include the failed attempt's (the engine keeps them until a commit lands, `engine/src/lib.rs:2038`), and rules A and B still agree. Segment ids are ULIDs, so a retry never reuses a lost attempt's key.
3. A write that straddles a 128 MiB shard boundary appears as two extents summing to the write.
4. A block rewritten with the same content is in the map (new segment).
5. A zero run over data at N is in the map as `zero`; a zero run over a hole is not.
6. **Planted faults**, each a variant of the rule run by the test and required to be caught:
   - the map including N−1's segments (rule A ≠ B, and `map_data_bytes > segments BYTES`);
   - a commit built by hand that re-references an old segment at a new place (rule A ≠ B, exit 4);
   - a diff without rebasing (rule B on a run split mid-extent gives a false change).

## 6. L: zdb on the copy read back by hash

For each commit N of the window, after the window has closed, the live pool has been exported and the daemon has drained:

1. `skyzfs-nodeb get --commit N --out IMG` from MinIO directly. **A copy of the cut, never a held cut**: the uploader lets a cut go at commit and refuses `release`, so the daemon's own state is never read.
2. `zdb -e -p DIR -C POOL` names the vdevs: the **data vdev's id** is the one child with `is_log: 0` (the paths shown under `-e -p` are the search's, so they only confirm it); one child with `is_log: 1` is the log device, and anything else is the rig's error. Then `zdb -e -p DIR -bbbbb POOL` (no `-L`, so the leak check runs), with DIR holding IMG and a copy of the log device as created, as `nodeb_check.py:296` to `:307` and `:385` do (zdb has no `-m`). The live pool is exported first, so zdb never sees two pools of one GUID. Timeout 600 s, under `lim` (`tests/lib/lim.sh`).
3. Parse the list with `replay_check.zdb_blocks` (`replay_check.py:637`). **Only DVAs of the data vdev count.** Each gives a device range `[off + 4 MiB, off + 4 MiB + asize)` (`DVA_OFFSET`, `replay_check.py:610`), every copy taken. The ranges are merged into a union before the sweep, so no range is counted twice. Embedded pointers have no bytes. zdb's `ganged count` is recorded for every commit. A ganged block is the rig's error, as in the every-copy check: a gang DVA's asize grows by its members' while its offset is the header's, so `[off, off+asize)` would be wrong. If a run meets one, the fix is to read the members from the gang header, never to drop the commit **[Q-6]**. An unreadable line or an incomplete list is the rig's error too.
4. **The offsets are verified** (`l_offsets_verified`). Its first clause: every DVA that L counts is of the data vdev. Its second: on the first and the last commit of the window (every commit with the dispatch input `verify_all`), every non-ZIL DVA that L counts is read from IMG at `off + DVA_OFFSET` and must pass its block's checksum, by `replay_check.bad_copies` (`replay_check.py:666`) called on the **filtered** list, after the guard `every_copy_verdict` makes before it (`:713` to `:714`): a filtered block whose checksum is not fletcher4 or not little-endian is the rig's error, never a false FAIL, and the count of DVAs it verified must equal L's count of non-ZIL DVAs and be above 0. ZIL blocks are left out of both counts, since `bad_copies` skips them (`:672`) and a ZIL block can sit on the data vdev where the log device's allocation falls back to the normal class. `every_copy_verdict` (`:686`) is not run on the whole list: it refuses any block on a vdev other than 0 as the rig's error (`:712`), which would turn `ctl_logvdev` into exit 2 instead of a FAIL. This is also the evidence that the pool sits on the whole volume with no partition table, which `label(N)`'s ranges assume.
5. **"Allocated" is zdb's traversal from uberblock N** (every dataset and snapshot), which zdb's leak check (`replay_check.py:595`) holds equal to the space maps; it must pass. A leak or a double allocation on the data vdev is a verdict line, not a silent pass. A leak that zdb reports *only* on the log vdev comes from the stand-in log device (blank but for its labels) and is the rig's matter: a line of its own, `zdb_leak_logvdev`, INFO, not a verdict on the data device. The space-map records are not parsed **[Q-4]**.
6. **L(N)** = the bytes of Map(N) ∩ allocated(N), by a sweep of the two sorted range lists. Also recorded: `alloc(N)`, the whole allocated space; `map(N)`; and `label(N)`, the map's bytes in `[0, 4 MiB)` and the last 512 KiB (labels, uberblocks, boot block). Those bytes are in U and never in L, and the figures say so.
7. IMG is deleted before the next commit.

**Userland.** The harness runs on Ubuntu 26.04 and 26.04-arm, whose zdb is of the module's release. The recording prints `zfs version` (userland and kmod). A difference in major.minor is the rig's error (exit 64 for a missing feature, as the cut rig). Ubuntu 24.04 (zdb 2.2 beside a 2.4.1 module) is not in M4.T0. It would need the pool created with `compatibility=openzfs-2.2-linux`, which changes what is measured **[Q-9]**.

## 7. The window

- **Opening:** at the aging's end the pool is synced and its last committed group G is read (the `txgs` kstat), with head. After the settling minute, `skyzfs-nodeb log` is polled every 2 s until head's group is past G; that head is **c0**, and the status file is read (`cut-record.sh:1387`). The uploader is far behind the aging when it ends (in the first runs 4 to 6 cuts uploaded and over 400 replaced), and its first commit after it maps the whole volume; this keeps that catch-up out of the window, which holds cuts of the window's load only (Q1). If no head is past G after 30 minutes, the catch-up bound is hit (the lead's ruling on #303). The run is then **NOT MEASURED (uploader did not catch up within 30 min)**, and the summary gives the counts at the bound: head's group against G, the segment PUTs (count, offered bytes, outcomes), uploads, cuts replaced, cuts abandoned at the bound, `upload_errors` and the proxy's faults. The load and the daemon stop, and the judge reads `u_total_match` and `refs_chain`. The job ends 0 only if those pass and the bound is the only cause. An uploader error, a proxy fault before the bound, or a missing counter is the rig's error (exit 2). The pin `window_after_catchup` holds c0's group past G (the lead's ruling on the review of #303).
- **The cause is read at the bound, before anything stops** (`eff_check.py bound`). With an uploader error, a proxy fault or a missing counter, the job ends 2 at once, and the summary and `rig-error.txt` say `catch-up bound hit, with upload errors` (or the other cause) with head's group against G, `upload_state`, `upload_errors`, `upload_last_error`, the refused PUTs by HTTP status, uploads, cuts replaced and abandoned, and the proxy's faults. The exit trap waits at most 30 s for the load and 60 s for the daemon and the proxy, then kills them. Run 49671923224 (arm, autotrim on, on de86d53d) waited on a stuck generator instead and said only `the generator ended with 124`. Its artifact shows why. Head's group was 30 against G 451 after 1813 s: 4 uploads, 1508 cuts replaced, 70 abandoned, `upload_state` backoff, `upload_errors` 7, `upload_last_error` `object storage: store: backend error: put: service error`. The proxy logged 81 segment PUTs refused with **507** (MinIO's storage full) and 2 aborted, and no 5xx other than 507, no timeout and no lease refusal. MinIO and the volume's image share the runner's root disk (123 GB free at the start). The bucket keeps every segment, since there is no GC on main, and the uploader's catch-up commits re-map the volume, so 117 GB of segments were taken before the disk filled. The daemon then logged its free-space hold (1.5 GB free, under its 5 GB reserve) and held the pool's writes, which stopped the generator. So the errors are expected on this layout: the disk, not the store's protocol or the lease. They are a rig error and not a verdict, and they leave the bound unmeasured.
- **Closing:** `row` is polled every 2 s until head's chain holds K commits above c0. `skyzfs-nodeb log` (`main.rs:1304`; one line per commit, `commit HEX PARENT GROUP EPOCH`, `main.rs:1289`) then gives c1 … cK, which are the window. After that the status is read again, the generator and the snapshotter stop, and the pool is exported. The drain follows, and the proxy is stopped.
- **Same cuts for U and L:**
  - The list from `log` (c1 … cK, each one's parent the one before, all of one epoch) must equal the **ordered head transitions**: the commits that the `ok` swaps between c0's swap and cK's swap move `head` to (§3), in `seq` order. It must also equal the list §6 read.
  - Each of c1 … cK has an `ok` PUT of `commit/<hash>` before its swap.
  - Other `commit/` PUTs in the window are not compared with `log`. The engine PUTs the commit object before the refs transaction (`engine/src/lib.rs:1975` to `:2011`), and the commit's hash includes its creation time, so a swap that fails and is tried again leaves an **orphan commit object** under another hash. Its bytes stay in U (kind `commit`, class lost), and the line `orphan_commits` gives their count.
  - `window_same_cuts` fails otherwise.
  - A change of epoch inside the window (a restart, a take-over) is the rig's error.
- **GC.** None runs on `main` (§1). A commit of the window that `get --commit` cannot find (exit 3) is the rig's error and names GC. Once M4.4 exists, the rig either runs with its sweep off, or reads each commit as it lands (with `log` polled in place of `row`). That choice is M4.4's to make.
- **The cuts behind the commits**, from the two status reads: the cuts taken, `cuts_replaced` and `cuts_abandoned` in the window (`status.rs:239`, `:259`), reported beside K, INFO. A replaced or abandoned cut's map is in the next commit, and its PUTs, orphans included, are in that commit's U.
- **The seed** is the first commit of a *new cut state on an image that already holds the aged pool*, not the first commit of a fresh sparse volume. Which start begins a new state (`serve.rs:1764`, the "held cuts: a new state" reasons) is a question for coding. Until it is settled, `ratio_seed` reads **NOT MEASURED** with that reason, INFO either way **[Q-3]**.

## 8. Verdict shape and controls

**Lines** (`results.tsv`, the summary's table):

- `u_total` and `u_<kind>` for kind in segment, node, commit, refs, other; `u_lost`, `u_orphan`, `orphan_commits`, `refs_unclassifiable`, `u_dead_in_commit`; `lost_swaps_refused` (count and bytes, in the cuts of the `ctl_lost` phase, so outside the window); `u_received_total`, `u_wire_total`; beside U and not in it, `not_a_cut_lease` and `not_a_cut_publish`; `l_total`, `map_total`, `alloc_mean`, `label_total`; `ganged_max`; `zdb_leak_logvdev`; the `param_*` lines and the cuts taken beside K.
- `ratio_window` = ΣU / ΣL.
- `ratio_no_lost` = (ΣU − lost − orphan) / ΣL.
- `ratio_alloc` = ΣU / Σalloc. This is the trivial ratio, shown so that it is not mistaken for the criterion.
- `ratio_seed` (NOT MEASURED until Q-3 is settled).
- `catchup_bound_hit`, always in the table: PASS when the window opened, HIT when the catch-up bound was hit (§7). With HIT, `ratio_window` reads NOT MEASURED with the counts, and so do the pins that need a window.
- Beside the window and never in its ratio, the catch-up after the aging (the commits above head at the aging's end, up to the first past G, §7): `backlog_u`, `backlog_commits`, `backlog_orphan`, `backlog_lost`, `backlog_map`, INFO.
- `cuts.tsv`, one line per commit: commit, parent, group, U by kind, lease bytes beside it, map, L, alloc, label, ganged count.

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
| `u_one_swap_per_commit` | §3: one `ok` swap per window commit; every refs PUT charged to a cut moves `head`; none unclassified | renewals charged to the cut; a swap picked by order alone |
| `l_offsets_verified` | §6: every DVA L counts is of the data vdev; on the verified commits every non-ZIL one passes its checksum at `off + DVA_OFFSET`, counts (non-ZIL) equal and above 0 | a wrong base offset (by the checksum); the log vdev's DVAs mapped onto the data image (by the vdev clause) |
| `refs_chain` | §3: each `ok` refs PUT's `If-Match` is the previous `ok` PUT's ETag | a log out of order |
| `window_same_cuts` | the head transitions = `log`'s c1…cK = L's commits; each has an `ok` commit PUT before its swap | a window of mismatched cuts; a window judged by commit PUTs, which an orphan commit breaks |
| `window_after_catchup` | c0's group is past the pool's last group at the aging's end (§7) | a window that opens on the aging's backlog |
| `catchup_bound_hit` | PASS: the opening recorded head's group past G within the limit; HIT: the limit passed with head's group not past G (§7, NOT MEASURED) | an opening, or a bound, that the record does not bear out |
| `l_from_bucket` | each zdb image is the `get --commit` output naming that commit | a read of anything but the copy |

**Controls**, run by the judge on altered copies of the run's own files. Each must make its pin FAIL, or the run fails:

| Control | Alteration | Pin that must catch it |
|---|---|---|
| `ctl_miscount` | one segment PUT line removed, one size changed | `u_segments_match`, `u_listing_match` |
| `ctl_oldmap` | Map(N) replaced by Map(N) ∪ Map(N−1) | `map_within_segments` |
| `ctl_whole` | L(N) replaced by alloc(N) | `l_within_map` |
| `ctl_shift` | L's commit list shifted by one | `window_same_cuts` |
| `ctl_renewal_in_cut` | #295's plant "ledger by time window": every refs PUT between two swaps charged to the cut, renewals included | `u_one_swap_per_commit` |
| `ctl_first_refs_swap` | the swap taken as the first `ok` refs PUT after `commit/<N>`, whatever its body | `u_one_swap_per_commit`, where a renewal fell between the two |
| `ctl_seq_base` | each refs PUT classified against the last `ok` body before it in `seq` order (the old rule) | `u_one_swap_per_commit`, where a renewal was refused after a swap won (a `head` moved backwards) |
| `ctl_offset` | `DVA_OFFSET` taken as 0 | `l_offsets_verified`, by the checksum clause |
| `ctl_logvdev` | the vdev filter off, with the log vdev's DVAs in the listing (where the listing has none, copies of data-vdev lines relabelled to the log vdev's id) | `l_offsets_verified`, by the vdev clause alone: the log vdev's blocks are ZIL blocks, which the checksum clause skips |
| `ctl_lost` | a runtime phase after cK's swap and before the export: the proxy aborts one segment PUT mid-body (`--abort-put`) and refuses another with 503 (`--refuse-put`) | lost bytes equal the bytes of the planned faults plus those of swaps refused 412 behind a lease renewal, the figure being the proxy's count from its PUT log (the pin does not test the daemon's counters) (**offered** bytes, the full length of each PUT, as #295 counts them; the refused swaps' rule is below), the faults' `received` is half and all of it, each is attributed to the cut in progress, and the SDK's retry of each key is `ok` (pin `u_lost_attributed`, judged on that phase only; its cut is outside the window) |
| `ctl_lost_figure` | the lost bytes charged to each cut of that phase off by one refs PUT, up and down; then that cut's commit object PUT refused 412, a loss that nothing planned | `u_lost_attributed`, each time |

**A swap refused 412 behind a lease renewal** is a loss that the pin expects and does not leave out: its bytes are in the figure and are added to what the figure must equal. It counts only where all of this is in the PUT log, and any other PUT of the cut that is not `ok` fails the pin:

- it is a swap by its body (§3), refused with status 412;
- an `ok` lease renewal took its refs version: the renewal has the same base, and began before the refusal was answered. One renewal accounts for one refusal, since the uploader reads the refs again after each;
- the `ok` swap of the cut it is charged to is its retry: the same refs, pins and meta rows, the owner's expiry apart;
- the refused swap, its base, the renewal and the retry name one holder of the lease at one epoch, and the renewal's expiry is above 0: a take changes the holder or the epoch, and a release sets the expiry to 0. Neither is a renewal.

The pin's line and `lost_swaps_refused` give their count and bytes. `ctl_lost_figure` reads NOT APPLICABLE where the pin fails on the run's own figure, since it could then show nothing; the run has failed already.

`ctl_renewal_in_cut` needs a renewal inside the window; with the default lease (30 s, renewed every 10 s) a window of 20 commits holds several. A window with none makes that control the rig's error, never a pass. A renewal that lands between `commit/<N>` and its swap may not occur in a given run, so `ctl_first_refs_swap` is judged on the run only where one did (said in its line) and always in the fixtures. The same holds for `ctl_seq_base` and a renewal refused after a swap.

The same alterations are unit tests of `eff_check.py` on small fixtures, B1's and B2's controls included: a fixture with a renewal between `commit/<N>` and its swap, a refused swap, a refused renewal, the reverse race (a renewal refused after the swap won, built on the state before it), a PUT whose `If-Match` names no `ok` PUT (expects exit 2, the rig's error), two `ok` refs PUTs swapped in `seq` (expects `refs_chain` FAIL, exit 1, and no other pin failing), an aborted refs PUT with an incomplete body (unclassifiable, in `refs_unclassifiable`), an orphan commit PUT before a failed swap and its retry (A's commit PUT `ok`, its swap refused, then B on the same parent; expects `window_same_cuts` PASS and `u_one_swap_per_commit` PASS, A's parent read from A's own object, A's bytes in U), and its plant, A's parent looked up in `log` (expects `u_one_swap_per_commit` FAIL); in the `ctl_lost` phase, a swap refused 412 behind a renewal and retried (expects PASS, its bytes counted), and the same with no renewal, no retry, another status, another class, another cut or a wrong figure (each expects `u_lost_attributed` FAIL); a zdb listing with log-vdev DVAs and an image whose checksums pass only at the right offset. The planted faults of §5 are unit tests of the map.

**Exit codes**, as the other rigs: 0, every pin PASS and every control CAUGHT (ratios INFO); 1, a pin FAIL or a control MISSED (a verdict); 2, the rig's own error; 64, a missing kernel feature.

## 9. Images, artifacts, order of work, open questions

**Images and jobs.** Matrix: `ubuntu-26.04` and `ubuntu-26.04-arm` × `autotrim` on and off, four jobs, each aging its own pool from the same seed. Triggers: by dispatch (inputs `images`, `autotrim`, `k`, `rate_mib`, `snap_s`, `vol_gib`, `verify_all`, `probe`, `daemon_ref`), and on a pull request that touches the harness's files or any crate that `skyzfsd` and `skyzfs-nodeb` build with (26.04 only, both autotrim settings; the workflow's `paths` list them, and `tests/kernel/test_rig_paths.py` holds the list to the closure of those two programs since M4.5e0). The workflow follows the house rules: `tests/lib/apt-fallback.sh` after checkout, and summary lines that say which lines rest on the kernel. Artifacts are named `eff-rig-<image>-autotrim-<on|off>`: `put-log.tsv.gz`, `refs-bodies.tar.gz`, `cuts.tsv`, `map-<N>.tsv.gz`, `zdb-<N>.txt.gz`, `churn.tsv`, the status reads, `results.tsv`, and the daemon's log.

**Order of work, test-first** (size in lines of code plus tests):

| Step | What | Size |
|---|---|---|
| 1 | `get --commit` (§4), `decode-refs` and `log --from` (§3): tests, then the code | ~200 + 240 |
| 2 | `map --commit` (§5): tests with the planted faults, then the code | ~250 + 300 |
| 3 | `put_count.py` (§3) and `test_put_count.py`, against a fake upstream: plain, `aws-chunked`, chunked, keep-alive, `100-continue`, `Host` kept, a client abort mid-body, an upstream 500, the refs bodies kept, `If-Match` and `ETag` logged, `--abort-put` and `--refuse-put` | ~350 + 300 |
| 4 | `churn.py` and `test_churn.py`: seeded repeatability, the op mix, the fill band, the rate limit | ~250 + 150 |
| 5 | `eff_check.py` and `test_eff_check.py`: the refs classes against each PUT's base, attribution, the vdev filter and offset check, the sweep, every pin and control on fixtures | ~550 + 550 |
| 6 | `eff-record.sh` (shellcheck clean, `test_eff_record.sh` for its argument and disk checks), the workflow; first the disk probe on both images (§2), then one dispatch on 26.04, then all four | ~450 + 150 |
| 7 | The baseline: two dispatches per image on one runner each (with and without the proxy, §3), figures to the lead for the notes | runs only |

Two sub-packages, one pull request each **[Q-7]**: **M4.T0a**, the node B tools (steps 1 and 2: `get --commit`, `decode-refs`, `log --from`, `map --commit`), touches only `bins/skyzfs-nodeb` (a rig tool), with no product crate changed; **M4.T0b**, the rig (steps 3 to 6: the proxy, the generator, the judge, the recording and the workflow, under `tests/` and `.github/workflows/`), opened once M4.T0a has merged. Step 7's runs and figures go to the lead after M4.T0b merges.

**The questions, as the vet answered them** (#296, comment 7727754997, and the lead's rulings):

- **[Q-1]** The proxy, accepted. U is in offered object bytes (decoded, not wire), with received and wire bytes in their own columns; `Host` is forwarded unchanged. The match with M4.1's counters is exact while `put_sdk_interceptor` reads 1 (§3). The M4 note's wording at line 55 ("a test-only wrapper") is the lead's to amend.
- **[Q-2]** Lease and publish PUTs are not in U. They are told apart by their bodies and shown beside U (§3), with `u_one_swap_per_commit` and two controls (§8).
- **[Q-3]** The seed is the first commit of a new state on an image that already holds the aged pool. `ratio_seed` reads NOT MEASURED until coding says which start begins one (§7).
- **[Q-4]** zdb's traversal, accepted with these conditions: no `-L` and the leak check passes; data-vdev DVAs only; ranges merged before the sweep; a leak only on the log vdev reported apart (§6).
- **[Q-5]** Accepted as the baseline load, with its parameters in the summary. Postgres on an aged pool is M4.11's. Whether G6 judges on more than this load goes to the owner at G6.
- **[Q-6]** A gang block stays the rig's error. The ganged count is recorded per commit, and the fix, if one is met, is reading the members (§6).
- **[Q-7]** Two sub-packages, M4.T0a and M4.T0b (above).
- **[Q-8]** Yes. K consecutive commits of one epoch, with the cuts taken reported beside K (§7).
- **[Q-9]** 24.04 is out. The disk probe comes first, and a short image shrinks the pool on both (§2).
