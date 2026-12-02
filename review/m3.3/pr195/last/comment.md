## Last look at `6e1d7df`

**Verdict: nothing blocks.**
- **F7:** fixed, and pinned by the new rows.
- **N5 and N8:** fixed.
- **The diff:** it holds nothing else.
- **Gates:** clean.
- **CI:** all green; the tables are below.
- **One new nit (N12):** it does not block.

I formed my view from the diff `83d8c34..6e1d7df` before reading the answer.

### F7: fixed

`plan::given_up` now reads `Unrecognized` as silence at its silence pattern (`crates/skyzfs-agent/src/plan.rs:632`), beside `ended`, `no-answer` and `no-upload`. Its own `may_pend` (`:647`) rightly stays without it, as for those three: past `held_until`, the give-up looks `snap/t` up and then releases, with no withdraw. That is how the age bound reads silence (`ends`, `away()`), and so it is what ruling (a) asks.

My probe now reads (copied from the run):

```
REVIEW PROBE give-up Unrecognized before held_until: looked absent -> Wait; not looked -> Wait
REVIEW PROBE give-up Unrecognized at held_until: looked absent -> Release; not looked -> Look
```

The other six lines are unchanged: `Ended` and `NoAnswer` wait and then release, and `Busy` releases.

The three new rows in `a_person_gives_up_in_the_order_of_every_give_up` (`plan/tests.rs:2355-2377`):
- **Plant xr** takes the fix out. The test then fails on the first row only: "asked, refused with an unknown code: Release, not Wait". That is what the answer claims. The other two rows pin the release at `held_until` and after an answered withdraw, which holds with or without the fix.
- **Plant w** makes the give-up's silence ignore an answered withdraw. The test then fails on the third row and on the existing `no-answer` row:
  ```
  asked, refused no-answer after a withdraw answered: Wait, not Release
  asked, refused with an unknown code after a withdraw answered: Wait, not Release
  ```

The crate docs (`crates/skyzfs-control/src/lib.rs`, "What a reader tolerates") and the description now say that a person's give-up keeps the hold too.

### N5: fixed

- `refused_why` (`engine.rs:2193`) trims the refusal's text.
- The parser did not change: the diff of `crates/skyzfs-control/src/lib.rs` is doc comments only.
  - The reader still keeps `quota ` for `refused quota`, as its test pins.
  - `refused unrecognized x` still parses as the known word. The crate's round trip pins this: every code, `unrecognized` included, with a text.
  - So I did not run the fuzz again.
- **Plant n5r** takes the trim out. `a_stop_on_a_refusal_names_its_code_and_text` then fails: left "the daemon refused it: unrecognized (quota )", right "the daemon refused it: unrecognized (quota)".

### N8: fixed

The field doc of `VolumeReply::uploads` now says that U is whether the channel answers `publish`.

### No other diff

`02016e5` and `6e1d7df` touch five files: `engine.rs`, `engine/tests.rs`, `plan.rs`, `plan/tests.rs` (all under `crates/skyzfs-agent/src/`) and `crates/skyzfs-control/src/lib.rs`. All of it is described above.

### N12 (new; does not block)

`refused_why` was put between `may_pend`'s doc comment and `may_pend` itself (`engine.rs:2179-2205`). As a result:
- `may_pend`'s doc ("Whether a request to publish answered `answer` may still pend …") now runs straight into "Why a publish stopped on a refusal …", and documents `refused_why`;
- `may_pend` has no doc at all.

The fix is to move `refused_why` above that doc comment, or below `may_pend`. No lint catches this, since both functions are private.

### Plants on `6e1d7df`

Each plant was applied alone, run, and reverted. The results are copied from the runs.

| plant | what | result |
|---|---|---|
| xr | `Unrecognized` taken out of the give-up's silence (F7 undone) | caught: `a_person_gives_up_in_the_order_of_every_give_up`, "asked, refused with an unknown code: Release, not Wait" |
| w | the give-up's silence ignores an answered withdraw | caught: same test, two rows "… after a withdraw answered: Wait, not Release" |
| n5r | the stop's text not trimmed (N5 undone) | caught: `a_stop_on_a_refusal_names_its_code_and_text`, "unrecognized (quota )" |

### Gates on `6e1d7df`

These ran on a clean tree with rustc 1.100.1, the current stable.
- `cargo fmt --all -- --check`: clean.
- `cargo clippy --all-targets -- -D warnings` is clean in four builds:
  - `--workspace`;
  - `-p skyzfsd --features test-hooks`;
  - `-p skyzfs-ublk-sys --features control-test-program`;
  - `-p skyzfs-agent-cli --features test-hooks`.
- `cargo test`:
  - `-p skyzfs-agent -p skyzfs-control`: 411 passed, 0 failed;
  - `--workspace`: 2196 passed, 0 failed, 16 ignored;
  - `-p skyzfs-agent-cli --features test-hooks`: 8 / 0.
- `RUSTDOCFLAGS='-D warnings' cargo doc --no-deps -p skyzfs-control -p skyzfs-agent`: clean.

### CI on `6e1d7df` (from the tables, not the colours)

There are 51 check runs: 46 succeeded, 5 were skipped, and none failed.

**The daemon rig** ([run](https://github.com/skyzfs/skyzfs/actions/runs/46993194212)), on 24.04, 26.04 and 26.04-arm: 55 pins on each image, the same as at `83d8c34`.
- 53 PASS.
- 1 NA, which is in the expected table: `pin_c_kill_with_applied_unacknowledged`.
- 1 WAITING: `pin_failed_volume_while_a_request_is_held`.
- No FAIL.

**The replay rig through skyzfsd** ([run](https://github.com/skyzfs/skyzfs/actions/runs/46993194183)):

| image | prefixes checked | flush boundaries | failed | `zdb -e -bcc` | base prefixes |
|---|---|---|---|---|---|
| 24.04 | 123 of 2209 | 81 of 82 | 0 | exit 0 | 4 of 4 |
| 26.04 | 122 of 2132 | 83 of 84 | 0 | exit 0 | 2 of 2 |

Every control is as expected. "Write into a hole", on both images: 0 violations in each of the six rows, and `withheld` caught in each.

**The control rig** ([run](https://github.com/skyzfs/skyzfs/actions/runs/46993194216)): 41 PASS on each of 24.04, 26.04 and 26.04-arm. The four `ctl_` controls fail, as the table expects.

**The cut-daemon rig** ([run](https://github.com/skyzfs/skyzfs/actions/runs/46993194320)):
- worst exit 0 on 26.04, 26.04-arm and 26.04-upload;
- 160, 160 and 79 PASS, and no FAIL;
- of the controls, 342 were caught and 38 were the same, each as expected.

**The publish rig** ([run](https://github.com/skyzfs/skyzfs/actions/runs/46993194392)):
- worst exit 0;
- 162 pins ok, and none otherwise;
- the three controls caught.

**The agent rig** ([run](https://github.com/skyzfs/skyzfs/actions/runs/46993194430)): a1, a2, d, f, fz, k, r and rt each end with worst exit 0. Every pin is ok, and every control is caught.

**The rest:** `ci` (test, lint, unit-arm64, s3-backends, chart-lint), `coverage`, `e2e` and `k3s-smoke` all succeeded.

### What blocks

Nothing. The review session sees nothing that blocks the merge. N12 is a doc fix that can go in with the merge or after it.

---
_Generated by [Claude Code](https://claude.ai/code)_
