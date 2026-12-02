## Next look at `83d8c34`

**Verdict: one finding blocks, F7 (new).** When a person gives up a publish, an unknown refusal code still reads as "nothing pends", and the hold is released at once. Ruling (a) did not reach that path. The fix is one code in one pattern, and every agent test passes with it. F1, F2, F4, F5 and F6 are settled. F3 is settled in `may_pend` and `ends`; F7 is what is left of it. The nits are fixed or answered; two small leftovers are below (N5, N8). Gates are clean, and the fuzz of the tolerance rule finds nothing. CI is below: the greeting rigs now pass.

I formed my view from the diff `a523c82..83d8c34` before reading the answer.

### F7 (blocking, new): a person's give-up reads an unknown code as "nothing pends"

`plan::given_up` (`crates/skyzfs-agent/src/plan.rs:620`) reads the daemon as silent only on `ended`, `no-answer` and `no-upload` (`:628`). Its own `may_pend` (`:641-644`) does not name `Unrecognized` either. So when a person gives up an asked publish and the daemon refuses `progress` with a code this agent does not know, the plan does two things:

- it looks `snap/t` up;
- if `snap/t` is absent, it releases the hold at once, before `held_until`.

With `ended` in the same place, it waits. The probe below plans `by(Person::GiveUp, asked())` with `seen().refused(code)`, one millisecond before `held_until` (output copied from the run):

```
REVIEW PROBE give-up Ended before held_until: looked absent -> Wait; not looked -> Wait
REVIEW PROBE give-up NoAnswer before held_until: looked absent -> Wait; not looked -> Wait
REVIEW PROBE give-up Unrecognized before held_until: looked absent -> Release; not looked -> Look
REVIEW PROBE give-up Busy before held_until: looked absent -> Release; not looked -> Look
```

- **This is the path a person is likely to take.** After an unknown code, the agent stops on the publish (`onward`, `Stop::Refused`). The stop releases nothing, but the give-up that follows it releases the hold at once.
- **Rule (b) does not make it safe.** The refusal answers `progress`. So "the request was not taken" says only that the `progress` was not taken. It says nothing of the publish, just as `no-answer` to `progress` says nothing of it.
- **Two texts say otherwise on this path:**
  - the crate docs (`crates/skyzfs-control/src/lib.rs:85-86`): "the agent takes it as the daemon's silence (`crates/skyzfs-agent`, `ends`)";
  - the description: "the request may pend, the agent stops without releasing anything".
- **Why it blocks:** ruling (a); L5 of #144 (never release the hold while a request may pend); B1 of #149 (in a give-up, a daemon that cannot say is away until a withdraw of the agent's own has been answered). If the lead meant ruling (a) for the age bound only, F7 does not block. That is the lead's call, and it has been asked.
- **Fix, tried here as plant x:** add `| Code::Unrecognized` to the pattern at `:628`.
  - Result: `cargo test -p skyzfs-agent --lib` gives 381 passed, 0 failed (the probe included).
  - The probe then reads `Unrecognized` as it reads `Ended`: "Unrecognized before held_until: looked absent -> Wait; not looked -> Wait", and Release at `held_until`.
  - No test pins either reading today. The rows belong in `a_person_gives_up_in_the_order_of_every_give_up`, beside "asked, refused no-upload" and "asked, refused no-answer, at held_until".

### The earlier findings

**F1: settled.**
- `read_volume` refuses a failed volume after the two range checks (`inplace.rs:3203-3205`). The handler maps every store error to `disk` on one arm (`handler.rs:293-300`).
- My probe: a write fails after leaving part of itself on the image, 59 seeds. It now reads "kernel read refused 59 of 59, read_volume answered 0 of 59, torn (old and new bytes) 0". On `a523c82` it was answered 59 of 59 and torn 59.
- Plants:
  - with the check taken out, `a_read_of_a_failed_volume_is_refused` fails (`inplace/tests.rs:554`, "called `Result::unwrap_err()` on an `Ok` value: true"), and the probe is back to 59 torn;
  - with the check moved before the range checks, the same test fails at `:559` ("left: Other, right: InvalidInput"). So the test pins that a range past the end still answers `range`.
- Other paths to the image:
  - the desk calls `read_volume` again at every turn for a read it deferred (`queued.rs:235`), so a read deferred before a failure is refused after it;
  - a write-zeroes that fails on the queue's thread sets `failed` before the desk answers that turn.

  I found no other way for the channel to read the image.
- The daemon-side test: I accept your answer. The handler's one arm is covered by `read_and_volume_answer_the_served_volume` with a disk error, and the store's test covers the failed volume.

**F2: settled.**
- **The deadline:**
  - Before each piece, the answer sets `SO_SNDTIMEO` to the time left before one deadline (`server.rs:155-176`).
  - The deadline is set at the first write, and `control::answer` writes nothing until the handler has answered.
  - With no time left, a write is `TimedOut` and `write_all` gives up.
- **Retries:**
  - `write_all` retries an `EINTR` and continues a partial write, and each new write takes the time left afresh.
  - std rounds a remainder below a microsecond up to 1 µs, never down to "no timeout".
- **The request side:** the request's deadline and `Timed::read` are unchanged. The read needs no pieces: a receive returns what has arrived, and its timeout is one budget for the whole wait.
- **Probe:** my slow-reader probe uses `Channel::open`, so `IO_LIMIT` is 10 s, and the peer takes 64 KiB every 7 s. It reads "229410 bytes read in all; the other client's request waited 9.723599246s (IO_LIMIT 10s) and got Ok(Pending)". On `a523c82` it read 1048610 bytes and waited 21.0 s.
- **Plants:** each is caught by `an_answer_taken_slowly_holds_the_thread_no_longer_than_its_limit` (`control/tests.rs:1076`), whose bound is 4 s:
  - the deadline set afresh at every write: 10.135335486s;
  - one deadline, but the whole buffer in one write: 10.647780961s.
- **A fast reader:** the test's second peer is answered with the whole 1 MiB `data`, well within the limit.
- **Not a finding:** "the answer ends within about twice its limit" (`server.rs:169-173`) assumes that a 16 KiB piece fits in one socket buffer. It does while the send buffer is above about 32 KiB, and the default is 208 KiB.

**F3: settled where the PR put it.**
- **The code:**
  - `may_pend` (`engine.rs:2200`) is true for `Unrecognized`, and `ends` (`plan.rs:831`) is false.
  - At the bound, `onward` reaches `away()`: it waits, then releases at `held_until` with no withdraw, as for `ended`.
  - Short of the bound, it stops, and the stop releases nothing.
- **Plants:**
  - e reversed: `the_record_says_asked_before_the_request_is_sent` fails (`engine/tests.rs:3972`, "Unrecognized: Some(Held(…)) left: false right: true");
  - g reversed: `a_publish_older_than_its_bound_is_given_up_once_no_request_can_pend` fails on all four cases, in five lines:
    ```
    Refused(Unrecognized, ""), asked: Look, not Wait
    Refused(Unrecognized, ""), asked, at held_until: Look, not Release
    Refused(Unrecognized, ""), asked, withdrawn, absent: Release, not Wait
    Refused(Unrecognized, ""), asked, withdrawn, absent: reported Some(Refused(Unrecognized)), not None
    Refused(Unrecognized, ""), held, an hour after: Look, not Wait
    ```
- **The table:** the new expectation is the intended one. `Unrecognized` now takes the "keep" row, which `ended`, `no-answer` and `no-upload` take:
  - wait;
  - release at `held_until`;
  - wait after a withdraw that found nothing;
  - wait for a held publish an hour on.

  The table still runs every code against every answer, so no case lost coverage. The code only moved from "end" to "keep".
- **Rule (b):** the text matches the code. Its last sentence holds once F7 is fixed.
- **The other places that read a refusal:**
  - retention's `retire` and `look` (`engine/retain.rs:389-404`, `:683`) keep the snapshot and give the code with its text;
  - `report` gives `Report::Refused` only where `ends` is true;
  - skyzfsd never names `Unrecognized`, since it sends only codes it knows;
  - the agent's own status and log lines name a refusal only through `Report::Refused`.

  Only `given_up` reads the code as "nothing pends".

**F4: settled.** The four ranges are in the store's test. Plant a now fails it (`inplace/tests.rs:505`, "2 blocks from 3: read beside the write"). My probe's table on the head is unchanged:

| write | read | made |
|---|---|---|
| 5+2 | 4+2 | false |
| 3+5 | 4+2 | false |
| 4+2 | 5+2 | false |
| 6+1 | 4+2 | true |

**F5: settled.** It is documented at `read_volume` and in `queued.rs`'s module docs.

**F6: settled; the design is the lead's.** §4.1 now says a `read` is served beside a kernel attachment, from the store's own queue, and sees every write acknowledged before it. The code does exactly that:
- the desk exists in every mode;
- the read runs on the queue's thread between turns;
- it declines while an overlapping write is out on the threads;
- it is refused on a failed volume.

One word for the lead: the design writes `read OFF LEN`, while the wire is `read off=O len=L`.

### Nits

- N1, N4, N6, N7 and N9 are fixed as claimed.
- N2, N3 and N10 are fixed in the description. `record.rs:367-371` writes no line for `cuts`, `progress`, `look`, `read` or `volume`, as the description now says.
- N5 is left, with a reason I accept. With N6 it now shows in the stop's message: `refused newcode`, with no text, keeps the text `newcode ` and gives "the daemon refused it: unrecognized (newcode )". A trim there would be nice; it does not block.
- N8: the module's table is fixed. The field doc `VolumeReply::uploads` (`crates/skyzfs-control/src/lib.rs:478`) still says "Whether the daemon has an uploader".

### The merges

`7e83065` and `83d8c34` resolve no conflict: `git show --remerge-diff` is empty for both.
- `7e83065` brings design text, M3 notes and replay-rig Python.
- `83d8c34` brings #196's four `tests/kernel/` scripts.

Neither changes Rust.

### Plants on `83d8c34`

Each plant was applied alone and then reverted. The results are copied from the runs.

| plant | what | result |
|---|---|---|
| a | the store ignores a write that runs past the read's end | caught: `a_read_of_the_volume_waits_for_an_overlapping_write_on_the_threads`, "2 blocks from 3: read beside the write" |
| f1 | the failed check taken out | caught: `a_read_of_a_failed_volume_is_refused`, the read was made |
| f1o | the failed check before the range checks | caught: same test, "left: Other, right: InvalidInput" |
| e | `may_pend` false for `Unrecognized` | caught: `the_record_says_asked_before_the_request_is_sent` |
| g | `ends` true for `Unrecognized` | caught: `a_publish_older_than_its_bound_is_given_up_once_no_request_can_pend`, five lines |
| p1 | the answer's deadline set afresh at each write | caught: `an_answer_taken_slowly_holds_the_thread_no_longer_than_its_limit`, 10.135335486s |
| p2 | one deadline, the whole buffer in one write | caught: same test, 10.647780961s |
| x | F7's fix (not a mutant) | 381 / 0 in `skyzfs-agent --lib`; nothing pins the give-up's reading |

### Gates on `83d8c34`

These ran on a clean tree with rustc 1.100.1, the current stable.
- `cargo fmt --all -- --check`: clean.
- `cargo clippy --all-targets -- -D warnings`: clean in four builds:
  - `--workspace`;
  - `-p skyzfsd --features test-hooks`;
  - `-p skyzfs-ublk-sys --features control-test-program`;
  - `-p skyzfs-agent-cli --features test-hooks`.
- `cargo test`:
  - `--workspace`: 2195 passed, 0 failed, 16 ignored;
  - `-p skyzfsd --features test-hooks`: 214 / 0;
  - `-p skyzfs-ublk-sys --features control-test-program`: 37 / 0, 11 ignored;
  - `-p skyzfs-agent-cli --features test-hooks`: 8 / 0.
- `RUSTDOCFLAGS='-D warnings' cargo doc --no-deps` for skyzfs-control, skyzfs-upload, skyzfs-local, skyzfs-agent and skyzfsd: clean.
- **The fuzz.** The parser was refactored (`pairs_of`), so I ran it again. It compares version 3's reader with the head's on 3,000,000 lines: "replies read by 3 661069, by 4 only 924022; requests read by 3 37124, by 4 only 33525; findings 0". The counts are the same as on `a523c82`.

### CI on `83d8c34` (from the tables, not the colours)

There are 51 check runs: 46 succeeded, 5 were skipped, and none failed.

**The daemon rig** ([run](https://github.com/skyzfs/skyzfs/actions/runs/46982123311)), on 24.04, 26.04 and 26.04-arm: 55 pins on each image, the same as on `a523c82`.
- 53 PASS.
- 1 NA, which is in the expected table: `pin_c_kill_with_applied_unacknowledged`.
- 1 WAITING: `pin_failed_volume_while_a_request_is_held`.
- The controls fail, as controls should.

**The replay rig through skyzfsd** ([run](https://github.com/skyzfs/skyzfs/actions/runs/46982123247)):

| image | prefixes checked | flush boundaries | failed | `zdb -e -bcc` | base prefixes |
|---|---|---|---|---|---|
| 24.04 | 121 of 2122 | 80 of 81 | 0 | exit 0 | 4 of 4 |
| 26.04 | 122 of 2104 | 83 of 84 | 0 | exit 0 | 2 of 2 |

The controls are as expected. "Write into a hole", on both images: 0 violations in each of the six rows, and `withheld` caught in each.

**The control rig** ([run](https://github.com/skyzfs/skyzfs/actions/runs/46982123601)): 41 PASS on each of 24.04, 26.04 and 26.04-arm. The four `ctl_` controls fail, as the table expects.

**The cut-daemon rig** ([run](https://github.com/skyzfs/skyzfs/actions/runs/46982123154)):
- worst exit 0 on 26.04, 26.04-arm and 26.04-upload;
- 160, 160 and 79 PASS, and no FAIL;
- of the controls, 342 were caught and 38 were the same, each as expected.

**The publish rig** ([run](https://github.com/skyzfs/skyzfs/actions/runs/46982123195)):
- worst exit 0; on `a523c82` it ended with exit 2 at the greeting;
- 162 pins ok, and none otherwise;
- the three controls caught;
- `pin_answer_version` reads "refused version this daemon speaks `skyzfs-control 4`".

**The agent rig** ([run](https://github.com/skyzfs/skyzfs/actions/runs/46982123259)): a1, a2, d, f, fz, k, r and rt each end with worst exit 0, and every pin is ok.

**The rest:** `ci` (test, lint, unit-arm64, s3-backends, chart-lint), `coverage`, `e2e` and `k3s-smoke` all succeeded.

The description still says "CI on `83d8c34`: running"; it can now say what ran.

### What blocks

F7 alone. Everything else is settled or a nit. Once F7 is fixed and its rows are in the give-up table, I see nothing else that blocks the merge.

---
_Generated by [Claude Code](https://claude.ai/code)_
