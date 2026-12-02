## Review of #198 (M3.1a: the present map of a `cache` volume) at a88d0b6

Reviewed as `83d8c34..a88d0b6`, this package's own diff.

**Verdict: not yet.** F1, F2 and F3 block the merge.

- All three are in the start's handling of the map. Each comes from a death, a refusal or a power cut at a step of a start. Acceptance criterion 4 ("a power cut at each step on the simulated disk") is about such steps, and no test reaches them.
- Each has a small fix, and the candidate fixes for F2 and F3 were tried as plants (below).
- F1's fix touches the start protocol and B1, so the lead should choose its form.
- F4 is a cost defect that must be fixed before M3.1b, but it does not block this package. F5 to F7 are gaps in the tests, and the rest are nits.

The order on the write and flush path, which the description asks about first, held up: I found nothing wrong there (see "Where I found nothing").

I formed a view from the diff and the design (design §4.1, §5.1; the M3 notes N1, N2 and the amendments B1 to B4) before reading the description. The probes and plants below were made in a scratch worktree, one at a time, and reverted. Nothing from them is pushed.

### Findings, most severe first

**F1 (defect, blocks the merge). An acknowledging start's distrust of the tentative marks is not durable before the marker is removed. A start that dies or is refused after the open leaves the next start trusting them.**

- **Where.**
  - The open removes the store's marker: `crates/skyzfs-local/src/inplace/start.rs:676-683`.
  - The lifecycle removes the failure note right after the open: `crates/skyzfs-ublk/src/lifecycle.rs:695` (`volume.open(held, acknowledging.is_some())`) and `:737`.
  - The marks are taken up later, in the start: `inplace.rs:1279` calls `take_up_marks`, which deallocates the dropped runs at `cache.rs:556`.
  - The cleared bits reach the map only in `write_present` (`cache.rs:573-588`). That runs at `inplace.rs:1301`, after the start's sync of the image (`:1283`) and `check_direct_io` (`:1298`).
- **Scenario.**
  1. A write into absent block X returns and is acknowledged. Its tentative mark's page is written.
  2. A flush's image sync fails. This is the case the description's conservative reading 2 is for: the failed sync may drop X's data. The volume fails and the marker is written.
  3. The operator acknowledges. The open removes the marker, and the lifecycle removes the note.
  4. The start then dies (`kill -9`, OOM) anywhere between the open and `write_present`'s sync. Or it is refused there by:
     - a deallocation error (the description's reading 3);
     - a failed write or sync of the map.

     A failed sync of the image at the start is not on this list, since it writes the marker again (`FailedStart`) where the disk lets it.
  5. The next start has no marker and no note, so the lifecycle starts it without acknowledging. Same boot, trusted: `SameBoot`. X is made firm and read from the image, which holds neither the base nor the write.
- **Probes** (store tests on the simulated disk, in the shape of `tests/cache.rs`, not committed). Block 3: the base's byte is `0xf9`, the write's `0x33`.
  - **B.** The acknowledging start is halted after k writes and syncs (`halt_after(k)`). The next start is plain, as the lifecycle makes it. The output:
    - k = 0 to 2: refused before the marker is removed. The next start acknowledges, `taken=OtherBoot(1)`, and block 3 reads `0xf9`.
    - At these k the next start is plain, `taken=SameBoot`, and block 3 reads `0x00`:
      - k = 3: `deallocating dropped blocks: injected halt error`;
      - k = 4: `the volume has failed`. The halt fails the start's sync, and the marker cannot be written: a death at that point;
      - k = 5 and 6: `writing the present map: injected halt error`.
    - k = 7 and 8: fine.

    At k = 3 nothing was deallocated. The `0x00` is the image's content from before the write, which the failed sync left: exactly what reading 2 is meant to prevent.
  - **D** (deterministic, the plainest). An acknowledging open (`opened(&disk, true, io)`), dropped before its start, as a `kill -9` between the open and the start leaves it. Then a plain start: `open, then a death: taken=SameBoot block 3: 0x00 ok=false`.
  - **C** (deterministic, no death). The acknowledging start is refused at `check_direct_io` (the simulated disk offers no direct I/O for that one start). Then a plain start: `taken=SameBoot block 3: 0x00 ok=false`.
- **Why the tests miss it.** The failed-sync ending of `cache_holds` makes one acknowledging start and checks it. No test interrupts that start.
- **The window is known.** The lifecycle names it (`lifecycle.rs:700-706`): after an acknowledging open, "the next start serves without --acknowledge-failure … and the open's new start token makes the next cut whole". The cut state is covered by that token. B1 keeps the token "for the cut state only", and nothing covers the map.
- **Fix: two forms, for the lead.**
  - (a) In the open, before the marker is removed, when the volume is marked and the open acknowledges, make the distrust durable in the map. Either clear the tentative bits, or write a header whose boot matches no boot; then sync. The deallocation can wait for the start, or be skipped, since only space is at stake once the bits are clear. A header that names no boot keeps B1's letter ("the boot id alone decides"). Mind F3: the map must be synced as read before that write.
  - (b) Keep the marker and the note until `write_present` has synced. This changes design §4.1's "the marker is removed by an acknowledging open".

  With either, add tests of D's and B's shape: a death after the open, and at each step of an acknowledging start, then a plain start.
- **Also untrue as written** under this finding:
  - `StartError::Present`'s "The volume has not failed" (`inplace.rs:586-589`);
  - `take_up_marks`' "Only space is at stake" (`cache.rs:521-523`).
- **Certainty:** high. Reproduced, and C and D are deterministic. This agrees with vicaya's (Gemini) comment on `inplace.rs:1279`, and the probes add a reproduction.
- **On vicaya's `start.rs:771` (use `self.acknowledged`, "as `CutsAtStart` does at `:792`"): I disagree; keep the option.**
  - `:792` passes `self.options.acknowledge_failure` too, so the two agree today.
  - The lifecycle acknowledges on this boot's failure note, given the operator's flag (`lifecycle.rs:689-691`, `noted_failure`), whether or not the store's marker exists. A note without a marker is what a daemon that died after writing the note leaves, or one whose marker write failed. The failure was real, and the distrust is right there. `self.acknowledged` would trust those marks.
  - What vicaya describes, R9 lost on a healthy volume started with the flag by hand, is real but small, and the same as the cut state's today.

**F2 (defect, blocks the merge). In another boot's take-up, the header that names the new boot is written before the slot pages that clear the dropped marks, and nothing syncs in between. A start that dies or fails between them leaves the next start in that boot trusting the previous boot's tentative marks.**

- **Where.**
  - `take_up_as` (`present.rs:486-514`) sets `self.boot = now` and marks page 0 dirty.
  - `write_begin` (`present.rs:722-749`) writes the dirty pages in ascending order, "the header first".
  - `write_present` (`cache.rs:582`) writes them all, then syncs once.
  - `take_up_marks` has already deallocated the dropped runs (`cache.rs:556`).
- **Scenario.**
  1. In boot A, writes into absent blocks are acknowledged. Their tentative marks reach the map's file, since its pages are written by direct I/O. Their data does not: there is a power cut.
  2. In boot B, the start drops the marks and deallocates the blocks. It writes the header (boot B), then dies, or a write or sync of the map fails, before the slot pages are durable.
  3. The daemon starts again in boot B. The header names B, so the start returns `SameBoot`, trusts A's tentative marks and makes them firm. The blocks are then read from the image: zeros after the deallocation, or whatever the power cut left, where the base's data belongs.
- **N1** says of another boot: "any order is safe, since both states mean absent". That holds for the bits and the deallocation, but not for the header's boot. The boot record may be durable only after the clears it vouches for.
- **Probe A** (not committed):
  - The setup:
    - write blocks 3 and 300 in boot A;
    - kill, which keeps the map's page writes, as a power cut that kept them would;
    - start in boot B, halted after k writes and syncs;
    - start again in boot B.
  - The output: k = 6 (`writing the present map: injected halt error`) gives `taken=SameBoot`, and blocks 3 and 300 read `0x00`. The base is `0xf9`/`0xf1` and the writes were `0x33`/`0x30`. Every other k is fine.
  - The same after `power_cut(LoseAll)` is fine, since no tentative page survives that cut.
  - F3's probe shows it with a seeded power cut in place of the kill: boot B's start halted at k = 6 or 7, then a power cut, then a start in boot B. Blocks 3 and 300 read `0x00` on 4 of 48 seeds (12 reads).
- **Why the tests miss it.**
  - `present/model.rs`'s `Run::new` writes and syncs the take-up at once.
  - `check` takes up a map only in memory.
  - The cache test's restart is one start, never interrupted.
- **Fix.** In another boot, write the cleared slot pages and sync before the header names the new boot: page 0 last, after a sync. The deallocation may stay where it is. Until the header is durable, a start in this boot still finds the old boot and drops the marks again. The cost is one more sync of the map, at such a start only.
  - **Tried as a plant:** page 0 is held back in `write_present`, then written and synced after the other pages are written and synced.
  - Probe A then passed at every k: 34 block reads, all the base. At k = 7 and 8 the error is the header's write, and the next start still drops the marks, or finds them dropped.
  - `cargo test -p skyzfs-local --lib` gave 363 passed, 0 failed, 1 ignored.
- **Certainty:** high. Reproduced.

**F3 (defect, blocks the merge). A start can write a page of the map over that page's only durable copy. A power cut before the start's sync of the map, or a failed sync of it and then a power cut, leaves a page with no whole copy. Every later start is then refused, and the map cannot be rebuilt.**

- **Where.**
  - `PresentMap::read` (`present.rs:337-384`) takes the newest whole copy of each page and records it as the synced one (`:378-382`).
  - Its documentation names the condition for that: "the caller syncs the file before it relies on that (a page a dead instance wrote by direct I/O can still be in the device's cache)" (`:332-336`). No caller syncs it:
    - `read_present` (`start.rs:480-500`) only reads;
    - the start's sync at `inplace.rs:1283` syncs the image (`home`), not the map's file;
    - the first write of the map at a start is `write_present`'s, which writes, then syncs (`cache.rs:582-583`).
  - `target` (`present.rs:700-720`) avoids the copy recorded as synced, which is the newest one read. So it can choose the older copy, which is the only durable one.
  - The module's own rule (`present.rs:60-66`): a page cannot be allowed to tear, because a lost mark has no safe reading.
- **Scenario.**
  1. A `cache` volume after a flush: page 1's synced version is in copy 0. Writes into absent blocks mark them, and page 1's next versions go to copies 1 and 2, written by direct I/O and not synced.
  2. The daemon dies (`kill -9`). The device's cache still holds copies 1 and 2.
  3. The restart reads copy 2 as the newest and records it as synced. The start writes page 1: in the same boot to make the marks firm, in another to clear them. `target` avoids copy 2, which it takes for both the synced and the last-written copy, and picks the first of the others: copy 0, the only durable copy.
  4. The power is cut before `write_present`'s sync ends. Copy 0 is torn, and copies 1 and 2 were never durable.
  5. Every start since then: `no copy of page 1 of the present map is whole`. The firm marks of completed flushes go with the page, so the volume cannot be served again, by the module's own rule.
- **Probes** (not committed).
  - **E.** Blocks 3 and 300 are written in boot A, then the daemon is killed. A start, in boot A or in boot B, is halted after k writes and syncs. Then `power_cut(SeededCut::new(seed))`, 48 seeds, and a start in boot B.
    - 768 runs: 20 restarts refused with `no copy of page 1 of the present map is whole`.
    - Every refusal follows a first start halted between its write of the map and its sync (`writing the present map: injected halt error`): 10 at k = 5 in the same boot, and 10 at k = 7 in another.
    - The control has the same death and power cut with no start between them: 0 of 48 refused.
  - **E′.** The same death. The start's sync of the map fails (`fail_sync_of("present.map")`), so the start is refused with `the present map: writing the present map: injected sync error`. That is a `StartError::Present`, so no marker is written. Then a power cut. 12 of 48 seeds are refused at every later start.
- **Why the tests miss it.**
  - The model test checks the map read after a death or a power cut, but never writes on a map it has read before cutting again.
  - The cache test's restart completes, its sync included, before anything else is cut.
  - E10 below (a write over the synced copy) is caught. Here the record of which copy is synced is itself wrong.
- **Fix.** Do what `read`'s documentation asks: sync the map's file after reading it and before any page of it is written, in `read_present` or at the top of `write_present`. A failed sync refuses the start, with nothing written. The cost is one sync of the map at a start.
  - **Tried as a plant:** `cache.file.sync()` at the top of `write_present`.
  - E then had 0 refusals in 864 runs, and E′ had 0 of 48. The blocks that still read wrong were F2's: boot B, at the step after the header's write.
  - With F2's plant as well: 960 runs, 0 refusals and 0 blocks read wrong.
  - `cargo test -p skyzfs-local --lib` gave 363 passed, 0 failed, 1 ignored with this plant, and the same with both plants.
- **Certainty:** high. Reproduced on seeded cuts. The mechanism follows from `read` and `target` as written, and the control rules out the cut alone.

**F4 (defect, cost; does not block this package, must be fixed before M3.1b). A mark counts the free slots of the whole table on every call.**

- `present.rs:593` runs `self.slots.iter().filter(|s| s.chunk == FREE).count()` before it looks at what is needed. `mark` runs on the queue's thread for every write, write-zeroes and fill, whether or not the blocks are present already. The table has one slot per MiB of the volume until M3.8.
- **Probe:** a mark of a block that is already present, averaged over 200 marks, in the test build (`opt-level = 1`):

  | Volume | Slots | One mark |
  |---|---|---|
  | 1 TiB | 1,048,576 | 3.22 ms |
  | 4 TiB | 4,194,304 | 23.88 ms |

  Every write of a 1 TiB `cache` volume then costs a few milliseconds of the queue's thread. That caps the volume at a few hundred writes a second, whatever the disk can do.
  - I did not measure a release build. The scan reads the whole table, 80 bytes a slot, so I expect memory bandwidth, not optimization, to bound it.
- It does not block this package, since the daemon refuses a `cache` volume until M3.1b.
- **Fix:** count only when `needed` is not empty, or use `slots.len() - by_chunk.len()`, as vicaya (Gemini) suggests on `present.rs:593`. `by_chunk` names exactly the used slots.

**F5 (gap). The conformance test runs one of the three harnesses it names, and never with cuts held.**

- `tests/cache.rs:832-858` loops `for held_cuts in [false]` and over `harnesses_io(0, io).into_iter().skip(2)`. That is only (16 requests, sync delay 3), on two I/O modes.
- The test's documentation says "with one request at a time and with sixteen … holding cuts and not". The description says "three harnesses, on the threads and on the caller's thread, holding cuts and not".
- **Probe:** I ran the ten missing configurations: the three harnesses × the two I/O modes × cuts held or not, less the two the test runs. Each gave `passed=true weaker=0`, in 34.29 s together. Widen the loop, which passes today, or correct both texts.

**F6 (gap). No test interrupts a start, so N1's "the start's sync, then firm" is not pinned.**

- **Plant E12.** In `take_up_marks`' `SameBoot` arm, the tentative marks are made firm and their pages written before the start's sync of the image. It passed every test: `cargo test -p skyzfs-local --lib`, 363 passed, 0 failed.
- **Why it is a defect.**
  1. The firm pages reach the device.
  2. The power goes before the start's sync. The blocks' data, written by the dead instance and never synced, does not survive.
  3. The next start is in another boot, and firm marks are kept there. The blocks are read from the image.
- **Why the tests miss it.**
  - The model test takes the map up only in memory.
  - `cache_holds`' restart is never cut short.
  - `the_start_takes_the_marks_up_by_the_boot` completes its starts.
- **A candidate test**, F3's probe E: a start halted after k writes and syncs, then a power cut and a start in another boot.
  - On the code as it is, it fails for F3 and F2 before E12 can matter.
  - With the plants for F2 and F3, it passes. With E12 planted on top of them, it fails: 18 blocks read neither the base nor the write (14 of them zeros), and 22 restarts are refused. All of them follow a start in the same boot halted at k = 4 or 5.
  - So once F2 and F3 are fixed, this probe is E12's test.
- F1, F2 and F3 slipped through the same gap. One family of tests closes all four holes, F1, F2, F3 and E12: a death or a power cut at each write and sync of a start, in the same boot, in another, and acknowledging, followed by every kind of next start.

**F7 (gap). The copies' refusal of an absent block (N2 rows 3 and 4) is not tested on its own.**

- **Plant E9.** `Copies.present` is always `None` (`inplace.rs:3111-3114`), so the copies read an absent block from the image. It passed every test: 363 passed, 0 failed.
- The description's `CACHE_CUT_READS_ABSENT` plants this site and the cut state's begin (`:2613`) together. `a_cut_of_a_cache_volume_holds_no_absent_block` catches only the begin's half.
- N2 asks for this mutant by name ("row 3 copies an absent block"). The guard exists only for a broken invariant, so a test needs the invariant broken on purpose. For example:
  - a mutant of the begin alone, which counts an absent block as changed;
  - a write into that block under a held cut;
  - with the guard the cut is abandoned, and without it the cut holds the image's zeros.
- Not reachable while N1's invariant holds, so this does not block.

### Nits

- **Nit 1.** `volume_read_waits` (`cache.rs:620-626`) asks again for a whole absent run when a fetch under way covers only part of it. `fetched` is true only when the whole run is covered. This breaks `Fetch::begin`'s "the store does not ask again for a block of a fetch that has not ended" (`fetch.rs:42-45`).
  - `fetching.insert(from, n)` can also replace an entry that starts at the same block.
  - When the first fetch ends, `take_fetches` removes that key (`cache.rs:258`) while the second is still in flight.
  - `ask_fetches` gets this right block by block (`cache.rs:225-240`), so use the same loop.
  - The channel asks again until the read is answered, so the repeats grow with the fetch's latency. Harmless to the data today, since a fill skips present blocks, but M3.1b's real fetch inherits it.
  - vicaya (Gemini) says the same on `cache.rs:622`. It adds a second point, which I confirm by reading:
    - a fetch begun here that ends in an error is forgotten (`take_fetches`, `cache.rs:258`);
    - `fail_reads` fails only the kernel's reads;
    - `read_volume` returns `Ok(false)` (`inplace.rs:3381-3383`), so the channel's next turn begins the same fetch again, until its limit answers `no-answer` rather than `disk`.

    Neither is reachable before M3.1b, since the daemon refuses a `cache` volume.
- **Nit 2.** `fill` slices `&data[from..from + len]` (`cache.rs:341`) without checking the fetched buffer's length. A short buffer from M3.1b's fetch would panic the queue's thread. Check `data.len() == count * BLOCK_SIZE`, and fail the reads otherwise. vicaya says the same.
- **Nit 3.** `fill` skips blocks that a write on the threads is writing. A read that waits for such a block is then still waiting, and `ask_fetches` begins another fetch of it, every turn until the write is collected. The read must wait for the write anyway, so these fetches are wasted. This is from reading the code; it was not run.
- **Nit 4.** `PresentMap::read` does not refuse bytes it does not know:
  - flags or unused bytes in a used slot, and unused bytes of the header;
  - a longer file: `read_present` (`start.rs:491-497`) reads only `file_len` bytes, so `read`'s `Shape` check for a longer file (`present.rs:341`) never fires from it.

  CONTRIBUTING asks for versioned formats. Refusing what version 1 does not write keeps the room for a version 2. vicaya says the same of the length (`start.rs:494`).
- **Nit 5.** `check_direct_io` (`inplace.rs:1366`) checks only the image's direct I/O, while the map's pages are written by direct I/O too. The map lives in the volume's directory, which may be on another file system than the image. A map file without direct I/O then refuses the start at `write_present`, with "writing the present map". The start is refused, so nothing is lost beyond F1's window, but the reason is unclear (vicaya's point 6).
- **Nit 6.** `mark_present` (`cache.rs:416-426`) repeats `write_pages` (`:651-660`). This is vicaya's refactor note, and I agree.
- **Nit 7.** Start-up memory, for the record until M3.8 bounds the table. The map's file is 3 × 4 KiB per 50 slots: about 240 MiB per TiB of volume. `read_present` reads all of it into one buffer at every start.

### Where I found nothing

**The order on the write path, the author's first question.** I read every place a mark is set and every place a flush completes.

- **A write.** Its mark (`marked`, `inplace.rs:1780`) follows `mutated()`, which sets `unsynced`, and comes after its data write has returned and before its completion. On a failed volume, `collect` answers `Failed` before marking. Write-zeroes zeroes, then marks. A discard changes no content (R6, `inplace.rs:1718-1728`), so it needs no mark, and an absent block discarded still reads as the base.
- **FUA.** A write with FUA is the write, then a flush that the pump adds (`skyzfs-ublk/src/pump/tests.rs:642`). That flush waits at its barrier while a write is on the threads (`inplace.rs:2030`). The write's mark is set when it is collected, so the flush's snapshot covers it.
- **A flush.**
  - Its image sync snapshots the tentative bits at `begin_sync` (B2).
  - `synced` → `cache_image_synced` makes them firm, writes the pages and begins the map's sync.
  - The flush completes only in `cache_map_synced` → `flushes_synced`.
  - `self.syncing` stays `Some` through the map's sync, so one sync, image or map, runs at a time.
  - A flush that arrives meanwhile joins only when nothing was written since (`!unsynced`). Every new mark follows a `mutated()`, so a joining flush needs no new firming.
  - A flush that covers no new marks is one sync, as before.
  - A probe halted the machine after each of a flush's first twelve writes and syncs, on the caller's thread and on four threads, then cut the power with 24 seeds and started in another boot. A write went into an absent block during the flush. Every flush that completed kept its writes (336 of them), and every block read the base or its write.
- **Many I/O threads.** Marks and page writes happen on the queue's thread at `collect`, so two writes of one page are never in flight together. A flush covers only completions that left before it arrived, and each of those was marked before it left.
- **A failed write or sync of the map.** The write's or the flush's request fails, `fail()` writes the marker, and the volume stays failed (`cache.rs:428-431`, `:512-516`).
- **`settle` and `settle_cache`.** A wait on a flush also waits for the map's sync. The re-entry through `NotBegun` (a synchronous sync) is bounded by the flushes that wait.
- **The three copies, once the store serves.** A write during the map's sync goes to the third copy: `target` avoids the synced copy and the one being synced. The reader takes the newest whole copy. A torn header copy cannot pass the version check, since the magic and the version share a sector. The flaw is only at a start, where the copy read is taken as synced before it is (F3).

**The conservative reading of an acknowledged failure, the second question.** It is safe as a rule, and not excessively lossy.

- A block whose bits are tentative only was covered by no completed flush: bits go from absent to tentative to firm, and firm is set after an image sync and before the flush completes.
- Dropping such a block reads the base, which design §4.1's "as after a power cut" allows.
- What is lost: the writes into absent blocks since the last completed flush, and the fills since then (fetched again). Firm blocks keep their data, and nothing is fetched again wholesale.
- The flaw is only that the reading is not durable (F1).
- Torn copies are skipped by their checksum. Sequence numbers grow across starts. The identity, the shape and the base flag are checked on the header, and the version before the checksum. The diff adds no `unwrap()` or `expect()` outside tests.

**Elsewhere.**

- **The volume file's version 2:** `SKYZVOL2`, the policy at 56 and the checksum at 60. An unknown policy is refused. A `complete` volume is still written as version 1, and both versions are read.
- **The cut paths take the map (N2):**
  - `take_up_cut_state` counts `present_runs`;
  - the copies refuse an absent block;
  - a ring with an absent block stays unknown, with the reason.
- **The daemon** refuses a `cache` volume with `StartError::Present`.

### Gates, on a clean worktree at a88d0b6

The toolchain is rustc 1.100.1, after `rustup update stable`.

- `cargo fmt --all -- --check`: clean.
- `cargo clippy --all-targets -- -D warnings`: clean for the workspace, `-p skyzfsd --features test-hooks`, `-p skyzfs-ublk-sys --features control-test-program` and `-p skyzfs-agent-cli --features test-hooks`.
- `RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps`: clean.
- Tests:

  | `cargo test` | Passed | Failed | Ignored |
  |---|---|---|---|
  | `-p skyzfs-local` | 374 | 0 | 1 |
  | `-p skyzfsd --features test-hooks` | 214 | 0 | 0 |
  | `-p skyzfs-ublk` | 164 | 0 | 0 |
  | `--workspace` | 2231 | 0 | 16 |

- **`unwrap()` and `expect()`:** the diff adds 92, and none is outside tests. They are in `present/tests.rs`, `tests/cache.rs`, `volume/tests.rs` and the test module of `fetch.rs`.
- **The documents against the code.** The description and the code's documentation agree with the code, with three exceptions:
  - the conformance test's reach (F5);
  - the two sentences that F1 makes untrue;
  - `read`'s "the caller syncs the file" (F3), which no caller does.

### Plants (one at a time, each reverted)

Each plant ran as `cargo test -p skyzfs-local --lib`, the reviewer's probes left out. The author's twelve were made unconditional: every `mutants.has(Mutants::X)` replaced by `true`. Without a plant the run gives 363 passed, 0 failed, 1 ignored. Test names are shortened: "model" is `present::model::after_a_death_or_a_power_cut_the_marks_are_what_was_promised`, "cache test" is `a_cache_volume_keeps_what_was_promised_after_a_death_or_a_power_cut`, and "conformance" is `a_cache_volume_passes_the_conformance_suite`.

**The author's twelve: every one is caught, as the description says.**

| Mutant | Failed | Caught by |
|---|---|---|
| `PRESENT_TORN_TRUSTED` | 5 | model; `present/tests.rs`: `the_reader_takes_the_newest_whole_copy`, `a_page_no_copy_of_which_is_whole_refuses_the_start`, `a_write_during_a_sync_never_goes_over_the_copy_it_covers`; `a_cache_volume_starts_only_with_its_map_and_a_fetch` |
| `PRESENT_BOOT_UNRECORDED` | 8 | model; `a_take_up_names_its_boot_in_the_header`, `the_same_boot_keeps_tentative_marks_and_another_drops_them`; cache test, conformance, `a_cache_volume_reads_no_ring_that_is_absent`, `a_death_between_the_write_and_its_mark_leaves_the_block_absent`, `the_start_takes_the_marks_up_by_the_boot` |
| `PRESENT_TENTATIVE_TRUSTED` | 7 | model; three of `present/tests.rs`; cache test, conformance, `the_start_takes_the_marks_up_by_the_boot` |
| `PRESENT_MARK_UNWRITTEN` | 13 | model; seven of `present/tests.rs`; five cache tests |
| `PRESENT_FIRM_UNSNAPPED` | 3 | model; `a_sync_of_the_image_makes_firm_only_what_was_tentative_when_it_began`; cache test |
| `PRESENT_TWO_COPIES` | 4 | model; `a_write_during_a_sync_never_goes_over_the_copy_it_covers`, `copies_are_chosen_around_the_synced_and_the_covered_one`, `the_reader_takes_the_newest_whole_copy` |
| `CACHE_MARK_BEFORE_WRITE` (3 sites) | 2 | `a_death_between_the_write_and_its_mark_leaves_the_block_absent`; conformance |
| `CACHE_FIRM_BEFORE_SYNC` | 2 | cache test; conformance |
| `CACHE_FILL_OVER_PRESENT` | 3 | cache test; conformance; `a_read_that_waits_for_a_fetch_holds_nothing_received_after_it` |
| `CACHE_READ_ABSENT_FROM_IMAGE` | 8 | cache test; conformance; `a_cache_volume_reads_the_base_where_nothing_is_present`, `a_cache_volume_reads_no_ring_that_is_absent`, `a_failed_fetch_fails_its_reads_and_not_the_volume`, `a_read_that_waits_for_a_fetch_holds_nothing_received_after_it`, `the_fill_test_notices_a_fill_over_a_present_block`, `the_start_takes_the_marks_up_by_the_boot` |
| `CACHE_CUT_READS_ABSENT` (2 sites) | 1 | `a_cut_of_a_cache_volume_holds_no_absent_block`, which catches the begin's site only (F7) |
| `CACHE_ACKNOWLEDGED_TRUSTED` | 1 | cache test |

**The reviewer's plants.**

| Plant | Change | Result |
|---|---|---|
| E1 | the flushes complete when the image's sync ends, before the map's | caught: cache test, conformance |
| E2 | the start does not sync the map (`write_present`) | caught: cache test, conformance, `the_start_takes_the_marks_up_by_the_boot` |
| E3 | the firmed pages are not written before the map's sync | caught: cache test, conformance |
| E4 | a fill goes over a block that a write on the threads is writing | caught: cache test |
| E5 | a failed sync of the map completes the flushes | caught: cache test |
| E6 | a failed write of a mark's page is ignored | caught: `a_death_between_the_write_and_its_mark_leaves_the_block_absent` |
| E7 | a ring with an absent block is read at the start | caught: `a_cache_volume_reads_no_ring_that_is_absent` |
| E8 | the channel's read does not wait for the fetch | caught: `the_channels_read_waits_for_the_fetch_of_absent_blocks` |
| E9 | the copies read an absent block (`Copies.present` always `None`) | **not caught**: 363 passed (F7) |
| E10 | a page write may go over the synced copy | caught: model, `copies_are_chosen_around_the_synced_and_the_covered_one`, cache test, conformance |
| E11 | a page write may go over the copy being synced | caught: model, `copies_are_chosen_around_the_synced_and_the_covered_one`, cache test |
| E12 | the same-boot take-up firms and writes before the start's sync | **not caught**: 363 passed. F3's probe E catches it once F2's and F3's plants are in (F6) |
| E13 | the header's identity is not checked | caught: `another_version_identity_or_shape_is_refused` |
| E14 | the same boot's tentative marks are not firmed at the start | caught: cache test, conformance, `the_start_takes_the_marks_up_by_the_boot` |
| fix F2 | page 0 held back, written and synced after the other pages (`write_present`) | probe A passes at every k; 363 passed, 0 failed |
| fix F3 | the map's file synced at the top of `write_present`, before any page is written | probes E and E′: 0 refusals; 363 passed, 0 failed |
| fixes F2 and F3 | both | probe E: 960 runs, 0 refusals, 0 blocks read wrong; 363 passed, 0 failed |

### CI on a88d0b6, read from the job summaries and logs

51 check runs: 46 succeeded and 5 were skipped. **No rig drives a `cache` volume**, since the daemon refuses one until M3.1b. The rigs show that the `complete` path did not regress, and nothing in CI judges the map. F1 to F3 are shown on the simulated disk only.

- **Daemon rig** ([run](https://github.com/skyzfs/skyzfs/actions/runs/46986084038)): `skyzfsd` with its test hooks, the in-place store, on 24.04, 26.04 and 26.04-arm.
  - On each image the pins read 53 PASS, 1 NA and 1 WAITING:
    - the NA is `pin_c_kill_with_applied_unacknowledged`: the store keeps no record of what it applied, and the expected table names it;
    - the WAITING is `pin_failed_volume_while_a_request_is_held`, as the rig documents.
  - The two other lines read PASS. The controls are as expected: five FAIL and `ctl_delay_before_apply` NA.
- **Replay rig, the jobs through `skyzfsd`** ([run](https://github.com/skyzfs/skyzfs/actions/runs/46986084072)): `--store in-place`, the pull-request budget. Both exited 0.

  | Image | Prefixes checked | Flush boundaries | Fsync marks | Sync marks | Failed | `zdb -bcc` at the end | Controls |
  |---|---|---|---|---|---|---|---|
  | 24.04 | 121 of 2075 | 80 of 81 | 27 of 27 | 9 of 9 | 0 | 0 | `withheld` and `stuck` caught, as expected |
  | 26.04 | 120 of 2118 | 81 of 82 | 27 of 27 | 9 of 9 | 0 | 0 | the same |

  This budget does not check every record prefix, so the run does not show design §9's criterion, as its summary says.
- **Write into a hole, through `skyzfsd`** (same run): six rows per image, ext4 and xfs on fallocate, sparse and zero-fill images. Every row had 0 violations, the zero-fill rows had 0 "on the disk, not in the file", and every row caught the `withheld` control.
- **Control rig** ([run](https://github.com/skyzfs/skyzfs/actions/runs/46986084083)): on 24.04, 26.04 and 26.04-arm, the binding's kernel tests ran 11 passed, 0 failed. The only FAIL lines are the `ctl_` controls, and the judge accepted the table.
- **ci.yml** ([run](https://github.com/skyzfs/skyzfs/actions/runs/46986084042)): `test` on 26.04 and `unit-arm64` on 26.04-arm gave the same counts:

  | Command | Passed | Failed | Ignored |
  |---|---|---|---|
  | `--workspace` | 2231 | 0 | 16 |
  | `skyzfsd --features test-hooks` | 214 | 0 | 0 |
  | `skyzfs-ublk-sys --features control-test-program` | 37 | 0 | 11 |
  | `skyzfs-agent-cli --features test-hooks` | 8 | 0 | 0 |

  `lint`, `s3-backends` and `chart-lint` are green.
- **Other workflows.** Coverage ([run](https://github.com/skyzfs/skyzfs/actions/runs/46986084093)), e2e ([run](https://github.com/skyzfs/skyzfs/actions/runs/46986084023)) and k3s-smoke ([run](https://github.com/skyzfs/skyzfs/actions/runs/46986084057)) are green. Three rigs ended with a worst exit of 0:
  - the cut-daemon rig ([run](https://github.com/skyzfs/skyzfs/actions/runs/46986084109)): 26.04, 26.04-arm, upload;
  - the publish rig ([run](https://github.com/skyzfs/skyzfs/actions/runs/46986084238));
  - the agent rig ([run](https://github.com/skyzfs/skyzfs/actions/runs/46986084108)), parts a1, a2, d, f, fz, k, r and rt.
- **Skipped, and why:**
  - skyzfs-ci's `test`, `unit-arm64` and `lint` ([run](https://github.com/skyzfs/skyzfs/actions/runs/46986041693)): that workflow leaves a branch with an open pull request to ci.yml, which ran them;
  - coverage's "Publish badges", which does not run on a pull request;
  - the replay rig's reference jobs: `tests/kernel/`, `tests/lib/` and the workflow are untouched.
- **Not run:**
  - the daemon rig's stand-in and the kernel probe, for the same reason;
  - failed-volume and the benchmark, which run by dispatch only.

---
_Generated by [Claude Code](https://claude.ai/code)_
