# Design review: the M3.1c rulings (descent, base advance, the stop, every present block)

**Subject.** `docs/skyzfs-m3-notes.md` at `zfs-topology` b557b74, the tip when read. The section under review is "M3.1c: rulings on the coding session's three questions" (lines 530-540), read with the amendments at lines 510-519 and the M3.1c section at line 523. I formed a view from design §4.1, §5.1 to §5.3 and the code at b557b74 before reading the rulings. No M3.1c code exists yet, so the rulings are judged against the code they will sit on: the uploader, its judge, the engine, the lease, the present map and the fetcher.

**Verdict.** The rulings cannot be accepted as written. Two findings block.

1. The descent walk cannot show what it is meant to show: that every commit between the base and head was made from this image. The gap is wider than "another holder", and it ends in silent corruption, not a refusal. It is the same holder after a node is restored from a VM snapshot or a backup, and it is any other holder. The corruption reaches the bucket's head first, and then, because the base advances (Q2), the live pool on the node.
2. "Written with the map's next sync", together with the cap of 4096 commits, turns an ordinary crash into a permanent stop of uploads. Under the present code the header naming the base is never synced while the working set is warm.

Both have one cheap fix: an exact base record in place of the walk (below).

The base advance itself is sound for this image's own history, at every crash point. "Every present block" agrees with the code, and so does the stop state with status version 23.

## Blocking

### 1. The walk cannot tell "this volume's own commits" from a history this image did not make (lines 516, 532 and 534)

**The rule.** "The head descends from the base when the head is the row's commit [...] and walking the parents from the head reaches the base with every commit on the way a `Flush` commit of this volume's id". The present delta is then committed onto head. Q2 then advances the base to the result. That is valid only if every block that is absent here holds the same content in the base and in head. That holds when every commit on the walk was made from this image. The walk checks the kind of each commit and its volume id, and neither one identifies an image.

**Failing scenario (no second holder, no M3.8):**

1. Node A serves `cache` volume V. Its present map's base is X, and it uploads cuts Y1 ... Yn on top of X.
2. A's VM is rolled back to a snapshot taken when the on-disk base was X. This is a node restored after a bad upgrade, or from a backup.
3. A starts. The holder is the same (same host name and machine id). `lease::acquire` renews the row for the same holder at the same epoch (`crates/skynbd-refs/src/lib.rs` 124-144). So the lease takes no notice.
4. A's intent map is self-consistent, so it is trusted, but it names an older cut than the row does. The judge answers `NotTheBase`, which is a mismatch.
5. The walk runs from head Yn back to X. Every commit on it is a `Flush` of V's id, so the head "descends".
6. A commits every present block of its old image onto Yn.
   - Blocks that Y1 ... Yn wrote and that A's old image has absent keep the newer content.
   - Blocks the old pool's tree still references, which the newer history freed and then reused, now hold the newer history's bytes.
   - The committed pool is two histories merged block by block. ZFS sees checksum errors on the next import or scrub of it: node B, a restore, every snapshot published from it.
7. Q2 moves A's base to that commit. A's live pool, which was healthy, now fetches absent blocks from the merged commit and reads the newer history's bytes where its own tree expects X's. The pool's data is corrupted, though no write touched it.

**What M2 does with the same events:** on a `complete` volume they end in a whole upload of the old image onto head (judge rule 2, `crates/skyzfs-upload/src/check.rs` 87-89 and 123-129). Head then holds a consistent pool. M3.1c is the first rule under which a mismatch can commit a pool that never existed.

**Other routes to the same merge:**

- **Another holder.** B took the lease while A's had expired, committed, and released it. A takes the lease back at a new epoch, and the walk runs through B's commits.
- **A copied volume directory, or a cloned VM** with the same host name and machine id. `serve.rs` 811-823 already says the lease "cannot tell two daemons of one name apart".
- **A `Flush` commit made with no lease** (epoch 0) by any other engine writer.

**What is wrong in the ruling's text:** "a `Flush` of another holder of the same volume's lease is not told apart", and "The epoch is not used". The code tells other holders apart today:

- Every commit records its writer's lease epoch (`Commit::epoch`, `crates/skynbd-format/src/lib.rs` 136-143).
- The uploader's engine stamps the epoch it holds (`engine_config(epoch)`, `bins/skyzfsd/src/upload.rs` 143-151).
- The commit lands only through `ActingRefStore`, which is fenced on holder and epoch (`maker`, `upload.rs` 896-909).
- `acquire` keeps an epoch only for the same holder, and bumps it for any other. So an epoch names one holder's tenure.

Requiring every commit on the walk to carry the epoch this daemon holds would close the other-holder and epoch-0 routes now, at the cost of one comparison per commit. Its only false stop is a lease that went to another holder and came back with no commit made in between. That case should stop anyway. The epoch does not close the same-holder routes (VM rollback, cloned VM).

**Is it guarded by the lease?** No. The lease orders writers: a commit made under an epoch that is not the row's lands nothing. In every scenario above, the daemon that merges holds the lease legitimately.

**Severity.** Silent at the daemon: the upload succeeds and the status reports nothing. Detected only later, as ZFS checksum errors, and by then in object storage and in the live pool.

**Certainty:**

- High on the mechanism, and on the code facts (epoch, lease, fence, M2's rule 2).
- Medium on how often it happens: a VM rollback or restore of a node is an ordinary operation, and the other routes need an operator.

**Change:** make descent exact rather than inferred. Either of these:

- **(a) A base record that names the commit about to land.** Before the swap, the present map records, synced: "base X; pending the cut (state, number, group) committed onto X". The row names the same cut identity and moves atomically with head (`commit_naming`, `remote.rs` 291-307). After the swap, the base becomes that commit.
  - Descent is then exact: head is the base, or head is the row's commit, the row names the pending cut, and head's parent is the base.
  - Anything else was not made from this image, so the uploader stops.
  - This needs no walk, no cap and no history (finding N-1). It closes every route above, the same-holder ones included.
  - It costs one header write and sync per commit, seconds apart.
- **(b) The `cache` counterpart of a whole cut.** Commit the base's tree with every present block written over it, with head as the parent and the swap on head. That is the local volume exactly, whatever head holds. It is M2's whole-upload behaviour (the lease holder's image replaces head), and it leaves only Q5's stop: head that is not the row's commit, which M2 has too.
  - It needs an engine call that builds the tree at a commit other than the one it swaps from. The format does not change.

At the least, if the walk stays, check the epoch, and say in the notes that the same-holder routes remain open.

### 2. The base may never reach the disk, so a crash can end uploads for good at the cap (line 534)

**The rule.** The base becomes the new commit, "written with the map's next sync". Past 4096 commits, uploads stop "as for a head that does not descend", and "a restart judges again at its next cut" (line 536).

**What the code does with that.** While the store serves, the map is written and synced only when a flush covered tentative bits. `cache_image_synced` returns early when it covered none (`crates/skyzfs-local/src/inplace/cache.rs` 573-585). A write into a present block sets no mark. So a header made dirty by a base change is not written until some flush covers a new mark: a write into an absent block, or a fill.

**Failing scenario:**

1. A `cache` volume has a warm working set. Its writes land on present blocks, which happens once the pool's free space it uses has all been written once, and its reads hit.
2. Cuts commit every few seconds, and the base advances in memory each time. The map is never synced.
3. A kill or a power cut comes more than 4096 commits later: about 5.7 hours at one cut every 5 s.
4. The next start reads the on-disk base, which is more than 4096 commits behind head. Uploads stop.
5. The restart judges the same way and stops again. Nothing defines an operator's action (line 516: "an operator acts").
6. Eviction stops too, so the bound fills and writes are held without limit (N3). The volume did nothing wrong.

**Certainty:**

- High on the present code.
- Medium that M3.1c would keep it: "with the map's next sync" reads as joining the next sync of the map, and that sync waits for a flush that covers a new mark.

**Change:**

- Write and sync the header after each commit, on the helper and apart from the flushes. With fix 1(a), that write comes before the commit, and the cap disappears.
- If a walk survives for any reason, sync the header at least well inside the cap.

## Not blocking

### N-1. The walk reads history that garbage collection does not keep (line 532)

- GC keeps the closure of each commit a ref names (`Engine::gc`, `crates/skynbd-engine/src/lib.rs` 1272).
- A commit's closure does not include its parent (`maintenance::closure`, "One commit's reachable closure"; `parent` is not followed).
- So one GC run, which is M4's and is called nowhere today, removes every commit object between head and the base. The walk then meets a commit that is not there, and the ruling does not say what follows.
- The base itself must also be kept from GC: the earlier review's N-1. With Q2 the on-disk base can be thousands of commits old.
- Fix 1(a) needs no history.
- **Certainty:** high on the engine.

### N-2. A new base for every commit discards the fetcher's tree (line 534)

- `Fetch::set_base` puts a new engine cell in place for each new commit (`crates/skyzfs-fetch/src/lib.rs` 156-170 and 372-377).
- An engine opened at a commit materialises its shards lazily, one GET per node of a shard's subtree. The fetcher opens with the emap off (`lib.rs` 279-300).
- If M3.1c tells the fetcher every new base, then after each commit the first miss in each shard walks that shard's subtree again. That adds GETs and latency to misses at the cadence of the cuts.
- Before eviction exists the base need not move for reads: an absent block holds the same content in every commit of this image's own history.
- **Options:** keep the fetcher's base until eviction needs a newer one, or share materialised shards between bases by their root hash, since untouched shards are shared by hash.
- **Certainty:** high on the code; the cost is not measured.

### N-3. Eviction after a restart runs before anything has judged (line 536)

- "Eviction stops" is a flag held in memory, and "a restart judges again at its next cut".
- Between a restart and that cut, eviction runs against the synced base. An idle volume may make no cut for a long time.
- Eviction against the base is correct locally. But if head was moved away from it (an operator's rollback), nothing keeps the base from GC. Evicted blocks whose only copy is in the base are then lost at the next GC.
- **Fix:** judge head against the base at the start before eviction resumes, or pin the base (the earlier N-1).
- **Certainty:** medium. It matters only from M3.8 and M4 on.

### N-4. "Every present block" re-uploads fills (line 538)

- The rule agrees with the code. `abandon_all_cuts` makes the next cut whole (`inplace.rs`, "every held cut is abandoned [...] and the next cut holds the whole volume"). On `cache`, a whole cut filtered by presence is every present block.
- The ruling's reason is right too: a mismatch says the intent map's account is not known to hold.
- **The cost:** present blocks include fills, which equal the base. A mismatch therefore uploads up to the whole bound, much of it base content.
- With fix 1(a) the delta could be the blocks written since the base, from a durable "written since the base" bit. That is not needed now.
- **Certainty:** high.

### N-5. The stop names no way out (lines 516 and 536)

- After a stop, eviction stops and the bound fills (N3), so the pool's writes are held for good until "an operator acts".
- The notes should say what the operator does. With fix 1(b) there is always a correct upload, so the only stop left is Q5's, as in M2.
- If the stop stays, name the command. For example: upload the base's tree with the present blocks onto head, or fetch every absent block and upload the volume whole.

## Nits

- **"`flush_seq` gives the distance before any read" (line 532).** It needs the head's and the base's commits, which is two reads before the walk. It is exact along a parent chain (`flush_seq: parent + 1`, `lib.rs` 1845), and a head whose `flush_seq` is below the base's is refused at once.
- **The crash point "before/after the row" does not exist for this uploader.** Head and the row move in one transaction (`commit_naming` with the row's `MetaCas`, `remote.rs` 291-307). Another writer can move head without the row, and Q5 covers that.

## Checked and found sound

**Q2's base advance against this image's own history, at every crash point.** Here X is the on-disk base and Z the cut's commit.

| Crash point | What the next start finds | Why it is safe |
|---|---|---|
| Before the commit | Head is unchanged. The cut is offered again (same boot), or there is a mismatch and a present delta onto head after a walk that reaches X. | Nothing landed. |
| After the commit, before the base is written | Base X, head Z. In the same boot the check finds the cut committed (the row names it), and the base advances then. After a power cut the intent map may name the older cut (Q8): a mismatch, and the walk reaches X through Z. | |
| After the header write, before its sync | A kill leaves Z on the device. A power cut leaves X or Z. | Either one is safe. |
| After the sync | Z. | |

In every case a block absent here holds the same content in X and in Z. A `cache` cut uploads only present blocks. Committed blocks were made firm by the flush that marked their cut, so they survive a power cut. No block of a held cut is evicted. Commit, then base, is the right order.

**A fetch that ends against its own base** (#203's decision) is safe before eviction exists, for the same reason.

**The amendments at lines 514 and 515 match the code:**

- `write_present` writes and syncs the slot pages, then the header (`cache.rs` 713-746).
- An open that acknowledges a failure writes the null boot (`PresentMap::distrust`, `take_up_marks`).

**The M3.1c section (line 523) matches the code:**

- `serve` refuses `--hold-cuts` and an uploading remote for a `cache` volume (`serve.rs` 926), and its channel refuses the cut commands (`serve.rs` 1138).
- `the_copies_refuse_an_absent_block` exists (`tests/cache.rs` 827).

**The stop state in status version 23** fits the file:

- The current version is 22 (M3.1b; `status.rs` 252).
- The upload already carries a state, what the last check found, and a reason.

**"A clone's first base is its own Import commit"** matches `clone_volume` (an `Import` commit with no parent, head at creation), and fits Q1's "with no row, is the base".

---
_Generated by [Claude Code](https://claude.ai/code)_
