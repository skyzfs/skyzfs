## Next look at #228 at 65398256858098005c2599f222526031056333d2

**Verdict: nothing blocks.** It can merge once the author has answered two findings; that needs no decision from anyone.

- **CI is green at 6539825.** Every job had ended at 10:49 UTC and nothing was still running. The four-image dispatch at bd8ae2c is also green, its last image (26.04-arm) included.
- **The author still has to answer the automated reviewer's two P2s at 6539825.** Both came in after the author's answer, and both have no reply yet. I reproduced both, and I agree with both. Each is a judge error on input the rig has never produced, not a hole that lets a harmed original pass:
  - [`reguid_check.py:530`](https://github.com/skyzfs/skyzfs/pull/228#discussion_r4798530442): a wrong FAILED. The fix is one line, and I would make it in this PR.
  - [`reguid_check.py:535`](https://github.com/skyzfs/skyzfs/pull/228#discussion_r4798530124): a wrong ERROR, only for a queue past 512 records. A fix or a reasoned answer will do.

**What the author did at bd8ae2c and 6539825.**
- My four findings from the last look are settled, each with a test that fails when its fix is reverted.
- The rig's isolation is still a chroot. The rig and workflow headers now name moving the tool to the agent's launcher once M3.5 builds it as an open item.

**What I checked.**
- **The judge.** 103 tests pass. I planted 47 faults one at a time and restored after each. 46 failed a test; the survivor is minor (finding 3).
- **The shell script.** shellcheck is clean. Its only changes since 6bf500c are comments.
- **The real artifacts.** This head's judge gives exit 0 on all ten:
  - #224's four images;
  - the 6bf500c push;
  - bd8ae2c's four images;
  - this head's push.

### Since 6bf500c

- **`window()`.** This is new: which records are new is now decided by the queue's order.
  - The new records are the later capture's records after the earlier capture's last record. The records up to that one must be the end of the earlier capture.
  - An eid in neither capture, between their lowest and highest, is ERROR.
  - Where the earlier capture's last record is gone, the new records are those the earlier capture lacks. That gives FAILED or ERROR, never ok.
- **`not_whole()`.** It no longer judges gaps within one capture. It still flags a dropped notice, a record without an eid, and an eid read twice.
- **`premise_strace_follows`.** It also needs exactly one strace file that no clone or fork line made, the root.
- **The new tests.**
  - The D8 gap test, finding 1 of the last look.
  - A failed capture that printed its header.
  - An original's event from before the tool that is not new.
  - The rollover window.
  - Clone lines that the rig cannot read.

### `window()`: wrong ERRORs and wrong oks

I ran scenarios through the full judge and data plants on this head's push artifact. A capture is written as its eids in queue order.

**Events posted at once, in reverse order: no wrong ERROR.**
- **Fixtures: ok.**
  - A pair reversed inside the window.
  - A lower eid queued after the earlier capture was read (`[1,2,3,5]` then `[1,2,3,5,4,6]`).
  - An earlier capture that ends on a reversed pair (`[1,2,4,3]`).
  - A hole in the earlier capture that the later one fills.
- **The real artifact.**
  - The two newest records of events-2 swapped: exit 0.
  - events-1's last record moved after events-2's first new one, as if it were queued late: ok with "10 new events".
  - The same, with that record an io ereport of the original: FAILED, exit 1.
  - In all 30 real captures (ten artifacts, three each), the eids are in increasing order and consecutive, 45 to 62 records.

**ERRORs that remain.** The first two are right:
- **A lower eid still not queued when the later capture is read** (`[1,2,3]` then `[1,2,3,5]`): ERROR. That event may be the original's, so "none" would be a wrong ok.
- **An eid taken and never queued**: ERROR. By my reading, OpenZFS drops an event after taking its eid when the event is too large or memory runs out. Such an eid cannot be told from a lost event.
- **The three-capture rollover** (finding 2). It is a wrong ERROR, and needs a queue of 512 records.

**Wrong oks: none found.**

| Case | Result |
|---|---|
| An event dropped between captures: the earlier capture's last record trimmed (`[1..5]` then `[7,8]`) | ERROR: "lacks the earlier capture's last eid", and the gap |
| A prefix reordered (`[1,3,2,4]` after `[1,2,3]`) | ERROR |
| A foreign record in the prefix (`[1,9,3,4]`) | ERROR |
| An eid twice before the anchor | ERROR |
| An earlier record read again after the anchor, not the original's | ERROR |
| An earlier record read again after the anchor, the original's vdev record | FAILED, a wrong verdict (finding 1) |
| A later capture identical to the earlier one | the import line ERROR (no new `pool_import`); the tool line ok with "0 new events", as before (N9's own limit) |

What is left is what the description already names: an event whose eid is the highest and that is not yet queued when the capture is read. That is the same as an event after the capture.

### `premise_strace_follows`

On a copy of this head's push artifact. As downloaded: 228 files, 227 tids spawned, one root file, ok.

| Plant | Line |
|---|---|
| clone lines with a decorated return (`= 31400<reguid>`), as a format change would give | ERROR: "0 tids spawned, 0 with no file of their own; 228 files that no clone or fork read made, not 1 (the first): 31399 31400 ..." |
| the root file removed | ERROR on every strace line: "not judged: no execve("/reguid") = 0 in the run's strace (227 files): the run was not traced". The root is the file with the exec, so a missing root reads as untraced |
| a second root (a copy of a thread's file under a new tid) | ERROR: "2 files that no clone or fork read made, not 1 (the first): 31399 999999" |
| a spawned thread's file removed | ERROR: "227 tids spawned, 1 with no file of their own: 31658" |

Each reason is clear and each exits 2.

### The last look's findings

| Finding | Now | Planted fault | Result |
|---|---|---|---|
| 1. The D8 gap case with the original's events untested | `test_a_gapped_after_capture_with_the_originals_events_is_a_verdict` | FAILED → ERROR when "consecutive" is in the reasons | caught |
| 2. Reversed eids give ERROR | `window()` by queue order | new by eid above the earlier capture's largest; above its last; the per-capture gap check put back | each caught (three tests) |
| 3. SPAWN reading nothing passes | exactly one unmade file | zero unmade accepted; many accepted; unmade ignored | each caught |
| 4a. A failed capture with its header | `test_a_failed_capture_that_printed_its_header` | status 1 accepted | caught |
| 4b. `new_vdev_events`' filter untested | `test_an_original_vdev_event_before_the_tool_is_not_new` | new taken from the whole later capture, in `events()` and in the helper | each caught |

### Findings at this head

None blocks. Most severe first.

1. **An earlier record read again after the anchor still counts as new, a wrong FAILED (exit 1).**
   - **Where.** `reguid_check.py:530-533`. This is the automated reviewer's P2 on `:530`.
   - **Certainty.** The code path is certain; I reproduced it. Whether the kernel can produce it is my reading, not verified against the source here.
   - **The code.**
     - `new = a[i + 1:]` keeps the records whose eid `again` names.
     - So with events-1 `[1 (io of the original), 2]` and events-2 `[1, 2, 1, 3]`, the import line is FAILED: "ereport.fs.zfs.io (1 new of the original's)". The only io was already in events-1.
     - The window's own docstring says none after the anchor may be one of the earlier capture's.
   - **Can the kernel give it?** From my reading of `zfs_zevent_next` and the drain, no:
     - A reader whose record is trimmed is moved back to the queue's tail. That is the next record it has not read.
     - The reader is also told it dropped events, which shows as the dropped notice.
     - So the reader never reads a record twice.
   - **The fix.** `new = [e for e in a[i + 1:] if e.get('eid') not in b_eids]`, keeping `again` in the reasons. That gives ERROR, and still FAILED when a really new event of the original is there too.
   - **The test.** The test case `([1, 2], [2, 1, 3])` at `test_reguid_check.py:897` asserts only the reason. Assert `new` there too, and add a full-judge case with the original's record repeated.
2. **The gap check cannot see a capture before the earlier one, a wrong ERROR (exit 2).**
   - **Where.** `reguid_check.py:534-537`. This is the automated reviewer's P2 on `:535`.
   - **Certainty.** Certain; I reproduced it with the full judge.
   - **The scenario.** events-0 `[1..510, 512, 511]`, events-1 `[511, 513..1023]`, events-2 `[513..1023, 1024 (the clone's import)]`.
     - The tool line is ok.
     - The import line is ERROR: "eids not consecutive over both captures: 0x201 after 0x1ff". But 512 is in events-0.
   - **Can the rig reach it?** The queue would need 512 records. The rig's real captures hold at most 62.
   - **The fix, or the answer.** Pass every earlier capture's eids into the import window's gap check, or say in the docstring that a window is judged alone and why that is enough here.
3. **The prefix's order is not pinned by a test.** Low.
   - **The planted fault.** Comparing the prefix with the end of the earlier capture as sorted lists instead of in order passes all 103 tests.
   - **Why.** In both prefix cases in `test_the_window_is_the_queues_order`, the two lists also differ as sets.
   - **Why it is low.** A permuted prefix hides no event: the new records are still those after the anchor. A test with the end of the earlier capture permuted (`[1,2,3]` then `[2,1,3,4]`) would pin it.

### Plants at this head

One at a time, the tests run, the file restored. All were caught but the one in finding 3.

- **`window()`.**
  - New records chosen by eid (above the largest; above the last).
  - The prefix not checked.
  - `again` not checked.
  - The gap check removed; or taken over the later capture only.
  - The fallback with no new records, with no reason, or with only eids above the largest.
  - The anchor taken as the first record.
- **`events()`.**
  - The window's reasons ignored.
  - The import's `pool_import` sought in the whole later capture.
  - New records taken from the whole later capture (also in `new_vdev_events`).
- **`not_whole()`.**
  - An eid twice not checked.
  - The per-capture gap check put back.
  - The dropped notice not checked.
  - A record without an eid accepted.
- **D8 and the capture.**
  - FAILED → ERROR on a gap.
  - FAILED → ERROR on any reason.
  - A cut "before" capture accepted.
  - Status 1, 124 or 141, or the bound, read as whole.
  - No header accepted.
  - An empty "before" capture, or one that is not whole, accepted.
  - An "after" capture that is not whole ignored.
  - The import not required.
- **`premise_strace_follows`.**
  - Zero, many, or any number of unmade files accepted.
  - Missing files ignored.
  - The unmade list replaced.
  - `clone3` not read.
- **The earlier items.** N8's FAILED; N2; N3; N4; N6; the D4 words; S1; N7's missing file.
- **The exit codes.** FAILED as 2; ERROR as 0.

### On a real kernel

**The four-image dispatch at bd8ae2c, [47313351085](https://github.com/skyzfs/skyzfs/actions/runs/47313351085).** It has ended, all success:

| Job | Time (UTC) |
|---|---|
| ubuntu-24.04 | 10:11:10 to 10:13:53 |
| ubuntu-24.04-arm | 10:12:00 to 10:14:21 |
| ubuntu-26.04 | 10:13:55 to 10:16:58 |
| ubuntu-26.04-arm | 10:24:31 to 10:26:56 |
| the check (no kernel) | 10:19:01 to 10:19:07 |

- **Each job's summary.** Each reads "every line holds (exit 0)". This head's judge gives the same table, line for line, on each of the four artifacts.
- **The two shell changes from 6bf500c now run on all four images.** On each:
  - `status-orig-1.txt.rc` and `status-orig-2.txt.rc` are 0;
  - `tool-caps.txt` has CapBnd `000001fff7dfffff`, with CAP_MKNOD and CAP_SYS_ADMIN clear.

  The last look's caveat (ubuntu-26.04 amd64 only) is settled.
- zfs is 2.2.2 on the 24.04 images and 2.4.1 on the 26.04 images.

**This head's push, [47315452512](https://github.com/skyzfs/skyzfs/actions/runs/47315452512).** The ubuntu-26.04 job ran 10:26:44 to 10:29:39 and ended success.
- Its summary and this head's judge, run locally, give the same table: exit 0.
- `premise_strace_follows` ok: "227 tids spawned, 0 with no file of their own".
- `orig_vdev_events_tool` ok: "none (0 new events, eids 0x1 to 0x35)".
- `orig_vdev_events_import` ok: "none (9 new events, eids 0x1 to 0x3e)".
- Both controls CAUGHT.
- It runs this head's window on the kernel, on its passing side only. Nothing was out of order, dropped or cut.

**The re-judged earlier artifacts.**
- #224's four-image run, [47300718138](https://github.com/skyzfs/skyzfs/actions/runs/47300718138): exit 0 on each image.
- The 6bf500c push, [47307752578](https://github.com/skyzfs/skyzfs/actions/runs/47307752578): exit 0.
- Each has the same events lines as before (eids to 0x2d and 0x36 on 24.04, to 0x35 and 0x3e on 26.04).

### What I could not verify

- **OpenZFS's own `zfs_zevent_next` and drain.** I could not open the source from this review. Whether a capture can read a record twice (finding 1) rests on my reading.
- **The ERROR and FAILED sides of `window()` on a kernel.** No run has had an event out of order, dropped or cut. They rest on the tests, the fixtures and the data plants above.

### CI at 6539825

I read it at 10:49 UTC, when every job had ended. Times are UTC, start to end.

| Workflow (run) | Job | Result | Time |
|---|---|---|---|
| ci ([47315461519](https://github.com/skyzfs/skyzfs/actions/runs/47315461519)) | changes | success | 10:25:55 to 10:25:58 |
| | shellcheck | success | 10:27:05 to 10:27:39 |
| | s3-backends | success | 10:30:15 to 10:33:48 |
| | chart-lint | success | 10:32:59 to 10:33:09 |
| | unit-arm64 | success | 10:26:16 to 10:37:02 |
| | test | success | 10:32:55 to 10:43:35 |
| | lint | success | 10:33:27 to 10:45:02 |
| coverage ([47315461485](https://github.com/skyzfs/skyzfs/actions/runs/47315461485)) | changes | success | 10:27:36 to 10:27:41 |
| | coverage | success | 10:32:52 to 10:49:10 |
| | Publish badges | skipped | |
| e2e ([47315461471](https://github.com/skyzfs/skyzfs/actions/runs/47315461471)) | changes | success | 10:23:59 to 10:24:08 |
| | e2e-tier-a | success | 10:26:01 to 10:30:13 |
| skyzfs-reguid-rig, push ([47315452512](https://github.com/skyzfs/skyzfs/actions/runs/47315452512)) | reguid, ubuntu-26.04 | success | 10:26:44 to 10:29:39 |
| | the check (no kernel) | success | 10:26:58 to 10:27:03 |
| skyzfs-kernel-probe ([47315461494](https://github.com/skyzfs/skyzfs/actions/runs/47315461494)) | kernel against flag | success | 10:27:29 to 10:27:35 |
| | ubuntu-24.04, ubuntu-26.04 | cancelled | at 10:23:58 |
| skyzfs-replay-rig ([47315461473](https://github.com/skyzfs/skyzfs/actions/runs/47315461473)) | every job | cancelled | at 10:23:58 |
| skyzfs-daemon-rig ([47315461548](https://github.com/skyzfs/skyzfs/actions/runs/47315461548)) | every job | cancelled | at 10:23:57 |
| skyzfs-ci, push ([47315452601](https://github.com/skyzfs/skyzfs/actions/runs/47315452601)) | gate, lint, test, unit-arm64 | cancelled | at 10:23:59 |

- **The three rigs.** They were cancelled within a minute of their start, as at 6bf500c. None of them runs or sources a file this PR changes. Whether "cancelled" is acceptable at the merge is the lead's call, as on #224.
- **skyzfs-ci's push run.** It was cancelled at the same minute. Its jobs (lint, test, unit-arm64) are the same ones ci.yml ran green on the pull request.
- **The automated reviewer.** Its two P2s at 6539825 (findings 1 and 2) had no reply when I read them at 10:49.

---
_Generated by [Claude Code](https://claude.ai/code)_
