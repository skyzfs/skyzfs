# M4.2 Discard tracking: plan

Plan only, for the reviewer's vet before any code (`docs/skyzfs-m4-notes.md`, "M4.2 Discard tracking", Phase 1; design §4.1, §5.2, §5.3). Written 2026-12-15 against `main` at 4c5cd234. Points marked **(check at code)** are assumptions to confirm before the first commit.

## What the daemon must know about a discard

Today a discard changes nothing locally and is not noted (`inplace.rs`, `Op::Discard`; `state.rs`, "A discard is not noted"): a cut carries a discarded block with the content it had, which §4.1's rule R6 allows and which costs bytes (the efficiency criterion's L counts only live blocks).

M4.2 notes it. The rule, in the words of §4.1 and the notes' row: **a discarded block goes into the next cut as a hole with no content (a zero extent), a write after the discard always wins, and a crash may forget a discard.**

The state.rs comment names the trap: a noted discard "would need either a copy before it or one more bit a block". The existing changed-block bit cannot be set by a discard: a held cut's copies are made **at the first change of a block after the newest cut's instant, found by that bit**, and a discard changes no content, so a bit set by a discard would make a later write skip the copy a held cut still needs. So the plan takes the second option:

- **A discard bit per block, in the open map and in each held cut's map** (`D`, beside the changed bit `C`), 1 bit a block: for a volume of N blocks, up to 4 maps (the open and the three held) of N/8 bytes each; 64 GiB is 2 MiB a map.
- A discard of an aligned range sets `D` for its blocks in the open map. It sets no `C` bit and makes no copy, and changes no content (R6 still lets a read return the old content). **`D` is set on the request queue's thread, in arrival order** (the thread that sets `C` for writes), so a discard that arrives after a flush that is waiting for its cut's freeze belongs to the next cut, never the one being frozen.
- **A write or a write-zeroes of a block clears its `D` in the open map**, before the write begins, in the same step that sets `C`. A write wins over an earlier discard in the same epoch; a discard after a write in the epoch wins (`D` set, `C` set, the block is a hole).
- **A freeze** hands the open map's `D` to the new cut with its `C`, as the state's one store does for `C` today **(check at code: whether `D` can ride in the same word swap or needs the state's region)**.
- **What a cut reads:** a block with `D` set in the cut's map reads as zeros (`Read::Zero`, the mechanism M2.4e built for the image's holes), whatever the image holds. **Copies stay decided by `C` alone** (the zero-copy idea of the first draft is dropped, see Q3): a held cut still gets its copy of a `D` block at the block's first change, so a cut never reads `Read::Image` for a block whose content changed after the cut's instant, whether or not `D` survived a restart.
- **The upload's block list is `C` union `D`**: a `D` block outside `C` is not read and not sent, it is written to the commit as a zero extent (a hole), so the tree diff supersedes the old content. Node B reads zeros for it.
- **When a map is handed on, `D` goes with a rule, not a copy.** `give()` in `state.rs` passes a donor cut's map to an heir (the next newer cut) when the donor ends. The heir's `D` is `D_heir | (D_donor & !C_heir)`: a donor's discard still stands for a block the heir did not change, and a block the heir changed (its `C` set) was written after the discard, so the donor's `D` must not make it a hole in the heir. Without the mask an heir would carry zeros for a block rewritten after the discard (the hazard H below). One test for each of the four paths that take a map (freeze into the open map's successor, release of a cut, replacement of a cut by a newer one, abandonment at the bound), each with the heir having `C` set and `D` clear for the block, and a plant that drops the mask.
- **A rewind clears `D`.** A `-T` rewind (design §5.2, the start that opens the pool as an earlier uberblock) can take the pool back past a trim: the rewound pool needs blocks that were trimmed (their content still on the volume, because a discard changes nothing locally) and a cut that held a zero extent for them would be a wrong pool. When the daemon sees a rewind (the start's take-over rule that already notes one), **every `D` bit is cleared and the volume counts as changed** for that cut, so its blocks carry their content. Safe over small: a wrong cut is data loss, a larger one is bytes. A rig recording shows it (below).
- **`D` is in memory only.** It is not written to the intent map or the cut state's region. A restart takes a held cut up with its `C` map and **no `D`**: its blocks carry their content again, which is correct and only larger ("a crash may forget one"). Said in the notes and in `status`'s help.

### What the rule does not do

- No local effect: reads of a discarded block return what the image holds until it is written (R6); the hole exists in the upload only.
- No effect on `cache` volumes' eviction or the present map (a discarded block stays present). A hole carried to a cut from a block the cache holds absent (`cache`, an absent block never read) is a **Question** below.
- Sub-block or unaligned discards do not occur (§4.1: aligned ranges). The page-size audit's write units (M3.9) do not change the bit's granularity: a write that covers a unit clears `D` for each 4 KiB block it covers.

### Why it is safe against the pool (§5.2)

ZFS trims a block only after the txg that freed it has finished writing its uberblocks and the flush behind them, so no uberblock the cut opens as reaches a block trimmed before the cut (§5.2: "Nothing that uberblock N can reach is ... discarded before the cut"). A discard that arrives after the cut's instant belongs to the next epoch. The vet should check this against the rewind rule (a cut that must open as an earlier uberblock than its own).

**Hazard H, used below:** a cut that carries a zero extent for a block whose content the pool still needs (a block written after the discard, or needed by a rewound pool).

## Tests first (each with a planted defect it catches)

1. **Store, `inplace/tests/cuts.rs` and `state/tests.rs`:**
   - discard then freeze: the cut reads zeros for the block and the upload's list carries it as a zero extent with no read of the image (plant: `D` not frozen with the cut);
   - **write after discard clears `D`: the cut reads the written bytes** (plant: a write does not clear `D`: the catastrophic one, the cut would carry zeros for data written after the discard);
   - discard after a write in one epoch: a hole; discard, write, discard: a hole; write, discard, write: the last write's bytes;
   - **a held cut with `D` for a block, then a write to it: the copy is made as for any block** (copies by `C` only) and the cut still reads zeros through its `D`; after a restart the cut has no `D` and reads the copy, never the image (plant: a copy skipped for a `D` block, so a restart reads post-cut bytes);
   - the four hand-over paths of `give()` (above), with the plant that drops `!C_heir`;
   - a rewind (a start the daemon takes as one) clears every `D` and counts the volume as changed (plant: `D` kept across a rewind);
   - a crash (a restart that takes the cut up): the cut carries content, no `D` (plant: `D` persisted wrongly, a hole without its bit);
   - a discard that arrives after a waiting flush belongs to the next cut (plant: `D` set off the queue's thread, in the frozen map);
   - a discard of a range that crosses chunk and map-word boundaries; a discard of the last block; a discard on a read-only target (still refused as today);
   - the counters (below).
2. **The model and the contract suite** (`skyzfs-blk`): discard cases still pass R6; the model's cut-checker accepts a cut that holds zeros for a discarded block and refuses one that holds zeros for a block written after the discard.
3. **Upload** (`skyzfs-upload`): a cut with `D\C` blocks commits with those blocks as zero extents, the tree diff shows them as holes, the counters (below) count them, bytes PUT fall by their size (M4.1's counters); a commit whose `D` block is later written is not affected.
4. **Rigs (testing's, existing and new).** Only the rigs that see `D` can catch hazard H: **the cut rig on the daemon** (`skyzfs-cut-daemon.yml`, which holds each written cut block by block against the content rebuilt from the request log) and **the node B rig** (which reads the cut back from the bucket and compares files and every copy of every block). The replay and daemon rigs cut below the daemon's upload and cannot see a cut's holes; they only show that nothing else broke. New for M4.2:
   - recordings that discard and rewrite (`autotrim` on, a trim of freed blocks then a reuse of them), and **one that rewinds past a trim** (`-T` to an earlier group after the trim) and shows node B reading a whole pool;
   - **controls (plants of the daemon's test hooks, each must be CAUGHT):** `discard-keeps-on-write` (a write does not clear `D`), `give-no-mask` (the heir takes the donor's `D` whole), `rewind-keeps-d`; the cut rig's `held_content` check and the node B rig's digest stage must fail each, and `EXPECTED` tables pin them;
   - **M4.T0b's harness with `autotrim=on` and off** (below).

## Status and how the harness sees it

One status bump, **30**: length **2040 bytes** (29's 2016 plus three appended 8-byte slots; the fourth key takes the reserved slot at offset 1936), **(check at code against `status.rs`)**. Four keys, all counters since the start:
- `discard_ops`: discards the store applied (ranges); `discard_blocks`: blocks noted `D` (before write-clears);
- `upload_discard_holes_saved`: blocks of committed cuts that were **not in `C`** and went as a hole because of a discard: no read and no bytes (the saving);
- `upload_discard_holes_changed`: blocks that were in `C` **and** `D` (a block written, then discarded, in the epoch): they went as a hole too, but the volume had the changes anyway; they show the discard's work and save the PUT of the content only. The existing `upload_zero_blocks` is the image's holes and zero writes; the three stay apart.

(One key in the slot at 1936, three appended; the exact order is fixed at code and the table in `status.rs` is the one place.) M4.1's table gets the entries, so they appear as `skyzfs_discard_ops_total{volume}` and so on with no new code in the endpoint.

**What the harness may expect.** ZFS trims a freed block only after its txg has synced and a further 32 groups have passed (design §5.2: "2+32 groups late"), so trims reach the volume well after the writes that freed the space, and a cut's `D` blocks lag the freeing. **The ratio ΣU/ΣL does not fall at once** with `autotrim=on`; it falls over the groups after the frees. **Gate G6 decides on the `autotrim=on` arm**, run long enough (more than 34 groups after the workload's last free) and against the `autotrim=off` arm as the baseline: `upload_discard_holes_saved` rises by about the bytes ZFS trimmed that no later write reused; with `autotrim=off` all four stay 0. The efficiency figure is read as before from M4.1's cumulative counters against L from `zdb`.

## Questions (reasoned recommendation first)

1. **Q5, should the agent check `autotrim=on` on a pool it publishes?** **Recommendation: no refusal, a notice.** The agent has no pool-create command and a pool without `autotrim` is valid, only larger to upload. `skyzfs-agent` prints one line at its first round if `autotrim` is off, and the harness sets it on. Option: refuse to publish (too strong).
2. **Absent blocks of a `cache` volume.** A discard of a block the cache holds absent: noting `D` for it makes the cut a hole for a block never fetched, which is right (no content needed) and saves the fetch. **Recommendation: note it the same way**; the present map is untouched. Option: ignore discards of absent blocks in this package.
3. **Zero-copy for `D` blocks:** **Decision: no** (review B2). A cut that skipped the copy for a `D` block would, after a restart that forgets `D`, read the image's bytes written after the cut's instant. Copies are decided by `C` only.
4. **Persisting `D`** across a restart would keep holes for a held cut taken up in another boot. **Recommendation: no** (§4.1 allows forgetting, and the loss is bytes, not correctness, because copies stay decided by `C`); revisit only if the harness shows restarts costing real bytes.

## Out of scope

Live-only upload (M4.3), garbage collection, encryption; any local effect of a discard (punching the image); persisted `D`; discards for blocks inside an in-flight cut's upload already read.
