# M4.2 Discard tracking: plan

Plan only, for the reviewer's vet before any code (`docs/skyzfs-m4-notes.md`, "M4.2 Discard tracking", Phase 1; design §4.1, §5.2, §5.3). Written 2026-12-15 against `main` at 4c5cd234. Points marked **(check at code)** are assumptions to confirm before the first commit.

## What the daemon must know about a discard

Today a discard changes nothing locally and is not noted (`inplace.rs`, `Op::Discard`; `state.rs`, "A discard is not noted"): a cut carries a discarded block with the content it had, which §4.1's rule R6 allows and which costs bytes (the efficiency criterion's L counts only live blocks).

M4.2 notes it. The rule, in the words of §4.1 and the notes' row: **a discarded block goes into the next cut as a hole with no content (a zero extent), a write after the discard always wins, and a crash may forget a discard.**

The state.rs comment names the trap: a noted discard "would need either a copy before it or one more bit a block". The existing changed-block bit cannot be set by a discard: a held cut's copies are made **at the first change of a block after the newest cut's instant, found by that bit**, and a discard changes no content, so a bit set by a discard would make a later write skip the copy a held cut still needs. So the plan takes the second option:

- **A discard bit per block, in the open map and in each held cut's map** (`D`, beside the changed bit `C`), 1 bit a block: for a volume of N blocks, up to 4 maps (the open and the three held) of N/8 bytes each; 64 GiB is 2 MiB a map.
- A discard of an aligned range sets `D` for its blocks in the open map. It sets no `C` bit and makes no copy, and changes no content (R6 still lets a read return the old content).
- **A write or a write-zeroes of a block clears its `D` in the open map**, before the write begins, in the same step that sets `C`. A write wins over an earlier discard in the same epoch; a discard after a write in the epoch wins (`D` set, `C` set, the block is a hole).
- **A freeze** hands the open map's `D` to the new cut with its `C`, as the state's one store does for `C` today **(check at code: whether `D` can ride in the same word swap or needs the state's region)**.
- **What a cut reads:** a block with `D` set in the cut's map reads as zeros (`Read::Zero`, the mechanism M2.4e built for the image's holes), whatever the image holds, and **needs no copy**: a held cut that reads a `D` block never reads the block's content, so a later write to it makes no copy for that cut. (An optimisation, pinned by a test, and safe to skip in the first commit if it complicates the copy planner.)
- **The upload's block list is `C` union `D`**: a `D` block outside `C` is not read and not sent, it is written to the commit as a zero extent (a hole), so the tree diff supersedes the old content. Node B reads zeros for it.
- **`D` is in memory only.** It is not written to the intent map or the cut state's region. A restart takes a held cut up with its `C` map and **no `D`**: its blocks carry their content again, which is correct and only larger ("a crash may forget one"). Said in the notes and in `status`'s help.

### What the rule does not do

- No local effect: reads of a discarded block return what the image holds until it is written (R6); the hole exists in the upload only.
- No effect on `cache` volumes' eviction or the present map (a discarded block stays present). A hole carried to a cut from a block the cache holds absent (`cache`, an absent block never read) is a **Question** below.
- Sub-block or unaligned discards do not occur (§4.1: aligned ranges). The page-size audit's write units (M3.9) do not change the bit's granularity: a write that covers a unit clears `D` for each 4 KiB block it covers.

### Why it is safe against the pool (§5.2)

ZFS trims a block only after the txg that freed it has finished writing its uberblocks and the flush behind them, so no uberblock the cut opens as reaches a block trimmed before the cut (§5.2: "Nothing that uberblock N can reach is ... discarded before the cut"). A discard that arrives after the cut's instant belongs to the next epoch. The vet should check this against the rewind rule (a cut that must open as an earlier uberblock than its own).

## Tests first (each with a planted defect it catches)

1. **Store, `inplace/tests/cuts.rs` and `state/tests.rs`:**
   - discard then freeze: the cut reads zeros for the block and the upload's list carries it as a zero extent with no read of the image (plant: `D` not frozen with the cut);
   - **write after discard clears `D`: the cut reads the written bytes** (plant: a write does not clear `D`: the catastrophic one, the cut would carry zeros for data written after the discard);
   - discard after a write in one epoch: a hole; discard, write, discard: a hole; write, discard, write: the last write's bytes;
   - **a held cut that reads a `D` block, then a write to it: no copy is made for that cut** and the cut still reads zeros; a held cut that does not have `D` for it still gets its copy (plant: `D` sets `C`, so the later write skips a needed copy and the older cut reads the wrong bytes);
   - a crash (a restart that takes the cut up): the cut carries content, no `D` (plant: `D` persisted wrongly, a hole without its bit);
   - a discard of a range that crosses chunk and map-word boundaries; a discard of the last block; a discard on a read-only target (still refused as today);
   - the counters (below).
2. **The model and the contract suite** (`skyzfs-blk`): discard cases still pass R6; the model's cut-checker accepts a cut that holds zeros for a discarded block and refuses one that holds zeros for a block written after the discard.
3. **Upload** (`skyzfs-upload`): a cut with `D\C` blocks commits with those blocks as zero extents, the tree diff shows them as holes, `upload_discard_holes` (below) counts them, bytes PUT fall by their size (M4.1's counters); a commit whose `D` block is later written is not affected.
4. **Rigs (testing's, existing and new):** the cut rig's `autotrim` and `edges` recordings (node B reads zeros for a trimmed block; every cut is still a whole pool); the replay rig's "what `fsync` promised" check (a hole never holds back data written after a discard); the daemon rig's discard checks; **M4.T0b's harness with `autotrim=on` and off** (below).

## Status and how the harness sees it

One status bump, **30** (to be confirmed against the lengths in `status.rs` at code time; 29 is 2016 bytes, offset 1936 is a reserved slot that this version may use), three keys, all counters since the start:
- `discard_ops`: discards the store applied (ranges), `discard_blocks`: blocks noted `D` (before write-clears),
- `upload_discard_holes`: blocks of committed cuts carried as holes because of a discard (the existing `upload_zero_blocks` is the image's holes and zero writes; the two stay apart).

M4.1's table in `status.rs` gets the three entries, so they appear as `skyzfs_discard_ops_total{volume}` and so on with no new code in the endpoint. **In the efficiency harness (M4.T0b)** the figure is read as before, from M4.1's cumulative counters (`committed_bytes_*` differences over K cuts) against L from `zdb`; the three new keys explain a change: with `autotrim=on` the ratio ΣU/ΣL should fall and `upload_discard_holes` should rise by about the freed bytes ZFS trimmed; with `autotrim=off` they stay 0 and the ratio is the baseline. Gate G6 reads the two ratios.

## Questions (reasoned recommendation first)

1. **Q5, should the agent check `autotrim=on` on a pool it publishes?** **Recommendation: no refusal, a notice.** The agent has no pool-create command and a pool without `autotrim` is valid, only larger to upload. `skyzfs-agent` prints one line at its first round if `autotrim` is off, and the harness sets it on. Option: refuse to publish (too strong).
2. **Absent blocks of a `cache` volume.** A discard of a block the cache holds absent: noting `D` for it makes the cut a hole for a block never fetched, which is right (no content needed) and saves the fetch. **Recommendation: note it the same way**; the present map is untouched. Option: ignore discards of absent blocks in this package.
3. **Zero-copy for `D` blocks** (the optimisation above): **Recommendation: build it in the first commit only if the copy planner stays simple; otherwise a follow-up.**
4. **Persisting `D`** across a restart would keep holes for a held cut taken up in another boot. **Recommendation: no** (§4.1 allows forgetting, and the loss is bytes, not correctness); revisit only if the harness shows restarts costing real bytes.

## Out of scope

Live-only upload (M4.3), garbage collection, encryption; any local effect of a discard (punching the image); persisted `D`; discards for blocks inside an in-flight cut's upload already read.
