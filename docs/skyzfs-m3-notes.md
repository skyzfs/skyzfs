# M3 design notes N1 to N5

For the lead, before M3.1a starts. Grounded in `zfs-topology` as checked out on 2026-12-02.
File and function names were read in the tree. What rests on my memory of OpenZFS or the
kernel, and not on this repository, is marked **unverified** and collected at the end.

Words used below. **Base**: the commit a volume's absent blocks are read from (contract R3
already has it: "a volume has a Base: empty, or a commit"). **Present**: the home image holds
the block's content. **Chunk**: 1 MiB of the volume, 256 blocks. **`complete` / `cache`**: the
two policies of design §5.1.

---

## N1. The present map

**Decision.**

1. The mark's unit is the block, 4 KiB. Marks are grouped in chunks of 1 MiB. The fetch unit
   is a separate thing and is M3.1b's (64 KiB to 1 MiB around a miss); it never decides what
   a write does.
2. A write never waits for a fetch. A write into absent blocks writes them and marks them.
   With a 4 KiB mark no write is smaller than the unit, so the question of sub-unit writes
   does not arise.
3. The map is one file on flash in the volume's directory (`present.map`), beside `intent.map`
   and written like it (direct I/O, 4 KiB pages, checksummed). Nothing of it is in the tmpfs
   region.
4. Each block has two bits: **firm** (covered by a completed sync of the image) and
   **tentative** (its data write has returned, no sync has covered it yet). In the boot that
   wrote them, tentative counts as present. After a restart of the machine, tentative counts
   as absent.
5. The file is a table of chunk slots sized from the cache bound, not from the volume. A
   `complete` volume has no present map at all (N2).

**Reasoning.**

- *4 KiB and not 64 KiB.* ZFS writes into free space all the time. With a larger unit, a
  4 KiB write into an absent unit would have to fetch the unit's other blocks first, which
  are dead data to ZFS. Writes would then stall on object storage, and the exit criterion
  (ten minutes without storage, under load, no error) would rest on luck. Sub-unit marks are
  the same thing as 4 KiB marks with more code.
- *Two bits.* Three losses have to be right. After `kill -9`, an acknowledged write must be
  there (R9), and ZFS, still imported, reads its own unflushed blocks back, so a mark that
  only a flush sets would return the base for a block ZFS just wrote. After a power cut, a
  block must hold its durable content or a version written since (R10): a durable mark over
  data that never reached the disk reads as a hole's zeros, which is neither. The tentative
  bit is written (not synced) before the acknowledgement, on the same footing as the data
  write itself; the firm bit is set only behind the image's sync.
- *On flash.* A mark lost within a boot loses acknowledged writes of a live pool. The cut
  region's trust rules (boot, start token, "state elsewhere") can distrust the region within
  a boot, and for cuts that costs one whole upload. For marks it would cost data.

**Rejected.**

- *A unit of 64 KiB to 1 MiB, writes wait for the fetch.* Above.
- *Live marks in the mapped region, durable marks on flash at the flush.* No I/O on the write
  path, but two structures and a trust rule whose failure is data loss. Kept as the fallback
  if the bench row below shows the page write costs too much.
- *Mark durable before the write, as the intent map does ("set before written"), and tell
  torn blocks by SEEK_HOLE at the start.* A sync on the write path for every clean chunk, and
  correctness would rest on how ext4 and XFS report an unwritten extent after a power cut,
  which M1.T27 measured on those two only.
- *A flat bitmap for the volume.* 32 MiB a TiB; 3.2 GiB for 100 TiB. Design §5.1's last bullet.

**What the code must do.**

*Durability order, a client write (or a fetch's fill) into absent blocks:*
1. the direct write of the image returns;
2. the tentative bits are set in memory and the chunk's page is written by direct I/O, not
   synced (one page write carries every mark waiting for that page; two writes of one page
   are never in flight together, as for `intent.map`);
3. only then the completion goes to the transport. (The same place as the uberblock mark's
   rule: in the state before the completion leaves.)

*A flush that covers new marks:* sync the image; then rewrite the pages with tentative turned
firm; sync the map; then complete the flush. A flush with no new marks is one sync, as today.
A failed write or sync of the map fails the volume, as a failed write of `intent.map` does.

*Eviction of a chunk:* clear its marks in memory (reads now fetch); write the page; sync the
map; only then punch the hole (`File::deallocate`). The punch needs no sync. Requests that
overlap the chunk wait from the decision to the punch's end, through the store's overlap rule.

*A start:* same boot (the header names the boot id and the start token): the start's sync of
the image has made every tentative block durable, so the start turns them firm and syncs the
map before it serves. Another boot: tentative marks are dropped, their blocks deallocated,
then the bits cleared; any order is safe, since both states mean absent.

*Pages cannot be torn.* For `intent.map` an unreadable page has a safe reading (the whole
volume changed). Here there is none. Each page is kept twice with a sequence number, written
alternately, never over the copy that holds the newest synced version; the reader takes the
newest copy whose checksum holds.

*Invariants.*
- **A fill never overwrites a present block.** It is a write in the store's overlap order
  and tests the marks when it runs, not when the fetch was asked.
- **Every block in any map of the cut state is present.** A block in the open map or a held
  cut's map is never evicted. Where a state begins from the intent map, the blocks counted
  as changed are the *present* blocks of the named regions, not the regions whole.
- **A chunk is evictable only if** it is not pinned, its intent region's bit is clear (the
  region equals the newest committed cut; "set before written" keeps later writes out), and
  no request on it is in flight or waiting.
- **The base is a commit hash**, the one head's row names (F1, row version 2), opened with
  `Engine::open_at_commit`, never "head" by name. It moves forward with each commit of this
  daemon. It must be pinned against garbage collection (the engine's `clone_volume` already
  asks its caller for a pin, `clone:<name>`).
- **No whole upload of a `cache` volume.** Every cut is a delta onto the base. Where
  `check::judge` answers `Mismatch` (`NoRow`, `NotTheBase`, `HeadMoved`), today's answer is
  "abandon, the next cut goes up whole"; a whole cut of a volume that is partly absent would
  commit a volume with holes where the base has data. For `cache`: uploads and eviction stop,
  the status says why, and an operator decides. **This needs the lead's word.**
- A read waiting for a fetch, and a write held for space (N3), wait in a lane of their own,
  as `Intent::waiting` does (`wait_for_intent`, `resume`, `must_wait`), not in `deferred`,
  which makes everything received later wait. A write that overlaps a waiting read does not
  wait for it: the read is then served as if received after the write (R3 allows either
  content for each block of two operations in flight together).

*Scale.* A slot is a chunk number, two bitmaps of 256 bits and a word of flags: 80 bytes. A
TiB of cache at two slots per MiB (for chunks partly present) is 160 MiB in memory and twice
that on flash. Neighbouring chunks share a page, so a metaslab's writes meet in few pages.
The file is read whole at a start (in proportion to the cache). Slots that run out are part
of "full" (N3).

*Not solved by this note.* The cut state's flat maps (130 MiB a TiB, locked) and the hole
trailer are still in proportion to the volume. `state/maps.rs` describes the pooled layout
for M3; it is a package of its own (state version 4) and is needed before a volume larger
than local flash is offered. The intent map is 3.2 MiB for 100 TiB and can stay.

**A test or rig must show.**
- On the simulated disk (`sim.rs`): a death after every store and every page write of the
  three sequences above (write, flush, eviction), then a power cut after each, with the
  model's answer being R9 and R10 against a base that is not zeros. Mutants: mark before the
  data write returns; firm before the image's sync; punch before the map's sync; a fill over
  a present block; tentative trusted in another boot.
- The replay rig's daemon jobs on a `cache` volume whose base is a recorded pool: every
  flush boundary as today, with absent blocks served from the base.
- A bench row: a fresh clone under tpcb, with and without the page write, on one runner.
  This is the figure that decides between the decision and the fallback.

**Touches.** `crates/skyzfs-local/src/inplace.rs`: `execute` (reads split by presence),
`write`, `write_zeroes`, `flush`/`begin_sync`/`synced` (the second sync), `must_wait`,
`accept`, `take_up_cut_state` (present blocks instead of regions), `release_cut` and
`intent_committed` (what becomes evictable). `inplace/pool.rs`: `Job` gets a fill.
`inplace/start.rs`: the start's order. `inplace/intent.rs`: a map that names no region with a
base, for a clone (today `IntentMap::new` names every region). `crates/skyzfs-local/src/io.rs`:
`File::deallocate`, `File::data_from`. `crates/skyzfs-local/src/volume.rs`: the volume file
gets the policy and the bound (a new version). `crates/skyzfs-upload/src/check.rs`: `judge`.
`crates/skynbd-engine/src/lib.rs`: `open_at_commit`, `read`, `block_status`.

---

## N2. Holes

**Decision.** The policy decides what a hole means, in one place. In `complete` there is no
present map and a hole of the image reads as zeros, exactly as M2 built it; the image stays
sparse (D6, and the decision of 2026-11-13). In `cache` the present map decides first: an
absent block is the base's, and a present block is read from the image, where a hole still
reads as zeros (a hydrated block whose base is a hole, for one). No code asks the file
system "is this a hole" to learn whether a block is local.

**Reasoning.** M2.4e's hole set says "this chunk held zeros when the state began and nothing
wrote it". That is true of a `complete` volume and false of a clone on its first day. The two
must not be told apart by a guess at the image.

**Rejected.** *One mechanism for both* (a present map for `complete` too, all marks set):
state and a page write on every `complete` volume for nothing, and M2's rigs would have to
be shown again. *Reading the hole set as "absent"*: it is a snapshot at a state's begin,
never refreshed, and dropped after the first commit.

**Every place that takes a hole as zeros, and what becomes of it.**

| # | Place | Today | `complete` | `cache` |
|---|---|---|---|---|
| 1 | `InPlace::execute`, `Op::Read`; `pool.rs` `Job::Read` | reads the image, a hole is zeros | unchanged | present blocks from the image; absent ones from the fetcher; the read waits in its own lane while the base is out of reach |
| 2 | `InPlace::read_rings` (the labels' rings at a start) | "on a volume that holds no pool they read holes" | unchanged | the four labels are pinned and fetched by `skyzfsd clone` before the first serve. A ring that is absent at a start is *unknown* (`rings_unread`), never empty: an empty ring would make cuts open as themselves that do not |
| 3 | `Copies::read_image`, called from `CutState::change` / `plan` | copies what the image holds, zeros for a hole | unchanged | only present blocks reach it (N1's invariant: every block in a map is present). A write into an absent block makes no copy: no held cut reads it |
| 4 | `CutState::read` → `Read::Image` | the image, zeros for a hole | unchanged | as 3: asserted, not assumed. A block of a map that is absent is a defect and abandons the cut |
| 5 | `CutState::read` → `Read::Zero`; `hole_of`, `reads_content`, `wanted`, `abandon_needing`, `in_hole`, `hole_run_end`, `slice_from`, `hole_reader`, `drop_unneeded_holes` (M2.4e) | a whole cut reads untouched hole chunks as zeros | unchanged | never reached: a `cache` state begins with `holes = None` and `changed = Some(..)`, so no cut is whole and `Holes::None` holds. `words_for` must not size a hole trailer for it |
| 6 | `InPlace::image_holes`, called in `take_up_cut_state` when `changed` is `None` | records the hole set | unchanged | not called. A state that cannot be taken up and has no intent map counts every *present* block as changed |
| 7 | `InPlace::read_cut_from` → `CutSlice::zeroes`; `skyzfs-upload/src/driver.rs` `write_slice` → `Remote::write_zeroes` → `Engine::write_zeroes` | zero runs go up as zero extents | unchanged | no zero runs (5) |
| 8 | `InPlace::zero` (write-zeroes) | writes zeros by direct I/O; the buffered test mode deallocates | unchanged | writes zeros and marks present. R5: it hides the base |
| 9 | `Op::Discard` | changes nothing | unchanged | unchanged. A discard is not an eviction and not a mark |
| 10 | `bins/skyzfsd/src/upload.rs` `place`: the empty commit, "every shard a hole" | the remote volume reads as zeros | unchanged | the base's own holes: `Engine::read` answers zeros with no GET. A fill of such a run may mark it present with no write at all |
| 11 | `InPlace::empty_cache` (the look at block 0) | reads a hole to test the cache drop | unchanged | unchanged: it tests the file, not the volume's content |

`crates/skyzfs-local/src/fs.rs` (`data_from`, `deallocate`) and the simulated disk keep
their meaning; N1 adds a reconcile that walks `data_from` over the image, whose cost is the
image's extents and so the cache.

**Promotion (M3.7).** When every block is present the map is all ones. Hydration ends by
writing the policy `complete` into the volume file, syncing, and only then removing
`present.map`; from then on rows 1 to 11 read their `complete` column. A death between
leaves `complete` with a stale map file, which a start removes. Demotion (`complete` to
`cache`) builds a map with every block present first.

**A test or rig must show.**
- Every M2 rig green and unchanged on a `complete` volume: the cut rig on the daemon
  (`held_content`), the hole jobs of the replay rig, the node B rig. That is the proof that
  the `complete` column says "unchanged" truthfully.
- A store test for each row of the `cache` column with a base whose every block is non-zero,
  so that any path that still reads a hole as zeros fails loudly. Mutants: row 1 reads the
  image for an absent block; row 3 copies an absent block; row 6 records a hole set for a
  clone; row 2 takes an absent ring for empty.
- The node B rig, extended: node B's volume is a clone served by `skyzfsd` (not read through
  the engine by `skyzfs-nodeb`), writes to it, uploads a delta, and a third reader of the
  bucket sees base content wherever the clone did not write.

---

## N3. The `cache` policy's bound

> **Revised (2026-12-10):** the floor, the fallback past the bound, the refusal at `create` and `clone`, `failmode=wait` only and the admin commands barred during a hold are ruled in "M3.8a: the held-write probes and the ruling on the half-written group"; CLOCK's passes, the check before a write, the reserve, the status, the start, the build order and the rig plan are revised in "M3.8: design note (coding, 2026-12-10)", both at the end. Where they differ from this section, they govern. "Status version 18" below is stale: the tip is at 23.

**Decision.**

- *What counts.* The bytes on flash that belong to the volume: the image's present blocks
  (a chunk in use counts at least 256 KiB, so slots cannot run out before bytes do),
  `copies.img` up to D7's bound, `present.map`, `intent.map` and the small files. The cut
  region is locked memory, not flash: the status shows it and the bound does not count it.
  A bound below the pinned set plus the copies' bound plus the state is refused at `create`
  and `clone`.
- *Eviction order.* CLOCK over chunks: a reference bit a chunk, in memory only, set by a
  read or a write. A background pass starts at 95% of the image's share and stops at 90%, so
  a write rarely meets the bound. Only evictable chunks are candidates (N1).
- *Pinned.* The four labels (the first and last 512 KiB). Nothing else is pinned in M3.
- *Scrub.* While the agent says a scrub runs, a miss is passed through: fetched, returned,
  not stored. The agent turns the distribution's periodic scrub off for a pool on a `cache`
  volume.
- *A held write* is held without limit and never turned into an error. The status says so at
  the first held write. The agent reports to the user after 60 s, and again at 240 s.
- *`complete` too.* The free-space check applies to both policies.

**Reasoning.**

- *Labels only.* The daemon cannot tell pool metadata from data at the block level, and ZFS
  moves its metadata every transaction group, so a pinned "import set" goes stale in seconds.
  What an import of a cold cache costs is a figure the rig should give first (below).
- *Pass-through for a scrub.* A scrub through the cache would evict the working set for
  blocks nobody will read again. Passed through, it still checks every block's checksum, the
  copy in object storage included, which is worth having; it costs GETs, and that is said.
- *60 s and 240 s.* Before the kernel's hung-task reports (120 s, measured in the daemon
  rig) and before ZFS's slow-I/O deadman (`zfs_deadman_ziotime_ms`, 300 s by the design's
  footnote), so the user hears it from the product before the logs do.
- *`complete`.* The record of what the owner asked is design §5.1: "a full local store is a
  wait and not a failure", with the reasons (ZFS retries a failed write without end, a
  suspended pool was once seen not to come back). The sentence that follows says "with the
  cache it must not". I read the ask as about the store, not the policy: failing a laptop's
  volume for good because its disk filled is the data loss the ask is against. In `complete`
  nothing can be evicted, so room comes from the operator or from copies freed at a release.
  **I found no fuller wording of the ask in the notes; the lead should confirm this reading.**

**Rejected.** *LRU*: a list update on every read. *Pin what an import reads*: above.
*Refuse scrubs*: a root user starts one anyway, and the daemon must behave. *Answer a write
with an error after a time*: design §5.1 already rules it out. *Check free space only in
`cache`*: above.

**What the code must do.**

- *The check before a write.* Cheap while there is room: the store's own count against the
  bound, and `fstatfs` of the image's file system against a reserve, read on a timer and not
  per write. When either is short, a write is let through only if it allocates nothing: in
  `cache`, all its blocks are present; in `complete`, `File::data_from` says the range is
  data. Any other write is held in its own lane (N1). A flush is not held for space; it
  waits only for writes on the threads, as today, not for held ones (R7 covers acknowledged
  operations).
- *ENOSPC from a direct write of the image* holds and retries the write instead of failing
  the volume: other users of the file system make the count racy. Every other error of a
  write, and every error of a sync, fails the volume as today.
- *Going on by itself.* A release (`release_cut`) or an eviction's punch re-runs the held
  lane; so does the timer when `fstatfs` shows room.
- *The three regimes of §5.1 are in the status*: the bound and what is used by kind, what is
  evictable now, writes held with the time of the oldest, reads waiting for the base with
  the time of the oldest, misses and fills, and whether a scrub is passed through.
- *A copy that cannot be made* still lets the cut go and not the write (the owner's ruling
  in M2.2b). The copies keep their own bound inside the total.
- *Failure cases.* Bound reached and nothing evictable (the uplink is gone): writes are held
  and reads of present blocks go on (caveats: M3.8a). The base out of reach: reads of absent blocks wait,
  writes go on while there is room. Both at once is the exit criterion's ten minutes.

**What is established, and what is not.**

Established in this repository: a ublk device added by root never times a request out
(notes, "The states of a device"; the driver re-arms the timer). One read held 300 s on the
stand-in completed with nothing in the kernel log. A device left 300 s without a server
under a pool lost nothing; hung-task warnings came at about two minutes and nothing failed.
With `zfs_deadman_failmode=wait`, the default, slow I/O is only reported (design footnote,
read in the source).

**Unverified, to pin on a kernel before M3.8 is built** (a probe or a daemon-rig check with a
hold hook; the design's line 176 already assigns "longer holds, many at once, and the daemon
itself" to M3):

1. Writes, not one read, held for 15 minutes by the daemon under tpcb: past the 300 s of
   `zfs_deadman_ziotime_ms` and the 600 s of `zfs_deadman_synctime_ms`. The exit criterion's
   ten minutes sit exactly on the second. No application error, no pool error, work resumes;
   which events ZFS posts; whether zed changes the vdev's state on `delay` events.
2. Reads of local blocks complete while writes are held. ZFS limits the writes it keeps
   outstanding per vdev (about ten of each class by default, from memory), so the queue's
   depth should leave tags for reads; this must be seen, not reasoned.
3. `zfs_deadman_failmode` is one value for the module; with `panic` a held write panics the
   node. The agent should refuse as it does for `zfs_nocacheflush`. The same for
   `kernel.hung_task_panic`.
4. What a `zpool` or `zfs` command that needs the group sync does during a hold, and what a
   shutdown does. The agent's steps have limits (`lim`); a reboot may hang.
5. ext4 and XFS: a direct write that fails with ENOSPC leaves the file such that a retry
   and the next sync succeed. A small file system filled to the brim, in the hole rig.
6. Debian and Ubuntu's periodic scrub honours a user property (`org.debian:periodic-scrub`,
   from memory).

**A test or rig must show.** The exit criterion as a rig course: MinIO stopped for ten
minutes under tpcb on a `cache` volume whose bound is below the working set's writes; no
error in the application, `zpool status` clean, the pool's error counts zero, held writes
and waiting reads shown in the status, and throughput back within a stated time. A control:
the same course with the hold replaced by an error must be caught (the pool suspends). A
figure for the lead, not a pin: blocks an import fetches on a cold cache, and its time at a
10 ms origin.

**Touches.** `inplace.rs`: `execute`, `write`, `must_wait`, `accept`, `mutated` (ENOSPC),
`release_cut`. `io.rs` / `fs.rs`: a free-space call beside `block_size` (`fstatfs` is
already used there). `state.rs`: `default_bound` (the copies' default, 1/256 of the volume and
at least 256 MiB today, so in proportion to the volume) and `words_for`. `bins/skyzfsd/src/cli.rs`, `serve.rs` (status version
18). `crates/skyzfs-control/src/lib.rs`: a request by which the agent says a scrub runs.
`crates/skyzfs-agent/src/zfs.rs`: `Zfs` gets the module parameters and the scrub state.

---

## N4. The offline GUID tool

> **Superseded in part (lead, 2026-12-04):** the manifest version that records leaf GUIDs, "both are required", the tool "removes any cache or spare" and `manifest.rs` among the files touched are replaced by the ruling at the end of N4's spike sections (design §5.4 at the tip). Cases I and P need loop devices (`st_rdev` is 0 for files): they run on GitHub runners; the spike's `config` subcommand is not in production.

**Decision.**

- *Which libzpool:* built from a pinned OpenZFS tag, linked statically. Not the
  distribution's.
- *Language:* C. A small program in the manner of OpenZFS's `zhack`, not Rust over FFI.
- *Licence and place:* CDDL-1.0, in `contrib/skyzfs-reguid/` with its own build, outside the
  cargo workspace. The agent runs it as a process. No daemon or agent code is linked with it.
- *Who parses labels:* the agent, with an XDR nvlist codec in Rust (a new crate,
  `skyzfs-nvlist`). The tool is given a packed configuration the agent wrote and builds none
  itself.
- *Isolation:* a private mount namespace on a root of its own that holds the tool, the
  configuration and one device node.

**Reasoning.**

- *Pinned.* Ubuntu 24.04 carries userland 2.2.2 beside a 2.4.1 module (the cut rig's notes),
  26.04 differs, and libzpool has no stable interface: one behaviour needs one source. A
  libzpool older than the module that wrote the pool may meet a feature it does not know.
  From 2.3 on the GUID can be chosen by the caller (unverified, below), which N5 uses. M5
  needs a pinned libzpool in any case, so the pin and its build are not thrown away.
- *C.* The interface is kernel-style C behind macros and private headers. A binding would be
  larger than the program and would link CDDL code into a Rust binary all the same.
- *Separate program.* Design §10's licensing row already puts the tool under the rule for
  the frontend: CDDL for what links CDDL code, and no daemon code in it. A process boundary
  with a file format between is the plainest form of that. It is not a lawyer's opinion and
  joins the review that row already owes.
- *The Rust codec.* §5.4's first rule is that ZFS is never given a configuration the agent
  did not write. If the tool rewrote the labels' paths with libnvpair, the configuration
  would be written inside the program the rule is meant to guard. The codec is also what
  the kernel import needs (a configuration the agent wrote) and what M5 needs where there is
  no device node.

**A finding the design should take in.** §5.4 says the agent "replaces the path, physical
path and device id of every leaf but the clone's data device". As I read ZFS (unverified), a
label holds only its own top-level vdev's tree, so the data device's labels do not name the
log device at all; its path is in the pool's own configuration in the MOS, which ZFS reads
after it has opened the pool and uses for vdevs the given configuration does not name. So
the agent's configuration can keep ZFS from the log device's path only if it *adds* a leaf
with the log device's GUID and a path that cannot resolve, and that GUID is not in the cut's
labels. Two consequences: the publish manifest should record the pool's leaf GUIDs
(`crates/skyzfs-agent/src/manifest.rs`, a new version), and for a recovery point with no
manifest the namespace is the only guard. The design's "both are required" stands; the
first rule is weaker than its sentence reads until the spike shows otherwise.

**Rejected.** *The distribution's libzpool*: above; and its headers may not ship. *Rust over
FFI*: above. *The tool reads the labels itself*: above. *`zpool import -d` on a directory
with one link, and `zpool reguid` after*: the pool would be imported in the kernel under the
original's GUID, which ZFS refuses on the node that holds the original. *Changing the GUID
by editing labels and uberblocks in Rust*: the GUID sum and the MOS configuration change in
a transaction; that is ZFS's work.

**What the codec must cover.** Decode and encode of the XDR form with its four-byte header;
the types a label and a cache file hold: uint64, string, boolean (the flag), boolean value,
nvlist, nvlist array, uint64 array. Any other type is refused, never skipped. Encoding is
canonical, and what it writes must be accepted by libnvpair. Reading: all four labels, the
checksum of the nvlist's area (`skyzfs-uberblock` has `label_checksum_holds` for the rings;
the same embedded checksum guards this area, unverified), agreement between the labels, and
the fields `version`, `name`, `state`, `txg`, `pool_guid`, `top_guid`, `guid`,
`vdev_children`, `vdev_tree`, `features_for_read`. Writing: the configuration for the tool
and the one for the kernel import, each with `path` set by the agent on every leaf and
`phys_path`, `devid` and the enclosure path removed.

**What the tool does.** Arguments: the configuration file, the expected pool GUID, the new
GUID, the new name. It imports in libzpool with the missing-log flag, removes the log
device and any cache or spare, checks the root vdev is healthy, changes the GUID, waits for
the sync, exports, and prints what it did as lines the agent parses. It refuses a pool with
a checkpoint (design §6.2 leaves discarding it open; M3 refuses). Any failure leaves the
clone to be deleted (N5), never repaired.

**Isolation, and its proof.** The agent makes a tmpfs, puts in it the static tool, the
configuration and a node for the clone's device, enters a new mount namespace, pivots into
it, drops `CAP_MKNOD` and `CAP_SYS_ADMIN`, and runs the tool. No `/dev`, `/proc` or `/sys`
of the host is inside. The rig, on one host with the original imported and writing to its
log device:

1. `strace -f` of the tool: every path it opened, compared with an allowed list of three.
2. A kernel probe on the block layer's open, recording device number and process for the
   whole session: the tool's processes opened the clone's device and no other. (The rigs
   already keep an ftrace block trace on the daemon's clock.)
3. The original's pool: `zpool status` clean and its error counts zero afterwards, its log
   device's vdev GUID and the pool's GUID unchanged, and a scrub of the original clean.
4. A control that must be caught: the tool run outside the namespace with a configuration
   that names a sacrificial device by a path that resolves. Lines 1 and 2 must show the open.
5. The source dataset with an absolute mount point (§5.4): nothing mounted over it.

**The first spike, before the tool.** One workflow, by dispatch, on Ubuntu 24.04 and 26.04,
amd64 and arm64, with `zhack`-style C of about a hundred lines:

- the pinned tag builds its userland statically in CI, and how long that takes cached;
- a pool made by the image's module, on a file copied from a cut of the cut rig's `life` and
  `slog` recordings, opens in that libzpool with the log device absent;
- removing the missing log device works there (§5.4: "that it works in this session is for
  M3 to prove"), and the GUID change after it;
- the kernel then imports the result with `-f -N -R`, by the new GUID, beside the original,
  with no `-m`, from a cache file the spike wrote with libnvpair (the Rust codec comes after);
- `strace` shows which paths libzpool tried for the log device, with and without a leaf for
  it in the given configuration. That settles the finding above;
- the transaction is seen by a daemon serving the clone as one cut (§5.4).

**Touches.** New: `contrib/skyzfs-reguid/`, `crates/skyzfs-nvlist/`. `crates/skyzfs-agent`:
`host.rs` (`Host` runs the isolated session), `zfs.rs` (`Zfs` gets import, the log device
and rollback), `manifest.rs` (leaf GUIDs), `daemon.rs` and `crates/skyzfs-control/src/lib.rs`
(a request that reads the labels through the daemon; `Request` has none today).
`.github/workflows`: the spike, later a rig. The NOTICES task of §10 gains the tool.

---

## N5. Two short answers

**(b) A restore that dies part way starts again from the clone.** The clone is constant
time, the cache is empty in any case, and the steps after the import (holds released,
renames, destroys, properties, rollback) change only the clone. Resuming would need each of
them shown idempotent at every kill point, which for the publish took a record, a kill
matrix and three rig courses. So the agent keeps a small record for cleaning up, not for
resuming: written and synced before the clone is made, it names the new volume, the new
pool name and the new GUID (chosen by the agent, which is why N4 wants a libzpool that takes
one). A restore found begun and not done is undone by what the record names and nothing
else: export the pool by that GUID if imported, detach the device, delete the volume's
directory, its head and its pin; then start anew. The record is marked done, durably, before
anything is mounted for use, so a death after that never deletes a volume someone has.
Rejected: resuming from a step record, for the cost above against a saving of seconds.
A rig must show a kill at each step followed by a second restore that ends as a first one
does, with nothing of the first left in the bucket's refs or on the node.

**(d) A recovery point from inside a `-T` window: refused in M3, by name.** (In my checkout
this is the sixteenth row of §10's table, not the twentieth; the fifteenth and twentieth are
the flush cost on real flash and licensing.) The exit criteria of M3 speak of published
snapshots, and a published cut always opens as itself. The window closes in seconds, since
the agent syncs the pool past the abandoned groups, so the case is a node lost within
seconds of an expert's `zpool import -T`. A restore of such a recovery point says that it
opens only with a rewind to group *N* and offers the newest published snapshot, which is a
whole pool of the history from before the rewind; the message must say that too. For this
the restore must be able to see the mark without the daemon: I found `itself` in the
uploader's `Uploadable` (`crates/skyzfs-upload/src/local.rs`) and did not find it written
into the commit or the row, so M3.2 should record it there. When it is built, later than
M3, the offline session is the place and not a kernel `-T`: the tool imports at the recorded
group and syncs until the labels' highest group is passed, so the kernel only ever sees a
pool that opens as itself. The spike can note in passing whether libzpool honours a
requested group; nothing else of it belongs in M3.

---

## Unverified

From memory of OpenZFS or Linux, not checked in this repository or on a kernel:

- A label's configuration holds only its own top-level vdev's tree; ZFS takes the paths of
  vdevs the given configuration does not name from the MOS (N4's finding).
- `zpool import -c` reads a cache file and does not scan; the cache file is an XDR nvlist;
  the label's nvlist area carries the embedded checksum the rings do.
- From OpenZFS 2.3 the GUID change takes a caller's GUID.
- `zhack` as a model of a libzpool program that imports a pool from a configuration.
- ZFS's defaults for outstanding writes per vdev, `zio_slow_io_ms`, the two deadman times,
  and what zed does on `delay` events (N3, items 1 and 2).
- `org.debian:periodic-scrub`.
- That one map page written per first write into absent blocks is cheap enough: no figure
  exists; N1 asks for the bench row.

Not found: a fuller wording of the owner's ask of 2026-11-15 than design §5.1's bullet; the
row numbers 15 and 20 as the request used them.

## Amendments after the coding session's read (2026-12-02)

Ruled by the lead; they override the text above where they differ.

- **B1 (trust).** For the present map the boot id alone decides whether tentative marks are trusted. The start token keeps its job for the cut state only. A refused start must not drop tentative marks of acknowledged writes (R9).
- **B2 (firming).** At an image sync only the bits that were tentative when the sync began are made firm; writes go on during the sync (the intent map's rule, intent.rs).
- **B3 (eviction base).** The commit that eviction relies on is stored in the present map's header, written and synced before any chunk is evicted against it. The intent header's unsynced base is not used for this.
- **B4 (first upload of a clone).** A new kind of intent Base names a commit (the clone's base commit), with a new intent version and a new judge rule: a clone with no row and that base is not `NoRow`; its first cut is a delta onto the base commit. The mismatch list includes `RowV1` and `Unreadable`. A mismatch on a `cache` volume stops uploads and eviction and the status says why.
- **Fills** do not go through `write()` (no intent bits, no base blocks in the open map). The read lane has its own wait set, not `waiting_ranges`. A 1 MiB chunk may span several intent regions. Eviction cannot free space off Linux (`deallocate` is Unsupported); `cache` is Linux-only until that is changed.
- **N2 additions.** `InPlace::read_volume` is a twelfth place: on a `cache` volume a range not present goes through the fetch. `create --zero-fill` and base fill are refused for `cache`. Promotion rewrites the volume file by a procedure (new file, sync, rename, sync the directory), since the file is otherwise written once. Row 2 needs a skip path for an absent ring; row 5 changes `words_for`'s signature; row 6 is the new Base (B4); row 10 (`place`) is create-only and refuses a clone today, so it moves to M3.2.
- **N4 corrections.** `Request::Read` exists (M3.3, #195: control protocol 4, whose `read` and `volume` let a clone's client read the served volume through the daemon and learn its id, size, block size and base). `record.rs` `Enrolled` already holds pool_guid and leaf_guid. `contrib/skyzfs-reguid/` carries its own CDDL LICENSE; skyzfs-nvlist is added to workspace members by hand. CI's path filter treats contrib/** as code; testing is asked to narrow it.
- **N1 page copies (2026-12-02).** Each page is kept in three copies, not two: the target is the copy that is neither the newest synced one nor under the sync in flight. With two, a write during a sync could tear the copy a completed flush relied on, losing firm bits (R9, R10). The cost is 3 x 80 B per slot. The copy count is a constant in the code.

## Measured: a request held for 660 s (testing, 2026-12-02)

Daemon rig check e alone (run 46957873773, bare ublk device, no pool) and the held-pool course (run 46986935767 at 860b37e, one run per image: 24.04 kernel 7.0.0-1018-aws, 26.04 and 26.04-arm 7.0.0-1020-azure; ZFS module 2.4.1; failmode wait, deadman ziotime 300 s, synctime 600 s, checktime 60 s; ublk io_timeout 30 s; hung-task 120 s). Each held request was issued once and completed 660.0 s later (block trace).

- Bare device: the reader finished with exit 0 after 660 s, no errors, timeouts, aborts or kernel lines; the 5 s control was caught.
- Read held under a pool: dd exit 0, data matches; the writer beside it kept going (0 failed, longest gap 1 s); 6 deadman ereports and 1 delay event; no I/O error; pool ONLINE; scrub clean.
- Write held (label 0's uberblock write of a group, so that group's sync waits): the writer stalled the whole 660 s with 0 failed; 7 deadman ereports and 1 delay event; txg_sync reported blocked; no I/O error; pool ONLINE; scrub clean.
- Reading: nothing below or around the daemon gives up on a request held 11 minutes under failmode wait. A held read stalls only its reader; a held write of a group's sync stalls every writer for the whole hold. So N3's "held writes have no limit, the status says so and the agent reports at 60 s and 240 s" is consistent with the kernels tested. Not tested: a hold beyond 660 s, other failmodes, a pool with no log device.
- **§5.4 property changes and mounting (2026-12-03, from the restore rig's kernel run 47012872868).** On ZFS 2.4.1 `zfs set mountpoint` and `zfs inherit mountpoint` both mount the dataset at once, even after `import -N`; `zfs set` has `-u`, `zfs inherit` has no such option. Rule: after the import, every member gets `canmount=off` first; then the manifest's properties are set (with `-u`) and the others inherited; then, after `rollback -r`, each member's `canmount` is set to the manifest's value (the default `on` when it records none), parents first, which mounts it. `quota`, `refquota`, `reservation` and `refreservation` cannot be inherited: a local one the manifest lacks is set to `none`. `canmount` cannot be inherited either: it is set to the manifest's value, and its source then reads local, which is accepted. The rig pins `mounted=no` after every set and inherit and before the explicit mount, with the early-mount control caught. Not driven on a kernel yet: a member whose quota was set after T.
- **Correction to the previous bullet (2026-12-03, restore rig run 47020239065, ZFS 2.4.1, both 26.04 images):** `zfs set canmount=on` does not mount a dataset that is not mounted, so after setting each member's `canmount` the restore runs its own `zfs mount`, parents first (7 of 7 members mounted that way, 0 by the set). `zfs set canmount=off` unmounts a dataset that is mounted. A quota set after T is restored as `none`, which ZFS reads back as 0.

## Amendments after the review's vet (2026-12-03, commit comment 212990260)

Ruled by the lead; they override the text above where they differ.

- **A start's order (N1).** The header naming the new boot is written after the slot pages and after a sync, never before them: a start killed between would let the next start in the same boot trust the old boot's tentative marks. (Same fix as #198's F2.)
- **B1 amended.** The present map's tentative marks are trusted only in the same boot and with no acknowledged failure since. A start that acknowledges a failure writes the null boot id, so every later start takes the marks up as after another boot (form (a), #198).
- **A mismatch on a `cache` volume (replaces "uploads and eviction stop for good").** A mismatch (refused start, torn intent page, region size change, no base, and so on) makes the next cut a delta of every present block onto the present map's synced base commit, the `cache` counterpart of a whole cut; absent blocks hold the base's content and are left out of the delta, so the cut is never a hole read as zeros. The commit goes onto the head when the head descends from that base through this volume's own commits. When it does not (the head moved), uploads and eviction stop and the status says why, and an operator acts. A clone's first base is its own Import commit (B4), not the source's, or its first upload finds the head moved.
- **"An absent block in a map is a defect; abandon the cut" is withdrawn.** Under D7 the abandoned cut's map passes to the next cut, so the rule would loop forever, and `read_cut_from` in #198 has no presence check. An absent block in a map means the base's content, and it is left out of the delta.
- **The bound can deadlock with a half-written group (open, M3.8).** A held write stalls its group, and eviction by 4 MiB region keeps the group's regions pinned. M3.8's design must choose before it is built: a floor equal to the largest group's regions, eviction of exact blocks, or a cap on ZFS's dirty data. N3 is revised then and vetted.
- The review's ten non-blocking points and three nits (garbage collection keeps the base past the source snapshot, a fill from an older base landing late, whether a flush waits for a held write, slot arithmetic) are taken by coding with the package they touch and answered in its pull request.

## M3.1c: the delta rule (named 2026-12-03)

A package of its own, after M3.1b and before M3.2: the rule of the amendments of 149fdbe. A mismatch on a `cache` volume makes the next cut a delta of every present block onto the present map's synced base commit (committed onto the head when it descends from that base through this volume's commits, else uploads and eviction stop with a reason in the status); absent blocks hold the base's content and are left out of the delta, in `read_cut_from` and in the maps, so no cut is abandoned over one; the test that pins the withdrawn rule (`the_copies_refuse_an_absent_block`) is changed on purpose, and the description says so. **Until M3.1c has landed, the daemon serves a `cache` volume with no cuts held and no uploads** (the review of #202): the code of M3.1a refuses an absent block and reads one as zeros in a cut, which is safe only because nothing that takes cuts can run on a `cache` volume. M3.1b's `serve` of a `cache` volume refuses `--hold-cuts` and an uploading `remote`; M3.1c lifts that.

## M3.1b: two points from its review (2026-12-03)

- **An orderly stop with a read waiting for storage.** A read waiting for storage that is out of reach must not keep `skyzfsd` from stopping. Ruled: the stop waits for held requests for a bound (10 s by default, a parameter), then the daemon ends as after a `kill -9`, without answering them, so the device waits for a server as the rig's kill courses already show; the status records that the stop was forced and how many requests were left. This is M3.1b's, since it introduces the wait.
- **The cache's memory** is bounded by about 3 × queues × depth × W: 16 MiB × 3 per queue at the defaults and 4 GiB × 3 per queue at `--depth 4096 --read-ahead-kib 1024` (from the review). Said in the daemon's help for the options.

## M3.1c: rulings on the coding session's three questions (2026-12-03)

**Descent (Q1).** The head descends from the base when the head is the row's commit (or, with no row, is the base) and walking the parents from the head reaches the base with every commit on the way a `Flush` commit of this volume's id; `flush_seq` gives the distance before any read. Where a commit records its writer (the holder), every commit on the walk must name this daemon's holder; where it does not, the gap stays: a `Flush` of another holder of the same volume's lease is not told apart, and the docs say so. This is not an acceptable end state for a volume that moves between nodes: it is named for M3.8 and for the review to judge. The epoch is not used.

**The base advances (Q2), with a cap.** (a): after a cut's commit has been committed, the present map's base becomes that commit, written with the map's next sync. This is valid because a `cache` cut holds only present blocks, so the absent blocks of the new head still read as the old base's. The order is commit, then base (a crash between them leaves the older base, and the walk reaches it through this volume's own commits). The walk is capped as well (4096 commits); past the cap uploads stop with a reason, as for a head that does not descend.

**The stop (Q3).** A new upload state, "the head does not descend from the cache's base", with the reason, in status version 23 (testing is told). "Eviction stops" is an in-memory flag on the store that M3.8 reads; a restart judges again at its next cut. Accepted.

**Every present block.** The delta after a mismatch is of every present block, not the blocks the intent map names: the intent map narrows a mismatch only when what diverged is known, and a mismatch says it is not.

These rulings amend this note, so they are sent to the review session before M3.8 builds on them; M3.1c may start now on the parts that depend on them, at the author's risk of a change.

## M3.1c: the review's vet of the rulings above (2026-12-03, comment 213052078 on b557b740)

The three rulings above are amended; where this section differs, it governs.

**Exact descent replaces the walk (blocking finding 1).** A walk through "`Flush` commits of this volume's id" cannot tell this image's own commits from a history it did not make (a VM rolled back to a snapshot with the lease renewed at the same epoch would have its old image's present blocks committed onto the newer head, two histories merged block by block). The rule: the present map records the **pending cut** (the identity of the cut about to be committed, not the commit's hash, which does not exist yet), written and synced **before** the swap; the head descends from the base when the head is the base, or the head is the row's commit that names that pending cut with the base as its parent. Anything else is a mismatch of history: uploads and eviction stop with the reason. The epoch check of `ActingRefStore` stays as it is. The other-holder gap of the first ruling is closed by this rule, except for the residue named under S1 below (two live clones of one host with memory sharing a cut identity), which is open. The fallback, if exact descent proves too hard, is M2's behaviour: commit the base's tree with every present block written over it.

**The base is synced at each commit (blocking finding 2).** The map's header is written and synced at each commit, not with the next flush that covers new tentative bits: with a warm working set the base would advance in memory only, and a crash would leave the on-disk base further behind than any cap. With exact descent the 4096 cap goes away. The order is: pending cut recorded and synced, commit swap, base advanced and synced.

Non-blocking points N-1 to N-5 of the comment are the author's to answer on the M3.1c pull request; the stop's missing operator exit (N-5) is for M3.8.

**Open from #207's review (S1).** Two live clones of one host with memory can share a cut identity, and one can advance onto the other's commit; a random token in the row would close it. The same weakness exists in M2's retry path. For the clone's hardening (M3.2/M3.5).

**S1 and S2 as built (#212, 2026-12-03).** A cache volume's pending record carries a 16-byte random token (present-map header v3; v1 and v2 still read) and its swap writes row v3 (v2 plus the token at bytes 66..82); descent and the retry path require the tokens to be equal. S2: `Remote::commit` returns the parent it committed onto and the base advances only onto the base as that parent. Complete volumes keep row v2 with no token and M2's match by identity: **the weakness of M2's retry path (two writers sharing a cut identity) stays open for them.** A pre-change uploader refuses row v3 by name (`RowError::Version(3)`); node B's `decode_row` and `cut_watch.py` read v3 since #214; the cache rig on #212's head (run 47226240994, 26.04 and 26.04-arm) records a row token (end-row.txt, read by the lead from the artifacts) after each of cput, cpend, cswap, cadv and ckill, and none after cnodesc, where no commit landed; no pin judged the row's token in that run, so it shows a v3 row only as a recording; #218's pin `nodesc_row_v3` is the first to judge one; a downgrade is unsupported as after F1. A failure of `getrandom` stops uploads with `BaseNotSynced`.

## M3.2: rulings from #210's review (2026-12-03)

- **Pinned snapshots and retention (N1, coding's fix).** Retention skips a pinned snapshot and retires the next unpinned one; a pinned snapshot still counts toward `--keep` and the marks. The agent says on its round line how many snapshots are held by pins.
- **L1, many pins.** With every snapshot pinned the 64 marks fill and publishes stop. Intended for now: nothing is dropped silently; the agent says "marks full, N held by pins" on each round and in the failure, and a clone's delete releases the pin (`skyzfsd delete --clone`, built in M3.5b-1, #233). Open for M3.7: a policy for the number of clones one volume may hold.
- **L2.** M4's collection must treat a clone's base commit, not pins alone, as the root that keeps the source's blocks.
- **L3.** A source daemon older than #210 ignores pins and may retire a pinned snapshot; pins protect only where every daemon and agent that retires is at least this version. Unsupported otherwise, as a downgrade is after F1; the clone's help says so.
- **L4.** M3.7's `delete --clone` accepts a name under which only a stray pin remains, and releases every `clone:<name>` pin on the source with its row. **Built in M3.5b-1** (#233, with #237's follow-ups), not in M3.7: both parts hold, the pins go last of what is deleted (the lease is let go after them), so a delete cut off leaves at worst a pin with no clone, and the same command finishes it. Left: the clone's commits and segments stay in the bucket (retention's, M4).

## N4: the M3.4 spike's first results (coding, 2026-12-04, userland, libzpool built from zfs-2.4.1)

A pool of two files (data and log), the data file copied as the clone, a C tool importing it from a given configuration with `ZFS_IMPORT_MISSING_LOG`, removing the log, checking the root, `spa_change_guid` with the caller's GUID, exporting; strace on every run and the original's files hashed before and after. **A** (the label's top vdev and the usual placeholder for the log id, no isolation): libzpool took the log's path from the MOS, opened the original's log read-write and the removal rewrote all four of its labels under the clone's name; the original's log was damaged. **B** (a leaf with the log's GUID and an unresolvable path of another vdev type): the same. ZFS copies a path only when type and GUID both match. **C** (a leaf with the log's GUID, the MOS's type and an unresolvable path): the original was never opened and its files are unchanged; the log CANT_OPEN, root DEGRADED, removal ok, HEALTHY, reguid ok, export ok; `zdb` on the clone: new pool GUID, the log slot a hole, the data leaf's GUID unchanged, `zdb -bc` clean. **D** (placeholders only, in a private mount namespace where the original's directory is empty): untouched, the same result as C. So the first rule protects only if the agent names every non-clone top vdev by exact GUID and type, and the namespace alone is enough (D). Cache and spare devices are not tried yet. `spa_change_guid` takes the caller's GUID in 2.4.1. Design §5.4 is amended (the sentence about replacing every leaf's path). Open: the manifest's new version (id, GUID, type of each log/cache/spare top vdev), the aux devices, a static build, the codec, and the kernel steps (import by the new GUID beside the original; a daemon seeing one cut), which need a dispatch workflow from testing.

## N4: the M3.4 spike's second results (coding, 2026-12-04, branch skyzfs-coding-m3.4 at 30ff635)

Seven cases (A to N and R, table in `trials.sh`) pass. (1) Cache and spare devices cannot be guarded by the configuration: `spa_load` opens them from the MOS aux lists before the given lists replace them (case E opened the original's files O_RDWR). The manifest's new version therefore records id, GUID and type of each *log* device only; aux protection rests on the resolver and the namespace (lead's ruling). (2) The tool's own resolver, `zfs_file_open` wrapped at link time (`-Wl,--wrap`), refuses any path not a leaf path of the configuration before any stat or open (case G: nothing of the original even named); the namespace is the second, independent guard (N alone, R both). (3) The clone keeps the original's cache and spare in its MOS and a second import opened them; the tool marks both lists for sync with no device in memory (it reaches into `spa_aux_vdev_t`, fixed by the pinned release); `trials.sh` imports each finished clone again, unguarded, and requires zero opens of the original. (4) With default settings the tool truncated or unlinked `/etc/zfs/zpool.cache`; now `spa_config_path` is empty, with an altroot and `cachefile=none`. `libzpool` still stats `/boot/zfs/zpool.cache`; only the namespace keeps that off the host. The tool links fully static (no static libudev, so the tree is built without udev; `build.sh` patches `zfs_config.h`, about 45 s on four CPUs, amd64 only, arm64 untested); it runs alone in a tmpfs root holding the tool, its configuration, the clone as `/dev/clone` and `/dev/random` and `/dev/urandom`. Open: arm64 build, the manifest version, the codec, the kernel steps.

**Row v3 layout (written here at review's request, 2026-12-04).** The refs row of a `cache` volume's commit is 82 bytes: bytes 0..66 are version 2 as before (the 34 bytes of v1 plus the head's commit hash), with the version field 3; bytes 66..82 are the 16-byte random token of the pending record the swap was made under. The authoritative text is the module doc of `crates/skyzfs-upload/src/row.rs`; both readers (the uploader, node B's `decode_row`) have cross-tests since #217 and #218. Complete volumes keep v2.

**N4: ruling after the design vet of 691761ab and 7a131d17 (lead, 2026-12-04).** Review's comments (commit comments 213267340, 213267343) block on one item: only the clone's path identified it. Accepted and written into §5.4: the clone is identified by its device number (the agent makes the node from the number the daemon reports and holds the volume for the session, refuses a node that is a leaf of an imported pool; the tool fstat-checks the opened file); the tool's trials get a case with a wrong file that must be refused before `spa_import`. **N2 decided: drop the first guard.** No log leaf in the configuration, no manifest version for logs (the manifest is not versioned for M3.4); the resolver and the namespace are each sufficient alone, shown by cases G and N. The log leaf would have needed each log's whole subtree, `hole_array`, `is_log` and a staleness check; that cost buys only cover against a leaf open that skips the wrapped function. Instead the allow-list admits the clone's path alone (N1), case G is the gate for every change of the pinned release and for arm64 (N7), and `zfeature_checks_disable` leaves the tool (N6). Wording: the tool empties the cache and spare lists, it removes nothing (N3); the tool reports the entries the lists hold after the last sync and the agent refuses a kernel load unless zero; the empty-array way (empty `spares` and `l2cache` in the configuration's tree, no private structure) is tried first, the private structure only if it fails; the failed clone's deletion comes before anything on the host can scan (N4, N5), and a scan import of a clone after a reboot mounts over the original's mount points: the package that defines a reboot's effect on a clone settles it. Trial cases to add: P (production form), I (identity control), M (mirrored log with a hole before it), a placeholder that resolves on the host; `skyzfs-ci.yml` runs the userland trials on amd64 and arm64 when `contrib/skyzfs-reguid/` changes. Open, not verified by anyone: ZED's reaction to the clone's copied devid and phys_path (N8).

**N4: the kernel proof with the spike's interface (testing, 2026-12-04; tool 30ff635, rig 8178807; runs 47254745296 on 26.04, 47254753559 on 24.04, 26.04-arm and 24.04-arm; one run per image, all exit 0).** Trials A B C E G N R as their rows say on all four images; the build and the trials pass on both arm64 images (the tool's arm64 build is tested once). The tool's run had 0 calls naming the original in 230 threads; the block probe saw 0 bios of the tool's on the original's devices, against 1295/896/1048/1072 on the clone (26.04/24.04/26.04-arm/24.04-arm). The original stayed ONLINE with no vdev events; the clone imported under its new GUID, ONLINE, no log, cache or spare, scrub 0 errors; the original's log kept taking writes beside the clone (3223/5774/4715/2540 ops/s after the scrub, 3167/6002/4509/2287 before); the point-in-time copy held the data device suspended 453/507/338/254 ms. Control (unguarded build, placeholders): caught by strace and the probe on all four; it opened the original's log, cache and spare O_RDWR|O_DIRECT (13 bios each; 7-8 reads and 6 writes each) and aborted with exit 134 after an unaligned O_DIRECT pread of the cache returned EINVAL; the sha256 of all three images was unchanged, so the writes put back the bytes already there. An unguarded open does write to the original's live log device on the kernel. Still to come on the new interface: st_rdev, cases I and P, the zero-entry count before the kernel import.

**N4: the M3.4 kernel proof on the production interface (testing, 2026-12-04; tool 8275434, O_DIRECT off in the trials build only; one run per image on four runner VMs).** Trials (run 47281971704, 26.04 and 26.04-arm): all nine cases as expected; A E G N R P M exit 0, I and L refuse with exit 1; P and I pass on loop devices. Rig (run 47281975636, 26.04, 26.04-arm, 24.04, 24.04-arm): exit 0 on all four, every pinned line ok. `run` (production build, private namespace, given MAJOR:MINOR) made 0 calls naming the original in 230 threads; the probe saw 0 bios of the tool's on the original's devices against 1133, 1234, 1006 and 1280 on the clone; the original stayed ONLINE with no vdev events; the clone imported under its new GUID, ONLINE, no log, cache or spare, scrub 0 errors; the original's log took 1339, 4246, 5784 and 3377 write ops/s beside the clone; the copy held the data device suspended 299, 291, 454 and 513 ms. The tool's own lines: identity was the clone's device number on all four; the lists held log=0 cache=0 spare=0 after the last sync, before the kernel import; the resolver refused exactly the original's log, cache and spare paths. Control (unguarded build): caught by strace and the probe on all four (13 bios each on log, cache and spare); it ends 134 on all four, from an unaligned O_DIRECT pread of the cache returning EINVAL and then SIGABRT, after it opened the aux devices. Production `run` keeps O_DIRECT (lead's ruling): an unaligned buffer aborts with 134 and loads nothing; case G/run on the runners is the gate for pin bumps. PRs: #223 (the tool), #224 (the workflows).

**M3.4 merged (#223, 2d0b339d, with the rig and trials workflows of #224 before it; lead, 2026-12-04).** The offline GUID tool (`contrib/skyzfs-reguid`, production build `run` alone; the trials build holds create, create-mirror, config, golden, repack and has no resolver; `build.sh` fails unless both production builds refuse every trials subcommand by name) and the `skyzfs-nvlist` codec. At the final head b152d72 the trials (run 47312362736) and the four-image reguid rig (47312367633) are green; figures of the first full run at b231bc7 (run 47305238820, 29 lines per image, none FAILED or ERROR): tool identity the clone's device number (7:4), cache, log and spare lists 0 after the last sync, the resolver refused exactly the original's three devices, 0 calls naming the original in 230 threads, tool opens `/config` 1, `/dev/clone` 2, `/dev/random` 1, `/dev/urandom` 1, the original ONLINE with no vdev events, clone imported with the wanted GUID and scrub clean; log ops/s before / beside the clone / after the tool: 26.04 1650 / 295 (one 3 s sample) / 1699, 24.04 1377 / 2477 / 2112, 26.04-arm 2890 / 3557 / 3558, 24.04-arm 3626 / 3939 / 3936; the copy held the data device suspended 324, 184, 297 and 342 ms. **`read_labels` as built:** accept a pair whose two copies agree (L0=L2, L1=L3, checksums valid) and take the newer pair at or below the cut's group; refuse a split pair, an unread label, two pairs at one group that differ, pairs naming another pool or top-level vdev, and (UnsyncedFirst) pairs that differ with the even pair at txg 0. **Known refusals, from the 324 recorded cuts (37 of the 40 first refused now read):** group 20 inside `zpool reguid` (pool_guid), 25 inside `zpool attach` (top_guid), 35 inside `zpool detach` (guid): a restore of a snapshot whose cut falls inside a change of the pool's identity or shape refuses with that cause and the user picks another snapshot; the refusal's words belong to the agent's restore package (M3.5). Open: S5 (the rig's loops are 512-byte, no ashift=12; settle before the agent runs the tool on ublk devices), a GUID with a leading zero read as octal (strict decimal parse, in M3.5), the rig runs a chroot (nodev, CAP_MKNOD and CAP_SYS_ADMIN dropped) until the agent's launcher exists, then it must run the tool through the launcher (M3.5).

**M3.5 review of #230 at 6c0f3f7 and the vet of dede11ae: rulings (lead, 2026-12-04).** D3 (quotas and reservations set before the rollback): the step order of 2026-12-03 stands for every property but the four space properties (`quota`, `refquota`, `reservation`, `refreservation`): they are set to `none` before the rollback and to the manifest's values after it and before the `canmount` step, quotas before reservations, nothing mounted between (design §5.4). Import without `-f` is the rule (the offline session exports the pool; ZFS's refusal of a pool in use stays; design §5.4 bullet retitled). D1, D2, D4 and D5 are coding's fixes in #230. Launcher (vet of dede11ae): B1 descriptors (the tool gets fds 0 to 2 only, none a directory or socket; the launcher closes everything above 2 and checks the three), B2 lifetime (the session ends with its launcher: parent-death signal plus the getppid check after it), S1 (the tool gets a uid of its own), S4 (the tmpfs is size-limited), S5 (capability drop order and securebits are coding's to get right), S6 (the real tool runs with no capability in the reguid rig, which pins the clone open), S7 and S8 (the text says why UTS, cgroup and time namespaces are not needed and which measure carries each claim). **Not built in M3, on purpose:** S2 (a user namespace of the tool's own) and S3 (seccomp): the guard is against mistakes and not exploits, since the tool is this project's code reading the user's own pool; recorded as open for the encryption and multi-tenant packages.


**Review of 41f8114a: three clauses taken (lead, 2026-12-04, 62070fe8).** B1: the parent-death rule was wrong as written. The tool is PID 1 of its own PID namespace, so `getppid` is 0 whether or not the launcher lives. The rule is now a pipe made before the fork, whose write end only the launcher holds and which the tool polls (a hang-up is the launcher gone), or a pidfd; the launcher changes its user id before `PR_SET_PDEATHSIG` (a later change clears it), forks from its only thread, and the dying launcher runs under the tool's user id or keeps `CAP_KILL`. B2: the descriptor rule is an allow-list (each of 0 to 2 open and a pipe or the null device; a terminal only where a person may run it). B3: the space properties are set after the rollback of every member and after the pool has freed what they released (`zpool wait -t free` or a retry). Also taken: `filesystem_limit` and `snapshot_limit` are set to `none` where they cannot be inherited; the sequence diagram has no `-f`; "starts with an empty capability set"; one sentence on what stays open (unprivileged user namespaces, io_uring, bpf and perf, AF_VSOCK); "a uid of its own" defined. S6, S7 and S8 are not in the text and are not claimed covered. Coding's f537b71 checks `getppid` and must change to the pipe.

**M3.5 rigs, first green runs on the real agent (testing's report, 2026-12-04; agent 1fa2b28, rigs at skyzfs-testing-m35 0714a91a; ubuntu-26.04, one run each).** Restore rig, run 47370833550, worst exit 0: restore 13 steps in order, 7 of 7 members' content as at T, names, snapshots, holds, local properties, mounts and log ok, nothing mounted early, 20 pauses each looked at; browse 5 steps ok; rec_c: node A stayed ONLINE with no vdev events, its 10 mounts unchanged, its writer kept going, the tool opened none of its devices; 7 restore/browse controls and 5 rec_c controls all CAUGHT as EXPECTED. Times (traced and paused, so INFO): restore 28.25 s (the rewrite, 6.60 s, is the largest step), browse 10.45 s. Reguid rig through the launcher, run 47370839997: exit 0 for 512-byte and 4096-byte sectors; the tool's mount namespace is rw, nosuid, nodev with no CAP_MKNOD and no CAP_SYS_ADMIN and no_new_privs, and it opened four things (/config, /dev/clone, /dev/random, /dev/urandom); 0 calls naming the original's devices in 231 threads; the clone imports and scrubs clean beside the original, which stays ONLINE with its log written (original suspended 163 ms, INFO); ctl_strace and ctl_probe CAUGHT. The red runs before (47364285279, 47364290453) were the rigs' fault (PID namespace not followed; no pause at the names aside when renames are skipped), fixed in 0714a91a. These runs were at 1fa2b28, before coding's fixes for review's D1, D2, D4, D5 and the launcher's pipe rule; the rigs run again on #230's final head.

**M3.5 review of #230 at 238b932: R1 ruled (lead, 2026-12-04).** Properties received with a send: plain `zfs inherit` does not go back to a received value (only `-S` does), and a received space limit is never cleared because the members step reads only locally set properties, so a pool that had a limit received after `zpool add` would fail the restore. Ruling: clearing uses `zfs inherit -S`; a member holding a space limit whose source is `received` is refused before the log device is added (design §5.4; wording is the agent's). A received value of another property stays as the cut holds it, as the design already says. R2 (the 900 s limit on `zpool wait -t free`) stays provisional and scales with the dataset count in M3.5b; R3 (the cleanup includes `zpool labelclear -f` on the log device) is M3.5b's.

**R1 and R2 revised on coding's proposal (lead, 2026-12-04).** Refusing a member with a received space limit (66699400) is replaced: a pool received from a replica is the failover case, so the restore reads the four limits with their source, sets a received one to `none` with the others, and after the rollbacks and the frees returns it with `zfs inherit -S` where the manifest has no local value. Limits stated in the design: received values are pool state, not snapshot state; the manifest carries local values only; a browse derives places from local values. R2: `zpool wait -t free` has no total limit; the restore fails when `freeing` does not fall for 300 s, and reports the time. S4 (a thick volume's `refreservation` grows with `volsize`) is a design sentence now. Testing adds a dataset made by `zfs receive` to the restore course (received mount point, local override after T); with the fix `d_restore_mounts` must pass.

**M3.5 #230 at 87eacee: readings confirmed (lead, 2026-12-04).** F1 to F6 are built (288fd46, 87eacee). A limit hidden by `zfs receive -x` is not returned; a received count limit of `none` is never returned. A limit set after *t* that the cut never received stays a local `none`: `none` is the default for these, so the value is *t*'s and only its source differs. Stated limit: an explicit `zfs inherit` at *t* (the `$inherit` mark) is not recorded in the manifest, so a restore cannot tell it from a property that never had a value there. The cleanup text names the log device's labels unconditionally; M3.5b makes it conditional on the log having been added.

**Correction to the 20:50Z reading (lead, 2026-12-04).** "A received count limit of `none` is never returned" was wrong on the source: with a received `snapshot_limit=none` at *t* and a local 7 set after *t*, clearing to a local `none` leaves source `local` where *t* had `received`, and a later receive of a limit then does not take effect (review's P2 on #230). Ruling: where `feature@filesystem_limits` is enabled or active a received count limit of `none` is returned with `zfs inherit -S` like any other; where it is disabled it is not returned and not refused (`inherit -S` fails with ENOTSUP there, the effective value is `none` either way). The F5 guard is unchanged.

**M3.5 merged: #230 at 0ce4c60 (merge b2447aa0, lead, 2026-12-05).** Review's tenth look: can merge, 67 check runs done (62 success, 5 skipped by design, none failed). Daemon rig 47480072582 judged 58 PASS on each of 24.04, 26.04 and 26.04-arm (the PR does not touch the rig, so no stand-in job). Agent rig 47480072530 all ten parts green. Restore rig 47482544968 (rig bc676fd, agent_ref 0ce4c60, 26.04, one run): worst exit 0, every line ok, the B-1 and B-2 cases refused with exit 5 before any mount, 12 CAUGHT. Not run on arm64 or 24.04 with the real agent on a kernel. Built as ruled in design §5.4: launcher hardening (pipe-based parent death, fd allow-list, own uid, empty capabilities, namespaces); space and count limits read with their source, set to none before the renames and returned after the rollbacks and the frees with `inherit -S` (a received count limit of none only where the source is local and the feature active; the restore never activates the feature); one place function for restore and browse (manifest local value, else received, else parent), a received `canmount` carried; refusals before the log (links, `.`/`..` components in mount points that mount, the altroot's typed path with a link, the private directory D and the walk of its ancestors, exit 5). Stated limits: received values are pool state, not snapshot state; `$inherit` is not recorded; the bar does not cover a directory an ordinary user can mount over (fstab `user`, FUSE `user_allow_other`); `openat2`+`mount(2)` is the stronger form, not built; a refusal part way leaves the earlier mounts (M3.5b's undo). Open for M3.5b: cleanup record, kill rig, undo of a begun restore in reverse order, time limits scaling with the dataset count, `zpool labelclear -f` on the log only if added, S4 tests, a stale comment at run.rs:1099-1102. The restored pool's serving daemon after a reboot is not M3.5.

## M3.8a: the held-write probes and the ruling on the half-written group (lead, 2026-12-10)

Measured by #238 and #239 (probes in `tests/obs/m38a-probes.sh`, dispatch only; the runs are named in the two pull requests). Ubuntu 26.04 and 26.04 on arm64; the 900 s hold on a fresh 16 GiB pool and an aged 64 GiB pool (fragmentation 45 to 46 %, capacity 29 %).

**What a held write does.**

- With writes held for 900 s the pool reports no error, work resumes within 4.7 s of the release (read from a 5 s progress grid, so "within"), the deadman events fire and `zed` leaves the vdev ONLINE. Local reads go on during the hold (79 000 to 86 000 reads, p99 1 to 20 ms).
- `zfs_deadman_failmode=wait` gave no errors. `continue` gave ten EINTR and a DEGRADED pool, and its end state varies from run to run (ONLINE, DEGRADED, SUSPENDED, WEDGED); every SUSPENDED or WEDGED run was on an Azure kernel and both AWS runs were ONLINE. **M3.8 uses `wait` only.**
- During a hold `status`, `list` and `get` return (`status` not once a scrub waits, see below); `set`, `snapshot`, `create`, `sync`, `scrub`, `clear` and `export` wait for the release; shutdown hangs and `export` is busy.
- **A waiting admin command stalls local reads.** A `zpool scrub` waiting as the config-lock writer blocked every new zio of the pool, reads included, until the release (2 of 2 runs at 60 s, 1 of 11 aged runs at 900 s, 0 of 6 fresh runs; why only sometimes is not known). Not shown for each command: from the source reading in #239 (testing's, not a run), `clear`, `online`, `offline`, `attach`, `detach`, `remove` and also `add`, `reopen`, `split` and zed's own `vdev_fault` take the same lock; `zpool status` hangs after a scrub has begun to wait.

**The sizes.** On the aged 64 GiB pool, over three runs per architecture: writers stop at 1.0 times `zfs_dirty_data_max` of dirty data (`dirty_over_max`); counting the ARC's anonymous bytes too it is 1.03 to 1.13 times; the largest group is 1.17 to 1.31 times it, in 4 MiB regions; the regions in flight at the release are 1.55 to 1.71 times it; the largest single group seen anywhere is 1.73 times (a 16 GiB aged pool). The ~280 MiB that the first round could not explain is intent-log blocks on the held device after the release (residual -16 to -1 MiB), seen with check 4 on. On the 16 GiB pool the writers stopped at about a 24th of the free space, where `dmu_tx_quota` moves (about 1.0 to 1.3 times available/24; design §6.3): ZFS's space reservation and not the dirty maximum.

**Ruling (answers the open point at "The bound can deadlock with a half-written group").** Option 1, a floor: the bound is never set below a multiple of the node's `zfs_dirty_data_max`, counted in 4 MiB regions. The multiple is **3**, not 2: 2 is the least the data allow and leaves about 16 % margin. It is a multiple and not a figure, because `zfs_dirty_data_max` is 10 % of RAM (capped at 4 GiB by default) and nodes tune it.

- *Pinned regions here* means the regions written since the last cut's instant: the open groups' regions, which no committed cut holds. It takes in the regions of cuts taken and not yet committed, so it is the regions that no *committed* cut holds; it is a different word from N3's "pinned" (the four labels). With this meaning those regions are never evicted, so when they alone exceed the share, writes go past the bound (the fallback) and the status says so; a write is held only in the cases design §5.1's third regime now names.
- *The fallback.* When the regions written since the last committed cut would exceed the image's share of the bound, M3.8 goes past the bound, says so in the status, and does not evict them. This cannot deadlock on the bound. It can still end in N3's other hold: a write held on `ENOSPC`, or when `fstatfs` falls short of the reserve. The overshoot has no limit of its own (a 50 MiB group spread to 50 times its bytes on a fragmented pool), so a half-written group on a file system with no room still waits for room and not for the uplink. M3.8 puts the floor into the reserve and into the check at `create` and `clone`, which makes that rare and does not remove it; the status says which of the two holds is on.
- *N3 is revised in M3.8's design, before M3.8 is built*, as the open point requires. Rulings now: a bound under the floor is **refused at `create` and `clone`**, with the floor computed from `zfs_dirty_data_max` then; at a start where `zfs_dirty_data_max` has changed (design §6.3: the agent tunes it) the volume starts and, only through the fallback, runs past its bound and says so; it is not refused, since it ran before. The same holds when the agent changes `zfs_dirty_data_max` while a volume runs. N3's free-space check still applies. The floor adds to N3's existing create minimum (the labels, the copies' bound and the state), and the reserve's floor applies to `complete` as it does to `cache`, since both hold a write on a full file system.
- Exact-block eviction (option 2) is the later way to drop the fallback and is not built in M3.8. A pool with no log device puts the intent log (238 to 353 MiB seen in the hold) on the data device, about 0.2 more.

**Consequences for M3.8's design.**

- The release of a held write must never depend on further I/O from ZFS, and the agent and `zed` must not issue `scrub`, `clear`, `online`, `offline`, `attach`, `detach`, `remove`, `add`, `reopen`, `split` or `vdev_fault` on a pool while a write is held. N3's "reads of present blocks go on" gets this caveat, and the status reports the hold.
- *Tags.* In the hold the daemon takes no tag from the transport, and reads went on only under dm-delay. With 346 writes outstanding against a depth of 64, the daemon's held writes could take every tag. M3.8 either sizes the depth for the floor or holds writes outside the tags, and a write-hold rig check pins which.
- The floor, the overshoot, the regions written since the last cut and which hold is on are in the status.
- **Not covered by the runs:** other RAM sizes, pools with no log device, older, fuller or more fragmented pools, small random sync writes, several pools on one node sharing the parameter, cuts held for upload, AWS and other clouds. M3.9's exit run repeats the held-write course under the chosen floor.

## M3.8: design note (coding, 2026-12-10)

N3 revised as the ruling above requires; the ruling is not reopened. Names are the code's at 7d98ca7d. **Out of scope:** the pooled maps of the cut state (N1, "Not solved by this note"; `state/maps.rs`), a later package. Where the ruling or N3 left a choice, the choice made here is marked (Qn) and listed under "Questions for the lead", each decided by the lead 2026-12-10; the lead's rulings on the review of #240 (2026-12-10) are written in where they apply. Not built, as ruled: exact-block eviction (the later way to drop the fallback); the ruling's "about 0.2 more" for a pool with no log device is not added to *F*.

**Words.** **Floor** *F*: 3 × `zfs_dirty_data_max`, rounded up to whole 4 MiB regions (the ruling). **Since-cut regions**: the regions the intent map names (`IntentMap::named_count`, already in the status as `intent_named`). The intent map's invariant ("a region whose content may differ from the newest cut committed has its bit set") is the ruling's "regions written since the last cut's instant, which no committed cut holds", cuts taken and not committed included. **Share**: the image's share of the bound: the bound less the copies' bound (`state::default_bound`) and the state (`present.map`, `intent.map`, the small files). **Used**: N3's count.

**1. N3 revised: the count, CLOCK and the passes.**

1. *The count* is N3's: each chunk with a slot counts its present bytes and at least 256 KiB; `copies.img` as it is; `present.map`, `intent.map` and the small files.
2. *CLOCK over chunks.* One reference bit a slot, in memory only (the slot's flags word in the file stays unused), set by a read served from the image, a write and a fill. The hand walks the slots of `PresentMap` in slot order. A chunk is a candidate only if N1 says it is evictable: not a label's chunk (the first and last 512 KiB); its intent region not named; no request on it in flight or waiting; eviction allowed (the store's in-memory flag, the field `eviction_allowed` of `Cache`, read by `InPlace::cache_eviction_allowed` and set by `InPlace::allow_cache_eviction` from the uploader's check, M3.1c); and the present map's synced base the commit it is evicted against (B3). A candidate with its bit set has it cleared and is passed; one without is evicted in N1's order: marks cleared in memory, page written, map synced, then the punch (`File::deallocate`).
3. *The passes, against the floor.* A pass starts when the image's used bytes reach 95 % of the share, or when a write is held by the bound (check 4.3), and stops at 90 %, or after a whole turn of the hand in which **no candidate was found**. A turn that only cleared reference bits found candidates, so the pass goes on and its next turn evicts them: a turn with nothing evicted is not a stop. Stopped, it waits for a release (`release_cut`, `intent_committed`), an `allow_cache_eviction(true)`, used to reach 95 % again, a write held by the bound (a held write wakes the pass), or, while writes are held by the bound, the free-space timer (a request in flight ending, or the map's next sync making the base the commit, B3, can make a candidate with none of the others). The free-space and ENOSPC holds start no pass. The share is at least *F* (item 3). The since-cut regions, which no pass may touch, were at most 1.73 × `zfs_dirty_data_max` in M3.8a, about 58 % of *F*: so on a volume at its floor, while the uploads commit, the pass reaches its 90 % while ZFS behaves as measured; where it cannot, the write path decides (point 4, and point 8 with the uplink gone).
4. *The check before a write that allocates* (a `cache` write with a block not present; a `complete` write where `File::data_from` does not say data), in this order. A write that allocates nothing goes on, as N3 says.
   1. Used plus the write's new chunks within the bound, and the file system's free space (`fstatfs`, on the timer) at or above the reserve: it goes on.
   2. Over the bound, and the since-cut regions (the write's own region counted if it is not named yet) × the region's bytes above the share: **the fallback**. It goes on past the bound, nothing since-cut is evicted, and the status says so (Q1). With the uplink gone this is how writes go on (point 8).
   3. Over the bound, and the since-cut regions within the share: **the bound's hold** (§5.1's third regime), in the lane of N1. While eviction is not allowed (before the uploader's first check after a start, or the head moved, M3.1c) it is design §5.1's hold "while eviction is disallowed, until it is allowed or an upload frees blocks", and it lasts until eviction is allowed or a release makes room: the only long hold of the bound. It lasts so only while the uploader's check of a held cut **is to come**: a cut is held (one whose flush is under way counts: a flush does not wait for a held write), and the upload driver has told the store that it can run a check (`Local::check_pending`, `InPlace::uploader_check_pending`). The driver says so at its first step, and says not once it rests for good: after `Descent::None` (`Stage::NoDescent`, head moved, M3.1c), whose check was the last though the checked cut stays held; at a stop (`Stage::Stopped`, after `Step::BaseNotSynced` or `Step::Kept`); and when the uploader's lease is lost for good (`Driver::no_check_to_come`, from `Uploader::turn`). From a start the store takes none to come until the driver says one is, and a volume with no uploader never hears one. While eviction is not allowed and **no check is to come** (no cut is held, as at a start that holds none or after the uploader turns eviction off and then lets go a `cache` cut whose commit does not descend from the base, `crates/skyzfs-upload/src/driver.rs`, `uploaded`; or the driver said none is to come), nothing can free space and nothing will allow eviction: such a write goes on past the bound as the fallback's (`cache_past_bound`, `cache_overshoot`, the line), and into the reserve as the fallback's (Q2): it may belong to the syncing group, whose flush, and so the next cut and its check, wait for it, and the reserve is there to let that group finish. ENOSPC's hold still stops it. A release tries the held writes again, and so does the driver's word that no check is to come, so either lets a write the bound held go so (point 6: neither waits on ZFS). The lead's rulings on #257's reviews, 2026-12-12. While eviction is allowed it is brief, design §5.1's "held only briefly, until a pass evicts": the held write wakes a pass and goes on at the punch that makes room (point 3).
   4. Under the reserve: **the free-space hold**, except a write of the fallback (check 4.2), and a write past the bound for no check to come (check 4.3), which go on into the reserve (Q2).
   5. A direct write that returns ENOSPC (`mutated`): **the ENOSPC hold**, retried on the timer and at each punch or release (N3).
5. *The reserve* is *F* for both policies (the ruling: the floor goes into the reserve; its floor applies to `complete` too). N3 gave no other figure (Q2).
6. *A release never waits on ZFS.* Held writes go on only at a punch, a `release_cut` after the uploader's commit, an `allow_cache_eviction(true)`, the driver's word that no check is to come (`uploader_check_pending(false)`), or the timer; none needs a further request from ZFS, so a half-written group cannot hold its own release.
7. *During a hold* (status `cache_writes_held` above 0) the agent issues none of `scrub`, `clear`, `online`, `offline`, `attach`, `detach`, `remove`, `add`, `reopen`, `split`: it waits for the hold's end and says why, and a user's request through it is refused with that reason. It serves no volume on a module whose `zfs_deadman_failmode` is anything but `wait`, nor with `kernel.hung_task_panic` set (N3, item 3, widened by the ruling). zed's `vdev_fault` is not the agent's to stop (Q7).
8. *With the uplink gone* (the lead's ruling on the review of #240, 2026-12-10). Design §5.1 holds a write over the bound for long only "while eviction is disallowed, until it is allowed or an upload frees blocks" (check 4.3). With the uplink gone and eviction allowed, the passes keep the bound by evicting what a committed cut holds; the regions of cuts taken and held for upload are since-cut regions and are never evicted. As those cuts accumulate the since-cut regions pass the share, and writes go past the bound by the fallback (check 4.2), which the status says: design §5.1's "The regions written since the last committed cut, those of cuts still held included, are never evicted, so writes go past the bound and the status says so". What stops them is N3's free-space hold (`fstatfs` under the reserve, then ENOSPC: checks 4.4 and 4.5, `cache_hold` 2 and 3), design §5.1's "when the file system itself has no room (the free-space check)", not a hold of the bound.
9. *Fills and mismatches.* A fill (a fetched block written to the image) is not checked: one over the bound is passed through and counted, and the passes evict after it. After a mismatch (M3.1c's delta rule) every region is named, so allocating writes go past the bound by the fallback until the delta commits and its release clears the names.

**2. The status.** The file's next version (24; 23 at the tip), fields after 23's, nothing moved; 23 still read. The store's figures come from `InPlace::cache_figures` (`CacheFigures`, extended), reach the file through `serve.rs`'s `store_shown` (a new `cache` part beside `intent`), and `skyzfsd status` prints each as a line. The agent reads the file for its reports at 60 s and 240 s (N3) and for point 7 of item 1.

| Field | What | Read from |
|---|---|---|
| `cache_bound` | the bound; 0 unbounded | the volume file, version 3 (item 3) |
| `cache_dirty_data_max` | `zfs_dirty_data_max` now; 0 not readable | `/sys/module/zfs/parameters/zfs_dirty_data_max`, read by `serve` at the start and on the free-space timer and handed to the store |
| `cache_floor` | *F* from that value, or from the value the volume file recorded at create when none is readable | computed by the store |
| `cache_under_floor` | 1 where the bound is below the least bound of item 3 with the floor now | computed by the store at each read |
| `cache_used_image`, `cache_used_copies`, `cache_used_state` | used, by kind | the store's count |
| `cache_evictable` | bytes of candidates now | the hand's last turn |
| `cache_overshoot`, `cache_overshoot_max` | used less the bound where above 0; the most since the start | the store's count |
| `cache_past_bound` | times the fallback was entered since the start | the write check |
| `cache_hold` | 0 none, 1 the bound's (long only while eviction is not allowed; brief, until a punch, while it is), 2 free space, 3 ENOSPC (the oldest held write's); with the uplink gone and eviction allowed, 0 or 2 and 3, not a long 1 (item 1, point 8) | the held lane |
| `cache_writes_held`, `cache_writes_held_max`, `cache_held_oldest_ms` | writes held now, the most at once, the oldest's age | the held lane |
| `cache_fs_free`, `cache_reserve` | free bytes at the last `fstatfs`; the reserve | the timer |
| `cache_evicted`, `cache_passes` | chunks evicted since the start, a running total; passes run since the start, each counted once (version 25, step 4c, at offsets 1664 and 1672; 0 in a file of version 24) | eviction (`EvictFigures`) |

The since-cut regions are `intent_named` (offset 376) × `intent_region_bytes`, already in the file; `status` also prints their bytes as `cache_since_cut` on a `cache` volume. The figures already in `CacheFigures` (present blocks, slots used, fetches, fills, reads waiting) are written too. One line goes to standard error at the first held write of a hold, at entering the fallback, and at a start under the floor.

**3. The check at `create` and `clone`.** `--bound BYTES` on `clone`, and on `create` with `--cache-of-head` (the only `cache` create today; Q8). The volume file gets version 3 (`SKYZVOL3`): version 2 plus the bound and the `zfs_dirty_data_max` read at create; version 2 reads as unbounded. The least bound is the labels (1 MiB: the first and last chunk), the copies' bound (`state::default_bound` of the size), the state (`present::Shape::file_len`, `intent::Shape::file_len`, the small files) and *F*: N3's minimum plus the floor. Checked before anything is made (no directory, no pin, no object written), with exit 2 (`Exit::Usage`, "nothing was done"). The words:

```text
skyzfsd clone: --bound <B> is under the least this node allows, <M> bytes:
the floor <F> (3 x zfs_dirty_data_max <D>, in 4 MiB regions), the copies' bound <C>,
the state <S> and the labels 1048576. Give --bound <M> or more, or lower
zfs_dirty_data_max on this node. Nothing was made.
```

Where the parameter cannot be read (the module not loaded) the command refuses with exit 1, naming the file it read (Q6).

**4. A start after `zfs_dirty_data_max` changed.** Nothing derived is stored but the value at create. At the start `serve` reads the parameter, the store computes *F* and the least bound again, and where the bound is now below it the volume starts all the same (the ruling: it ran before), with `cache_under_floor` 1 and the standard-error line naming the bound, the floor and both values. Behaviour does not change: the fallback (point 1, check 4.2) does not use *F*, so a bound under the floor runs past itself only when the since-cut regions need it, and says so. The same when the agent changes the parameter while the volume runs: the timer reads it. Unreadable at a start (ZFS may load after the device is served): the floor and the reserve come from the value recorded at create, and the status shows 0 for the value now (Q6).

**5. Tags or depth: the depth** (decided by the lead 2026-12-10, Q4). Held writes keep their tags, and the queue is deep enough that they cannot take every tag: holding writes outside the tags would mean acknowledging them from memory, which breaks R9, or spilling them past the bound. The depth is sized from `zfs_vdev_max_active` (the most I/Os ZFS keeps in flight to one leaf vdev, 1000 by default), not from a measurement: a bounded `cache` volume serves, unless `--depth` is given, at the next power of two at or above it, at least 64 (the depth every other volume gets) and at most 256, so 256 at the default (the lead's ruling on the review of #259, which revised the 1024 at the default and 4096 at most first ruled); `serve` reads `/sys/module/zfs/parameters/zfs_vdev_max_active` as it reads `zfs_dirty_data_max`, and takes 1000 (so 256) where it cannot. A `--depth` given (1 to 4096) overrides both the floor and the cap. **The depth's memory:** each tag has two request buffers of `MAX_IO` (1 MiB), libublk's (`alloc_queue_io_bufs`) and the queue's own (`Buffers::new`), locked with the rest of `serve` (`mlockall`): about 2 MiB locked per tag, so 128 MiB a volume at 64, 512 MiB at 256, 2 GiB at 1024 and 8 GiB at 4096; hence the cap at 256. The read-ahead's cap (below) bounds the read-ahead, not the tags. The check is **`chtags`**, a new course of the cache rig (item 7). It holds writes by the bound on the real daemon (not dm-delay) under tpcb with the M3.8a writer and reader, and records the most writes held at once (`cache_writes_held_max`) against the depth, and the local reads during the hold (count, p99, the longest gap; the M3.8a watcher's 2 s). Pass: at the depth sized here the reads go on with no gap of 2 s. Control: the same run forced to a small depth (`--depth 16`, well under the 346 writes M3.8a saw outstanding), so that the held writes take every tag: the reads' stall must be caught.

*The read-ahead's cap* (the lead's ruling on the review of #240, 2026-12-10). The read-ahead's memory (W the read-ahead window: `OpenOptions::read_ahead`, `serve --read-ahead-kib`, 64 KiB to 1 MiB, 256 KiB unless given; M3.1b) today follows from the depth and nothing enforces it; at the depth sized above that would be far too much for a daemon. It gets a cap of its own, **enforced, 256 MiB a volume unless given**, set by a new `serve --read-ahead-cap-mib N` beside `--read-ahead-kib` (to be added in step 7 of item 6, which fixes its range; the help's two passages that bound the read-ahead's memory by the depth, under `--depth` and in the `cache` volume's paragraph, are rewritten then to name the cap). It is a volume's, not a queue's: the count is kept by the volume's store (its `Cache`, one per `InPlace`), whatever the number of queues (`serve` takes one today, `MAX_QUEUES`). It limits read-ahead only.

- *What it counts*: the read-ahead under way, in a new count on `Cache` (`ahead_bytes`, to be added, kept per fetch beside its count in `Cache::fetching`): the blocks a fetch was begun for (`begin_fetches`, `Fetch::begin`) because `ask_fetches` widened a read to its window, outside that read's own blocks, from the begin until `take_fetches` takes that fetch's end off `Cache::fetching` (filled or failed).
- *Where it is checked*: in `ask_fetches` alone, where a read is widened (`widen_last`: the read that has just come, from `wait_for_fetch`). Where the window's blocks outside the read's own would take `ahead_bytes` past the cap, the read is not widened: it asks for its own absent blocks only, as a read asked again from `run_reads` does, and the read-ahead is **dropped, not deferred** (a read is widened once, when it comes, so nothing asks for it later). The drops are counted in `CacheFigures` (`ahead_dropped`, to be added, for the tests).
- *What it never touches*: a read's own blocks are begun whatever the count and are not counted, so a read of a requested block is never delayed by the cap; their memory is bounded by the tags, each waiting read holding one in `Cache::reads`, as today.

*Why reaching the cap cannot block the write path or a held write's release:*

1. *It is checked only where read-ahead is issued, and it drops instead of waiting.* The check is arithmetic on `Cache` in `ask_fetches`, on the store's thread: past the cap the widening is left out and `ask_fetches` returns. It does not sleep, park a request or wait for a fetch (the shape of `Mutants::CACHE_WAITS_FOR_FETCH`, which the step 7 mutant copies). A write's path (`InPlace::execute` for `Op::Write`, the check of item 1, point 4, the held lane) never calls `ask_fetches`.
2. *It never takes a tag.* The cap is not a request and holds none. A read whose widening is dropped waits in `Cache::reads` exactly as with no cap, for its own blocks only, so the reads hold no more tags than today and the depth of this item is not spent by the cap; a dropped read-ahead holds nothing at all.
3. *It holds nothing a write or a release needs.* No lock (the store's thread owns `Cache`; the cap adds no mutex), no slot, no intent region, no place in the held lane, and no block a write is writing (`begin_fetches` leaves out `writing_blocks` today, and `fill` skips them). Writes do not wait for fetches (N1: a write that overlaps a waiting read does not wait for it), so whether a read-ahead was begun or dropped changes nothing for a write. A drop only means fewer fills, so it cannot add to used (item 1, point 9).
4. *It is given back by fetches ending, and by nothing a held write waits for.* `ahead_bytes` falls only in `take_fetches`, when a fetch ends on the fetcher's own threads (`skyzfs-fetch`) and the store's wake takes it. A held write goes on only at a punch, a `release_cut`, an `allow_cache_eviction(true)`, an `uploader_check_pending(false)` or the timer (item 1, point 6), and none of those reads or waits for the cap; neither wait has a step in the other, so they cannot wait on each other.
5. *With the uplink gone* a fetch under way does not end (it tries again on its own: `crates/skyzfs-local/src/fetch.rs`), so the cap stays full and every later miss fetches its own blocks alone. That is its only effect: held writes go on by item 1, point 8, as without it.

**6. The build, in order** (each step a pull request with its test; nothing evicts before step 4).

1. *The volume file v3, `--bound`, the floor, the refusal.* Tests: the floor's rounding and each term of the least bound; the refusal's words and exit 2 with nothing made (no directory, no pin, nothing in the fake bucket); a cross-version decode test (v2 as unbounded, v3 round trip).
2. *The count and the status v24*, no eviction, no hold. Tests: the store's count after writes, fills, copies and a release equals the count worked out afresh from the maps and the files (each chunk with a slot its present bytes and at least 256 KiB, so not the image's size on disk; `copies.img`'s size; the state files' sizes); status round trip and v23 still read (`status/tests.rs`'s pattern). As built (#243): the small files (`volume`, `volume.start`, `lock` and the like) are counted at the least bound's fixed allowance of 64 KiB (`bound::SMALL_FILES`), not at their sizes, accepted by the lead against "the state files' sizes"; the count of the copies is the file's length as each start finds it (a restart while copies are held is tested); a start that holds no cuts (`serve --serve-without-upload`) counts the `copies.img` and `intent.map` it finds on the disk though it does not use them; and `cache_overshoot_max` is kept from this step, as the most overshoot since the start, raised at the start, at each mark and at each write of copies, and left at its peak when the overshoot falls (the lead, 2026-12-11: a 0 would read as a measurement).
3. *The free-space and ENOSPC holds*, both policies (no eviction needed), and the agent's refusal to serve on a module whose `zfs_deadman_failmode` is not `wait` (`panic` included) or with `kernel.hung_task_panic` set: this is the first step that holds a write, so the refusal comes with it and not with the agent's other work in step 6. Tests: the simulated disk gains an ENOSPC fault and a free-space figure; a write held and then retried, nothing failed, R9 against the model; a write held for free space starts no pass; the agent's fakes of `Zfs` for each refusal; mutant: ENOSPC fails the volume as today. As built (coding, 2026-12-11): the held lane is `inplace/space.rs`, on both policies. The reserve of a `complete` volume is *F* from `zfs_dirty_data_max` now, 0 while it cannot be read (Q6: ENOSPC alone); `serve` tells the store the parameter at every start, whatever the policy. Check 4.3 is not built: with nothing to evict it would hold a write no release lets go, so a write it would hold goes on past the bound as in step 2, unless it is under the reserve, where the free-space hold takes it; check 4.2 is built only as far as 4.4 needs it (a write of the fallback goes into the reserve; no `cache_past_bound`, no line). A write held keeps its tag, is answered only once written, and orders the requests that overlap it as a write on the threads does; a flush passes it. The timer is `InPlace::space_timer` (`fstatfs`, then the lane run again), called by the queue's thread once a second as it turns, and the main thread wakes the queue's thread once a second while writes are held; a release runs the lane too. A failed volume fails its held writes; a stop or a drop leaves them, and what waits behind them, unanswered, as a kill does. The agent's refusal is part of the premise, beside `zfs_nocacheflush`: it reads `zfs_deadman_failmode` and `/proc/sys/kernel/hung_task_panic` (absent: not set). The status's hold fields, `cache_fs_free`, `cache_reserve`, `cache_dirty_data_max` and `cache_floor` are written for a `complete` volume too.
4. *Eviction*: CLOCK, the candidate test, N1's order, the passes. Tests on the simulated disk: a death after every store and page write of the eviction, then a power cut after each (N1's list), R9 and R10 against a base that is not zeros. Mutants: the punch before the map's sync; a named region evicted; eviction while not allowed; a label's chunk evicted; a chunk with a request in flight evicted; the pass stops after a turn with nothing evicted (every candidate's bit set: the first turn only clears them, and the pass ends above 90 % with candidates left). As built (coding, 2026-12-11; `inplace/evict.rs`, tests in `inplace/tests/evict.rs`): the reference bits and the hand are in memory, the hand in slot order (a chunk's slot is its own place where free, so mostly chunk order) and kept from pass to pass; a read served from the image, a write and a fill set the bit, the channel's reads for an upload do not. The candidate test is the note's, plus two rules of coding's: **no fetch under way covers a block of the chunk** (the fetch reads the base it was begun on and its fill writes that into the blocks absent at its end: a chunk evicted meanwhile would have a block written since, and committed in a newer base, filled with the old content, R9; coding chose this over dropping the fills of evicted blocks as the smaller rule), and **while a sync of the image is under way, no mark of the chunk is tentative** (that sync took the tentative bits as they were when it began and would make firm, at its end, a bit set again after an eviction it did not cover). With no such sync under way a tentative chunk is a candidate: ZFS sends no flush while its write is held by the bound, so waiting for the next flush would hold that write for good once every evictable chunk had been filled since the last flush. B3 is the map's synced base equal to its base; a pass walks only while the map's file is idle (`InPlace::map_file_idle`), and a change of the base keeps the file busy from its header's write to the end of its sync, so the two cannot differ: the check is kept as a guard, the planted defect "B3's check removed" fails no test, and none is built. N1's order per step of a pass (a step visits at most 4096 slots, `EVICT_VISITS`, so a turn with no candidate in a large table is walked over several steps; the turn's count and whether it found a candidate carry over, so a pass still stops only after a whole turn with none; a chunk batched in a step is not batched nor counted again when the hand comes back to it in that step): up to 64 chunks cleared together, the pages written, **one sync of `present.map` on the queue's thread, blocking** (coding's choice: no request can come between clear and punch; the pass waits while a flush's or a base change's sync is under way), then the punches; a failed write or sync fails the volume, a punch the file system does not offer is ignored. A pass starts at 95 % of the share or when woken (a release, `allow_cache_eviction(true)`, a write held by the bound, the timer while one is held) and, once the image has been under 95 %, again on reaching it; it stops after a turn with no candidate, or at 90 % once it has also freed what used is over the bound with the held writes' blocks (coding's reading of "held only briefly"); `InPlace::evicting` makes `serve` turn the queue's thread again while a pass is on. **Built here, though the list puts it in step 5, as the brief for this step asked:** check 4.3, the bound's hold (`cache_hold` 1, its line), and check 4.2 in full (`cache_past_bound` counted at each entry into the fallback, a line once per entry); a volume serving without cuts (no intent map) goes past the bound as the fallback's, having nothing it may evict. The fetch now reads the base the map advances to (`Fetch::set_base` at each advance; before this nothing absent had ever been present, so the old base served). Tests: a halt after each of the eviction's four operations (page write, sync, two punches) and after none, each followed by a power cut (all lost, none lost, the image kept and the map lost, seeded), at once or after a death and a start in the same boot, every block of the written chunks read against a base that is not zeros (the eviction makes no store to the cut state's region); the candidates (not allowed, labels, a named region, a read waiting for a fetch, a held cut with the uplink gone); the bits; the passes (two chunks evicted after a turn that only clears, down to 90 % and no further, the hand's place over three passes, `cache_evictable`); the bound's hold allowed and not; the fallback with the uplink gone (`cache_past_bound` 1, overshoot, fills passed through, ENOSPC's hold the stop); a free-space hold starts no pass. Planted defects (`EvictMutants`), each failing its test: the six of the list, and the hand not kept, each reference bit left unset, eviction below 90 %, a held write that wakes no pass, a held cut's regions evicted, a free-space hold that wakes a pass. From #248's review (blockers 1 to 3, coding, 2026-12-11): the candidates also take a read held in flight by the test hook (with no fetch under way); a fetch under way when its chunk would be evicted (the channel's read of an absent block held, the block written, cut 2 committed and released, a pass, then the fetch ends with the old base: the block reads as written); tentative chunks, every evictable one filled since the last flush, where a write held by the bound goes on with no sync under way, and no tentative chunk is evicted while a flush's sync of the image is; a pass that needs three chunks evicts three and ends at or below 90 % when its turn comes back to the chunks it batched; a step visits a bounded number of slots and the pass stops after the whole turn. Their planted defects, each failing its test: a chunk under a fetch evicted, a tentative chunk always refused (as first built), a tentative chunk evicted during a sync of the image, a chunk counted twice in a step, a step with no bound on its visits. What the benchmark is to measure (not built): the queue's thread is held, for each step that evicts, by the map's page writes, one sync of `present.map` and up to 64 punches; the figures are a step's length with a full batch on the target's file system, and the requests' p99 latency with passes running against the same load without, which say whether 64 is the batch. Not here: step 5's half-written group, and writes after a mismatch. Not tried on a kernel: a fill past the bound with the real daemon, the uplink gone, a restart in the middle of an eviction (the rig needs a kill point inside it).
   - **4b. The kill points** (as built, coding, 2026-12-11): a test-hooks build of `skyzfsd serve` takes `--kill-at-evict mark:N|page:N|sync:N|punch:N`, the pattern of `--kill-at-upload` (a default build refuses it, exit 2; a serve of a volume that is not a `cache` volume refuses it as never reached). The store calls the hook on the queue's thread (`inplace/evict.rs`, "The kill points"): `mark` once an eviction has cleared its chunks' marks in memory, before the map's pages are written; `page` once that write has come back, before the map's sync; `sync` once the sync has come back, before the first punch; `punch` once a chunk's punch has come back. `mark`, `page` and `sync` count evictions (the steps of a pass that evict a batch), `punch` counts chunks over every eviction, each from 1 over the serve; the Nth time fires once: one line on stderr (`skyzfsd: test hook --kill-at-evict: killed page:2: eviction 2 wrote the map's pages, before the map's sync`), then SIGKILL. Tests (`inplace/tests/evict.rs`, one a point): over two evictions (two chunks, then one), the hook fires once, at the operation named (the map's writes and syncs and the bytes punched, counted on the simulated disk), and an N past the last eviction never fires; the kill halts the disk, then a start in the same boot and, after a power cut of each kind, a start in a later boot read every block against the model, on a base that is not zeros. Planted and caught: each point one operation early or late, N off by one either way, punch wired to page, N 0 or the flag accepted in a default build. The rig's use: testing's rig runs serve with `--kill-at-evict` to cut a restart in the middle of an eviction ("Kill points" in the rig plan below), then serves again and reads every block against the record.
   - **4c. The plants** (as built, coding, 2026-12-11): a test-hooks build of `skyzfsd serve` takes `--plant NAME`, one rule of the holds or of eviction broken on purpose from the start of serving, so that testing's rigs can show that their checks catch it (the pattern of `--kill-at-evict`: a default build refuses it, exit 2; an unknown name is refused naming the five; the store's switch, `InPlace::plant` in `inplace/plant.rs`, exists only in a test-hooks build and sets the store's planted-defect bits, which are 0 otherwise; the daemon says `skyzfsd: test hook --plant NAME: planted` on stderr). `hold-error`: a write that a hold would take (the bound's, free space's, ENOSPC's) fails instead, with the volume, as an ENOSPC did before step 3; a rig's hold checks (`cache_hold` seen, nothing failed) catch it. `no-fallback`: no write goes past the bound; a write of the fallback (check 4.2, and a volume that holds no cuts) is held by the bound instead and `cache_past_bound` stays 0; the uplink-gone rig's write past the bound is held for good. `no-evict`: no pass starts; the image stays over 95 % of its share, a write held by the bound is never let go by eviction, `cache_evictable` stays 0. `no-wake`: a held write is run again only by the free-space timer (once a second while one is held), never by a pass's punch, a release, eviction allowed or (from step 5) the driver's word that no check is to come; a held write still wakes a pass. What catches it is a check that a release or a punch lets a held write go at once (within less than the timer's second), since the timer still lets it go. `punch-first`: an eviction punches its chunks before the map's pages are written and synced (the kill points then come as `mark`, the punches, `page`, `sync`), so that `--kill-at-evict punch:N` with it (a plain `kill -9`, no power cut) leaves the chunk present in the map and punched in the image: the restart reads a block as zeros where the record has data. The last three plant nothing on a `complete` volume and `serve` refuses them there. Tests (`inplace/tests/evict.rs` and `space.rs`, `the_plant_*`; one a plant, each with the plant off and on): the kill at the first punch reads back off and loses a block on (and N1's test notices it); two chunks evicted off, no pass on; the write of the fallback goes past the bound off and is held by the bound on; the held write goes on at the punch off, and on only at the timer, an `allow_cache_eviction(true)` not running it; on a `complete` volume a release runs the held write off and only the timer on; a write held for free space, for ENOSPC and by the bound is held off and fails with the volume on; `skyzfsd`'s parse, its refusal in a default build, `run`'s own `plant` on both policies. Then, with the lead's rulings on the step's report (coding, 2026-12-11): **status version 25** (`SKYZST25`, 1680 bytes) adds eviction's running totals at the end of the cache part, `cache_evicted` (chunks evicted since the start, each eviction's batch added; offset 1664) and `cache_passes` (passes run since the start, each counted once as it starts, however many steps it takes; offset 1672), which `status` prints after `cache_reads_waiting`; nothing moved (the part still starts at 1472, every key of version 24 keeps its offset and name); a file of version 24 (`SKYZST24`, 1664 bytes) is still read, with both as 0, and version 23 still reads without the part. The store gives both to the status through `CacheFigures` (`evicted`, `passes`, from `EvictFigures`). And **`serve --kill-at-evict` on a `cache` volume with no bound is refused** (`fetch_of`, before the store is opened): "… is a cache volume with no bound: no eviction will ever run, so --kill-at-evict would never be reached"; with a bound the volume file records it is taken, and a `complete` volume's refusal is as before. **So are `--plant no-evict`, `punch-first` and `no-fallback`** there (the same place and exit): "… is a cache volume with no bound: no eviction will ever run and no write is held by a bound, so --plant NAME would change nothing"; no pass runs and nothing is past or held by a bound, so the plant changes nothing and a rig would read its check's pass as a catch. `hold-error` and `no-wake` are taken there: the free-space and ENOSPC holds they change, and a release's run of the held writes (`release_cut` → `run_held`), do not need a bound. Tests (`serve.rs`): `the_plant_{no_evict,punch_first,no_fallback}_is_refused_on_a_volume_with_no_bound` (refused with none, taken with a bound) and `the_plant_{hold_error,no_wake}_is_taken_on_a_volume_with_no_bound`. Tests: `status/tests.rs`'s `a_file_of_the_twenty_fourth_version_is_read_with_no_evictions_or_passes` (v24 reads with both 0, v25 round trip, both lines printed), v23 still read, the layout and the version printed; `inplace/tests/evict.rs`'s `the_status_counts_the_chunks_evicted_and_the_passes_since_the_start` (three slots a step, two passes evict four chunks then one over several steps and batches: the totals grow by five and two); `serve.rs`'s `the_kill_point_inside_an_eviction_is_refused_on_a_volume_with_no_bound` and the figures' mapping. Planted and caught: a batch not added to `evicted` and a pass counted at each step (`EvictMutants`), a key written at another offset, the version written as 24, the refusal removed.
5. *The bound's hold and the fallback.* Tests: past the bound with eviction not allowed and a cut held, a write is held (`cache_hold` 1) and an `allow_cache_eviction(true)` lets it go; with no check to come (no cut held, or the driver's word) it goes past the bound and into the reserve, ENOSPC's hold still stopping it, and a `release_cut` that leaves no cut held, or the driver's word, lets a held one go so (check 4.3, the lead's rulings on #257's reviews); with eviction allowed and every candidate's bit set, a held write wakes a pass whose second turn evicts and lets it go; with the uplink gone (no commit) the passes evict only what committed cuts hold, the regions of cuts held for upload stay, and once the since-cut regions exceed the share writes go past the bound, the status says so, and the free-space hold is what stops them; a half-written group whose regions exceed the share completes with no release (the fallback), overshoot shown; a fill over the bound is passed through; after a mismatch writes go past the bound until the delta commits. Mutants: the fallback holds (the test hangs past its limit); the fallback evicts a since-cut region; a region of a cut held for upload evicted; a held write that does not wake the pass (the test hangs past its limit).
   - **5. As built** (coding, 2026-12-12; tests in `inplace/tests/evict.rs`). **Already built before this step:** check 4.3 (the bound's hold, `cache_hold` 1, its line) and check 4.2 in full (`cache_past_bound`, the line once per entry) in step 4, as its entry says; the fallback into the reserve (Q2) in step 3 (`Mutants::FALLBACK_HELD`); fills not checked since step 4. Of the list, these were already tested in step 4: a write held with eviction not allowed (`cache_hold` 1) and let go by `allow_cache_eviction(true)`, and, with eviction allowed and every candidate's bit set, a held write that wakes a pass whose second turn evicts (`a_write_held_by_the_bound_wakes_a_pass_and_goes_on_at_its_punch`; the held write that wakes no pass, `the_bound_test_notices_a_held_write_that_wakes_no_pass`); the uplink gone, where the passes evict only what committed cuts hold, the regions of cut 2, held for upload, stay, writes go past the bound with the line, `cache_past_bound` 1 and the overshoot, and a fill over the bound is passed through and counted (`with_the_uplink_gone_writes_go_past_the_bound_and_nothing_since_the_cut_is_evicted`; a held cut's regions evicted, `the_uplink_test_notices_a_held_cut_evicted`). There the stop is ENOSPC's hold (`cache_hold` 3): a write of the fallback goes into the reserve (Q2), so `fstatfs` under the reserve does not hold it. **Added here.** *A release lets a held write go* (`a_release_lets_a_write_held_by_the_bound_go`), a pin (it passed when written): eviction allowed and no chunk a candidate (chunks 1 to 5 filled whole by reads, each with a region named, chunk 6 with one named, the labels never), a write into a named region over the bound with the since-cut regions at the share is held (`cache_hold` 1, through the timer's turns), and the commit and release of the cut let it go with no timer turn after. With eviction **not** allowed a release frees no room in the store: no chunk is a candidate while eviction is not allowed, and a release frees nothing of the count (`copies.img` keeps its length). It does happen in the daemon: the uploader turns eviction off and then lets go a `cache` cut whose commit does not descend from the base (`driver.rs`, `uploaded`), and with no cut left no check would come to let the write go (#257's review, B1). By the lead's ruling, check 4.3 now sends a write the bound would hold, while eviction is not allowed and no check is to come, past the bound as the fallback's (`BoundCheck::NoCheck`: `cache_past_bound`, the overshoot, its own line) and into the reserve as it; where a check is to come the write stays held for it. The re-review (B1) found a held cut no warrant of a check: after `Descent::None` the driver rests in `Stage::NoDescent` with the checked cut held, and in `Stage::Stopped` after `Step::BaseNotSynced`, so such a write was held until a restart. By the lead's ruling the driver now tells the store whether a check is to come (`Local::check_pending`, through `Store`, the queue's desk, `Call::CheckPending`, and the test-hooks wrappers in `bins/skyzfsd/src/kill.rs`; told only where it changes): true at its first step that can run one, false at the step that brings it to rest for good and when the uploader's lease is lost, and the store takes none to come until it is told (`Cache::check_pending`, memory only). The re-review (B2) found the free-space hold of such a write able to last until room appeared outside the volume: its group cannot flush, so no cut, no check, no eviction. By the lead's ruling it goes into the reserve, as the fallback's. Tests, each failing before but the pins: *no cut held* (`with_eviction_not_allowed_and_no_cut_held_a_write_goes_past_the_bound`: answered with no timer turn, past the bound once, said, overshoot shown, none held; then under the reserve the next write goes on into it, and on a full file system a write is held by ENOSPC's hold, `cache_hold` 3; planted, the write held all the same, `UNCUT_HELD`, and held for free space under the reserve, `NO_CHECK_OUT_OF_RESERVE`); *a cut held and a check to come* (`a_write_held_by_the_bound_wakes_a_pass_and_goes_on_at_its_punch` now takes cut 2 and the driver's word first: held through the timer's turns, then `allow_cache_eviction(true)` lets it go; planted, it goes past the bound with a check to come, `CUT_HELD_PAST_BOUND`); *a cut held and no check to come* (`with_a_cut_held_and_no_check_to_come_a_write_goes_past_the_bound`, cut 2 held throughout and eviction never allowed: from the start, before the driver's word, a write goes past the bound; told a check is to come, the next is held by the bound through the timer's turns; told none is, as at `NoDescent`, it goes on past the bound with no timer turn; planted, the driver's word not heeded, `UNPENDING_HELD`, a check to come not heeded, `CUT_HELD_PAST_BOUND`, and the word that runs no held write, `UNPENDING_NO_RERUN`); *the driver's word* (`skyzfs-upload`'s `tests/cache.rs`: none at a store's start, a check to come once the driver has stepped, none after `NoDescent` and after `BaseNotSynced`; `tests/uploader.rs`'s `the_lease_lost_on_a_cache_volume_tells_the_store_no_check_is_to_come`; each failing with the driver's or the uploader's word taken out by hand); *a release that leaves no cut* (`a_release_that_leaves_no_cut_lets_a_write_held_by_the_bound_go`: held while cut 2 is, then `allow_cache_eviction(false)` and cut 2 let go with the base unchanged, as the uploader does, and the write goes on past the bound with no timer turn; planted, a release with eviction not allowed that runs no held write, `RELEASE_UNALLOWED_NO_RERUN`). The `hold-error` plant's test of the bound's hold now takes a cut and the driver's word first. Step 4's edge of the fallback (`tests/cache.rs`, `the_fallback_begins_just_over_a_share_above_0`) held its write at the share by the old rule (no cut held, held for free space under the reserve); it now allows eviction, and the write at the share or under it is held by the bound. The release lets the write go by two ways, each enough alone (it wakes the pass, whose punch runs the held writes; it runs them itself, and the write, held again, wakes the pass), so the planted defect is a release that does neither (`EvictMutants::RELEASE_NO_WAKE` with `Mutants::RELEASE_NOT_RETRYING`), and the test also shows each alone is no defect. *A half-written group* (`a_half_written_group_over_the_share_completes_past_the_bound`), a pin: from cut 1 released, writes naming three regions of each of chunks 1 to 6, over a share of two chunks, no cut, no release, no timer turn, with eviction allowed and not: every write answered, none held, the fallback entered once and said, the overshoot and its most shown, and a pass after evicts nothing written since the cut. Planted: the fallback holds (`FALLBACK_HOLDS`: the write is not answered within the tests' limit of a second), and the fallback evicts a since-cut region (`FALLBACK_EVICTS`: a chunk with a named region is a candidate while writes go by the fallback). *After a mismatch* (point 9), **not built before**: `InPlace::abandon_all_cuts` left the intent map as it was, so a write past the bound with the regions named within the share was held by the bound and the passes evicted the chunks not named (the test failed so: `writes_held_max` 1, two chunks evicted). Now, on a `cache` volume, the mismatch names every region (`name_every_region_at_mismatch`, in memory; the pages are written and synced before a write relies on them, as for any bit set): a write past the bound goes by the fallback, nothing is evicted, and the delta's commit and release clear the names, after which a pass evicts (`after_a_mismatch_writes_go_past_the_bound_until_the_delta_commits`; planted, the mismatch names nothing, `MISMATCH_UNNAMED`). A write after the delta's instant and before its release keeps its region named: with the share then at one chunk, a pass evicts every chunk written but that one (#257's review, non-blocking 1; a pin on `changed_after`, passing when written). This holds on an unbounded `cache` volume too, where it changes only `intent_named` (every region, from the mismatch to the delta's release) and what a start in another boot counts as changed, which the delta holds in any case. From #254's review: a wake where no pass can run (the `no-evict` plant, or a volume with no bound, after a release or an `allow_cache_eviction(true)`) was never consumed, so `InPlace::evicting` stayed true and `serve` turned the queue's thread again for good, a busy spin; `run_pass` now clears the wake on those returns too (`a_wake_with_no_pass_to_run_is_consumed`, failing before for each). Not tried on a kernel.
6. *The agent*: the periodic scrub off, the commands barred during a hold, the 60 s and 240 s reports; N3's scrub pass-through (a control request). The failmode and hung-task refusals are step 3's. Tests: the agent's fakes of `Zfs` for each barred command; the agent's own scrub waits during a hold and a user's is refused. As built (coding, 2026-12-12; `skyzfs-agent`'s `hold.rs` and `engine/admin.rs`): the agent reads the daemon's `status` file beside its control socket (v24 and v25 read; an older version is no status, so no hold; any other content, or an error of reading it, is taken as a hold, since a held write cannot be ruled out); the status format and the store are untouched. **The bar**: the ten commands of M3.8a (`zfs.rs`'s `Barred`, run through `Zfs::barred`). A person's goes through `skyzfs-agent zpool --volume VOL --run RUN --pool POOL -- COMMAND ARG...` (the arguments must name POOL), refused while `cache_writes_held` is above 0 with the reason (`` `zpool clear` on tank is barred: the volume's daemon holds N writes (hold W, the oldest for S s) ``…) and exit 13, nothing run; the agent's own command, its scrub, waits, looking again each second, and says why once. The agent's reopen of a lost volume is not barred (its daemon is gone). Restore's `zpool add POOL log DEV` is barred the same way by the clone's daemon's status (`WORK/vol`'s run directory; the lead's ruling on #258): barred before the record says `log-add`, so the restore ends with the reason, exit 13, and its undo (which then clears no label) removes what it made. Its undo's `zpool labelclear` is deliberately not barred (the lead's ruling on #258): it is not among M3.8a's commands and takes no imported pool's config lock. The window between the read of the status and the command stays (closing it needs the daemon to refuse to begin a hold). **The periodic scrub**: at each round of `run` with no write held, on a `cache` volume the agent records the local value of `org.debian:periodic-scrub` in `skyzfs:periodic-scrub-was` (`-` where unset), first, then sets it to `disable`; on a `complete` volume with the record there it restores the value (or inherits it) and removes the record; the property's name and value stay under "Unverified" for the rig to pin. **The pass-through**: the control request `scrub running=yes|no` (protocol v4, a verb added without a new greeting; the reply echoes it). The agent sends `yes` before a scrub it starts (its own or a person's), and at each round with no hold, on a `cache` volume, what `zpool status` shows; a refusal is said once and is not an error. The daemon's side (a miss fetched, returned, not stored) needs the store and is **not built**: `skyzfsd` refuses `scrub` `malformed` with that reason, so a scrub still reads through the cache. **The agent's own scrub**: `run --scrub-every-s S` (off unless given: the period is the lead's to choose) scrubs a `cache` volume's pool once S has passed since `skyzfs:scrubbed` (ms since the epoch; unset, unreadable or ahead of the clock counts as due), and none is under way; it is the scrub that replaces the periodic one. A crash between the scrub and the record scrubs again once the scrub has ended. **The reports**: a thread of `run` reads the status once a second and says `skyzfs-agent: held POOL after_s=60|240 writes=N oldest_s=S hold=W: …` on stderr once each per hold (both thresholds passed at once say 240 alone; a status not read keeps what was told; a hold ends only at a read that shows no write held, so the oldest write let go while others stay held does not repeat a report, review of #258, and a hold that ends and another that begins within a second of reads are taken as one). It is a thread of its own because the rounds' thread may wait in a ZFS command that the hold holds. Tests: the agent's fakes of `Zfs` (`engine/fake.rs`: the status, its hold's end, `barred`, `scrubbing`, the user properties) for each barred command refused during a hold and run after it; the agent's own scrub begun only after the hold's end (`waited_ms`), and an end of `run` while it waits; the restore's `zpool add` barred during a hold before its `log-add` record and run after it (`restore/run_tests.rs`, on `restore/fake.rs`); the periodic scrub off, kept off and restored; the reports at 60 s and 240 s; the status cross-checked against `skyzfs_ublk::status::write`; the CLI adapter's commands against recordings (`zpool scrub`, a scan in progress) and as run; `zpool`'s parse and its exit 13; the control line `scrub` round trip and `skyzfsd`'s refusal.
7. *The depth and the read-ahead's cap* (item 5). Tests: the depth from `zfs_vdev_max_active` (1000 gives 256, a value over 4096 gives 256, unreadable gives 256, a value under 64 gives 64, a `--depth` given is kept; the lead's ruling on the review of #259); `serve --read-ahead-cap-mib` (256 unless given, its range, the help rewritten); the cap, with the `FakeFetch` holding fetches (`FakeControl`): with read-ahead under way up to the cap, a further miss fetches its own blocks only, is answered as soon as they come, and `ahead_dropped` counts it; when a held fetch ends `ahead_bytes` falls and the next miss is widened again; and **the cap reached while writes are held**: step 5's setup (eviction not allowed, writes held by the bound, `cache_hold` 1) with read-ahead held up to the cap, a miss then answered from its own blocks, a write that allocates nothing goes on, and an `allow_cache_eviction(true)` and then a `release_cut` each let the held writes go at once, with the read-ahead fetches still held. Mutants: the cap not applied (`ahead_bytes` passes the cap); **the cap waits instead of dropping** (a read past the cap parked until `ahead_bytes` falls, or the store's thread waiting for it as `CACHE_WAITS_FOR_FETCH` does): the held-writes test hangs past its limit, the release is late or the miss is not answered.
   - **7. As built** (coding, 2026-12-12; tests in `inplace/tests/ahead.rs`, `bins/skyzfsd/src/depth.rs`, `cli/tests.rs` and `serve.rs`). **The depth:** `serve` gives the queue of a device it adds `--depth` where given (`Serve::depth` is now an `Option`, kept whatever the volume); else, on a `cache` volume whose volume file records a bound, the next power of two at or above `zfs_vdev_max_active`, read at the start from `/sys/module/zfs/parameters/zfs_vdev_max_active` as `zfs_dirty_data_max` is (`depth::depth_for`, `serve::depth_of`), at least 64 and at most 256 (`depth::MAX_SIZED_DEPTH`; the lead's ruling on the review of #259, from the depth's locked memory, about 2 MiB a tag: item 5), and 1000 (so 256) where the file cannot be read or holds no number; else 64, as before (a `complete` volume and an unbounded `cache` one hold no write by a bound: item 5 sizes "a bounded `cache` volume"). A device taken over keeps its own depth, as before; the agent passes nothing. **Found while building, and changed with it:** the store's own queue (`OpenOptions::queue_depth`) was left at its default of 64 whatever `--depth`, and the pump hands the store at most that many requests at once (`skyzfs_ublk::pump`, `room`), so writes held by the bound would have taken the store's 64 at any device depth and the reads behind them waited in the pump's backlog; `serve` now opens the store with a queue of 4096 (`MAX_DEPTH`, `serve::store_options`), so that the device's tags are the only bound, a taken-over device's included. **The cap:** `OpenOptions::read_ahead_cap` (bytes; `DEFAULT_READ_AHEAD_CAP`, 256 MiB) from `serve --read-ahead-cap-mib N`, 1 to 16384 (16 GiB, above the 12 GiB the old help gave as the read-ahead's most at `--depth 4096 --read-ahead-kib 1024`), refused (status 1) for a volume that is not a `cache` volume, as `--read-ahead-kib` is. `Cache::fetching` keeps, beside each fetch's count, its read-ahead: its blocks outside every waiting read's own blocks when it was begun (`begin_fetches`); `Cache::ahead` is their sum, raised there and lowered only in `take_fetches`, when the fetch's end is taken. The check is in `ask_fetches` alone, for a read being widened: the blocks its window would begin a fetch for (absent, under no fetch, not being written, no waiting read's own); where there are some and they would take the read-ahead under way past the cap, the read asks for its own absent blocks only and `ahead_dropped` counts it. Arithmetic on the store's thread: no sleep, no parked request, no tag, nothing on a write's path. The channel's reads (`volume_read_waits`) begin their own blocks only, counted as no read-ahead (`the_channels_reads_count_as_no_read_ahead`, added on finding 3 of the review of #259: a channel read of a whole window, its fetch held, leaves `ahead_bytes` at 0, and a miss after it is still widened, where counting the channel's 16 blocks would drop it; planted defect `CACHE_CHANNEL_AHEAD`, bit 125, the channel's blocks counted as read-ahead, fails it, as the reviewer's plant of `&[]` for the read's own blocks does). The figures are `CacheFigures::ahead_bytes`, `ahead_cap` and `ahead_dropped`, for the tests: **not in the status** (no new version), as item 5 has them. The help: `--depth`'s passage names the default, `zfs_vdev_max_active`, the floor of 64 and the cap of 256, and the depth's cost (about 2 MiB locked per tag: 128 MiB at 64, 512 MiB at 256, 8 GiB at 4096), and says the read-ahead has a cap of its own; the `cache` volume's paragraph names the cap and that a read-ahead past it is dropped, never waited for; the usage lists the option. Tests: `depth_for` (1000 gives 256, 257 and more give 256, unreadable gives 256, a power of two from 64 to 256 kept, 100 gives 128, under 64 and 0 give 64, a `--depth` given kept on any volume, 64 with no bound) and the parameter's file; `serve::depth_of` on no volume file, a `complete` volume and a `cache` volume with and without a bound; the store's options (the read-ahead and the cap in bytes, the queue of 4096); `--read-ahead-cap-mib`'s range, default and help, and its refusal on a `complete` volume. In the store (window 16 blocks, cap two one-block misses' read-ahead, 15 blocks each): `past_the_cap_a_miss_fetches_its_own_blocks_and_a_fetch_ended_gives_room_back` (two misses widened, their fetches held, the read-ahead at the cap; a third miss asks for its own block alone, is answered within 1 s of its submit with the base, `ahead_dropped` 1; the first held fetch let go, its read answered, `ahead_bytes` down by 15 blocks, the next miss widened again) and `the_cap_reached_while_writes_are_held_holds_nothing_they_need`, run twice: **allowed** (cut 1 committed, cut 2 held, eviction not allowed) and **released** (cut 1 committed, chunks 1 to 6 written again and cut 2 held, eviction allowed, so that the pass the held write wakes finds no candidate until cut 2's release); each with the read-ahead at the cap and a write of a new chunk held by the bound (`Hold::Bound`, one held), then the miss past the cap answered within 1 s from its own block, a write of present blocks answered, the held write still held, then `allow_cache_eviction(true)`, or the commit of cut 2 and its `release_cut`, answers the held write within 1 s, with both read-ahead fetches still held and `ahead_bytes` at the cap; the write reads back. The release case runs with eviction allowed because on this step's base (before #257) a `release_cut` while eviction is not allowed runs the held writes again but frees nothing, so it lets none go; with #257's ruling (a release that leaves no cut held, eviction not allowed, lets a held write go past the bound) both cases hold as written: the allowed case holds cut 2, so its write is the bound's. Planted defects (`Mutants`, bits 122 to 124), each failing its test: `CACHE_AHEAD_UNCAPPED` (the miss past the cap widened: both tests), `CACHE_AHEAD_WAITS` (where the cap would be passed, the store's thread waits for the read-ahead under way to fall, up to 10 s, as `CACHE_WAITS_FOR_FETCH` waits: the miss is answered after 10 s, both tests) and `CACHE_AHEAD_KEPT` (the read-ahead never falls: the cap test). Not built: the other form of the waiting defect, a read parked until `ahead_bytes` falls (a read is asked again for its own blocks, unwidened, at the next `take_fetches`, so a park would need state of its own; the store's thread waiting is the form built); a status field for the read-ahead or a line naming the depth chosen (the rig reads the depth from the device; `chtags` may want `ahead_dropped` in the status, which would be a new status version). Not tried on a kernel.
8. *The rig courses of item 7*, `chtags` first.

After step 8 and before M3.9 begins: the stop's operator exit (Q8), a package of its own; M3.9 does not start without it.

**7. The rig plan** (testing's). New courses of `skyzfs-cache-rig.yml` unless said; hooks in the test build only.

- **`chold`**: N3's exit course: MinIO stopped ten minutes under tpcb, eviction allowed (a check passed before the stop), the bound below the working set's writes, on a file system small enough that the fallback reaches the reserve within the ten minutes. Pinned: no application error, `zpool status` clean, error counts zero; `cache_since_cut` rising with the cuts held for upload, which are never evicted, while the passes keep used at the bound; then `cache_past_bound` above 0 and the overshoot in the status; then the stop, `cache_hold` 2 or 3 (N3's free-space hold), with the held and waiting figures; no `cache_hold` 1 longer than a pass takes (`cache_held_oldest_ms` under a stated limit while it is 1), not `cache_hold` 1 for the stop (item 1, point 8); after MinIO returns, throughput back within a stated time and the overshoot evicted down to the bound. zed's events, the vdev's state (ONLINE pinned) and zed's slow-I/O settings (`zio_slow_io_ms`, the vdev's `slow_io_n` and `slow_io_t`) recorded (Q7). Control: the hold replaced by an error (`--plant hold-error`) must be caught (the pool suspends).
- **`chtags`**: item 5.
- **`cfloor`**: the bound at exactly the least bound, MinIO stopped, the M3.8a writer dirtying as fast as it can: the since-cut regions' most, `cache_past_bound` and the overshoot recorded against *F*; after MinIO returns, throughput back and the overshoot evicted down to the bound. Plant: a build with no fallback (`--plant no-fallback`) must be caught, and the plant runs with the bound **under** the floor, in `cunder`'s setup (`zfs_dirty_data_max` raised after create), not at it: at the floor the open group (at most 1.73 × `zfs_dirty_data_max` in M3.8a) fits the share, so a build without the fallback recovers once MinIO returns and is not caught. Under the floor the open group's regions exceed the share, the planted build holds the group's writes with nothing it may evict, and the writers stall past MinIO's return.
- **`cunder`**: `zfs_dirty_data_max` raised between two serves until the bound is under the floor: the start serves, `cache_under_floor` 1, the course runs.
- **`cfull`** (the hole rig): a small file system filled to the brim; the free-space hold, then ENOSPC from a direct write, retried, and the next sync succeeds (N3 item 5); `cache_hold` 2 then 3; `complete` and `cache`.
- **Kill points**: `serve --kill-at-evict mark:N|page:N|sync:N|punch:N` (the pattern of `--kill-at-upload`), each followed by a start and a read of every block against the record; and `kill -9` during a hold, the held writes reissued by the kernel to the next server. Power-cut points for the same four steps in the power-cut rig.
- **Barred commands** (agent rig): during a hold a user's scrub through the agent is refused with the reason, and the agent's own waits. INFO only, not a pin: a `zpool scrub` issued directly during a hold, the read stall of M3.8a (seen only sometimes).
- **A figure, not a pin** (N3): blocks an import fetches on a cold cache and its time at a 10 ms origin.
- M3.9's exit run repeats the held-write course under the chosen floor (the ruling).

**Questions for the lead** (each with the recommendation it was asked with; all decided by the lead 2026-12-10).

- **Q1. The fallback's line.** The ruling says "would exceed the bound"; read here against the share, so that the copies and the state filling the rest cannot hold a write the fallback should let through. Recommend the share. **Decided by the lead 2026-12-10:** the share.
- **Q2. The reserve.** "The floor goes into the reserve" read as: allocating writes are held below a reserve of *F*, and fallback writes go on into it until ENOSPC. Volumes sharing a file system each keep their own reserve, not summed (several pools sharing the parameter are not covered by M3.8a). Recommend as read. **Decided by the lead 2026-12-10:** as read.
- **Q3. The region size.** The floor is counted in 4 MiB regions and measured only there; `serve --intent-region-mib` takes 1 to 1024. Recommend: a bounded `cache` volume refuses any region but 4 MiB in M3.8. **Decided by the lead 2026-12-10:** as recommended.
- **Q4. Tags or depth.** Recommended sizing the depth from `chtags`' measure. **Decided by the lead 2026-12-10:** the depth, sized from `zfs_vdev_max_active` (1000) and not from a measurement (revised on the review of #259: the next power of two at or above it, at least 64 and at most 256, since each tag locks about 2 MiB, 2 GiB a volume at 1024; `--depth` overrides both), with a cap on the read-ahead's memory, and (the lead's ruling on the review of #240, 2026-12-10) that cap enforced at 256 MiB a volume unless `serve --read-ahead-cap-mib` (to be added) is given, on read-ahead only: past it a read-ahead is dropped, never waited for, a requested block is never delayed, and the cap takes no tag; holding outside the tags would mean acknowledging from memory, which breaks R9, or spilling past the bound. `chtags`' control forces a small depth so that it bites. Item 5 has the detail, with why the cap cannot block a write or a release; step 7 of item 6 builds and pins it.
- **Q5. The slot table.** N1 sizes it from the bound; past the bound a bound-sized table runs out (`Full`, which fails the volume). Recommend keeping `Shape::for_volume` in M3.8 (3 × 80 B a MiB of volume on flash, in the state term) and sizing from the bound with the pooled maps. **Decided by the lead 2026-12-10:** as recommended.
- **Q6. `zfs_dirty_data_max` unreadable.** Recommend: refused at `create` and `clone`; at a start, the value recorded at create; a `complete` volume (none recorded) has no reserve hold until it is readable, ENOSPC alone. **Decided by the lead 2026-12-10:** as recommended.
- **Q7. zed's `vdev_fault`.** The agent cannot stop zed. Recommend relying on M3.8a (zed left the vdev ONLINE through 900 s), pinned in `chold`, with no change to zed's configuration in M3.8. **Decided by the lead 2026-12-10:** as recommended, and `chold` records zed's slow-I/O settings beside its events.
- **Q8. Defaults and scope.** A `clone` with no `--bound` stays unbounded (no eviction, the free-space hold only); a `cache` `create` with an empty base and a change of the bound after create are not M3.8's; the stop's operator exit (N-5 of the M3.1c vet, named for M3.8) is a package of its own. Recommend as listed. **Decided by the lead 2026-12-10:** as listed, with the operator exit built after step 8 of item 6 and before M3.9 begins.
