# Review notes, #195 (M3.3: control protocol 4), head a523c82

Base zfs-topology 19ded8d. Commits b0e7ff4 (the work) and a523c82 (merge of the tip;
docs/skyzfs-m3-notes.md only). 23 files, +1606 -109. Not committed.

## Files here

- comment.md: the comment to post (not posted by the review session's run).
- probe-store.diff: the two store probes (crates/skyzfs-local/src/inplace/tests.rs).
- probe-channel.rs: the slow-reader probe (bins/skyzfsd/src/control/tests.rs, mod socket).
- fuzz-drive.rs: the driver comparing the v3 (base) and v4 (head) parsers. It was built
  against copies of crates/skyzfs-control at the base and at the head, renamed v3 and v4.
- plants.sh: the textual plants (a, b, c, d, e, f, g), each applied, run and reverted.

## Raw results (copied from the output files)

Probe, store, failed volume (59 seeds):
    REVIEW PROBE failed volume: kernel read refused 59 of 59, read_volume answered 59 of 59, torn (old and new bytes) 59
Same with plant f (the failed check added):
    REVIEW PROBE failed volume: kernel read refused 59 of 59, read_volume answered 0 of 59, torn (old and new bytes) 0
Probe, store, writes held beside the read:
    REVIEW PROBE write 5+2 read 4+2: read made beside it: false
    REVIEW PROBE write 3+5 read 4+2: read made beside it: false
    REVIEW PROBE write 4+2 read 5+2: read made beside it: false
    REVIEW PROBE write 6+1 read 4+2: read made beside it: true
Probe, channel, slow reader:
    REVIEW PROBE slow reader: 1048610 bytes read in all; the other client's request waited 21.001410915s (IO_LIMIT 10s) and got Ok(Pending)
Fuzz:
    lines 3000000: replies read by 3 661069, by 4 only 924022; requests read by 3 37124, by 4 only 33525; findings 0

Plants (per command: passed / failed):
- f: probe as above; skyzfs-local --lib 328 / 0 (1 ignored; the two probes included)
- a (`&& to <= end`): skyzfs-local --lib 328 / 0; skyzfs-upload 211 / 0; skyzfsd --features test-hooks 212 / 0. NOT CAUGHT.
- d (busy ignored): skyzfs-local --lib 327 / 1 (inplace/tests.rs:489); skyzfs-upload 130 / 1 (tests/queued.rs:625; later binaries not run)
- b (declined read answered): skyzfs-upload 130 / 1 (tests/queued.rs:625, "the read was made while the write was on the disk")
- c (declined read dropped): skyzfs-upload 130 / 1 (same line)
- e (may_pend true for Unrecognized): skyzfs-agent 380 / 0. NOT CAUGHT.
- g (ends false for Unrecognized): skyzfs-agent 379 / 1 (plan/tests.rs:1985: "Refused(Unrecognized, \"\"), asked: Wait, not Look"; "at held_until: Release, not Look")

Gates on a clean tree at a523c82, rustc 1.100.1, CARGO_PROFILE_DEV_DEBUG=0:
- fmt --check: exit 0
- clippy -D warnings, exit 0: --workspace --all-targets; -p skyzfsd --features test-hooks;
  -p skyzfs-ublk-sys --features control-test-program; -p skyzfs-agent-cli --features test-hooks
- test --workspace: 2192 passed, 0 failed, 16 ignored
- test -p skyzfsd --features test-hooks: 212 / 0
- test -p skyzfs-ublk-sys --features control-test-program: 37 / 0, 11 ignored
- test -p skyzfs-agent-cli --features test-hooks: 8 / 0
- doc -D warnings (control, upload, local, agent, skyzfsd): exit 0

CI on a523c82 (runs 46966689302 daemon rig, 46966689284 replay rig, 46966689367 control rig,
46966689191 agent rig, 46966689276 cut-daemon, 46966689492 publish rig, 46966689403 ci,
46966646339 skyzfs-ci):
- daemon rig, 24.04 / 26.04 / 26.04-arm: 53 PASS, 1 NA (pin_c_kill_with_applied_unacknowledged),
  1 WAITING (pin_failed_volume_while_a_request_is_held), green
- replay through skyzfsd: 24.04 119 of 2134 prefixes, flush boundaries 78 of 79, 0 failed, zdb 0,
  controls as expected; 26.04 122 of 2231, 83 of 84, 0 failed, zdb 0, controls as expected
- control rig: 41 PASS on each image
- publish rig: worst exit 2, "the request starts with b'skyzfs-control ?\n' ... send a greeting of HELLOS" (known, #196)
- agent rig: a1 a2 d f fz k r rt, each worst exit 0 and no FAIL line

## Reading notes

- Torn read within one instance: sound. busy entries are added in on_thread (queue thread) and
  removed in collect(); write-zeroes runs on the queue thread in 1 MiB direct steps (zero,
  inplace.rs:1777); read_volume runs on the queue thread with &mut self.
- Take-over: channel opens after the start / END_USER_RECOVERY is answered (serve.rs:1594),
  before the reissued requests may have been received; a write applied in part by the dead
  instance is visible until reissued (F5).
- Failure path keeps the channel open through note, wait (ANSWER_LOOKS 200 x 10 ms), delete,
  stop, join (serve.rs:1694-1766); desk.answer runs every turn while !ended (serve.rs:1338-1359).
- may_pend (engine.rs:2187) false for Unrecognized; ends (plan.rs:829) true; give-up at the
  bound (plan.rs:960) releases without a withdraw. away() (silence) waits until held_until.
- Design §4.1 line 162: "exclusive with a kernel attachment to the same volume" (F6).
- vicaya (Gemini) posted 7 inline comments at 20:52 on a523c82; F1, F2, N2, N7, N9 agree with
  them. No Codex comments at the time of reading.

## Housekeeping

The scratchpad ran out of disk during the first build. Deleted: the scratchpad's stale
`target188` (about 12 GB of build output from the review of #188), the worktree's own
`target`, the fuzz harness's first target, and later the shared scratch `target` (15 GB),
rebuilt with debug info off. Nothing outside the scratchpad was touched.
