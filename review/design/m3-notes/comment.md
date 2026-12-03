# Design review: M3 notes N1 to N5

**Subject.** `docs/skyzfs-m3-notes.md` at `zfs-topology` 31844a1: the draft 0e61f21, with 19ded8d, dcf7a2b, 9c26606, f8b0b0d and 80dce71. I checked it against `docs/skyzfs-design.md` and the code at the same tip. Where a finding bears on M3.1a, I also read #198 at its head a88d0b6. Line numbers are the notes' at 31844a1 unless another file is named.

**Verdict.** The notes are not ready to build from as written. There are five blocking findings:

- Finding 1 is a defect in the code #198 adds, and the notes' text allows it.
- Finding 2 is an amendment ruling that #198 already contradicts, and #198 is the one that is right.
- Finding 3 turns ordinary events into a permanent stop of a `cache` volume. It bears on M3.2.
- Finding 4 is an invariant that loops under D7, and #198 handles its case by uploading zeros.
- Finding 5 can hang the exit criterion's own course. It bears on M3.8.

Most of N1's orders hold. Each fix changes a rule, not the approach.

## Blocking

### 1. A start records the new boot before the dropped marks reach the map (N1 "A start", lines 82-85; #198)

**The notes say:** "Another boot: tentative marks are dropped, their blocks deallocated, then the bits cleared; any order is safe, since both states mean absent." Both states mean absent only while the header still names the old boot. Once the header names the new boot, a tentative bit left on a slot page counts as present.

**#198 writes in the unsafe order:**

- `PresentMap::take_up_as` (present.rs 486-513) sets `boot = now` and marks page 0 dirty along with the slot pages.
- `write_begin` (present.rs 722-749, "the header first") takes the dirty set in ascending order.
- `write_pages` (cache.rs 651-660) writes the pages one after another.
- One sync follows (`write_present`, cache.rs 573-588).
- The dropped blocks are deallocated before any of this (`take_up_marks`, cache.rs 535-566).

**Failing scenario:**

1. Boot 1. A write into absent block B is acknowledged; the base holds D at B. B's mark is tentative. A power cut comes before any flush, and the data never reaches the disk.
2. Boot 2, start S1. The take-up drops B's mark and deallocates B, and the start's sync runs. Then `write_present` writes page 0, whose header names boot 2.
3. S1 is killed before B's slot page is written. A failed page write has the same effect: the start is refused with `StartError::Present`.
4. Boot 2, start S2. The header names the current boot and no failure is acknowledged, so the take-up is `TakeUp::SameBoot`. B's boot-1 tentative mark is trusted and made firm.
5. A read of B returns the deallocated image's zeros. R10 allows only D, or a version written since. The bit is now firm, so no later start corrects it.

**Certainty:** high. I read it in the code, and the sequence needs only a kill inside a start.

**Change:**

- Record the new boot last: write the header that names it only after every slot page that clears a dropped mark has been written and has returned. No sync is needed between the two, because a power cut in between changes the boot again. Alternatively, carry the boot in every slot page.
- Lines 128-132 ask for simulated-disk tests that kill after every page write of the write, flush and eviction sequences. The start's page writes need the same course, with the mutant "header before the slot pages".

### 2. Amendment B1 trusts tentative marks after an acknowledged failure (Amendments, line 490)

**B1 says:** "For the present map the boot id alone decides whether tentative marks are trusted."

**The design says otherwise:**

- A failed volume, "when the volume is next opened for a new client, it is as after a power cut" (§4.1, design line 157).
- The mapped state is trusted only "if no sync of it has failed, and only if the volume has not failed since" (§5.2, design line 316).
- The intent map's own module documentation treats a failed volume as a power cut (`inplace/intent.rs`, "Trust").

**Failing scenario:**

1. A write into absent block B is acknowledged; the base holds D at B. The mark is tentative.
2. The flush's `fdatasync` fails, and the volume fails and leaves its marker.
3. In the same boot, a start acknowledges the failure. Under B1 the tentative mark is trusted, and it is made firm after the start's sync.
4. The design promises nothing about B after a failed sync (line 157: "the kernel may have dropped the pages and the error with them"). Whatever B reads, it is served as present and made firm. If that is not the write, it is neither D nor a version written since.

**What #198 does:** the opposite, and it says why (`take_up_marks`, cache.rs 528-541: "N1's B1 does not say, so this is coding's conservative reading"). The mutant `CACHE_ACKNOWLEDGED_TRUSTED` checks it. The amendments override the body, and here they contradict both the design and the code.

**Certainty:** high that B1 contradicts the design. Step 4 rests on the design's own reading of a failed sync.

**Change:** tentative marks are "trusted only in the boot that wrote them, and not by a start that acknowledges a failure". B1's last sentence (a refused start must not drop the tentative marks of acknowledged writes) stands.

### 3. On `cache`, every routine distrust becomes a permanent stop (N1 "No whole upload", lines 105-109; B4, line 493; N2 row 6, line 177)

**The rules as they stand:**

- When `check::judge` answers a mismatch, uploads and eviction stop and an operator decides. B4 makes this the rule: "A mismatch on a `cache` volume stops uploads and eviction".
- A write held at the bound waits without limit (N3, lines 225 and 272-274).

**Ordinary events that end in a mismatch on `cache`:** each of these costs one whole upload today.

- **A refused start.** Every open writes a new token, and a start that did not keep the intent map leaves an older one there (`inplace/intent.rs` 73-80). So the next start distrusts the map.
- **A torn intent page, or a change of the intent region's size.** Either one distrusts the map.
- **A serve without held cuts.** No map is kept. The notes do not say that `cache` refuses to serve that way.
- **The lead's open Q8.** A power cut between a commit and the intent header reaching the disk (`crates/skyzfs-upload/src/check.rs` 30-34) gives `NotTheBase` (the test at 293-294). `intent_header_sync` narrows that window to the sync's own time but does not close it.

**Why each one stops the volume:** in each case the next state begins with no base. N2 row 6 says such a state "counts every present block as changed", but does not say onto which commit. The judge answers a part cut with `base: None` with `NotTheBase` when a row exists, and `NoRow` when none does (check.rs 130-132). On a `cache` volume every cut is a part cut (row 5).

**Failing scenario:**

1. A server holds a `cache` volume. One start is refused because direct I/O is missing on a misconfigured mount, and the mount is then corrected.
2. The next cut is judged `NotTheBase`, and uploads and eviction stop.
3. Writes keep filling the bound. At the bound every write is held without limit.
4. The group sync stalls. The measured section (line 505) shows that one held write of a group's sync stalls every writer.
5. The pool stays stuck until an operator acts, and the notes do not say what the operator can do.

**B4's Base names the wrong commit.** B4 says "a new kind of intent Base names a commit (the clone's base commit)".

- `Engine::clone_volume` (`crates/skynbd-engine/src/lib.rs` 608-720) writes an `Import` commit with `parent: None` in the clone's own namespace. It names the source's commit only in `CloneBase`, and head is the `Import` commit.
- A Base that names the source's commit therefore never equals head. The rule at check.rs 138 then answers `HeadMoved` on the clone's first upload.
- The Base must name the `Import` commit that `clone_volume` returns.

**Certainty:** high for the mechanism, which I read in the code. How much it costs depends on how often these events happen: at least once for each misconfigured start, and once for each power cut inside the Q8 window.

**Change (a proposal for the lead):** `cache` has its own analogue of a whole upload, and the cache bounds its size.

- The upload is every present block, as a delta onto the present map's own base X (B3's header, which is synced). Every absent block reads from X by B3's rule.
- The delta may be committed onto head when head is X, or when head descends from X through this volume's own commits. The blocks in which X and head differ were written here and are still present, because an eviction against a newer commit first moves the header to that commit.
- Stop only when head does not descend from X that way: an operator's rollback or another writer, which is `HeadMoved` proper.
- This settles Q8 for `cache` and gives row 6 its base. The notes still need to name the operator's action for the stop that remains.

**Bearing:** M3.2 (the judge and the new Base).

### 4. "An absent block of a map is a defect and abandons the cut" loops, and #198 uploads such a block as zeros (N1 invariant, lines 95-97; N2 row 4, line 175)

**Why it loops:** D7 hands an abandoned cut's map to the next cut (design §5.2). So a block that makes one cut abandon makes every later cut abandon too. No cut commits again, eviction has no committed cut to evict against, and the bound fills, ending as in finding 3.

**How a map comes to name an absent block:**

- **The pooled layout, by design.** Lines 122-125 say M3 needs it. `inplace/state/maps.rs` 56-68 says "a held map gives up chunks by counting them whole", which is "a superset of its changes, which is safe for what is uploaded". On `cache`, a chunk counted whole includes absent blocks.
- **A write noted but never applied.** `InPlace::write` calls `note_change` before the data write (`inplace.rs` 1655-1663). If the daemon is killed and the device is then detached, the request fails (design line 159) and the noted blocks stay in the open map.
- **A hold placed after `note_change`.** If M3.8 puts the hold for space there, every held write into absent blocks lands in the open map. N3 says a flush passes held writes (lines 259-261), so a cut would freeze those blocks.

**What #198 does with such a block:**

- `Copies::read_image` refuses an absent block, and the cut is abandoned, as row 4 says.
- `read_cut_from` (`inplace.rs` 3262-3305 on the branch) reads `Read::Image` from the image with no presence check. The upload therefore sends the image's hole, which is zeros, for that block.
- With the pooled layout, this would put zeros over live base blocks in a committed cut.

**Certainty:**

- High that the rule conflicts with the pooled layout and would loop under D7.
- High on what #198's `read_cut_from` does.
- Medium on how often the second route happens today.

**Change:**

- N1 itself defines an absent block as holding the base's content. So a cut leaves a block that was absent at its instant out of its delta.
- A write into an absent block that a held map names makes no copy, and takes the block out of that map.
- Nothing abandons a cut on such a block.
- Row 4 then reads "absent blocks are the base's and are left out of the delta". Lines 95-97 become "a block of a map is present, or is the base's".

**Bearing:** #198 (`read_cut_from`, and the refusal in `Copies::read_image`), and the pooled-layout package.

### 5. The bound can deadlock with a transaction group half written (N3 "What counts", lines 212-217; failure cases, lines 272-274; N1 "evictable", lines 98-100)

**Mechanism:**

1. A held write of the syncing group stalls that group (line 505). No cut forms until the group's uberblocks are written.
2. Eviction needs the chunk's intent region bit to be clear (line 98). A region is 4 MiB by default (`HoldCuts::intent_region`), so every region the stalled group touched is pinned whole, along with everything the group has already written.
3. When the uplink comes back, the held cuts upload, but their blocks become evictable only outside those regions.

**Failing scenario:**

1. A `cache` volume's bound is below the working set's writes. This is the exit criterion's own course (lines 306-309).
2. The uplink goes, and the bound fills.
3. When the hold begins, one group is half written. A group is up to a few GiB on a server: ZFS's dirty data limit, which is a share of memory by default (from memory, unverified). Its metadata copies make it larger.
4. The uplink returns, and the held cuts commit. Eviction frees only chunks outside the regions the group touched.
5. If that frees less than the rest of the group needs, the group never completes and no cut forms. Nothing more becomes evictable, so writes stay held for good even with the uplink up.

**The floor misses this:** the floor at lines 216-217 (the pinned set, plus the copies' bound, plus the state) has no term for it.

**Certainty:** medium. The mechanism follows from the notes' own rules. Whether real configurations reach it depends on the group's size against the bound, which nothing has measured.

**Change:** one of these.

- A floor that includes the largest group the host can write, rounded up to the region.
- Eviction decided by the open map's exact blocks within a boot, instead of by region. The region rule is what a restart needs.
- The agent caps the module's dirty data from the smallest bound on the host.

In each case, add a rig course: the exit criterion's course with the bound just above the floor.

**Bearing:** M3.8.

## Not blocking

### N-1. Garbage collection does not keep the base once it moves (N1, lines 101-104)

- `clone:<name>` pins the source snapshot only.
- GC keeps the closure of each commit a ref names, not that commit's parents (`Engine::gc`, lib.rs 1195; `maintenance::closure`, "One commit's reachable closure").
- Once head moves from X to Y while the present map's header still names X, a GC of the clone's namespace can sweep X's objects that Y replaced. Reads of absent blocks then wait for ever.
- No production caller of GC exists yet, so this is latent.
- **Change:** a pin that moves with B3's header. Sync the header naming Y first, then move the pin from X to Y.
- **Certainty:** high on the engine, medium on when it bites.

### N-2. A fill fetched from an older base can land after the base has moved (N1 line 93-94; Fills amendment, line 494)

"A fill tests the marks when it runs" catches a block written since the fetch began. It misses a block that was written, committed and evicted again against a newer base in between.

**Scenario:**

1. A fetch of B from X begins while the uplink is slow.
2. A write to B lands, and its cut commits as Y.
3. The header moves to Y, and B's chunk is evicted against Y.
4. The old fetch ends. B is absent, so the fill writes X's content and marks it present, where Y's content is right.

**What is missing:** N1 keeps a chunk with a request "in flight or waiting" from eviction, but does not say whether an outstanding fetch counts. #198's `Fetch` and `Fetched` (`fetch.rs`) carry no base.

**Change:** either count an outstanding fetch as a request on its chunk, or tag each fetch with the base it read and drop a fill whose base is not the header's.

**Certainty:** medium-high. **Bearing:** M3.1b (the fetch crate) and the eviction package.

### N-3. N1 and N3 disagree on whether a flush waits for a held write (N1 lines 110-114; N3 lines 259-261)

- **N1** holds writes "as `Intent::waiting` does (`wait_for_intent`, `resume`, `must_wait`)". In `must_wait`, a range that waits for the intent map counts as a write, and `Op::Flush => return busy.any(|(_, _, write)| write)` makes the flush wait for it (`inplace.rs` 1902-1918).
- **N3** says a flush does not wait for held writes.
- **If the flush does not wait,** design §5.2's barrier ("every request received before the flush has taken effect", design lines 293 and 311) no longer holds. The store must then treat a held write as received after the barrier: its blocks go in the next map, and the cut gets copies.
- Either choice is defensible. The notes must pick one, and if it is N3's, restate the barrier.
- They must also place the hold before `note_change` (finding 4's third route).
- **Certainty:** high on the contradiction.

### N-4. The slot arithmetic does not close (N1 lines 116-120; N3 line 213)

- **Too few slots.** N1 sizes the table at two slots per MiB of bound. N3 counts "a chunk in use at least 256 KiB", which allows four chunks per MiB. With a sparse working set, slots run out at half the bound, against N3's "slots cannot run out before bytes do". Either count a chunk as at least 512 KiB, or size the table at four slots per MiB.
- **The flash figure is stale.** "Twice that on flash" predates the three copies (line 497). It is three times, 480 MiB per TiB, plus the page headers.
- **Page sharing needs a placement scheme.** "Neighbouring chunks share a page" requires placing slots by chunk number. A free list does not give it.
- **Certainty:** high (arithmetic).

### N-5. Promotion and demotion need every block firm, not "all ones" (N2 lines 188-192)

- With two bits per block, a map that is "all ones" can include tentative bits.
- If promotion writes `complete` and removes the map while a block is only tentative, a power cut leaves that block reading whatever the image holds, with no base behind it (R10).
- **Change:** promote only after a sync that has made every block firm. For demotion, build the map with every block firm, after the image's sync.
- **Certainty:** high.

### N-6. Row 10's fill "with no write" is unsafe against an unsynced punch (N2 line 181; N1 line 79)

- N1 says "The punch needs no sync." A power cut can therefore undo the punch, leaving the evicted chunk's old bytes in the image under an absent mark.
- A fill of one of the base's hole runs that marks it present "with no write at all" then serves those old bytes where the base has zeros.
- **Change:** write the zeros, or mark present without a write only where the run's deallocation is known to be durable.
- **Certainty:** high on the logic. **Bearing:** M3.2, where the N2 additions moved row 10.

### N-7. Requiring "agreement between the labels" refuses pools that ZFS imports (N4, lines 381-382)

- ZFS writes the even labels, then the uberblocks, then the odd labels (`vdev_config_sync`).
- After a power cut during a configuration change, labels 0 and 2 can therefore hold another configuration than labels 1 and 3. ZFS takes the best valid label; it does not require them to agree.
- **Change:** require a label whose checksum holds, and choose among the valid labels as `vdev_label_read_config` does: the highest group.
- **Certainty:** medium (OpenZFS from memory).

### N-8. The isolation's proof is too narrow, and its namespace too open (N4, lines 394-408)

- **The allowed list is too short.** Line 400 allows "a list of three" paths. libzpool's initialisation opens `/dev/random` and `/dev/urandom`, and the host id comes from `/etc/hostid` or a module parameter (from memory). Inside the namespace these are missing, and that changes behaviour: a host id of 0, on an import of a pool that records another host. Provide what the tool needs inside the namespace, and judge the opens that succeed, not every attempt.
- **Too many capabilities remain.** Dropping `CAP_MKNOD` and `CAP_SYS_ADMIN` leaves `CAP_DAC_READ_SEARCH`. With it, `open_by_handle_at` reaches files outside a pivoted root through any descriptor on that file system. `CAP_SYS_RAWIO` also remains. Drop every capability the tool does not need, and close inherited descriptors before the exec.
- **Check the chosen GUID.** The GUID the agent chooses (N5(b)) should be checked against the pools and vdevs the kernel has imported.
- **Certainty:** medium.

### N-9. Gaps in N3's free-space rules (N3, lines 222-224 and 255-261)

- **`complete` and unwritten extents.** The rule lets a write through when "`File::data_from` says the range is data". ext4 and XFS report preallocated unwritten extents as holes to `SEEK_DATA` unless the page cache holds them. Once §5.1's preallocation is built, every write would be held while space is short, although none of them allocates anything.
- **The scrub pass-through catches application reads.** The daemon cannot tell a scrub's reads from an application's. For the hours of a scrub, every application miss is fetched and not kept.
- **Certainty:** medium.

### N-10. Where the restore's "done" mark goes (N5(b), lines 443-444, with lines 507-508)

- Lines 507-508 set the order: `canmount=off`, the properties, the rollback, `canmount` set, then an explicit `zfs mount`. Under that order, the record should be marked done after the last `canmount` set and before the first `zfs mount`.
- On 2.4.1 `zfs inherit mountpoint` mounts at once, so the order that keeps everything unmounted until then matters, and the notes should state it.
- **Certainty:** high on the placement. Low severity.

## Nits

- **Line 318:** "status version 18". `skyzfs_ublk::status::VERSION` is 21 at the tip.
- **Line 238:** "300 s by the design's footnote". The footnote (design line 614) names `zfs_deadman_ziotime_ms` but gives no value. The 300 s is the measured run's (line 501).
- **Body text that the amendments supersede,** which a reader meets first:
  - line 82: the start token decides, against B1;
  - line 88: "kept twice", against three copies;
  - lines 117-118: "twice that on flash";
  - line 175: row 4 (see finding 4);
  - line 181: row 10, now moved to M3.2;
  - line 427: "`Request` has none today".

  Strike these or mark them in place.

## Checked and found sound

**Orders under a crash.** I checked each at every point, with the device free to reorder writes.

- **N1's write order, under a kill and under a power cut.** A kill between the data write and the page write leaves the write unacknowledged, and the kernel sends it again. After a power cut, the next boot drops tentative marks, whichever of the two writes reached the disk. R9 and R10 hold, given finding 1's order at a start.
- **The flush order and B2.** The order is image sync, pages made firm, map sync, then completion. Under B2 a bit becomes firm only if it was tentative before a sync that covered its data.
- **Three page copies (line 497).** With two copies, a page written while a sync covers the other copy can tear the copy that a completed flush relied on. With three, and at most one write and one sync in flight per page, the newest synced copy is never the target.
- **The eviction order** (clear in memory, write, sync, punch). At every crash point the block reads either the image's unchanged content or the base. B3 (the base synced in the present map before any eviction against it) is what makes this true, apart from N-6.
- **"A fill never overwrites a present block".** #198's `fill` tests the marks when it runs and skips blocks that a write on the threads covers.
- **A start in the same boot makes tentative marks firm** after its sync. That sync covers what earlier instances wrote by direct I/O (design §5.1, "A start").

**The hole table.** Rows 1, 2, 3, 5, 6, 7, 8, 9 and 11 name the right functions and say truly what each does today. `read_volume` is a twelfth place, as the N2 additions say, and #198 implements it.

**Claims about existing code.** I read each of these and found it true:

- `check::judge` and its mismatches: `NoRow`, `NotTheBase`, `HeadMoved`, `RowV1`, `Unreadable`.
- `Intent::waiting` and `must_wait` work as described, and `deferred` makes everything received later wait.
- `default_bound` is 1/256 of the volume, and at least 256 MiB (state.rs 640-642).
- `clone_volume` asks its caller for the pin `clone:<name>`, and `Engine::open_at_commit` exists.
- `LABEL_SIZE` is 256 KiB with four labels, so "the first and last 512 KiB" is right. `label_checksum_holds` takes any slot length, so it serves the nvlist area if ZFS seals that area the same way.
- `Uploadable` has `itself`, and neither the commit nor the version 2 row records it (N5(d)).
- The N4 corrections: `Request::Read` exists, `Enrolled` holds `pool_guid` and `leaf_guid`, and the manifest has `pool_guid` only.

**N3's timings.** Reports at 60 s and 240 s come before the hung-task report (120 s) and the deadman (300 s). The measured section (lines 499-506) supports holding without limit under `failmode=wait`.

**N4's decisions:**

- the pinned libzpool;
- a separate CDDL program;
- the agent writes every configuration;
- the spike's list.

N4's finding, that a label holds only its own top-level vdev's tree, agrees with my reading of OpenZFS. It is the right question for the spike to settle.

**N5(b):** starting again from the clone rather than resuming.

**Against the design:** I found no contradiction beyond finding 2, N-3 and the superseded text listed under Nits.

## What this changes for coding

- **#198 (M3.1a):**
  - Finding 1: the start writes the header after the slot pages.
  - Finding 4: `read_cut_from` must not read an absent block from the image, and the refusal in `Copies::read_image` becomes "no copy; out of the map".
  - Finding 2: #198 is right, and the notes must follow it.
- **M3.1b:**
  - N-2: a fetch carries its base, or eviction counts it as a request.
  - In #198, `fill` (cache.rs 302) does its direct write on the queue's thread, so no request is taken in while it writes. Fills of 64 KiB to 1 MiB will make that visible.
- **M3.2:** finding 3 (the judge for `cache`, and B4's Base naming the `Import` commit), N-1 (the pin follows the base) and N-6.
- **M3.7:** N-5.
- **M3.8:** finding 5, N-3, N-4 and N-9.
- **The N4 spike:** N-7 and N-8.

---
_Generated by [Claude Code](https://claude.ai/code)_
