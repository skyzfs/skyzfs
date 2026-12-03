## Design review: e3be8ee (§4.1, a read beside a kernel attachment) and bea3d29 (M2 exited, its last criterion restated)

Read on `origin/zfs-topology` at 31844a1, the code included (`skyzfsd`, `skyzfs-control`, `skyzfs-upload`, `skyzfs-local`), the M2 notes, the M3 notes, the rigs' scripts and workflows, and the runs and #190 comments named below.

**Verdict.**

- **e3be8ee: sound for what the code does within one instance. Nothing blocks.** It answers F6 of #195's review: the design now follows the code. Four clarifications are below. A1 should land before M3.1 puts the fetch into `read_volume`.
- **bea3d29: does not stand as written. Four findings block (B1 to B4).** The cost criterion was weakened after the round that was written for it failed, and the record does not show the owner's decision. The power-cut loss is not shown by the rig the exit cites, or by any other kernel rig. None of M2's publish criteria has run on arm64 (goal 8). The list of evidence that the exit points to does not exist in the notes.

---

### Blocking (bea3d29)

**B1. §9, M2 row (line 491) and the "Cost" bullet (line 506): the criterion was weakened after its pre-registered round failed. The record lacks the owner's decision, and the new criterion is not shown by the standard set for the old one.**

- **Before:** "A snapshot every minute changes p99.9 by no more than run-to-run noise." Its rule was written before the round (notes line 1335; `tests/bench/agent_noise.py`, #190):
  - the line holds on a runner when |delta| ≤ noise, where noise is the max minus the min of the four N rows;
  - it is shown when it holds on both runners;
  - "If it fails on either, that is a finding for the lead with the figures; the round is not run again to get a pass."
- **The result: FAILS** (notes line 1336; runs 46790038133 and 46790041811 at 7046aa3).
  - Runner B: every A row is above every N row, delta +2.03 ms against noise 0.79 ms (+13%).
  - Runner A: no verdict.
- **After:** "costs what ZFS's own snapshot and destroy cost, and the daemon and the agent add no more than run-to-run noise to it." This drops the only bound on the cost the user sees: any cost that ZFS's snapshot and destroy carry now passes. M2 therefore no longer checks goal 2 (line 40). This is a weaker criterion, not the same one reworded.
- **Consent.** The notes end their M2.T4 entry with: "The lead has asked the user whether to restate the criterion so …; design §9 is not changed until the user says."
  - bea3d29 changes §9 with no attribution, where the design elsewhere names the owner's decisions ("asked by the owner, 2026-11-15", "The owner's choice, 2026-12-03").
  - No later commit or note records an answer.
- **Evidence.** Both rounds the new line rests on declared that they judge nothing: "This round judges nothing … does not reopen the criterion" (#190 comments 7334036808 and 7337097427).
  - The agent's share comes from runner D alone, three rows a kind (A−S +0.25 ms, L−S +0.42 ms). Runner C could not be read.
  - The daemon's share comes from runner F alone, three rows a kind ((Sd−Nd)−(Sm−Nm) = −0.90 ms). Runner E could not be read.
  - By the rule written for this criterion (four rows a kind, both runners), each half is a verdict on one runner and no verdict on the other.
  - "The daemon and the agent" together were never measured against plain ZFS on one machine.
  - "Noise" is not defined for the new line. With N's spread on D (0.34 ms), L−S (+0.42) lies beyond it; with S's spread (0.64 ms), it lies within.
- **Fix:**
  - record the owner's decision, with its date, in §9 and in the notes;
  - then either write the new line's rule (what noise is, the baseline, rows and runners) and judge one round by it, or say in §9 that the line rests on diagnostic rounds on one runner each and that the owner accepted it on that basis.
- **Certainty:** high on what the record says and does not say. I cannot see whether the user answered in a session.

**B2. §9 line 491 ("the same verification passes for a cut taken after … a power cut in the middle of an interval") and exit bullet line 504: the power-cut loss is not shown on a kernel. The rig cited for it does not make cuts.**

- **The rig cited.** The exit names "the replay rig through skyzfsd" for this loss.
  - That rig creates its volume with `skyzfsd create` and no endpoint (`tests/kernel/replay-rig.sh:289`).
  - It serves without `--hold-cuts` (`tests/kernel/replay_daemon.py:437`; `serve_args` is empty on a pull request).
  - So it holds no cut, keeps no intent map, uploads nothing, and checks the pool, not a cut. That is M1's criterion.
- **No other rig takes a cut across a power cut.**
  - `--boot-id-file`, the only way a rig starts the daemon as after a reboot, appears in `replay_daemon.py` alone.
  - The cut rig's courses have no such course: life to full, bound, boundsparse, edges, takeover, failed, the `u*` upload courses and the `p*` publish courses.
  - `agent-record.sh:168` leaves "a power cut under the agent's record" to the fakes.
  - The M2.T3 stage planned for this loss was never built. Its plan (notes line 1090) reads: "After M2.3: a power cut in the middle of an interval … After M2.4: the same through object storage and node B". The review record lists M2.T3 stages 2b, 2c, 2d, 2e, 3 and 3b, and none of them is this one.
- **What does exist:**
  - M2.3's property test on the simulated disk, with the power cut at every prefix (notes lines 1081 and 1152);
  - the cut rig's `failed` course on a kernel, where an acknowledged failure takes the intent map up as a power cut would (`carried_across_failure` 1780 and 1789 of 6177). That is the same boot, with no write lost and no stale state file, so it is not the case either.
- **Why it matters:** design §10 (line 568) says "M2's exit criterion verifies every block the restored pool reaches after each loss that could cost a cut a block (§9); without those cases the verification would catch nothing." The reboot path has never run under ZFS on a kernel:
  1. the boot id changes;
  2. the cut state is not trusted;
  3. the map's named regions are carried whole into the next cut;
  4. that cut goes up as a delta onto the map's base.
- **What only the simulated disk guards today:** a bit's page write lost with the power, or a map taken up without a region that changed. The first cut after the reboot then goes up as a delta that lacks that region's blocks, and node B restores a pool that holds a block from the cut before.
- **Fix:** add a course, or restate the clause on the record (lead's or owner's call). A course would cut the lower disk under a daemon that holds or uploads cuts, start with a new boot id, and verify the next cut on node B. A restatement would say that the power-cut clause is shown on the simulated disk only, until such a course exists.
- **Certainty:** high on what the rigs do. This is from reading them, not running them; I withdraw the finding on a run that shows otherwise.

**B3. Goal 8 (line 46: "a milestone's exit criteria hold on both"): M2's criteria are not shown on arm64, and the exit does not say so.**

| Rig or criterion | On arm64 |
|---|---|
| Agent rig | Only parts `f` and `fz` (dispatch runs 45950782679 and 45952536440). The publish crash matrix (`k`), `run` (`r`, which includes R-rewind) and retention (`rt`) never ran there. I listed every agent-rig run. |
| Publish rig (rewind with cuts held, kill points) | No arm64 job in its last 100 runs. |
| Cut rig's upload courses | Two dispatches, 44412122537 and 44417014190 (2026-11-18/19), before publishing existed. |
| Cost (M2.T4) | All three rounds on ubuntu-26.04. No arm64 benchmark job since 2026-11-20. |

- What arm64 does show: held-cut content (the cut rig on the daemon, on pull requests), node B on reference cuts, and the failed-volume parts of the agent rig.
- M1's exit named arm64 for every criterion (lines 510 to 512). M2's says nothing about it.
- **Fix:** either run the agent rig (all parts), the publish rig and the cut rig's upload stage with `images` including `ubuntu-26.04-arm` on the exit build, or say in §9 that M2 exited on amd64 with arm64 still owed, and get the owner's word on goal 8.
- **Certainty:** high (the runs were listed through the API).

**B4. Line 501: the exit's evidence is not on record.** The line reads: "on `zfs-topology` at 6ae04d3 plus this document, every criterion shown by the rigs that the notes (M2) list".

- **The notes have no such list, and they still describe M2 before its exit:**
  - the M2 Status (line 1040) stops on 2026-11-15 ("Next: M2.2d …");
  - the milestones table (line 23) says M2 is "In progress";
  - "Which package shows which exit criterion" (line 1101) still carries the old p99.9 wording, and its power-cut row points at the stage that was not built (B2);
  - "M3 to M9" (line 1381) says no package has started, while M3.3 is merged;
  - line 1336 still says §9 waits for the user.
- **6ae04d3 is a commit that changes only the notes.** Its only check is skyzfs-ci (46848786038).
  - The kernel rigs ran on that tree through #193's merge ref, all green on 2026-12-02 06:49: cut rig on the daemon 46827670646, agent rig 46827670648, node B 46827670754, publish rig 46827670741, replay rig 46827670533, daemon rig 46827670654. None of these is cited.
  - The daemon rig dispatched on bea3d29 (46957873773) ran after the exit had been written.
- M1's exit names its build and its runs (lines 508 to 513).
- **Fix:** an "M2 exit" section in the notes that gives the runs for each criterion and image, the notes' status and tables brought up to the exit, and §9 citing that section.
- **Certainty:** high.

### Non-blocking (bea3d29)

**N1. Lines 491 and 506: "about 7 to 8%" comes from runner F alone.** The three fast-sync runners gave:

| Runner | Comparison | p99.9 | Change |
|---|---|---|---|
| F | Sd−Nd (through skyzfsd) | +1.23 / 15.42 ms | +8.0% |
| F | Sm−Nm (the model) | | +7.1% |
| D | S−N (through skyzfsd, no agent) | +1.04 / 8.05 ms | +12.9% |
| B | A−N (with the agent) | +2.03 / 15.49 ms | +13.1% |

Say "about 8 to 13% on three fast-sync runners, one round each".

**N2. The yardstick for "the daemon adds nothing".**

- On F the model ran at 2376 tps against the daemon's 3396 (0.70), with p99 at 21.4 ms against 6.3 ms. The report says "the rows do not say why" (#190 comment 7340544270). In M1 the two were within 10% of each other.
- `zfs-slog` is ZFS over the benchmark's dm-snapshot model (`tests/bench/topology-bench.sh:69` and `:93`), so "the in-kernel model with no daemon" is not ZFS alone.
- A relative cost taken against a baseline that runs a third slower, for no known reason, is weak ground. The firmer evidence that the cost is ZFS's own is D's S ≈ A ≈ L, all through the daemon. Say which comparison carries which half.

**N3. Some sections now read against M2's figures.** These are goal 2 (line 40), §1.1 ("`zfs snapshot` cost nothing", line 28) and §5.2 ("The study measured no cost", line 344). The figures are p99.9 +8 to 13% and tps −1 to −2% on fast-sync runners. Qualify those sentences, or point them at §9.

**N4. §10 and D7 still read as they did before M2's exit.**

- Line 568 still says "None is built".
- Line 572 still says "Open in M2: whether the daemon uploads at all for a pool the agent has not vouched for". M2.5 decided it: every cut is uploaded (notes line 1376).
- Lines 577 and 592 say the bound's default is set from M2's measurements. The notes (lines 1306 and 1312) still call it provisional.
- Close each of these, or carry it to M3 or M4 by name.

**N5. Line 504: "the same verification" for the losses is a chain of evidence. Say so.**

- For the kill and the abandoned cut, the kernel evidence is the cut rig's content check against the reference cut: courses `takeover`, `bound` and `ukill`.
- Node B's import is shown for the reference cuts (M2.T1 and M2.T2) and for published snapshots: `nb.verify` at `publish_check.py:1188` and `agent_check.py:1355`.
- The chain is sound, but the exit should state it.
- `ukillput` (course (f), a kill inside an upload, dispatch only) has no recorded run; `ukill` kills after the swap. "A kill with a cut pending" rests on the hold stage's take-over course and on the agent rig's `carry-put` kill point. Name them.

### Non-blocking (e3be8ee)

**A1. Line 162, "from the store's own queue": a beside read must never hold the queue's thread. This should land before M3.1 puts the fetch into `read_volume`.**

- Today `read_volume` runs on the queue's thread (`crates/skyzfs-upload/src/queued.rs:235`, `crates/skyzfs-local/src/inplace.rs:3188`).
- M3's notes route it through the fetch: "`InPlace::read_volume` is a twelfth place: on a `cache` volume a range not present goes through the fetch" (`docs/skyzfs-m3-notes.md` line 495).
- §4.1 (line 159) holds a read that needs object storage until the storage answers.
- **Scenario:** during an outage, the agent reads the labels of a `cache` volume that is attached. If the fetch is made or waited for on the queue's thread, every kernel request (the writes and flushes behind it) waits for that read. The transaction group's sync stalls and the deadman fires. A control request has then broken §5.1's "a miss costs a fetch … and everything else is unaffected".
- The paragraph also says these clients "use the same contract", but the channel fails a `read` after `ANSWER_LIMIT` (`no-answer`). That is the opposite of "held, not failed after a timeout".
- **Fix:** say that a beside read waits at the desk (`Ok(false)`, asked again at a later turn) and never on the queue's thread, and that the channel's limit, not the contract's hold, ends that wait.
- **Certainty:** high on today's code path. The M3 design is not built yet.

**A2. The text gives no limit at a take-over.**

- "Sees every write acknowledged before it" is accurate. But next to "They use the same contract", it implies §4.1's read rule (line 138): "never a block that is itself partly written".
- After a take-over the channel opens once `END_USER_RECOVERY` is answered. Until the kernel issues again what was in flight, a write that the lost instance applied in part sits on the image and is not in the new store's `busy` set. A `read` then sees it in part. Examples: a write-zeroes cut between two of its 1 MiB steps, or a write cut short by the kill.
- The store says so itself (`inplace.rs:3178` to `:3184`, `queued.rs:52`), and so did F5 of #195's review.
- The protocol's own reference states the promise without that limit: "no write is in them in part" (`crates/skyzfs-control/src/lib.rs:199` to `:203`).
- The risk today is low, since M3's reader reads a clone that nothing imports. But the text now allows any use beside an attachment.
- **Fix:** state the limit in §4.1 and in the protocol's documentation.
- **Certainty:** medium. This is from the code and its own documentation; it was not run.

**A3. Say what one call gives, and that nothing holds across calls.**

- One `read`, of at most 1 MiB, is its range at one instant between the kernel's requests, with each write either whole or absent. It includes:
  - writes received and executed but not yet acknowledged;
  - blocks of the open transaction group;
  - acknowledged writes that no flush has covered, so a power cut can take back what it returned.
- Two calls are two instants.
- **Scenario beside an imported pool:** read labels 0 and 1 at t1 and get uberblock *N*. Then read a block that *N* reaches at t2, after ZFS has freed and reused it (two groups of deferral, about 10 s). The reader now holds a tree that never existed on the volume. A backup made with `read`, or a hydration that reads, would be such a fuzzy copy.
- The read also runs on the queue's thread, one MiB at a turn, one connection at a time (`bins/skyzfsd/src/control.rs:23`). It suits small reads such as labels, not bulk copies of a live volume.
- **Fix:** say that the read is consistent only within one call, and that a consistent image of an attached pool is a cut (§5.2).
- **Certainty:** high.

**A4. Line 162 and the GUID tool.**

- Line 162 still lists "rewriting a clone's GUID (§5.4)" among the clients of the library interface, and now adds "A client that writes is exclusive with a kernel attachment".
- Until M5, §5.4 (line 382) and N4 of the M3 notes run the GUID tool against the clone's device node in a private mount namespace. That is through the kernel attachment.
- This is older than the commit, but the new sentence turns it into a rule that M3's flow appears to break.
- **Fix:** say that the writing client of the library interface is M5's, and that before M5 the tool writes through the device node.

### Nits

- bea3d29 was committed on 2026-12-02 at 19:45 UTC, yet it records "restated on 2026-12-03" and "M2 exited on 2026-12-03". The notes' last word, dated 2026-12-02, is that the user had been asked. If that date is a local one, say so.
- Line 506 cites "M2.T4: the round, the cause-separation round and the model against the daemon". Give the runs and the #190 comments, as M1's bullets do: 46790038133 and 46790041811; 46803689934 and 46803699993; 46825246498 and 46825235765.
- The parenthesis in the M2 row of the table now carries figures. They read better in the exit bullet, with the row keeping only the criterion and the date it was restated.

### What I checked and found sound

**e3be8ee**

- **It agrees with §5.4.** In §5.4 the agent reads the clone's labels while V2 is exposed as a block device and before the GUID tool runs. The old text ("exclusive with a kernel attachment") forbade that read. The new one allows it, and it resolves F6 of #195's review.
- **Within one instance the code keeps the promise:**
  - `read` is asked at the store's desk (`handler.rs` `read` → `Desk::read_now`), on the queue's thread, after the counts and before the uploader's call;
  - `read_volume` refuses a range past the end and any read of a failed volume;
  - it waits (`Ok(false)`) while a write on the I/O threads overlaps the range;
  - write-zeroes and the copies before overwriting run on the queue's thread itself;
  - so no write is seen in part, and every acknowledged write is on the image;
  - it reads the home image by direct I/O, as the kernel's reads do;
  - it changes no cut state, intent map or order, and it is not a flush.
- **No conflict with the start rules of §4.1.** The channel opens after `END_USER_RECOVERY`, so after the start's sync and cache drop, and never serves what a start may not serve.
- **The states of a device (§4.2):**
  - with no daemon there is no channel;
  - a take-over opens a new channel;
  - a failed volume refuses the read and its daemon exits;
  - a start without `--acknowledge-failure` serves nothing;
  - `detach` needs a stopped daemon.
- No contradiction with the implementation notes was found. They do not mention the exclusivity.

**bea3d29**

- Every other M2 criterion was carried over word for word; only the p99.9 sentence changed.
- **On amd64:**
  - Visibility and verification: the publish rig and the agent rig run node B's whole verifier on each published `snap/T` (refs, content, read-only import with `-m`, snapshot, mount, files, copies), and node B's controls are caught.
  - A rewind import with cuts held: `prewind`, `prewindf` and `prewindc`, and R-rewind.
  - The crash matrix of publish: the agent rig's `k` kill points and the publish rig's `pkill*` courses.
  - The agent's schedule, retention and lost-volume report. The failed-volume parts also ran on arm64.
- The M2.T4 figures quoted in §9 match the runs and the #190 comments, apart from the range of N1.

---
_Generated by [Claude Code](https://claude.ai/code)_
