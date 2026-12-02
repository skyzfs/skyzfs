## Review of #195 (M3.3: control protocol 4) at a523c82

**Verdict: not yet.** F1 and F2 block the merge; each has a small fix. F3 and F6 need the lead and do not block. F4 and F5 are gaps, and the rest are nits.

I formed a view from the diff and the design before reading the description. The textual plants and probes below were made in a scratch worktree, one at a time, and reverted. Nothing from them is pushed.

### Findings, most severe first

**F1 (defect, blocks the merge). A `read` of a failed volume answers `data` and can return part of the write that failed.**

- `crates/skyzfs-local/src/inplace.rs:3178-3208`: `read_volume` does not check `self.failed`. `execute` does (`:1593`), so every request of the kernel's fails once the volume has failed. Design §4.1 says: "A failed volume fails every request, including the reads".
- The daemon keeps answering the desk after a failure. `bins/skyzfsd/src/serve.rs:1338-1359` calls `desk.answer` after every turn until the queue ends. The failure path (`:1694-1766`) keeps the channel open through:
  - the failure note;
  - a wait of up to 2 s (`ANSWER_LOOKS` × `ANSWER_LOOK`);
  - the delete, the stop and the join.

  The channel closes only when serve returns.
- **Scenario.** A write fails part-way through. The simulated disk says a failed write "may have written any subset of its sectors", and a real EIO can leave the same. The volume is now failed and the kernel's reads of the range are refused. A `read` of that range inside the window gets `data len=L`, with old and new bytes mixed.
- **Probe** (a store test, not committed). For seeds 1 to 59:
  1. write 8 blocks of 0x11 at block 8;
  2. fail the next write;
  3. write 8 blocks of 0x22 over them (this write fails);
  4. read the range as the kernel does, then with `read_volume`.

  The output: `kernel read refused 59 of 59, read_volume answered 59 of 59, torn (old and new bytes) 59`.
- **The fix, tried as a plant.** I added `if self.failed { return Err(io::Error::other("the volume has failed")) }` after the two range checks. The probe then reads `answered 0 of 59, torn 0`, and `cargo test -p skyzfs-local --lib` still passes: 328 passed, 0 failed, 1 ignored, the two probes included.
- Placing the check after the range checks keeps `range` for a range past the end. `handler::read` answers the new error `disk`.
- A test of that shape is needed. A second test through the desk or the handler, which should answer `refused disk`, would pin the daemon's half.
- **Certainty:** high at the store (deterministic). At the daemon it rests on reading `serve.rs`, since no kernel is available here. This agrees with vicaya's (Gemini) comment on `inplace.rs:3193`, and the probe adds a reproduction. It is also a case of the description's "Can a read observe half of … a write? No": here the read does see part of one.

**F2 (defect, blocks the merge). A client that reads a 1 MiB answer slowly holds the channel's only thread for longer than `IO_LIMIT`.**

- `bins/skyzfsd/src/control.rs:213` sends the answer's bytes with `write_all(reply.payload())`. `Timed::write` (`control/server.rs:146-152`) has only the per-write `SO_SNDTIMEO` of `IO_LIMIT`, set at `:311-312`.
- Before this pull request every answer was one short line that fit in the socket's buffer, so this never mattered. A `data` answer of `READ_MAX` does not fit.
- **Probe** (a channel test, not committed):
  - The handler answers `read` with 1 MiB.
  - One client asks `read off=0 len=1048576`, then reads 64 KiB every 7 s three times, then the rest.
  - A second client asks `progress`.

  The output: `1048610 bytes read in all; the other client's request waited 21.001410915s (IO_LIMIT 10s) and got Ok(Pending)`.
- Every read of at least one byte within 10 s starts the limit again, so the reader's pace is the only bound on the hold. At 64 KiB every 7 s, the whole 1 MiB takes about two minutes, past the agent's `ASK_LIMIT` (40 s).
- Only the daemon's own user or root may connect, so the cause would be a slow or broken local tool, not an attacker. This is the same class as F3 of #127's review on the request side, which was fixed with one deadline for the whole request before #127 merged. The answer side was safe until now only because answers were small. I count F2 as blocking by that same bar; the lead may weigh it otherwise.
- **Suggested fix:** one deadline for all of the answer's writes, mirroring `Timed::read`: before each write, set `SO_SNDTIMEO` to the time left. Add a test of the probe's shape that asserts the bound.
- **Certainty:** high; it is measured.
- This agrees with vicaya's (Gemini) comment on `control.rs:213`.

**F3 (a question of design for the lead; does not block). The agent reads a refusal code it does not know as "nothing pends", and the tolerance rule gives it no ground for that.**

- `crates/skyzfs-agent/src/engine.rs:2187-2189`: `may_pend` returns false for `Refused(Unrecognized)`. So at `:1868` the publish is recorded as unasked (`Phase::Held`).
- `crates/skyzfs-agent/src/plan.rs:829-846`: `ends` returns true for `Unrecognized`. So a publish past its bound (`:960`) is looked up, then given up and its hold released, with no `withdraw` first. That is the path L7 keeps for "the daemon ended the request itself, or never ran it".
- The doc at `plan.rs:823-828` says such a code "cannot come from a daemon of the version both sides greeted with". The rule this pull request writes says the opposite (`crates/skyzfs-control/src/lib.rs:61-74`): "a later version may add … a refusal code … and keep the greeting". A later daemon can therefore send this agent a code it does not know, under `skyzfs-control 4`, and the agent cannot know whether that code means "took nothing".
- **Scenario.** A later 4 adds a code that means "taken, runs later". This agent, holding a publish past its bound, then:
  1. reads that code;
  2. records the publish as unasked;
  3. looks and does not find `snap/T`;
  4. gives up and releases the hold, while the daemon may still publish.

  L5 is broken.
- The lead's confirmation, as the description gives it, covers the stop (`onward`'s `Stop::Refused`), which happens in the process and releases nothing. It does not cover the release at the bound, or the record as unasked.
- **Two consistent ways out:**
  - **(a)** The agent reads `Unrecognized` conservatively, as it reads the daemon's silence (`ended`, `no-answer`):
    - `may_pend` returns true;
    - `ends` returns false, so at the bound the hold is kept until the request's own expiry (`held_until`), and only then released (plant g shows this: `Wait`, then `Release` at `held_until`);
    - `range` and `disk` can stay as they are, since within 4 they answer only `read`.
  - **(b)** The rule gains a duty for whoever writes a later version:
    - a refusal code added within 4 means the request was not taken;
    - an added key must not change what an older reader takes the answer to say.

    Without (b), a key on `data` could change how many bytes follow, and a key on `done` could qualify it. Today the rule names what may be added but not what an addition may mean, so (b) closes that hole as well.
- **Plants:**
  - **e:** `may_pend` true for `Unrecognized`. Not caught: `cargo test -p skyzfs-agent` gave 380 passed, 0 failed. Nothing pins the record as unasked after an unknown code, either way.
  - **g:** `ends` false for `Unrecognized`. Caught by `plan::tests::a_publish_older_than_its_bound_is_given_up_once_no_request_can_pend` (`plan/tests.rs:1985`), which printed `Refused(Unrecognized, ""), asked: Wait, not Look` and `…, at held_until: Release, not Look`. The table pins this pull request's reading, so choosing (a) means changing that table on purpose.
- **Certainty:** high on the reading. The scenario needs a later version, so nothing breaks today.

**F4 (gap). No test has a write that runs past the read's end, or one that covers the whole read.**

- The store's test writes blocks 4 to 5 and reads 5 to 6, so the write begins before the read. The desk's test writes block 10 and reads 9 to 11, so the write lies inside.
- **Plant a:** the check ignores a write that reaches past the read's end (`… && at < to && to <= end`). Nothing caught it:
  - `cargo test -p skyzfs-local --lib`: 328 passed, 0 failed (the two review probes included);
  - `cargo test -p skyzfs-upload`: 211 passed, 0 failed;
  - `cargo test -p skyzfsd --features test-hooks`: 212 passed, 0 failed.

  Under this plant a write over blocks 5 to 6 would be read in part by a read of blocks 4 to 5.
- **Probe of the current code** (not committed), with the write held on a thread:

  | write (blocks) | read (blocks) | read made |
  |---|---|---|
  | 5+2 | 4+2 | no |
  | 3+5 | 4+2 | no |
  | 4+2 | 5+2 | no |
  | 6+1 | 4+2 | yes |

  The check itself is right.
- **Suggested tests:** two more cases in `a_read_of_the_volume_waits_for_an_overlapping_write_on_the_threads`, a write that begins inside the read and ends past it, and one that covers it.

**F5 (gap, low). "It never sees part of a write" needs a qualification at a take-over.**

- The claim is at `inplace.rs:3155-3168` and `crates/skyzfs-upload/src/queued.rs:43-51`.
- **Within one instance it holds.** Every write to the image either:
  - goes through `on_thread` and so into `busy`; or
  - runs on the queue's thread (write-zeroes in 1 MiB steps, `zero` at `:1777-1788`; writes when there are no I/O threads).

  `read_volume` runs on that same thread with `&mut self`.
- **After a kill it does not hold.** The channel opens once END_USER_RECOVERY is answered (`serve.rs:1594`), and the kernel then issues again what was in flight. A write that the dead instance applied in part stays on the image in part until it is issued again and executed, and the new store's `busy` is empty. Examples:
  - a write-zeroes cut between two of its 1 MiB steps;
  - a buffered write cut short by the kill.

  A `read` answered in that window sees part of the write.
- The window is narrow, and M3's caller reads a pool that nothing imports (design §5.4), so a sentence in the documentation is enough.
- **Certainty:** medium. This is from reading the code; it was not run.

**F6 (gap, for the lead's design).** Design §4.1 says the agent's tools use the contract "through a library interface in the daemon, exclusive with a kernel attachment to the same volume". This pull request serves `read` beside the kernel attachment, which is why the guard against a torn read is needed at all. Either the design follows the code, or `read` is refused while a device serves the volume. Does not block.

### Nits

- N1. `bins/skyzfsd/src/control.rs:9-10` still says "The protocol (version 3)".
- N2. The description says "The request log records the new verbs". `bins/skyzfsd/src/record.rs:367-371` writes no line for `read` or `volume` (vicaya says the same).
- N3. The description cites "Design §6 (the control channel)". §6 is the ZFS layer; the daemon's client interface is §4.1, and its use is §5.4.
- N4. `bins/skyzfsd/src/control/handler.rs:293-295` answers every `InvalidInput` from the store `range`. The handler has already checked the range against the volume, so an `InvalidInput` that still arrives is an EINVAL of the direct read, which is a `disk` error.
- N5. `crates/skyzfs-control/src/lib.rs:863` keeps an unknown code with no text as `"word "`, with a trailing space (a test pins it). `refused unrecognized x` parses as the known word, so `unrecognized` is reserved on the wire; the docs could say so.
- N6. `crates/skyzfs-agent/src/engine.rs:1469` stops with "the daemon refused it: unrecognized". That drops the code's own word, which the reader kept in the text. Include the text.
- N7. `crates/skyzfs-upload/src/queued.rs:344` allocates `Buf::zeroed(blocks)` (up to 1 MiB) while holding the slot's mutex, which the queue's thread takes every turn (vicaya says the same).
- N8. `bins/skyzfsd/src/serve.rs:928-931`: when the uploader's handler cannot be made, `volume` answers `uploads=no` while the uploader's thread runs. The doc says U is whether "the daemon has an uploader". Say instead whether the channel answers `publish`.
- N9. `bins/skyzfsd/src/commands.rs:748-767`, as vicaya says: `skyzfsd read` exits 0 and writes no file when a daemon answers neither `data` nor a refusal.
- N10. No kernel rig asks `read` or `volume`, as the description says. The claim rests on the tests of the store and the desk.

### Where I found nothing

- **`serve.rs`:**
  - the desk exists in every mode;
  - the channel opens after the start (or END_USER_RECOVERY) is answered;
  - an orderly stop closes the channel and then the desk;
  - modes without a channel are unchanged;
  - `open_channel` takes `Served` in both branches.
- **The handler's `read`:**
  - it checks the range with `checked_add`;
  - `no-answer` drops the read, because the desk skips a read whose asker has gone;
  - `ended` comes from a closed desk.
- **The deferral in `Desk::answer`:** reads that are put back go ahead of those asked meanwhile, and a desk closed meanwhile drops them.
- The CLI's parsing of `volume` and `read`.
- **The client:** a `data` answer whose length is not the one asked is `InvalidData`, and `Reply::parse` refuses `len` over `READ_MAX` before allocating.
- **The tolerance rule, by fuzzing.** I sent 3,000,000 random lines through the parsers of the base (version 3) and the head (version 4):
  - Of the replies, 661069 were read by 3, and 4 read every one of them the same.
  - 924022 were read only by 4, all within the stated tolerance: an unknown key dropped, `data`, `volume`, `range`, `disk`, or an unknown code.
  - Of the requests, 37124 were read by 3, and 4 read them the same.
  - 33525 were read only by 4, all `read` or `volume`.
  - Every line 4 reads writes back and reads the same.
  - There were no panics, and 0 findings.
- **The cross-version decode tests** are present, and the status format is unchanged.
- **The `unwrap()` rule:** the diff adds no `unwrap()` outside tests.

### Gates, run locally on a523c82 with rustc 1.100.1 (the current stable)

- `cargo fmt --all -- --check`: exit 0.
- `cargo clippy … --all-targets -- -D warnings`, exit 0 in each of four builds:
  - `--workspace`;
  - `-p skyzfsd --features test-hooks`;
  - `-p skyzfs-ublk-sys --features control-test-program`;
  - `-p skyzfs-agent-cli --features test-hooks`.
- `cargo test`, on a clean tree:
  - `--workspace`: 2192 passed, 0 failed, 16 ignored (the description's figure);
  - `-p skyzfsd --features test-hooks`: 212 passed, 0 failed;
  - `-p skyzfs-ublk-sys --features control-test-program`: 37 passed, 0 failed, 11 ignored (the kernel tests);
  - `-p skyzfs-agent-cli --features test-hooks`: 8 passed, 0 failed.
- `RUSTDOCFLAGS='-D warnings' cargo doc --no-deps -p skyzfs-control -p skyzfs-upload -p skyzfs-local -p skyzfs-agent -p skyzfsd`: exit 0, no warnings.

### Plants (one at a time, each reverted)

| Plant | Change | Result |
|---|---|---|
| f | `read_volume` refuses on a failed volume (F1's fix) | Probe: `answered 0 of 59, torn 0`. `skyzfs-local --lib`: 328 passed, 0 failed |
| a | `read_volume` ignores a write that reaches past the read's end | **Not caught** (F4): local 328, upload 211, skyzfsd with test hooks 212, all passed |
| d | `read_volume` ignores `busy` (`if false && beside_a_write …`) | Caught by `a_read_of_the_volume_waits_for_an_overlapping_write_on_the_threads` (`inplace/tests.rs:489`) and `a_read_through_the_desk_waits_for_an_overlapping_write_on_the_disk` (`tests/queued.rs:625`) |
| b | `Desk::answer` answers a declined read with its untouched buffer | Caught by the desk's test (`tests/queued.rs:625`, "the read was made while the write was on the disk") |
| c | `Desk::answer` drops a declined read instead of keeping it | Caught by the same test at the same line: the read ended early with nothing |
| e | `may_pend` true for `Unrecognized` | **Not caught**: `skyzfs-agent` 380 passed, 0 failed (F3) |
| g | `ends` false for `Unrecognized` | Caught by `a_publish_older_than_its_bound_is_given_up_once_no_request_can_pend` (`plan/tests.rs:1985`) |

The author's own plants (`VOLUME_READ_BESIDE_WRITE`, the deferral removed) match d and b.

### CI on a523c82

Read from the jobs' logs and tables, not their colours.

- **Daemon rig** (`skyzfsd`, in-place store), on each of `ubuntu-24.04`, `ubuntu-26.04` and `ubuntu-26.04-arm`:
  - 53 PASS;
  - 1 NA, `pin_c_kill_with_applied_unacknowledged`, which the in-place store's table expects;
  - 1 WAITING, `pin_failed_volume_while_a_request_is_held`, not built, as `CLAUDE.md` says;
  - the job is green.
- **Replay through skyzfsd** (pull-request budget):

  | Image | Prefixes checked | Flush boundaries | Fsync marks | Failed | `zdb -bcc` | Both controls |
  |---|---|---|---|---|---|---|
  | `ubuntu-24.04` | 119 of 2134 | 78 of 79 | 27 of 27 | 0 | exit 0 | caught as expected |
  | `ubuntu-26.04` | 122 of 2231 | 83 of 84 | 27 of 27 | 0 | exit 0 | caught as expected |

  The write-into-a-hole jobs are green.
- **Control rig:** 41 PASS on each of the three images; its kernel tests show 11 passed. The rigs' "table and judge" jobs are green.
- **Unit jobs:** `test`, `unit-arm64`, `lint`, `coverage`, `s3-backends` and `e2e-tier-a` are green.
- **Cut-daemon rig** (`record through skyzfsd`, including `-upload`): worst exit 0.
- **Agent rig:** parts a1, a2, d, f, fz, k, r and rt each ended with worst exit 0 and no FAIL line.
- **Publish rig** (`ubuntu-26.04`): failed with worst exit 2, the rig's own error. The cause is in the log: "the request starts with b'skyzfs-control ?\n' … send a greeting of HELLOS". This is the known greeting issue that #196 fixes, and not a verdict on this change.
- No kernel job asks `read` or `volume` (N10).

---
_Generated by [Claude Code](https://claude.ai/code)_
