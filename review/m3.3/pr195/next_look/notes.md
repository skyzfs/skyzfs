# Review notes, #195 next look (head 83d8c34)

Base 9666ce1 (the merge of #196). Since the last look (a523c82): 9f3bba8 and ee49ae1 (the
answers), 7e83065 and 83d8c34 (merges of zfs-topology). Both merges have an empty
`git show --remerge-diff`: no conflict was resolved. 7e83065 brings design text, M3 notes and
replay-rig Python; 83d8c34 brings #196's four tests/kernel scripts. Not committed.

## Files here

- comment.md: the comment to post.
- plants.sh: the plants of this look (a, f1, f1o, e, g, x, p1, p2), each applied, run, reverted.
- probe-give-up.rs: the new probe of a person's give-up (appended to plan/tests.rs).
- The store probes and the slow-reader probe are the first look's (../probe-store.diff,
  ../probe-channel.rs), applied unchanged.

## Raw results (copied from the output files)

Store probes on 83d8c34:
    REVIEW PROBE write 5+2 read 4+2: read made beside it: false
    REVIEW PROBE write 3+5 read 4+2: read made beside it: false
    REVIEW PROBE write 4+2 read 5+2: read made beside it: false
    REVIEW PROBE write 6+1 read 4+2: read made beside it: true
    REVIEW PROBE failed volume: kernel read refused 59 of 59, read_volume answered 0 of 59, torn (old and new bytes) 0

Slow-reader probe on 83d8c34 (Channel::open, IO_LIMIT 10 s):
    REVIEW PROBE slow reader: 229410 bytes read in all; the other client's request waited 9.723599246s (IO_LIMIT 10s) and got Ok(Pending)
(On a523c82: 1048610 bytes, 21.001410915s.)

Give-up probe on 83d8c34:
    REVIEW PROBE give-up Ended before held_until: looked absent -> Wait; not looked -> Wait
    REVIEW PROBE give-up Ended at held_until: looked absent -> Release; not looked -> Look
    REVIEW PROBE give-up NoAnswer before held_until: looked absent -> Wait; not looked -> Wait
    REVIEW PROBE give-up NoAnswer at held_until: looked absent -> Release; not looked -> Look
    REVIEW PROBE give-up Unrecognized before held_until: looked absent -> Release; not looked -> Look
    REVIEW PROBE give-up Unrecognized at held_until: looked absent -> Release; not looked -> Look
    REVIEW PROBE give-up Busy before held_until: looked absent -> Release; not looked -> Look
    REVIEW PROBE give-up Busy at held_until: looked absent -> Release; not looked -> Look
Same with plant x (`| Code::Unrecognized` added to given_up's silent pattern):
    REVIEW PROBE give-up Unrecognized before held_until: looked absent -> Wait; not looked -> Wait
    REVIEW PROBE give-up Unrecognized at held_until: looked absent -> Release; not looked -> Look
    (the other six lines unchanged)

Plants (passed / failed per command):
- a (`&& to <= end`): store probe table becomes true, true, false, true; skyzfs-local --lib
  328 / 1, a_read_of_the_volume_waits_for_an_overlapping_write_on_the_threads at
  inplace/tests.rs:505:17, "2 blocks from 3: read beside the write". CAUGHT.
- f1 (failed check removed): probe "read_volume answered 59 of 59, torn (old and new bytes) 59";
  skyzfs-local --lib 328 / 1, a_read_of_a_failed_volume_is_refused at tests.rs:554:44,
  "called `Result::unwrap_err()` on an `Ok` value: true". CAUGHT.
- f1o (failed check moved before the range checks): skyzfs-local --lib 328 / 1, same test at
  tests.rs:559:5, "left: Other, right: InvalidInput". CAUGHT.
- e (may_pend without Unrecognized): skyzfs-agent --lib 380 / 1,
  the_record_says_asked_before_the_request_is_sent at engine/tests.rs:3972:9,
  "Unrecognized: Some(Held(Taken {...})) left: false right: true". CAUGHT.
- g (ends true for Unrecognized): skyzfs-agent --lib 380 / 1,
  a_publish_older_than_its_bound_is_given_up_once_no_request_can_pend at plan/tests.rs:1986:5:
      Refused(Unrecognized, ""), asked: Look, not Wait
      Refused(Unrecognized, ""), asked, at held_until: Look, not Release
      Refused(Unrecognized, ""), asked, withdrawn, absent: Release, not Wait
      Refused(Unrecognized, ""), asked, withdrawn, absent: reported Some(Refused(Unrecognized)), not None
      Refused(Unrecognized, ""), held, an hour after: Look, not Wait
  CAUGHT.
- x (the F7 fix, not a mutant): skyzfs-agent --lib 381 / 0 (probe included). Nothing pins
  either reading of an unknown code in a person's give-up.
- p1 (answer deadline set afresh at each write): skyzfsd --features test-hooks --lib 211 / 1,
  an_answer_taken_slowly_holds_the_thread_no_longer_than_its_limit at control/tests.rs:1076:9,
  "10.135335486s". CAUGHT.
- p2 (one deadline, whole buffer in one write): same test, 211 / 1, "10.647780961s". CAUGHT.

Fuzz (v3 at the old base vs v4 = the head's lib.rs, sha256 28a87e40...):
    lines 3000000: replies read by 3 661069, by 4 only 924022; requests read by 3 37124, by 4 only 33525; findings 0

Gates on a clean tree at 83d8c34, rustc 1.100.1 (current stable), CARGO_PROFILE_DEV_DEBUG=0:
- fmt --check: exit 0
- clippy -D warnings, exit 0: --workspace --all-targets; -p skyzfsd --features test-hooks;
  -p skyzfs-ublk-sys --features control-test-program; -p skyzfs-agent-cli --features test-hooks
- test --workspace: 2195 passed, 0 failed, 16 ignored
- test -p skyzfsd --features test-hooks: 214 / 0
- test -p skyzfs-ublk-sys --features control-test-program: 37 / 0, 11 ignored
- test -p skyzfs-agent-cli --features test-hooks: 8 / 0
- RUSTDOCFLAGS='-D warnings' doc --no-deps (control, upload, local, agent, skyzfsd): exit 0

CI on 83d8c34: see comment.md, "CI".
