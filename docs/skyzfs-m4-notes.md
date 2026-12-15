# M4 plan: efficiency and hardening (lead, 2026-12-15; for the review's vet before any package starts)

Design §9's M4 row: *discard tracking, live-only upload, garbage collection and retention, encryption by default, dirty-data sizing in the agent, second object API, many pools on one node, metrics.* Exit: bytes uploaded per cut within 1.5 times the live bytes ZFS reports; a seven-day soak with a snapshot every minute and no leak in the store; twenty pools on one node without a stalled second. Size L.

This note decomposes the row into work packages, orders them, says how each exit criterion is shown on GitHub Actions, and lists what only the owner can decide. It changes no criterion: the restatements it proposes (Q1 and Q2 below) wait for the review and, for the soak, the owner.

## What is already there, and what is carried in

- **Discard.** Discards are accepted and ordered (§4.1) but change nothing locally and are not noted in a cut's map (§5.2, §5.3): a cut carries a discarded block with the content it had. Holes (M2.4e) exist for the *image's* sparse regions, not for discards. The cut rig has an `autotrim` recording.
- **Garbage collection.** `skynbd-engine` has a mark-and-sweep (`maintenance.rs`, tests `gc_fsck.rs`) written for SkyNBD's object graph, single-writer, run with the engine held, with the epoch and grace machinery explicitly left out. Whether it walks SkyZFS's graph (delta cuts onto a base, clone bases, manifests, the segments an abandoned cut leaves behind, M2.4f's Q2) is **not established**; M4.4 starts by finding out.
- **Retention.** The agent retires refs and runs `zfs destroy` (M2.7b); nothing reclaims the objects.
- **Encryption.** D8 (§10.1) is decided and **not ready to build on**: the review of 2026-12-03 (blocking items B1 to B5) needs the package's own design, vetted, first.
- **Carried from M3:** the local-I/O throttle of the `cache` volume's hydration walk (G2: above `--hydrate=128` on a slow disk the walk starves the foreground); 16 KiB and 64 KiB pages (OWNER item 23; hosted runners have 4 KiB only); the depth cap of 256 beside a workload far over the bound (item 24); the two unpinned rows and `kkeep-rule`'s missing negative control (M3.10, notes "not done").
- **Status** is a structured file (version 28). It counts `upload_blocks`; it does not count bytes PUT, tree nodes written, or the segments of lost attempts, which the upload criterion and the leak check need (review of this note, B2, B3).
- **Owed to M4 by §10** (review, B1): a replay that reorders writes within a flush interval ("owed before M4"); flush cost on real flash ("before M4 exits"; needs an owner machine); a database larger than RAM and an aged pool in the benchmark ("before M4 exits"); `PR_SET_IO_FLUSHER` and an audit of the daemon's allocations. They are packages M4.10 to M4.13 below.

## Packages, in order

Each is its own pull request, test-first, vetted when it changes a format or the design.

**Phase 0: measure before building (testing, with metrics).**

- **M4.T0 The efficiency harness.** A rig that runs a churning workload (create, overwrite, delete, `zfs snapshot` every few seconds, `autotrim=on` and off), takes cuts, and records per cut the bytes uploaded (read from the bucket until M4.1's counters exist) and what is live (below, Q1), on an aged pool: one that has been filled, churned and snapshotted before the window. It first runs on `main` as it is: the baseline that says how far from 1.5 we start. *Needs Q1 settled.* Also the **soak harness** (M4.T1, below).
- **M4.1 Metrics.** A text exposition of the daemon's and the agent's counters (Prometheus format) on a local socket or loopback port. It adds the counters the criteria need and the status lacks: bytes PUT per cut (data and tree nodes apart), objects written by attempts that were lost, and the bytes of cuts abandoned. Early, because the soak and the many-pools rigs read it instead of parsing the status file. Small to medium; the counters change the status (a version) and are vetted with it.

**Phase 1: the upload criterion.**

- **M4.2 Discard tracking.** A discard is noted in the cut's map as a hole with no content; the cut carries it as a zero extent, the way M2.4e carries image holes. Keeps §4.1's discard rule (never applied to data written after it; a crash may forget one). The agent has no pool-create command (review), so `autotrim=on` is set by the rigs and stated in the operator documentation; whether the agent should check it on a pool it publishes is a question for M4.2's design (Q5). Rigs: the contract suite's discard cases, the cut rig's `autotrim` and `edges` recordings, node B reading a cut with discard holes.
- **Gate G6** after M4.2 and the harness's second run: is the ratio within 1.5? ZFS trims late (two groups plus a batch of 32) and never extents under 32 KiB (§10, risk row on trim). If yes, M4.3 is dropped; if no:
- **M4.3 Live-only upload (only if G6 says so).** Options in the risk row: (a) a smaller `zfs_trim_txg_batch` and `zfs_trim_extent_bytes_min`, set by the agent (cheap, costs flash writes and has to be measured); (b) a second source of liveness, the daemon reading the cut's space maps through the parser it already has. (b) is a design package before any code.

**Phase 2: the store.**

- **M4.4 Garbage collection and retention.** First a design note: does the sweep walk SkyZFS's graph; what it must never delete (a base a `cache` volume still fetches from, which becomes a GC root; a clone's base; a cut mid-upload) and what it must collect (the segments of an abandoned cut and of a lost attempt). The existing sweep is safe only inside the uploader, between cuts: it takes the engine by `&mut self` and refuses a dirty one (`DirtyGc`), so run anywhere else it would sweep a cut that is mid-upload; the design says where GC runs. Readers elsewhere (node B's restore, a clone reading a base, a browse) need pins or a two-pass sweep: an age rule protects new objects, not someone reading an old commit. Then the build: reclaim objects no ref reaches, the agent's retention driving it, and `fsck` as the judge. The known leaks are the review's B3 list: segments of lost upload attempts (M2.4f Q2), the dead slices inside 8 MiB segments that nothing repacks, and `skyzfs/manifest/*`, which `retire` leaves and which the sweep never lists. The design note settles each: collect it, or bound it and say so (repacking is not in M4 unless the note shows the bound is unacceptable). "No leak" is then shown by the store holding exactly what the live refs reach plus the stated bound, not by wall time (Q2).

**Phase 3: hardening, in parallel (three at most).**

- **M4.5 Encryption: the design, then the build.** The design runs from the start, in parallel with Phase 1, because it is a document: B1 to B5 closed (the downgrade order and where the expectation is pinned; the volume key's first write by a conditional put with a key check value and a recovery key; which key a clone uses and what "volume" in the associated data names; commits adopted by listing bypassing every MAC; the plain metadata). Build after M4.4, so that GC is written once and encryption is then shown against it (a sweep reads the index and manifests, which D8 authenticates): SSUP v3, the frame layer in `put_sealed` and the resolver's ranged read, Argon2id key slots, SREF v2. "By default" means `create` makes an encrypted volume unless told not to; existing volumes stay plain. Rigs: node B restore of an encrypted volume, a tampered segment, a wrong key, GC over an encrypted volume.
- **M4.6 The hydration walk yields to local I/O.** The throttle named in G2; rerun the M3.9 rig at `--hydrate=256` on the slow-disk arm64 runner that FAILED. Small.
- **M4.7 Dirty-data sizing in the agent (§6.3).** The agent sets `zfs_dirty_data_max` from the smallest pool and the ARC. Needs the many-pools rig to mean anything; tuned there, since smaller groups cost flash writes (27% in the one configuration measured).
- **M4.8 Second object API.** Behind the engine's `ObjectStore` trait; the lease, the refs swap and a volume's create all need a compare-and-swap, which every candidate has (If-Match, ETag, generation match). *Which API is Q4.* The rig runs the object-store conformance cases against an emulator beside MinIO.
- **M4.9 Many pools on one node.** One daemon per volume stays (failure isolation, §3); the question is what twenty of them cost in threads, arenas and ublk queues, and whether one pool's burst stalls another through the shared ARC, the dirty limit or the CPU. Measure first with the metrics; change only what the numbers show. Rig: twenty small pools on one runner, a light load on each and a burst on one, the longest I/O gap of any pool as the verdict. *The hosted runner's memory bounds the pool size; the rig says what size it used.*

**Owed by §10 (testing, in parallel, none blocks another):**

- **M4.10 The reordering replay.** The replay rig's cut also reorders writes within a flush interval and tears a sector, as the simulated disk of the store's own tests does.
- **M4.11 The aged pool and the large database.** The benchmark gains a database larger than RAM and an aged pool.
- **M4.12 `PR_SET_IO_FLUSHER` and the allocation audit.** The daemon sets the flag; the audit lists what its I/O path allocates; the kernel rig's stress test with the flag.
- **M4.13 Flush cost on real flash.** A measurement on a machine with a local flash device, with barriers on. Needs an owner machine (below); until then it stays open and M4 does not exit.

**Phase 4: the exit.** M4.T1, the soak; M4.T2, the exit round on amd64 and arm64.

## How each criterion is shown

1. **Bytes uploaded per cut within 1.5 times the live bytes.** Q1 pins the definition. The review's definition (B2), adopted: over K consecutive cuts of an aged pool, ΣU / ΣL, with U the bytes the uploader put in the bucket for the cut (data segments and tree nodes, from M4.1's counters, checked against a listing) and L the bytes of the blocks the pool allocates at that cut (read from the held cut with `zdb`, which is what ZFS reports as live at that instant). The change in `allocated` over a window is about zero under churn, so it is not the measure. The seed's ratio is reported too; both on both images, the figures in the notes.
2. **Seven-day soak, no leak.** **A hosted job lasts 6 hours at most and every runner of this repository is hosted** (review), so a real seven days cannot run on Actions, and 5.6 hours of snapshots plus setup and the final sweep does not fit one job. Q2 proposes: an *accelerated* soak, 10,080 snapshots (seven days of one a minute) at one a second, about 2.8 hours with the setup and the final sweep inside five, or two jobs if the uploader cannot keep up at that rate (the rate is then a finding), retention and GC at their real counts, and the verdict that the store holds exactly what the live refs reach (object count and bytes, `fsck` clean) after retention retires all but `--keep`. What it does not show is wall time: leases, token and clock effects, the machine's own drift. A real seven days needs a machine the owner provides (Q2's second option).
3. **Twenty pools without a stalled second.** M4.9's rig. "Stalled" is measured at the client, not the daemon: a writer held in ZFS's dirty-data throttle sends the daemon nothing (review, B5). Each pool has a probe issuing a small synchronous write and a read every 100 ms and timing them; the verdict is the longest probe latency of any pool, under 1 s while one pool takes a burst; the daemons' request logs say whether a long one was the daemon's.

## Order and who

Testing: M4.T0, M4.T1, the rigs of each package. Coding: M4.1, M4.2, then M4.4 and M4.5 as designs, then the builds. The lead: the notes, the gates, the merges; a reviewer vets each design before its build starts. At most four subagents at once; the two long-lived sessions each hold one open pull request.

## What only the owner can decide

- **Q2, the soak.** Accelerated on Actions (the proposal), or also a real seven days on a machine you provide, or restate the criterion as the accelerated one.
- **Q4, the second object API.** Azure Blob (an emulator exists), Google Cloud Storage, or another. Proposal: Azure Blob first.
- **16 KiB pages (item 23) and flush cost (M4.13).** Hosted runners cannot show either. One machine can serve both: a Linux machine with a local flash device, ideally arm64 with 16 KiB pages (an Apple Silicon Linux VM on an SSD, say), that you provide to testing. Otherwise a QEMU job under emulation for the pages, and the flush-cost measurement stays open and holds M4's exit.
- **The CSI revision.** `skynbd-csi-design.md` is due (§2.2: both backends, a StorageClass parameter). Proposal: a design-only package alongside M4, build in a later milestone; or leave it for M8.

## Open for the review

- **Q1:** is the proposed ratio's definition the criterion's meaning?
- **Q3 (revised after the first review):** are pins or a two-pass sweep, with GC run only between cuts inside the uploader, enough for a restore or a clone that reads a base while the sweep runs?
- Is anything in the row missing a package, or is a package here not needed to meet its criterion?
