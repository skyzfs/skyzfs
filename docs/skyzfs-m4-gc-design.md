# M4.4 garbage collection: design note (kickoff, for the review's vet before any build)

Work package M4.4 of `docs/skyzfs-m4-notes.md` ("Phase 2: the store") asks for a design note first: does the existing sweep walk SkyZFS's object graph, what garbage collection (GC) must never delete and what it must collect, where it runs, how a reader elsewhere is protected, and how "no leak" is shown. This is that note's first version. It changes no format and no code. Every statement about code below was read at `origin/main` c63d3624; a statement marked **(check at code)** is an assumption the build confirms first, and §12 lists what could not be established.

## 1. The objects a SkyZFS volume has in the bucket

All under `skynbd/v1/<vol>/` (`crates/skynbd-engine/src/keys.rs`):

| Key | What | Written by |
|---|---|---|
| `sb/0`, `base` | superblock; a clone's base (source volume and commit) | create, clone |
| `refs` | **one object** holding every ref, pin, meta row and the lease, rewritten by conditional PUT (`skynbd-refs/src/object_store.rs`) | every commit, publish, retire, pin, lease renewal |
| `seg/<ULID>` | data segments, up to `segment_max_bytes` = 8 MiB (`lib.rs:250`), PUT as they seal (`Engine::put_sealed`) and at the commit | the uploader's engine |
| `node/<blake3>` | tree nodes, content-addressed, PUT unconditionally whenever a shard is rewritten (`lib.rs:2070`, `2087`) | each commit |
| `commit/<blake3>` | commits; each holds the **whole** tree (a commit's shard index plus the nodes it shares), so a delta cut onto a base is a complete tree, not a delta in the store | each commit |
| `snap/<SnapId>` | SkyNBD's snapshot manifest (names the ref and commit) | each publish (`remote.rs`, `EngineRemote::publish`) |
| `skyzfs/manifest/<SnapId>` | the ZFS manifest of design §5.4 | each publish, before `snap/<SnapId>` |
| `emap/`, `obj/` | SkyNBD's materialized map and CAS objects | not written by SkyZFS's uploader (**check at code**) |

The rows inside `refs` that matter here: refs `head` and `snap/<t>`; meta `skyzfs/cut` (the cut row, naming head's commit since F1), `skyzfs/snap/<t>` (the snapshot's row: cut, commit, SnapId, manifest length and hash), `skyzfs/pin/<t>/<holder>` (a pin's row: the commit pinned, `publish.rs` `encode_pin_row`); pins `snap/<t>` → `clone:<name>`.

## 2. Does the existing sweep walk SkyZFS's graph?

**Partly. It walks every ref's tree correctly, but its roots are SkyNBD's, it prunes all history to the refs, and it does not know three things SkyZFS keeps alive outside the refs.** No SkyZFS program calls it today: the only callers of `Engine::gc` are `skynbd-api` (`lib.rs:1287`, `1406`); `skyzfs-upload`, `skyzfsd` and the agent never run it (grep, and the code's own words: `remote.rs:212` "the commit's blocks and the manifests stay, for garbage collection (M4)").

What `Engine::gc` (`crates/skynbd-engine/src/lib.rs:1395`) does:

- **Refuses a dirty engine** (`DirtyGc`) by `overlay.is_empty()` only. A cut under way has written its blocks into the overlay, so this engine's own stored and pending segments are protected; another handle's are not (the warning at `put_sealed`, `lib.rs:1763`).
- **Roots**: every ref of the volume (`refs.list`), `sb/0`, `base`, the pending CAS objects of `prepared/` meta rows, every `snap/<SnapId>` manifest whose `ref_name` is a ref now, and the `emap/` of every live commit. **Pins are not roots**: `refs.pins` is read only by `snapshot_delete` and SkyZFS's `retire`, to refuse. Pin rows (`skyzfs/pin/`) and the cut row are not read.
- **Marks** with `maintenance::closure` per ref: the commit, its shard index, the shard roots and leaves (two flat levels), and an `exists` probe (one HEAD) for each data object. **It never follows `Commit::parent`**: a commit not named by a ref is garbage, with the nodes and segments only it reaches. The test `gc_sweeps_orphans_preserves_live` says so ("design §10.1 prunes to refs"). There is no cross-ref memory: each ref's closure fetches every node again.
- **Resolves through the clone base chain** (`Resolver`), so a clone's closure includes keys in its source's namespace; the sweep lists only the volume's own prefix, so those are inert there.
- **Sweeps** only `seg/`, `node/`, `commit/`, `obj/`, `snap/`, `emap/` of its own prefix: LIST each, DELETE each key not live, one at a time. No age rule, no lease check. `skyzfs/manifest/` is never listed.
- **Reads the refs object in pieces**: `refs.list`, `refs.meta_list` and each manifest's check are separate loads of `refs` (`object_store.rs`: each method calls `load`), so its roots are not taken from one version.
- **Reports segment liveness** (`GcReport.segments`: live bytes per segment against `SegmentMeta.len` of the introducing commit). In SkyZFS the introducing commit is a cut's commit, which is swept as soon as a later cut lands, so `total_bytes` would be `None` for nearly every segment: the report is blind to dead slices on this graph. The store API has no object size in its listing (`ObjectStore::list`, `list_with_mtime`), so the sweep cannot get it there either.

What it does with each case the plan names:

| Case | What the sweep does today |
|---|---|
| A delta cut onto a base (`cache` volume) | Correct: the cut's commit holds a whole tree (`commit_inner` rewrites shards from the previous index plus the overlay), so its closure is complete. |
| The base a `cache` volume fetches from | Kept only while a ref names it. In the pending window (head's parent is the base, `check.rs` `Descent::Pending`), under another writer (`Descent::None`), and for `rebase --keep-local`'s old base (K2), nothing does: **swept**. |
| A clone's base | Kept while `snap/<t>` exists (the pin makes `retire` refuse). The recorded window in `Remote::retire` (a pin landing between retire's look and its transaction) leaves a pin with no ref: **swept**, and the clone breaks (M3 notes L2). So would a pin with no row, or one taken against a daemon older than #210 (L3). |
| Segments of an abandoned cut or a lost attempt (M2.4f Q2) | **Collected**, if the sweep ever runs while no cut is under way: they sit under `seg/` and no ref reaches them. Nothing runs it, so today they are kept for ever. |
| A cut mid-upload | Safe only through the same engine (`DirtyGc`). Through any other handle, or run while the commit's nodes are PUT and the swap not yet made: **swept**, and the commit that lands names missing objects. |
| Commits between snapshots | **Swept** (history pruned to refs). This breaks `skyzfs-nodeb log`, `get --commit` on an old commit (M4.T0's read-back), and the message of `skyzfsd rebase` that the other writer's ancestors stay "reachable by hash" (`rebase.rs:862`). |
| `snap/<SnapId>` manifests | Collected once their ref is gone. Kept by ref *name*: every manifest of a name stays while any ref of that name exists, including those of failed publish attempts. |
| `skyzfs/manifest/*` | **Never listed: a leak** (the B3 item). |
| A deleted clone's namespace | Never swept: no daemon serves it, so no engine of it runs GC (M3 notes L4). |

## 3. What GC must never delete, and what it must collect

**The root set** of a sweep, all read from **one version** of the `refs` object (one GET, not one per method):

1. Every ref (`head`, `snap/*`): its commit's closure.
2. **Every pin row's commit** (`skyzfs/pin/<t>/<holder>`), whether or not `snap/<t>` still names it (L2). A pin with no row holds the commit `snap/<t>` names, as `retire` already reads it.
3. **Every base pin** (new, §5): the commit a `cache` volume fetches from, while it is a `cache` volume.
4. **Every reader pin** (new, §5), unexpired.
5. The fixed keys: `sb/0`, `base`, `refs`; and the `snap/<SnapId>` and `skyzfs/manifest/<SnapId>` of every `skyzfs/snap/<t>` row whose ref names the row's commit.

**Never deleted besides the roots**: any object written after the sweep's `refs` read (the age rule, §4), which covers a cut mid-upload and the lease holder's in-flight objects whoever holds the lease.

**Collected**: every other object under `seg/`, `node/`, `commit/`, `snap/`, `skyzfs/manifest/` of the volume. That is the segments, nodes and commits of abandoned cuts and lost attempts, of commits no ref names, of retired snapshots, and the manifests of retired snapshots and failed publishes.

## 4. Where GC runs

**In the uploader of the daemon that holds the volume's lease, at rest**: the driver between two cuts (no cut under way, the engine clean, `Descent::Base`: the base is head), and between publish and retire steps (they are steps of the same driver, `driver.rs` module docs). The agent's retention drives it: after its retires, it asks for a sweep over the daemon's channel (a new verb, as `retire` is one). There, only this process writes the volume, so no commit and no publish interleaves with the sweep, and `&mut self` on the engine is what the driver has. A sweep is not begun with less than a margin of the lease left, and is stopped at a DELETE when the lease is lost or near its end.

**The age rule** protects what a new holder writes after a takeover, which the lease alone does not (a DELETE is not fenced: the store API has no conditional delete): a key is deleted only if its listing time (`list_with_mtime`) is older than the sweep's `refs` read less a clock margin, and, for `seg/`, its ULID's time too. **This does not cover a node a new holder PUTs again** (nodes are content-addressed and re-PUT on every rewrite, so a key listed as old can be written anew before our DELETE lands): node and commit DELETEs are made only while the lease is held with margin.

What this means elsewhere:

- **Node B** (`bins/skyzfs-nodeb`, the restore and browse of another node) never runs GC: it holds no lease. It is a reader (§5).
- **A clone reading its source's base**: the clone's daemon sweeps the clone's own prefix only; the source's daemon sweeps the source and keeps what the clone reads through the clone's pin row (root 2). A clone's tree reaches only its own objects and objects of the pinned commit's closure (its first commit is the source's shard index; later nodes are PUT under the clone's prefix, `keys::node(self.vol_id, ..)`), so the pin's commit is enough. **(check at code)** for a clone of a clone.
- **Restore and browse** are `skyzfsd clone` plus a served `cache` volume (`skyzfs-agent/src/restore.rs`), so they are the clone case.
- **A volume nobody serves** is not swept; what it leaked waits for its next serve. A deleted clone is never swept (§8, Q6).
- **A sweep takes the uploader's turn**, and while it runs no cut is uploaded: the copies grow toward their bound and a long sweep can make cuts abandoned. Its cost (§9) is what decides whether a concurrent mark is needed later (Q4).

## 5. The pin protocol

A reader elsewhere can resolve a ref, pause, and read after retention removed the ref and a sweep deleted what it reached. An age rule does not protect it (its objects are old), and two sweeps that see the same objects unreachable do not either (it may pause across both). The rule (Q3 of the M4 plan):

- **Acquire atomically with the lookup, or pin and revalidate.** The pin is a transaction on `refs` that compares what the lookup read (the ref's commit and, for a snapshot, its row) and adds the pin; or the pin lands and the ref is read again, and the reader gives up where it changed. Nothing the reader opens before its pin is trusted. Compare the **commit and the row, not the generation**: a ref created anew starts at generation 0 again (`object_store.rs:144`).
- **Held for the whole read**, and let go at its end.
- **Deletion synchronized with acquisition**: the sweep takes its roots, pins included, from one version of `refs`. Argument: from the lookup until the pin, the ref names the commit in every version (else the compare fails); from the pin until its release, the pin does. Every version a sweep can read roots the commit. This holds under one assumption, which SkyZFS's writers keep and the rig tools `move-snap`, `copy-ref` and `rollback` of `skyzfs-nodeb` do not: **a ref is only ever set to a commit that is a root at that moment** (head moves to a commit just made; a publish names the cut just committed). **(check at code)** for every writer of refs.

**Mechanisms, with the store API as it is** (`put`, `put_if` with `IfMatch` or `IfNoneMatch`, `get`, `get_versioned`, `exists`, `list`, `list_with_mtime`, `delete`; no conditional delete, no batch delete, no size in a listing):

| | How | Cost |
|---|---|---|
| **A. Pin rows in `refs`** (recommended) | The clone's mechanism made general: `RefOp::Pin` plus a row naming the commit and, for a reader that is not a clone, an expiry; acquired in one `transact` with a compare (`MetaCas` of the row onto itself, or `CasRef` of the ref onto itself, **check at code** that the latter is a no-op swap). The sweep reads them in the same GET as the refs. | Two rewrites of `refs` per read (pin, release), plus one per renewal; each can race the uploader's commit, which retries an etag race (up to 16, `RACE_RETRIES`). Needs write access to `refs`. |
| **B. Pin objects** | `put_if(IfNoneMatch)` of `skyzfs/readers/<id>` naming the commit, then re-read `refs`; the sweep reads `refs` **first**, then LISTs `skyzfs/readers/`. Correct only with read-after-write LIST consistency and that order (the Dekker argument), and the same assumption. | One PUT, one GET, one DELETE per read; one LIST per sweep; no contention with the writer. Needs write access to that prefix. |
| **C. No pin: a reader lifetime** | A sweep deletes only what was unreachable at two `refs` reads at least *T* apart; a reader aborts once its lookup is older than *T*. | Nothing for the reader; collection delayed by *T*; correct only if every reader enforces *T*, which a restore that hydrates for an hour does not. Not proposed. |

**Expiry.** A reader that dies leaves its pin. Pins that are not a clone's carry an expiry, renewed by the reader before it runs out; the reader stops reading once it cannot renew, as the lease's holder stops uploading; the sweep ignores a pin only after its expiry plus the clock margin. A clone's pin has none: it is released by `delete --clone`, and a stray one keeps blocks (M3.2 ruling), reported by the sweep (Q7).

**Base pins** for `cache` volumes (root 3): a row `skyzfs/basepin/<volume's identity>` naming the base, written **in the commit's own transaction** (an op of `commit_naming`, no extra request): each commit names the base it went onto, so the row names head's parent until the base advances and head after the next commit. It survives another writer's commits (a `MetaPut` by key), so `Descent::None` and `rebase --keep-local`'s K2 still find their base. Written by `demote` (a `complete` volume made `cache`, M3.7 PR 2); removed at the promotion to `complete` (`serve --hydrate`), at `rebase`'s finish and by `delete --clone`. The daemon's own sweep also roots every base its fetcher has open (`skyzfs-fetch`: a fetch under way ends against its own base). The format is a new meta row: vetted with the build. Alternative (Q2): root the cut row's commit and its parent, which costs no row but fails under `Descent::None`.

Readers today, and what each gets: `skyzfsd clone` (restore, browse) has A already; the `cache` fetcher gets a base pin; `skyzfs-nodeb get`, M4.T0's read-back by commit and `rebase --keep-local`'s K2 take a reader pin (A).

## 6. Leaks: collect or bound

| Leak | Decision | Bound |
|---|---|---|
| Segments of lost attempts and abandoned cuts (M2.4f Q2, B3) | **Collect** (the sweep does once it runs; §3). | Between sweeps: the bytes PUT by attempts lost since the last sweep, which M4.1 counts (`skyzfs_lost_bytes_total{reason="cut"}`, `abandoned_bytes`). After a final sweep at rest: 0. |
| Nodes and commits of commits no ref names, and of retired snapshots | **Collect.** | As above. |
| `skyzfs/manifest/*` (B3) | **Collect**: live iff a `skyzfs/snap/<t>` row whose ref names the row's commit names its SnapId (one rule for `snap/<SnapId>` too, replacing "by ref name"). | 0 after a sweep. |
| Dead slices inside live 8 MiB segments (B3) | **Bound, report exactly** (repacking is not in M4). | *D* = Σ over live segments *s* of (*T*ₛ − *L*ₛ), *T*ₛ the object's size, *L*ₛ the union of its slices the roots reach. Worst case *D* ≤ *n* · (8 MiB − 4 KiB), *n* the live segments, and *n* ≤ min(segments ever committed, live bytes / 4 KiB): one live block can hold a whole segment, so the worst case is about 2047 times the live bytes, which no criterion accepts. The bound is therefore stated as the measured *D*, its ratio to the live bytes, and its trend (Q5). Needs *T*ₛ: a listing with sizes (S3's ListObjectsV2 has them; the trait drops them). |
| A stray pin (a clone pin with no clone, a base pin of a volume gone) | **Bound**: kept, reported by name and age. | The closure of each stray pin's commit not reached otherwise. |
| A deleted clone's namespace (L4) | Q6. | Per deleted clone: what it uploaded and no other clone reaches. |
| `refs` meta rows | Removed by the operations that end them (retire, delete); not GC's. | Rows of live snapshots and pins. |
| Noncurrent versions in a versioned bucket | Out of the design: a DELETE in a versioned bucket keeps the bytes. The operator documentation says the bucket must be unversioned, or have a lifecycle rule. | Unbounded otherwise. |

No multipart uploads are made (`s3.rs` uses `put_object` only), so no incomplete upload is hidden from LIST.

## 7. How "no leak" is shown

The testing harness once filled a 117 GB MinIO disk with kept segments, because nothing collects them (reported in the brief; the run is not in the notes). The verdict is not wall time and not a byte total that "looks stable", but an exact account, after a final sweep at rest with no reader pinned:

- **The store's keys under the volume's prefix are exactly** the closure of the root set (§3) plus the fixed keys, and nothing else: a new `fsck --exact` mode lists every prefix (including `skyzfs/`) and reports both a missing object (as `fsck` does now) and an extra one (which `fsck` does not check today: it verifies each ref's closure and never lists).
- **Dead slices**: the reported *D*, and the stored segment bytes equal to Σ *L*ₛ + *D* (checked from the listing's sizes).
- **Stray pins** listed, each with the bytes only it keeps; zero in the soak unless planted.
- The soak (M4.T1) applies this at its end, and a mid-run sweep applies it with the lost bytes since the last sweep (M4.1's counters) as the only allowed excess.

## 8. Tests the build must have

Each with its plant, which the test must catch.

1. **The paused restore** (the plan's test): a clone pins `snap/t` and opens it, pauses; `snap/t` is retired through the recorded window (a retire whose pin check is skipped), two sweeps run; the reader resumes and reads every block. Plants: pins not rooted; roots read in two `refs` versions with the pin landing between; the reader opening before its pin without revalidating; a two-pass sweep in place of pins.
2. **The paused node B read**: `skyzfs-nodeb get --ref` with a reader pin, paused across a retire and two sweeps; then the pin expired and the reader's renewal refused: it must stop, not read. Plant: expiry ignored by the reader.
3. **The `cache` base**: a kill after the swap and before the base's advance (`--kill-at-upload swap:N`), a sweep by another process holding the lease, a restart: every absent block is fetched. Then `Descent::None` and `rebase --keep-local` K2 after the other writer's sweep. Plant: no base pin.
4. **Mid-upload and takeover**: a sweep through a second handle during a cut; a lease lost mid-sweep with a new holder uploading. Plants: `DirtyGc` removed; the age rule removed; node DELETEs after the lease is lost.
5. **The leak account**: the crash matrix that makes lost attempts and abandoned cuts (`--kill-at-upload put:N`, store outages), failed publishes, retires; a final sweep; `fsck --exact` clean and *D* as reported. Plants: `skyzfs/manifest/` not swept; manifests kept by ref name; an extra object planted in each prefix.
6. **History**: a sweep removes the commits between snapshots; `skyzfs-nodeb log` and `get --commit` say so as a result, not a panic; `rebase`'s message is corrected.
7. **Cost**: the mark's GETs counted on a volume with *K* snapshots sharing most nodes; with the cross-ref memory it is the distinct nodes, not *K* times them. Plant: the memory off.

## 9. Cost of a sweep (estimates, not measured)

Mark: one GET per distinct node across the roots (today *K* times that, plus one HEAD per segment per ref, which a mark does not need: only `fsck` does), one GET of `refs`, one GET per `snap/` manifest. Sweep: one paginated LIST per prefix, one DELETE per object. During it the uploader takes no cut. Measured in the build on the soak's volume; if the stall makes cuts abandoned at the bound, Q4.

## 10. The build's packages

- **M4.4a** this note, vetted.
- **M4.4b** the engine: roots from one `refs` version (pin rows by commit, base pins, reader pins, snapshot rows), the `skyzfs/` prefixes and the manifest rule, the age rule, the cross-ref mark, sizes in the listing (a store API addition with its conformance case), `fsck --exact` and the dead-slice report. In-process tests 1, 5 (in part), 7.
- **M4.4c** the pins: base pin rows in the commit transaction and their removal; reader pin rows with expiry (format vetted); `skyzfs-nodeb get` and `rebase` K2 take one. Tests 2, 3.
- **M4.4d** the run: the sweep in the driver at rest with the lease margin, the channel verb, the agent's retention asking for it, the status's figures (a version). Tests 4, 6.
- **Testing**: the kernel and MinIO courses of tests 1, 3, 4, 5; the soak's final account.

## 11. Open questions, each with a recommendation

- **Q1 (lead) History.** The sweep removes every commit no ref names. Keep that (SkyNBD's §10.1), and M4.T0 reads its commits as they land, which its notes allow; or keep a window of recent commits as roots. *Recommend: prune to the roots; fix `rebase`'s message and `log`'s end.*
- **Q2 (lead) The base's root.** A base pin row in the commit's transaction (works under another writer), or the cut row's commit and its parent (no new row, fails under `Descent::None`). *Recommend: the row.*
- **Q3 (lead, review) Reader pins.** A (rows in `refs`) or B (objects). *Recommend A*: one version read gives roots and pins together, and it is what the clone does; B if the soak shows `refs` contention.
- **Q4 (lead) A sweep that stalls uploads.** Stop-the-world at rest first, measured; a concurrent mark only if the soak shows cuts abandoned for it (it needs the age rule and an in-process record of keys PUT since the `refs` read). *Recommend: stop-the-world in M4.*
- **Q5 (lead, owner) The dead-slice bound.** What ratio of dead to live bytes is acceptable before repacking enters M4. *Recommend: report D exactly, require it not to grow over the soak's second half at constant retention, and decide repacking on that figure.*
- **Q6 (lead) Deleted clones.** Collect a deleted clone's prefix in M4.4 (`delete --clone` ends by removing what is left under its prefix, refused while the clone holds pins of its own) or leave it bounded and out of scope. *Recommend: in M4.4, as the last step of the delete.*
- **Q7 (lead) Stray pins.** Report only, or expire clone pins too. *Recommend: report only; a released pin could lose blocks.*
- **Q8 (review)** Is the root set of §3 complete, and is the assumption of §5 (a ref is set only to a commit that is a root) kept by every writer?

## 12. Out of scope, and what this note could not establish

**Out of scope**: repacking segments (unless Q5 says otherwise); GC over encrypted volumes (M4.5 shows it); the second object API; SkyNBD's ingestion and its epoch and grace machinery (§10.2 of SkyNBD's design); the deletion of a source volume; lifecycle rules; versioned buckets.

**Not established, to check at code before the build:**

- Whether a fetch under way against an older base can need a segment that head's tree no longer reaches (a block written while its fetch was under way); the fetcher's open bases are rooted (§5) so that it need not matter.
- Whether `serve --serve-without-upload` reads a `cache` volume's base while another holder's uploader sweeps; the base pin covers it if so.
- Whether any path other than the rig tools sets a ref to a commit that is not a root at that moment.
- Whether a segment key is ever PUT again after the engine has forgotten it (a failed PUT retried by `put_sealed` or the commit is still in the engine's uncommitted state).
- Whether `CasRef` with `expected` equal to `new_commit` is accepted as a no-op compare in a transaction.
- Whether a clone of a clone, and the delete of a clone that is itself a source, keep the pin rule.
- That `emap/` and `obj/` are never written by SkyZFS.
- The list consistency of the target stores (MinIO and AWS S3 are strongly consistent; others not checked).
- Any figure of a sweep's cost: nothing has been measured.
- The source of the 117 GB incident.
