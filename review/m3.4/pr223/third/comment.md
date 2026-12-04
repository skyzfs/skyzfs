## Third look at #223 at b152d72d60edc0f724a1ac0246aa54d11454cecf

**Verdict.** No defect, and nothing blocks the merge on my side. It cannot merge yet only because CI at this head is still running (see "CI" at the end).

- **The head.** It is b152d72. It moved from b231bc7 by one commit, which answers the automated review's two findings.
- **Finding 1 (txg 0) is fixed.** Two differing pairs with the even one at transaction group 0 are now refused (`UnsyncedFirst`).
- **The order of the checks** is identity, then the same txg, then txg 0. I found no state where that order gives a wrong refusal or a wrong accept against OpenZFS 2.4.1. Where two checks apply at once, every order refuses, and only the error named differs. No test pins the order. I think that is fine, and I give a suggestion below.
- **Finding 2 (the device number) is fixed.** `parse_dev` refuses every edge input I tried with exit 2, and lets through only what fits.
- **The new trial.** The `args` step fails on the old `sscanf` parse, and on the old GUID parse, each built alone.
- **Planted faults.** Every fault I planted in the rule and in the new test was caught, except the two reorderings.

**What changed (b231bc7..b152d72).** One commit, b152d72, changing four files:

- `crates/skyzfs-nvlist/src/lib.rs`: `LabelError::UnsyncedFirst` and its check;
- `crates/skyzfs-nvlist/src/tests.rs`: the test `two_pairs_with_the_even_one_at_group_zero_are_refused`;
- `contrib/skyzfs-reguid/skyzfs-reguid.c`: `parse_dev` and the tighter `parse_u64`;
- `contrib/skyzfs-reguid/trials.sh`: the `args` step.

I read the diff first, then the answers on the two threads (r4798293476 and r4798293820), then the description's new lines.

### 1. `UnsyncedFirst` and the order of the checks

**The rule now** (`crates/skyzfs-nvlist/src/lib.rs:445-460`). When the two pairs differ, it refuses in this order:

1. different identity: `OtherDevice`, given at label 1;
2. the same txg: `Disagrees`, given at label 1;
3. the even pair at txg 0: `UnsyncedFirst`, given at label 0.

Otherwise it reads the pair with the newest txg not above the group.

**Against `vdev_label_read_config`** (`module/zfs/vdev_label.c:838-855`). `read_labels` requires all four labels to read, so ZFS's first valid label is always L0. Call the even pair's txg *e*, the odd pair's *o*, and the cut's group *g*.

| state | ZFS reads | the rule | same? |
|---|---|---|---|
| pairs equal, at 0 | L0 | L0, at any group | yes |
| pairs differ, `e = 0` | L0 (txg 0), whatever L1 holds | refused | refusal |
| pairs differ, `e > 0`, `o = 0`, `e ≤ g` | L0 (L1 at 0 is skipped: a configuration is already held) | even | yes |
| pairs differ, `e > 0`, `o = 0`, `e > g` | L1 (L0 skipped above the group; L1 at 0 taken as the first) | odd (the only pair not above the group) | yes |
| pairs differ, both > 0 | the newest not above `g`, or nothing | the same, or `AfterGroup` | yes |

Where the rule differs from ZFS, it refuses. In no state does it read a pair ZFS would not read.

**Order.** The three checks overlap in exactly two states:

- **(a)** The even pair is at 0, and the pairs name different identities. The rule says `OtherDevice` where it could say `UnsyncedFirst`.
- **(b)** Both pairs are at 0 and their lists differ. The rule says `Disagrees`.

In both, ZFS reads L0 whatever the odd pair holds, and the rule refuses in every order. So no order gives a wrong accept or a wrong refusal; only the error's name changes.

I found no ZFS write that leads to (a) or (b) on a data leaf:

- `vdev_label_init` writes txg 0 only under a newly generated guid. On a fresh skyzfs volume there are no older labels for it to leave behind; a label not yet written fails its checksum and is refused first.
- No recorded cut has the even pair at 0.

The refusal names a true property of the labels either way, and the restore's answer (pick another snapshot) is the same. I count the order as right.

If the error is meant to name why ZFS's read would differ, `UnsyncedFirst` first would say that in both states. ZFS's choice there depends on L0's txg alone.

**Planted faults in the rule**, one at a time, each restored. The `every_recorded_cut…` test still shows 324 cuts, 37 read between the pairs, and the same three refusals.

| plant | caught by |
|---|---|
| the txg-0 check removed | `two_pairs_with_the_even_one…` |
| the odd pair's txg checked instead | `two_pairs_with_the_even_one…`, `every_recorded_cut…` (the group-4 cuts have the odd pair at 0) |
| either pair at 0 refused | `two_pairs_with_the_even_one…`, `every_recorded_cut…` |
| the even pair at 0 refused even when the pairs agree | `two_pairs_with_the_even_one…` (the four-at-0 block) |
| refused only where the rule would read otherwise than ZFS (`o ≤ g`) | `two_pairs_with_the_even_one…` (groups 0 and T-1) |
| the even pair taken, as ZFS does, instead of refused | `two_pairs_with_the_even_one…` |
| given at label 1 | `two_pairs_with_the_even_one…` |
| `Disagrees` instead of `UnsyncedFirst` | `two_pairs_with_the_even_one…` |
| **the txg-0 check moved first** | **not caught** |
| **the txg-0 check moved between identity and the same-txg check** | **not caught** |

The two reorderings are expected not to be caught, by the analysis above. The order is stated in the answer on the thread, but no test holds it.

**Planted faults in the new test's expectations** (`tests.rs:918`), with the rule correct. Each made the test fail:

- the refusal expected at label 1;
- the odd pair at 0, cut at or after the even pair's group, expecting the odd list;
- below the even pair's group, expecting the even list;
- all four labels at 0, expecting the old list.

**Wording (optional).** `UnsyncedFirst`'s doc (`lib.rs:367-373`) says ZFS "takes the first label it reads at group 0 as it is". ZFS takes a label at 0 only while it holds no configuration yet. The test's doc says this correctly ("ZFS skips a later label at group 0 once it has one"). "the first label it reads, when that one is at group 0" would match the code.

### 2. `parse_dev`, `parse_u64` and the `args` step

**Edge inputs**, through the production build at this head, as `run MISSING-CONFIG DEV 1 2 clone`:

| `MAJOR:MINOR` | exit | |
|---|---|---|
| `""`, `7:`, `:4`, `7`, `+7:4`, `" 7:4"`, `-0:4`, `0x7:4`, `7:4x`, `7:4:5`, `7::4`, `"7:4 "` | 2 | usage error |
| `7:4` followed by a newline | 2 | |
| `4294967296:0`, `99999999999999999999999:4`, `7:99999999999999999999999` | 2 | |
| `07:04`, `00000000000000000000007:4` | 1 | read as 7:4 (base 10), then the missing configuration |
| `4294967295:0` | 1 | fits an `unsigned int`; no device has it, so the identity check would refuse it |

Every result is what the header (`skyzfs-reguid.c:93-96`) now promises. The GUIDs are checked in `main` (980-981) and the device number at the top of `run` (823), both before the configuration is read.

**The trial truly fails against the old parse.** I extracted the `args` step from `trials.sh` (326-347) and ran it on four builds:

| build | `args exit` | lines that reached the configuration (exit 1, not 2) |
|---|---|---|
| this head | 0 | none |
| `parse_dev` replaced by b231bc7's `sscanf("%u:%u%c")` | 1 | `-1:4`, `4294967303:4`, `7:4294967296`, `7:-1`, `+7:4`, `" 7:4"`, `"7: 4"` |
| `parse_u64` back to b231bc7's | 1 | `-1`, `" 1"` and `+1`, in each GUID position |
| both, as the description reports | 1 | the 13 above together, which matches the description's "13 malformed values reached the configuration" |

**Faults planted in the new parse**, one at a time, each rebuilt and restored. Each made `args exit=1`:

- no range check (`4294967303:4`, `7:4294967296`);
- no leading-digit check in `parse_dev` (`+7:4`, `" 7:4"`, `"7: 4"`, `:4`, `7:`);
- any tail allowed after MINOR (`7:4x`);
- no `errno` check in `parse_u64` (`18446744073709551616` in each position).

`shellcheck` 0.9.0 is clean on `trials.sh` and `build.sh`. The rig's judge (`tests/kernel/reguid_check.py` on `zfs-topology`) reads only `trials.rc` and pastes `trials.txt`, so the new `args exit=0` line does not disturb it.

**One quirk, unchanged by this commit** (low; not blocking). `parse_u64` reads with base 0, so a GUID with a leading zero is octal: `010` reads as 8, and `08` is a usage error. The header says "in decimal or with 0x in hex". The agent writes GUIDs without leading zeros, so it does not meet this. Base 10 unless the string starts with `0x` would make the code match its header.

### Gates at this head

- `cargo fmt --all --check`: clean.
- `cargo clippy -p skyzfs-nvlist --all-targets -- -D warnings`: clean.
- `cargo test -p skyzfs-nvlist`: 38 passed, 1 ignored. The recorded cuts read 324, with 37 between the pairs.
- `RUSTDOCFLAGS=-D warnings cargo doc -p skyzfs-nvlist --no-deps`: clean, including the new intra-doc link.
- The toolchain was rustc 1.100.1, the current stable. The crate has no features, and nothing in the workspace depends on it.
- `bash contrib/skyzfs-reguid/build.sh`: exit 0, with both split checks.

### Still open from earlier (none blocks)

- **Exact counts.** `every_recorded_cut_reads_its_labels` still checks `cuts > 300` and `between > 0` (`tests.rs:1019-1020`). Pinning 324 and 37 would make a dropped cut visible.
- **A trial row for the `O_EXCL` refusal**: hold the clone with an exclusive open, then expect `resolver refused /dev/clone open: Device or resource busy` and exit 1.
- **The README** does not mention case O, the log-leaf refusal, or the EBUSY refusal.
- **S5** is with testing: the rig still gives the clone 512-byte loops and does not pass `ashift=12`.

### What I could not verify

- Anything with a block device here. This container has no loop, ublk or ZFS module; the `args` step needs neither and ran here in full.
- Whether ZFS can ever write states (a) or (b) above. I rest that on reading `vdev_label_init`'s callers, not on a recording.

### CI at the head (b152d72, read at 10:10 UTC)

46 check runs so far: 20 completed (17 green, 3 skipped as expected), 8 running and 18 queued. Nothing has failed. Some workflows have not created all their jobs yet, among them the agent rig (its `rt` included) and `ci.yml`'s `test` and `unit-arm64`.

- **Completed green:**
  - `skyzfs-ci`'s gate (its lint, test and `unit-arm64` skipped with a pull request open);
  - `ci.yml`'s `shellcheck`;
  - the trials workflow on `ubuntu-26.04` (it now runs on the pull request: [run 47312145775](https://github.com/skyzfs/skyzfs/actions/runs/47312145775));
  - the control rig on `ubuntu-26.04-arm`;
  - node B's record and check on `ubuntu-26.04`;
  - the no-kernel logic jobs of node B, the stand-in, the cache rig, the cut-daemon rig and the agent rig;
  - the `changes`, `which …` and `which server` jobs.
- **Running:**
  - the trials on `ubuntu-26.04-arm`;
  - the control rig on `ubuntu-24.04`;
  - the daemon rig on `ubuntu-24.04` (daemon and stand-in), with its table and judge;
  - node B's record and check on `ubuntu-26.04-arm`, and restore on `ubuntu-26.04`;
  - the publish rig on `ubuntu-26.04`.
- **Queued:**
  - `ci.yml`'s `changes` (then `test`, `unit-arm64`, `lint`, `chart-lint`, `s3-backends`);
  - `coverage`, `e2e-tier-a` and the k3s smokes;
  - the daemon rig on `ubuntu-26.04` (daemon and stand-in) and `ubuntu-26.04-arm` (daemon);
  - the agent rig (`which jobs`, then its cases, `rt` among them);
  - the cut-daemon record jobs, the publish rig's no-kernel logic and the cache volume jobs;
  - restore on `ubuntu-26.04-arm`;
  - the control rig on `ubuntu-26.04`, with its table and judge.

**The reguid rig, dispatched with `tool_ref=b152d72`** ([run 47312367633](https://github.com/skyzfs/skyzfs/actions/runs/47312367633)):

- `ubuntu-24.04-arm` is green: `args exit=0`, all ten cases as expected, and every step through the kernel step and the judge green.
- The other three images are queued.

**At the previous head.** All 58 check runs at b231bc7 completed green, `rt` and the daemon rig among them. The rig dispatched at b231bc7 was green on all four images.

**Base.** `zfs-topology` moved to 4079bb3 (#227, `skyzfs-local` only). The pull request still merges cleanly (`mergeable` true).

**Whether it can merge.** Yes, on my side, once the running and queued jobs above finish green. Those are above all `ci.yml`'s `test` and `unit-arm64`, the agent rig with `rt`, the daemon rig, the trials on arm64, and the dispatched rig's remaining three images. No finding of mine needs a change first.

---
_Generated by [Claude Code](https://claude.ai/code)_
