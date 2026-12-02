# Review notes, #195 last look (head 6e1d7df)

Since 83d8c34: 02016e5 (N5: the stop's text trimmed, `refused_why`) and 6e1d7df (F7: a
person's give-up reads `Unrecognized` as silence; N8 field doc; the crate docs). Five files:
engine.rs, engine/tests.rs, plan.rs, plan/tests.rs, skyzfs-control/src/lib.rs (doc comments
only there, so the parser did not change and the fuzz was not re-run). Not committed.

## Files here

- comment.md: the comment to post.
- plants.sh: this look's plants (xr, w, n5r), each applied, run, reverted.
- The give-up probe is ../next_look/probe-give-up.rs, applied unchanged.

## Raw results (copied from the output files)

Give-up probe on 6e1d7df:
    REVIEW PROBE give-up Ended before held_until: looked absent -> Wait; not looked -> Wait
    REVIEW PROBE give-up Ended at held_until: looked absent -> Release; not looked -> Look
    REVIEW PROBE give-up NoAnswer before held_until: looked absent -> Wait; not looked -> Wait
    REVIEW PROBE give-up NoAnswer at held_until: looked absent -> Release; not looked -> Look
    REVIEW PROBE give-up Unrecognized before held_until: looked absent -> Wait; not looked -> Wait
    REVIEW PROBE give-up Unrecognized at held_until: looked absent -> Release; not looked -> Look
    REVIEW PROBE give-up Busy before held_until: looked absent -> Release; not looked -> Look
    REVIEW PROBE give-up Busy at held_until: looked absent -> Release; not looked -> Look

Plants (skyzfs-agent --lib, passed / failed):
- xr (Unrecognized taken out of given_up's silence): probe back to "Unrecognized before
  held_until: looked absent -> Release; not looked -> Look"; 381 / 1,
  a_person_gives_up_in_the_order_of_every_give_up at plan/tests.rs:2408:5:
      asked, refused with an unknown code: Release, not Wait
  (only the first new row; the other two hold with or without the fix). CAUGHT.
- w (`!seen.withdrawn` replaced by `true` in given_up's silence): 381 / 1, same test:
      asked, refused no-answer after a withdraw answered: Wait, not Release
      asked, refused with an unknown code after a withdraw answered: Wait, not Release
  CAUGHT.
- n5r (text not trimmed in refused_why): 381 / 1,
  a_stop_on_a_refusal_names_its_code_and_text at engine/tests.rs:5628:9:
      left: "the daemon refused it: unrecognized (quota )"
      right: "the daemon refused it: unrecognized (quota)"
  CAUGHT.

Gates on a clean tree at 6e1d7df, rustc 1.100.1 (current stable):
- fmt --check: exit 0
- clippy -D warnings, exit 0: --workspace --all-targets; -p skyzfsd --features test-hooks;
  -p skyzfs-ublk-sys --features control-test-program; -p skyzfs-agent-cli --features test-hooks
- test -p skyzfs-agent -p skyzfs-control: 411 passed, 0 failed
- test --workspace: 2196 passed, 0 failed, 16 ignored
- test -p skyzfs-agent-cli --features test-hooks: 8 / 0
- RUSTDOCFLAGS='-D warnings' doc --no-deps -p skyzfs-control -p skyzfs-agent: exit 0

Nit found: refused_why sits between may_pend's doc comment and may_pend (engine.rs:2179-2205),
so may_pend's doc now documents refused_why and may_pend has none.

CI on 6e1d7df: see comment.md.
