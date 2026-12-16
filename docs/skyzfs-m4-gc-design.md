# M4.4 garbage collection: design note (kickoff, for the review's vet before any build)

Work package M4.4 of `docs/skyzfs-m4-notes.md` ("Phase 2: the store") asks for a design note first: does the existing sweep walk SkyZFS's object graph, what garbage collection (GC) must never delete and what it must collect, where it runs, how a reader elsewhere is protected, and how "no leak" is shown. This is its second version: the review of skyzfs/skyzfs#308 (four blocking findings, B1 to B4, each checked at code and right) and the lead's decisions on its questions are taken in. It changes no format and no code. Every statement about code below was read at `origin/main` c63d3624; a statement marked **(check at code)** is an assumption the build confirms first, and §12 lists what could not be established.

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
| `emap/`, `obj/` | SkyNBD's materialized map and CAS objects | not written by SkyZFS (the review of #308 confirmed `emap/`: the fetcher sets `use_emap: false`; `obj/` is SkyNBD's ingestion's) |

The rows inside `refs` that matter here: refs `head` and `snap/<t>`; meta `skyzfs/cut` (the cut row, naming head's commit since F1), `skyzfs/snap/<t>` (the snapshot's row: cut, commit, SnapId, manifest length and hash), `skyzfs/pin/<t>/<holder>` (a pin's row: the commit pinned, `publish.rs` `encode_pin_row`); pins `snap/<t>` → `clone:<name>`.

## 2. Does the existing sweep walk SkyZFS's graph?

**Partly. It walks every ref's tree correctly, but its roots are SkyNBD's, it prunes all history to the refs, and it does not know three things SkyZFS keeps alive outside the refs.** No SkyZFS program calls it today: the only callers of `Engine::gc` are `skynbd-api` (`lib.rs:1287`, `1406`); `skyzfs-upload`, `skyzfsd` and the agent never run it (grep, and the code's own words: `remote.rs:212` "the commit's blocks and the manifests stay, for garbage collection (M4)").

What `Engine::gc` (`crates/skynbd-engine/src/lib.rs:1395`) does:

- **Refuses a dirty engine** (`DirtyGc`) by `overlay.is_empty()` only. A cut under way has written its blocks into the overlay, so this engine's own stored and pending segments are protected; another handle's are not (the warning at `put_sealed`, `lib.rs:1763`).
- **Roots**: every ref of the volume (`refs.list`), `sb/0`, `base`, the pending CAS objects of `prepared/` meta rows, every `snap/<SnapId>` manifest whose `ref_name` is a ref now, and the `emap/` of every live commit. **Pins are not roots**: `refs.pins` is read only by `snapshot_delete` and SkyZFS's `retire`, to refuse. Pin rows (`skyzfs/pin/`) and the cut row are not read.
- **Marks** with `maintenance::closure` per ref: the commit, its shard index, the shard roots and leaves (two flat levels), and an `exists` probe (one HEAD) for each data object. **It never follows `Commit::parent`**: a commit not named by a ref is garbage, with the nodes and segments only it reaches. The test `gc_sweeps_orphans_preserves_live` says so ("design §10.1 prunes to refs"). There is no cross-ref memory: each ref's closure fetches every node again.
- **Resolves through the clone base chain** (`Resolver`), so a clone's closure includes keys in its source's namespace; the sweep lists only the volume's own prefix, so those are inert there.
- **Sweeps** only `seg/`, `node/`, `commit/`, `obj/`, `snap/`, `emap/` of its own prefix, **in that order: bottom-up**, LIST each, DELETE each key not live, one at a time. A kill, a lost lease or a store error in the middle therefore leaves unreachable `commit/` objects whose segments or nodes are already gone (§4, "An interrupted sweep"). No age rule, no lease check. `skyzfs/manifest/` is never listed.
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
| Commits between snapshots | **Swept** (history pruned to refs). This breaks `skyzfs-nodeb log`, `get --commit` on an old commit (M4.T0's read-back), and `skyzfsd rebase`'s look at the chain (`chain_within`, which then answers "unknown"); its message where head descends from the old base says the other writer's commits stay "reachable by hash and snapshot" (`rebase.rs:853`), which after a sweep holds for snapshots only (its other two messages already say "until garbage collection"). |
| A commit a pending publish will name (B1 of the review of #308) | **Swept.** The uploader keeps the newest 64 committed cuts in view (`publish.rs:133`, `KNOWN_CUTS`) and puts a publish on the first known cut that carries it (`Publishing::absent`), which can be up to 64 cuts behind head; a publish that fails waits up to 5 min (`wait_after`, `backoff::LAST`) while cuts go on landing (F3 of #122), and may pend for an hour (`EXPIRY_MAX`). A sweep in between deletes that commit, and the publish's `CasRef` from none then makes `snap/t` name a commit that is gone: the transaction does not check that the commit exists. |
| `snap/<SnapId>` manifests | Collected once their ref is gone. Kept by ref *name*: every manifest of a name stays while any ref of that name exists, including those of failed publish attempts. |
| `skyzfs/manifest/*` | **Never listed: a leak** (the B3 item). |
| A deleted clone's namespace | Never swept: no daemon serves it, so no engine of it runs GC (M3 notes L4). |

## 3. What GC must never delete, and what it must collect

**The root set** of a sweep. Everything it takes from the `refs` object comes from **one version** of it (one GET, not one per method):

1. Every ref (`head`, `snap/*`): its commit's closure; and **head's parent** (named in head's commit, which the mark reads anyway; its closure is mostly head's). That covers a `cache` volume's base in the pending window (`Descent::Pending`: head's parent is the base) and lets a reader of the newest cut pin N−1 and N (§5).
2. **Every pin row's commit** (`skyzfs/pin/<t>/<holder>`), whether or not `snap/<t>` still names it (L2).
3. **A pin with no row** (a pin of SkyNBD's own, or one from before #210): where `snap/<t>` exists, it holds that ref's commit, already a root by 1. Where the ref is gone (the L3 case), nothing in `refs` says what it holds: for a holder `clone:<name>`, the commit named by that clone's `base` object (`skynbd/v1/<volume_id(name)>/base`, `skyzfsd/src/remote.rs` `volume_id`) where that object names this volume; for any other holder, or a clone with no `base` object (a clone being made, or a delete cut off), **the sweep is refused** and says which pin, so that nothing is deleted on a guess.
4. **Every base pin** (new, §5): the commit a `cache` volume fetches from, while it is a `cache` volume.
5. **Every reader pin** (new, §5), unexpired.
6. **In-process roots of the sweeping uploader** (B1 of the review of #308): every commit in the publishes' window of known cuts (`Publishing`'s `known`, the newest 64), the commit of every pending publish at `Ready` or `Recheck`, the `snap/<SnapId>` and `skyzfs/manifest/<SnapId>` of every pending publish (PUT before its transaction), and every base the fetcher has open. A publish can name only these, so with them a publish never names a swept commit.
7. **Young objects** (the age rule, §4): every `commit/` written after the sweep's reference time is a root, with its closure, so that a kept commit never loses what it reaches; other young objects are kept without being roots.
8. The fixed keys: `sb/0`, `base`, `refs`; and the `snap/<SnapId>` and `skyzfs/manifest/<SnapId>` of every `skyzfs/snap/<t>` row whose ref names the row's commit.

Roots 1 to 5 and 8 come from one GET of `refs`; 6 from the uploader's memory, taken in the same turn of the driver; 7 from the listing. Together they cover a cut mid-upload, the lease holder's in-flight objects (whoever holds the lease) and every commit a ref can be set to by SkyZFS's own writers (§5).

**Collected**: every other object under `seg/`, `node/`, `commit/`, `snap/`, `skyzfs/manifest/` of the volume. That is the segments, nodes and commits of abandoned cuts and lost attempts, of commits no ref names, of retired snapshots, and the manifests of retired snapshots and failed publishes.

## 4. Where GC runs

**In the uploader of the daemon that holds the volume's lease, at rest, stop-the-world** (the lead's decision on Q4): the driver between two cuts (no cut under way, the engine clean, `Descent::Base`: the base is head), and between publish and retire steps (they are steps of the same driver, `driver.rs` module docs). There only this process writes the volume, so no commit and no publish interleaves with the sweep, `&mut self` on the engine is what the driver has, and the publishes' in-process roots (§3, root 6) are at hand. A sweep is not begun with less than a margin of the lease left, and stops before any DELETE when the lease is lost or near its end.

**The cadence** (B4 of the review of #308; the lead's default). Retention makes garbage at every round, but **a sweep never follows a round**: at the soak's rate a round ends about every 2 s (#297), and a stop-the-world sweep each time would stop uploads. A sweep is due when the bytes PUT since the last sweep began (M4.1's counters: committed, lost and abandoned) reach a quarter of the store's bytes at the last sweep's end, or 1 GiB where that is more, and **never sooner than 10 minutes after the last sweep began**; both figures are options of `serve`. The channel has a verb that makes one due at once (for a rig's final sweep and the operator), under the same 10-minute floor unless forced. The agent does not ask for sweeps.

**The mark's limit.** The mark (the `refs` GET, the walk, the listings) has a time limit, 60 s by default (an option): past it the sweep is given up with nothing deleted, cuts go on, and the next sweep is due at the next 10-minute floor. The status counts sweeps given up and says why; a volume whose mark is given up three times in a row says that its mark is too slow for stop-the-world (the trigger to reopen Q4). DELETEs of `commit/` and `node/` run in the same stop. DELETEs of `seg/` could run in later rest windows between cuts, since a segment's ULID key is never PUT twice once its engine has forgotten it (§12, to confirm); until that is confirmed they run in the same stop.

**The age rule and its clock.** A DELETE is not fenced (the store API has `delete(key)` and no conditional delete: `crates/skynbd-store/src/lib.rs`, `ObjectStore`), so the lease alone does not protect what a new holder writes after a takeover. The reference is **the store's clock, not the node's**: the `LastModified` of the `refs` object, read by a `list_with_mtime` of its exact key right after the roots' GET (a version at least as new as the one the roots came from, since `refs` is rewritten by every commit and lease renewal). A key is deleted only if its listed time is older than that reference less a margin; a key listed with no time is kept. Young commits are roots (§3, root 7). **This does not cover a node a new holder PUTs again**: nodes are content-addressed and re-PUT at every rewrite (`lib.rs:2070`, `2087`), so a node listed as old can be written anew before our DELETE lands. Node and commit DELETEs are therefore made only while the lease is held with margin (checked before each batch).

**The residual risk, accepted.** Between the lease check and a DELETE landing, the process can be paused (a stopped VM, a scheduler stall, a DELETE the store holds). If the pause outlasts the margin and a new holder took the lease and re-PUT that node in a commit meanwhile, its commit names a node we deleted. Bound: it needs a pause longer than the margin (half the lease's time to live, 15 s at the default of 30 s) **and** a new holder that re-PUT that very node, a dead node whose content its first commits produce again. Each DELETE has a time limit (the store client's; **check at code**), the margin is more than it, and `fsck` finds such a commit. Accepted for M4 and recorded; a conditional DELETE (where a store has one) would close it with M8's second API.

**An interrupted sweep** (B2 of the review of #308). The DELETEs go **top-down**: `snap/` and `skyzfs/manifest/`, then `commit/`, then `node/` (a shard index and internal nodes before the leaves they name, within one LIST's order where it can be had; leftovers are garbage either way), then `seg/`. Each phase starts only once the one before has ended. So after a kill, a lost lease or a store error at any DELETE, every commit left in the store still has its whole closure: an unreachable commit is deleted before anything it reaches, and a live commit's closure is never deleted. A sweep writes nothing to the store (it rewrites no tree: there is no repacking), so there is no new state to make durable before a DELETE. A sweep run again recomputes its roots and is idempotent: a key already gone is skipped, and what an interrupted sweep left is garbage the next one collects. Under an eventually consistent LIST the same holds: a key the listing misses waits for the next sweep, and a key listed after its DELETE is deleted again (a DELETE of a missing key succeeds on S3; **check at code** for the memory store). Only `refs` needs read-after-write, which `put_if` already assumes.

What this means elsewhere:

- **Node B** (`bins/skyzfs-nodeb`, the restore and browse of another node) never runs GC: it holds no lease. It is a reader (§5).
- **A clone reading its source's base**: the clone's daemon sweeps the clone's own prefix only; the source's daemon sweeps the source and keeps what the clone reads through the clone's pin row (root 2). A clone's tree reaches only its own objects and objects of the pinned commit's closure (its first commit is the source's shard index; later nodes are PUT under the clone's prefix, `keys::node(self.vol_id, ..)`), so the pin's commit is enough. The same holds for a clone of a clone (the review of #308, at code: `commit_inner` PUTs every new node under the engine's own prefix), so pins chain, **provided** a clone that is itself pinned cannot be deleted: `delete --clone` reads today only its own pins on the source (`clone/delete.rs:584`), not pins on the clone; the build adds that refusal (Q6).
- **Restore and browse** are `skyzfsd clone` plus a served `cache` volume (`skyzfs-agent/src/restore.rs`), so they are the clone case.
- **A volume nobody serves** is not swept; what it leaked waits for its next serve. A deleted clone's prefix is collected by `delete --clone` itself (Q6, decided).
- **A sweep takes the uploader's turn**, and while it runs no cut is uploaded: the copies grow toward their bound and a long sweep can make cuts abandoned. The mark's limit bounds that stall; its measured cost (§9) decides whether a concurrent mark is needed after M4 (Q4).

## 5. The pin protocol

A reader elsewhere can resolve a ref, pause, and read after retention removed the ref and a sweep deleted what it reached. An age rule does not protect it (its objects are old), and two sweeps that see the same objects unreachable do not either (it may pause across both). The rule (Q3 of the M4 plan):

- **Acquire atomically with the lookup, or pin and revalidate.** The pin is a transaction on `refs` that compares what the lookup read and adds the pin; or the pin lands and the ref is read again, and the reader gives up where it changed. Nothing the reader opens before its pin is trusted. **The compare is a `MetaCas` of a row onto itself, never a `CasRef` of a ref onto itself** (B3 of the review of #308, confirmed at code): `apply` gives a swapped ref `expected.generation + 1` (`object_store.rs:144`), so a reader's self-swap of `head` would make the uploader's next commit, which compares head with its generation, fail as "ref moved" and reset its engine. The row compared is the snapshot's row `skyzfs/snap/<t>` for a snapshot (as `clone::place` already does, `clone.rs:645`), and the cut row `skyzfs/cut` for a reader of head or of a commit by hash; a row names the commit, so the compare covers it. Self-swaps of a ref are forbidden to every pin.
- **A reader by commit pins the commit and its parent** where it reads both: M4.T0's read-back (`skyzfs-nodeb map`, `map.rs`, reads commit N and its parent N−1) pins N−1 and N (the lead's condition on Q1). It does so while N is head: its pin compares the cut row naming N, and at that version N is head and N−1 head's parent, both roots (§3, root 1). A commit older than that, named by no ref, cannot be pinned atomically and is not offered: the harness reads each commit as it lands, which the M4 notes already allow.
- **Held for the whole read**, and let go at its end.
- **Deletion synchronized with acquisition**: the sweep takes its roots, pins included, from one version of `refs`. Argument: from the lookup until the pin, the ref names the commit in every version (else the compare fails); from the pin until its release, the pin does. Every version a sweep can read roots the commit. This holds under one assumption: **a ref is only ever set to a commit that is a root at that moment**. The first version of this note claimed it for SkyZFS's writers because "a publish names the cut just committed"; **that was wrong** (B1): a publish names a cut up to 64 behind head, after waits of up to 5 min. With §3's root 6 the assumption holds again for the uploader: head moves to a commit just made, and a publish names a commit in its known window or held by a `Ready`/`Recheck` publish, all roots of the uploader's own sweep (and only that uploader sweeps). The rig tools `move-snap`, `copy-ref`, `rollback` and `move-head` of `skyzfs-nodeb` do not keep it (they set refs to any commit, and `move-head` moves head without the row, which also defeats the cut row's compare): a rig that uses them runs no sweep across them. **(check at code)** for any other writer of refs.

**Mechanisms, with the store API as it is** (`put`, `put_if` with `IfMatch` or `IfNoneMatch`, `get`, `get_versioned`, `exists`, `list`, `list_with_mtime`, `delete`; no conditional delete, no batch delete, no size in a listing). **Decided: A** (the lead, on Q3); B and C are kept for the record.

| | How | Cost |
|---|---|---|
| **A. Pin rows in `refs`** (decided) | The clone's mechanism made general: `RefOp::Pin` plus a row naming the commit (or N−1 and N) and, for a reader that is not a clone, an expiry; acquired in one `transact` with a `MetaCas` of a row onto itself (above; never a `CasRef` onto itself). The sweep reads them in the same GET as the refs. Safe under an eventually consistent LIST: only `refs` needs read-after-write. | Two rewrites of `refs` per read (pin, release), plus one per renewal; each can race the uploader's commit, which retries an etag race (up to 16, `RACE_RETRIES`). Needs write access to `refs`. |
| **B. Pin objects** | `put_if(IfNoneMatch)` of `skyzfs/readers/<id>` naming the commit, then re-read `refs`; the sweep reads `refs` **first**, then LISTs `skyzfs/readers/`. Correct only with read-after-write LIST consistency and that order (the Dekker argument), and the same assumption: **not safe under an eventually consistent LIST.** | One PUT, one GET, one DELETE per read; one LIST per sweep; no contention with the writer. Needs write access to that prefix. |
| **C. No pin: a reader lifetime** | A sweep deletes only what was unreachable at two `refs` reads at least *T* apart; a reader aborts once its lookup is older than *T*. | Nothing for the reader; collection delayed by *T*; correct only if every reader enforces *T*, which a restore that hydrates for an hour does not. Not proposed. |

**Expiry.** A reader that dies leaves its pin. Pins that are not a clone's carry an expiry, renewed by the reader before it runs out; the reader stops reading once it cannot renew, as the lease's holder stops uploading. The expiry is a time of the store's clock (the reader takes the `LastModified` of `refs` as its pin lands, as the sweep takes its reference time, §4), and the sweep ignores a pin only once its reference time is past the expiry plus the margin. A clone's pin has none: it is released by `delete --clone`, and a stray one keeps blocks (M3.2 ruling), reported by the sweep (Q7, decided).

**Base pins** for `cache` volumes (root 4; the lead's decision on Q2): a row `skyzfs/basepin/<volume's identity>` naming the base, written **in the commit's own transaction** (an op of `commit_naming`, no extra request): each commit names the base it went onto, so the row names head's parent until the base advances and head after the next commit. It survives another writer's commits (a `MetaPut` by key), so `Descent::None` and `rebase --keep-local`'s K2 still find their base: **K2 is covered by the base pin, not by a reader pin**. Written by `demote` (a `complete` volume made `cache`, M3.7 PR 2); removed at the promotion to `complete` (`serve --hydrate`), at `rebase`'s finish and by `delete --clone`. The daemon's own sweep also roots every base its fetcher has open (`skyzfs-fetch`: a fetch under way ends against its own base). The format is a new meta row: vetted with the build. *The upgrade window:* a `cache` volume made before the build has no base pin until its first commit under it. Its own daemon's sweep roots its base in process and head's parent from `refs` (root 1), so a sweep of the upgraded daemon is safe; the daemon writes the row in a transaction of its own at its start, before its first sweep, where the base is not head. What is not covered: such a volume stopped under `Descent::None` before any upgraded start, whose base another writer's sweep may collect; `rebase --keep-local` then refuses as M3.10's K2 already does when the old base cannot be read, and the operator can still discard. Recorded as accepted.

Readers today, and what each gets: `skyzfsd clone` (restore, browse) has A already; the `cache` fetcher and `rebase --keep-local`'s K2 get the base pin; `skyzfs-nodeb get` (of `head` or `snap/<t>`) and M4.T0's read-back (N−1 and N, while N is head) take a reader pin (A).

## 6. Leaks: collect or bound

| Leak | Decision | Bound |
|---|---|---|
| Segments of lost attempts and abandoned cuts (M2.4f Q2, B3) | **Collect** (the sweep does once it runs; §3). | Between sweeps: the bytes PUT by attempts lost since the last sweep, which M4.1 counts (`skyzfs_lost_bytes_total{reason="cut"}`, `abandoned_bytes`). After a final sweep at rest: 0. |
| Nodes and commits of commits no ref names, and of retired snapshots | **Collect.** | As above. |
| `skyzfs/manifest/*` (B3) | **Collect**: live iff a `skyzfs/snap/<t>` row whose ref names the row's commit names its SnapId (one rule for `snap/<SnapId>` too, replacing "by ref name"). | 0 after a sweep. |
| Dead slices inside live 8 MiB segments (B3) | **Bound, report exactly** (repacking is not in M4). | *D* = Σ over live segments *s* of (*T*ₛ − *L*ₛ), *T*ₛ the object's size, *L*ₛ the union of its slices the roots reach. Worst case *D* ≤ *n* · (8 MiB − 4 KiB), *n* the live segments, and *n* ≤ min(segments ever committed, live bytes / 4 KiB): one live block can hold a whole segment, so the worst case is about 2047 times the live bytes, which no criterion accepts. The bound is therefore stated as the measured *D*, its ratio to the live bytes, and its trend: **default, owner to confirm (Q5)**: at the soak's end *D* ≤ *L* (the stored segment bytes at most twice the live bytes reached), and the slope of *D*/*L* over the soak's second half ≤ 0; repacking enters M4 only if either fails. Needs *T*ₛ: a listing with sizes (S3's ListObjectsV2 has them; the trait drops them). |
| A stray pin (a clone pin with no clone, a base pin of a volume gone) | **Bound** (Q7, decided): kept, reported by name and age; reader pins expire instead. | The closure of each stray pin's commit not reached otherwise. |
| A deleted clone's namespace (L4) | **Collect** (Q6, decided): `delete --clone`, under the clone's own lease, refuses while anything pins the clone, then deletes what is left under its prefix top-down (§4), and lets the source pin go last. | 0 once the delete has run to its end; a delete cut off leaves garbage that the same command, run again, collects. |
| `refs` meta rows | Removed by the operations that end them (retire, delete); not GC's. | Rows of live snapshots and pins. |
| Noncurrent versions in a versioned bucket | Out of the design: a DELETE in a versioned bucket keeps the bytes. The operator documentation says the bucket must be unversioned, or have a lifecycle rule. | Unbounded otherwise. |

No multipart uploads are made (`s3.rs` uses `put_object` only), so no incomplete upload is hidden from LIST.

## 7. How "no leak" is shown

The testing harness once filled a 117 GB MinIO disk with kept segments, because nothing collects them (reported in the brief; the run is not in the notes). The verdict is not wall time and not a byte total that "looks stable", but an exact account, after a final sweep at rest with no reader pinned:

- **The store's keys under the volume's prefix are exactly** the closure of the root set (§3) plus the fixed keys, and nothing else: a new `fsck --exact` mode lists every prefix (including `skyzfs/`) and reports both a missing object (as `fsck` does now) and an extra one (which `fsck` does not check today: it verifies each ref's closure and never lists).
- **Dead slices**: the reported *D*, and the stored segment bytes equal to Σ *L*ₛ + *D* (checked from the listing's sizes).
- **Stray pins** listed, each with the bytes only it keeps; zero in the soak unless planted.
- The soak (M4.T1) applies this at its end, and each mid-run sweep applies it with the bytes PUT since that sweep's reference time (M4.1's counters) as the only allowed excess.
- **What the soak records per sweep** (B4 of the review of #308), so that criterion 2 is measured during the run and not only at its end: snapshots published and retired since the last sweep; cuts, kills, and abandoned and lost bytes; the sweep's start, its mark's time, given up or not, and objects and bytes deleted by prefix; the longest upload stall during it and the cuts abandoned while it ran; and, after it, the store's segment bytes against Σ*L*ₛ + *D*, with *D*/*L*. These are status fields and metrics of M4.4d (a status version).

## 8. Tests the build must have

Each with its plant, which the test must catch.

1. **The paused restore** (the plan's test): a clone pins `snap/t` and opens it, pauses; `snap/t` is retired through the recorded window (a retire whose pin check is skipped), two sweeps run; the reader resumes and reads every block. Plants: pins not rooted; roots read in two `refs` versions with the pin landing between; the reader opening before its pin without revalidating; a two-pass sweep in place of pins; the pin's compare a `CasRef` of the ref onto itself (the uploader's next commit must not fail, and the plant must make it fail). Then the same with a pin with no row: the clone's `base` object rooted, and the sweep refused where there is none (plant: a rowless pin ignored).
2. **The paused node B read**: `skyzfs-nodeb get --ref` with a reader pin, paused across a retire and two sweeps; then the pin expired and the reader's renewal refused: it must stop, not read. Plant: expiry ignored by the reader.
3. **The `cache` base**: a kill after the swap and before the base's advance (`--kill-at-upload swap:N`), a sweep by another process holding the lease, a restart: every absent block is fetched. Then `Descent::None` and `rebase --keep-local` K2 after the other writer's sweep. Plants: no base pin; head's parent not rooted.
4. **Mid-upload and takeover**: a sweep through a second handle during a cut; a lease lost mid-sweep with a new holder uploading. Plants: `DirtyGc` removed; the age rule removed; the age rule's reference taken from the node's clock, on a node whose clock runs ahead; young commits not rooted (their segments deleted); node DELETEs after the lease is lost.
5. **The publish window** (B1): a publish fails and waits while cuts land, a sweep runs, the publish lands: `snap/t` names a commit whose closure is whole (`fsck` clean). Plants: the known window not rooted; a `Ready` or `Recheck` publish's commit not rooted; a pending publish's manifests not rooted.
6. **A sweep killed** (B2): a test-hooks `serve --kill-at-sweep PREFIX:N` (SIGKILL after the Nth DELETE of that prefix, one line on stderr) for each prefix; after the restart, `fsck` is clean at once (every commit left has its closure), and `fsck --exact` is clean after the next sweep. Plant: the bottom-up order of today.
7. **The leak account**: the crash matrix that makes lost attempts and abandoned cuts (`--kill-at-upload put:N`, store outages), failed publishes, retires; a final sweep; `fsck --exact` clean and *D* as reported. Plants: `skyzfs/manifest/` not swept; manifests kept by ref name; an extra object planted in each prefix.
8. **History**: a sweep removes the commits between snapshots; `skyzfs-nodeb log` and `get --commit` say so as a result, not a panic; `rebase`'s message is corrected.
9. **Cost and cadence**: the mark's GETs counted on a volume with *K* snapshots sharing most nodes; with the cross-ref memory it is the distinct nodes, not *K* times them (plant: the memory off). A sweep is not begun after a retire round alone, nor sooner than the 10-minute floor (plant: a sweep per round); a mark past its limit deletes nothing and cuts go on (plant: the limit not checked).

## 9. Cost of a sweep (estimates, not measured)

Mark: one GET per distinct node across the roots (today *K* times that, plus one HEAD per segment per ref, which a mark does not need: only `fsck` does), one GET of `refs`, one GET per `snap/` manifest. Sweep: one paginated LIST per prefix, one DELETE per object. During it the uploader takes no cut; the mark's limit (60 s by default) bounds the mark's share of that stall, the DELETEs' share is measured. Measured in the build on the soak's volume, per sweep (§7); a mark given up three times in a row, or cuts abandoned during sweeps, reopen Q4 after M4.

## 10. The build's packages

- **M4.4a** this note, vetted.
- **M4.4b** the engine: roots from one `refs` version (refs and head's parent, pin rows by commit, rowless pins, base pins, reader pins, snapshot rows) plus the roots handed in by the caller (root 6) and the young commits, the `skyzfs/` prefixes and the manifest rule, the age rule on the store's clock, the top-down order, the cross-ref mark, sizes in the listing (a store API addition with its conformance case), `fsck --exact` and the dead-slice report. In-process tests 1, 5, 6 (with an in-process kill), 7 (in part), 9's cost.
- **M4.4c** the pins: base pin rows in the commit transaction, at an upgraded start, and their removal; reader pin rows with expiry on the store's clock and the `MetaCas` compare (format vetted); `skyzfs-nodeb get` and `map` take one. Tests 2, 3.
- **M4.4d** the run: the sweep in the driver at rest with the lease margin, the publishes' roots, the cadence and the mark's limit, the channel verb, `--kill-at-sweep`, the per-sweep figures in the status and the metrics (a version); `delete --clone` collects the clone's prefix (Q6). Tests 4, 6, 8, 9's cadence.
- **Testing**: the kernel and MinIO courses of tests 1, 3, 4, 5; the soak's final account.

## 11. Questions: decided and open

**Decided by the lead (after the review of #308):**

- **Q1 History: prune to the roots.** The sweep removes every commit no root reaches, now that B1's roots are in (§3, root 6) and a reader by commit pins N−1 and N (§5). `skyzfs-nodeb log` ends at the first commit that is gone, as a result and not an error, and `rebase`'s `chain_within` answer "unknown" and its "reachable by hash and snapshot" message say so (test 8).
- **Q2 The base's root: the base pin row**, in the commit's transaction, with the upgrade window of §5.
- **Q3 Reader pins: A**, rows in `refs`, acquired with a `MetaCas` of a row onto itself (B3).
- **Q4 Stop-the-world in M4**, with the cadence (by growth, never sooner than 10 minutes, never per round) and the mark's limit of §4. A concurrent mark is reopened only by the per-sweep figures.
- **Q6 Deleted clones are collected in M4.4** by `delete --clone`, under the clone's own lease, top-down, refused while anything pins the clone, the source pin released last.
- **Q7 Stray clone pins: reported only**; reader pins expire.
- **Q8 The root set** is completed by the publishes' in-process roots (B1), head's parent, young commits, and the rowless pin (§3, roots 1, 3, 6, 7). The assumption of §5 holds for the uploader with root 6, and not for the rig tools that set refs, across which no sweep runs.

**Open:**

- **Q5 (owner; does not block the build) The dead-slice bound.** *D* is measured either way. **Default, owner to confirm**: at the soak's end *D* ≤ *L*, and the slope of *D*/*L* over its second half ≤ 0; repacking enters M4 only if either fails. For the owner's choice, the review's figures: repacking every segment below a live fraction *t* keeps *D* ≤ (1−*t*)/*t* · *L* and rewrites *t*/(1−*t*) bytes per byte freed: at *t* = 0.5, *D* ≤ *L* and one byte PUT per byte freed (about one segment PUT per 8 MiB freed); at *t* = 0.25, *D* ≤ 3*L* and a third of a byte per byte freed (about one PUT per 24 MiB freed); each repack also costs ranged GETs of the live slices and a commit with its nodes.
- **For the review:** the figures of §4 proposed here and not given by the lead: the growth trigger (a quarter of the store's bytes, at least 1 GiB), the mark's limit (60 s) and the lease margin (half the lease's time to live).

## 12. Out of scope, and what this note could not establish

**Out of scope**: repacking segments (unless Q5's default fails); GC over encrypted volumes (M4.5 shows it); the second object API and its conditional DELETE; SkyNBD's ingestion and its epoch and grace machinery (§10.2 of SkyNBD's design); the deletion of a source volume; lifecycle rules; versioned buckets.

**Settled at code since the first version** (the review of #308): `CasRef` of a ref onto itself is not a no-op (it bumps the generation, `object_store.rs:144`): not used (B3). SkyZFS writes no `emap/`. A clone of a clone reaches source objects only inside its base commit's closure. The store API has no conditional DELETE (`ObjectStore::delete(key)` only). Today's sweep deletes bottom-up (`lib.rs:1462`).

**Not established, to check at code before the build:**

- Whether a segment key is ever PUT again after the engine has forgotten it (a failed PUT retried by `put_sealed` or the commit is still in the engine's uncommitted state). Until confirmed, segment DELETEs stay in the stop (§4).
- Whether each DELETE of the S3 store has a time limit shorter than the lease margin (the residual risk of §4 rests on it), and whether the memory store's `delete` of a missing key succeeds as S3's does.
- Whether a fetch under way against an older base can need a segment that head's tree no longer reaches; the fetcher's open bases are rooted so that it need not matter.
- Whether `serve --serve-without-upload` reads a `cache` volume's base while another holder's uploader sweeps; the base pin covers it if so.
- Whether any writer of refs other than the uploader and the rig tools sets a ref to a commit that is not a root at that moment.
- Whether the lease's ops can carry the base pin's first write at an upgraded start, or it needs a transaction of its own (§5).
- The list consistency of target stores other than MinIO and AWS S3 (mechanism A needs it only for `refs`).
- Any figure of a sweep's cost: nothing has been measured.
- The source of the 117 GB incident.
