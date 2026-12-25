# FIP-0001: Verify the crash-critical core with Verus

| | |
|---|---|
| FIP | 0001 (SkyZFS Improvement Proposal) |
| Status | **Gate 1 passed 2026-12-25**, approved by the owner (§6, The result of gate 1). Stage 2 started the same day. State and tasks: [`fip-0001-phase2-notes.md`](fip-0001-phase2-notes.md); stage 1: [`fip-0001-phase1-notes.md`](fip-0001-phase1-notes.md) |
| Asks for | The owner's approval of stage 2's write model and specification, and gate 2 (§6) |
| Touches | `skyzfs-local` first. `CONTRIBUTING.md`, one CI job, one new crate |
| Figures | Taken at `main` 875a30c. Rust counts are lines of code, without comments and blank lines |

## 1. Summary

A small part of SkyZFS decides whether a pool survives a crash: which blocks changed, which copy a held cut reads, which bit may be counted as durable. That code is mostly synchronous, does no I/O, and already states its rules in prose. We propose to prove those rules with Verus[^verus], a verifier for Rust, on the code we ship.

- **What we gain.** A proof covers every input and every crash point. A test covers the ones it tries.
- **What it costs.** A verifier to pin and upgrade, a CI job, and proof text to maintain.
- **What it does not do.** It does not shrink the repository. We estimate that it can retire 8 to 13% of the Rust test code over time, and it adds several lines of proof for each line of test that goes (§5.3). The case for it is stronger evidence, not less text.

We ask for a trial on two modules, with conditions under which we stop. No test is deleted until the trial has passed its gate (§6).

## 2. Motivation

### 2.1 A bug of the kind proofs catch

The intent map records which regions of a volume may differ from the newest uploaded cut. A bit may be relied on only once a power cut can no longer lose it. The first version of that logic had a hole, found in review[^r105]:

```mermaid
sequenceDiagram
    participant M as Map in memory
    participant F as Map file
    participant S as Sync
    M->>F: W1, the page with the bit set
    F->>S: a sync begins and covers W1
    Note over M: a cut is committed, the region is let go
    M->>F: W2, the page with the bit clear
    Note over M: a write into the region arrives
    M->>F: W3, the page with the bit set
    S-->>M: the sync ends
    Note over M: first draft counts the bit as durable
    Note over F: a power cut may keep W2 and lose W3
```

The write into the region then goes ahead on the strength of a bit that the disk may not hold. After a power cut, the next cut silently lacks a block. No daemon used the map yet, so no volume was at risk.

The tests did not find this. The review recorded that the test named for the rule did not test it, and that the model test could not reach the case. It also recorded that the store's own order of calls never reached the case: the map's rules allowed it, and a later change to the store could have. Both tests were then extended, and they catch it now. The next hole of this kind has to be found the same way. A proof of the rule fails on that first draft, whatever schedule anyone thinks of. We checked this (§2.3).

### 2.2 What the tests do today

The project already tests these rules hard: random programs against a model, a death at every store, and planted defects (`Mutants`) that show the tests notice. It is the right method for tests, and it has a price:

| | Product | Tests |
|---|---|---|
| Rust, whole workspace | 102k | 172k, in 3,653 tests |
| Cut state, maps, discard | 2.2k | 3.3k |
| Intent map and present map | 1.3k | 1.9k |

The planted defects also live in product code: 330 flag constants and 362 checks of them. For a proved rule, neither the model nor the flags are needed, because the proof itself fails when the code breaks the rule.

### 2.3 What the pilots showed

Three pieces were transcribed from the shipped code and proved. Every planted defect was rejected.

| Pilot | What is proved | Lines in total | Time | Slowest function | Defects rejected |
|---|---|---|---|---|---|
| Maps: `insert`, `move_into` and their helpers | After every store, a death leaves a map the protocol allows. During `insert`, each bitmap word is the old one or the final one | 380, for 78 of product code | 2.4 s | 0.4 s | 5 of 5 |
| Request translation (`translate`) | It accepts exactly what the block contract allows, for all inputs | 58 | 1.3 s | not taken | 4 of 4 |
| Intent map's durability rule, one word of one page | A bit counted as durable is in every image a power cut may leave, and a sync that succeeds makes durable what it covered | 157 | 1.7 s | under 0.1 s | 11 of 11, among them the first draft of §2.1 |

All three pass with `--no-cheating`, which refuses unproved assumptions. The first versions of the maps and the translator were also built with stable Rust 1.97, and one unit test ran the translator there.

**The first specifications were too weak.** The reviews of this document found three holes, and we confirmed each by running the verifier on such a defect:

- The maps' specification let `insert` leave **extra** blocks in the map between two stores. Such a block is later overwritten with no copy, which damages a held cut. A version that stores a neighbour's bit first was accepted, although five existing tests catch that defect in the shipped code (the reviewer's run).
- The intent map's specification asked only that no bit is wrongly counted as durable. A `synced` that does nothing was accepted.
- When a counter of syncs was added to the intent map (§4.2), the contract of `write_begin` did not mention it. A version that resets the counter was accepted. The end of the running sync would then be ignored.

The table shows the corrected versions, which reject all three. No planted defect of ours had pointed at any of them. §4.6 and gate 1 are written with that in mind.

**Limits of this evidence.**

- The pilots are transcriptions, not the shipped files, and leave out the `Mutants` switches.
- The maps pilot has neither the listing functions nor `clear`, `insert_range`, `put_word`, `remove_range`, `move_words` and `clear_words`, all of which store. It adds one bounds check.
- The translator's proof does not say which refusal is given.
- The intent pilot models one word, not a page and not the file format.
- The author of the specifications chose the planted defects, except those that a review named.
- `CutState`, the largest target, has not been tried.

The pilots' source is in the descriptions of two pull requests: the intent map's in [skyzfs/skyzfs#376](https://github.com/skyzfs/skyzfs/pull/376), the other two in [skyzfs/skyzfs#374](https://github.com/skyzfs/skyzfs/pull/374).

## 3. Goals and non-goals

**Goals**

1. Prove the safety rules of the crash-critical core on the code we ship, not on a separate model.
2. Keep the normal build unchanged: stable Rust, `cargo build`, `cargo test`, `cargo clippy`.
3. Say exactly what is assumed, in one place that a reviewer can read.
4. Delete a test only where a named theorem replaces it.

**Non-goals**

- Verifying ZFS, the kernel, the file system, S3 or the cryptographic primitives.
- Verifying `async` code. Verus does not support it[^features], and we will not rewrite the uploader or the engine for its sake.
- Proving performance, or that something eventually happens (liveness).
- Reducing the test code as a whole. Most of it is outside what a proof can reach (§5.3), and needs a proposal of its own.

## 4. Design

### 4.1 The boundary

Verified code goes into one new leaf crate, `skyzfs-proved`. It holds decisions and data structures and does no I/O. The store calls it as it calls the modules today.

```mermaid
flowchart TB
    subgraph tested["Tested: rigs, conformance suite, unit tests"]
        PUMP["ublk pump, uploader, agent"]
        STORE["skyzfs-local<br/>threads, files, order of calls"]
    end
    subgraph proved["Proved: skyzfs-proved"]
        INTENT["Intent map rules"]
        MAPS["Maps of changed blocks"]
        LATER["Later: cut state, present map"]
    end
    subgraph trusted["Assumed: written down, tested by the rigs"]
        MEM["Region, implemented outside:<br/>a word store is whole, in order"]
        DISK["A completed sync is durable,<br/>a torn page is noticed"]
        CALLS["The order of calls<br/>the store keeps"]
        TOOLS["Verus, Z3, rustc, vstd"]
    end
    PUMP --> STORE
    STORE --> INTENT
    STORE --> MAPS
    INTENT -.-> DISK
    INTENT -.-> CALLS
    MAPS -.-> MEM
    LATER -.-> MEM
    proved -.-> TOOLS
```

Why a crate of its own:

- `vstd`, the Verus library, becomes a dependency of one crate and not of the workspace.
- The verifier reads a few thousand lines, not `skyzfs-local` with its threads and files.
- The boundary is visible. A function is proved if it is in that crate.

### 4.2 How a crash is modelled

**A death of the daemon.** The cut state lives in shared memory that outlives the process, and is changed one 64-bit store at a time. A death can fall between any two stores. We follow the PoWER method[^power]: `store` takes a ghost permission, and its precondition is that the state it is about to leave is an allowed one.

```rust
fn store(&mut self, at: usize, value: u64, perm: Ghost<Perm>)
    requires
        at < old(self).view().len(),
        (perm@.ok)(old(self).view().update(at as int, value)),
    ensures
        final(self).view() == old(self).view().update(at as int, value);
```

A caller cannot make a store that would leave a state outside `ok`. The proof is therefore worth as much as `ok` is exact. "Nothing was lost" is not enough, as §2.3 shows. For the maps, `ok` has to say that every word of the block bitmap is the old one or the final one:

- **`insert`:** the pilot asks for this.
- **`move_into`:** the pilot asks only that the two maps together name the blocks they named before, and that the target loses none. A source word could then gain the target's blocks between two stores. The shipped code does not do that, and its caller reads the two maps as one while it runs. The trial asks for the exact rule: a target word is the old one or the old one with the source's bits, and a source word is the old one, or zero once the target has its bits. A move of a map into itself would lose it. The caller never asks for one today, and the trial makes `move_into` do nothing then, so that it needs no precondition.

The words of the summary have a rule of their own: the summary names every bitmap word that is not zero. It may name more. A move notes one bitmap word at a time, so a summary word passes through values that are neither the old one nor the final one, and each of them is allowed.

- **Part of `ok`, at every store,** for `insert`, `insert_range`, `put_word`, `remove_range`, `move_into` and `clear`.
- **Not part of `ok` for the map that `move_words` or `clear_words` empties.** Both end by clearing that map's whole summary, whatever words they were given. If the words missed one that is not zero, the summary no longer names it. Their theorem says that the rule holds afterwards if the words given include every word that is not zero. That they do is the cut state's obligation (§4.3).

The permission is erased when the code is compiled.

**A power cut.** The intent map is a file. A ghost sequence holds every page image that the disk may be left with: the newest one known to be synced, and each one written since. The theorem has two sides:

```rust
// Safety: a bit counted as durable is in every image a power cut may leave.
forall|i: int| 0 <= i < self.disk@.len() ==> within(self.durable, self.disk@[i])

// Progress of one call, a postcondition of `synced`: if the token is that of
// this map's running sync, a sync that succeeded makes durable what it covered.
old(self).ends(token) && ok ==> self.durable == old(self).durable | covered
```

Without the second side, a map that never counts a bit as durable would pass. The store would then fail the volume, because a write waits for a bit that no sync gives it. The same holds for `covers`, `set` and `clear`: each states exactly what it returns or changes.

A contract gives the **whole** value after the call: the fields that change, and that every other field is as it was. A contract that lists the fields it thinks of says nothing about the rest, and nothing about a field added later. That was the third hole of §2.3.

`sync_begin` merges a second sync into one that is running. That is wrong, since the end of the first would make the second's bits durable. No caller does it today. The trial replaces the merge with a refusal.

The refusal has to be noticed. A caller that ignores it and then reports the end of its own sync brings the same defect back. So `sync_begin` returns an `Option` of a token, and `synced` takes the token by value. The token can be neither copied nor made elsewhere. It carries the number of its sync, and which map gave it: the sixteen random bytes of the start that keeps the map, which the map holds already.

- A caller that was refused has no token, and cannot report an end.
- A token used twice does not compile.
- `synced` ignores a token of another sync or of another map, so it needs no precondition, and its theorem says which sync it ended. If the ends of two maps' syncs are swapped, neither map gains a durable bit. Both keep the bits they had, and both stay as if their sync still ran, since the tokens are used up.

We tried this in the intent map's pilot. It verifies, with a theorem for the swapped ends. A version that accepts an old token is rejected, and so is one that accepts another map's.

**The token has a price.** One that is lost, or given to the wrong map, leaves the sync running for good: every later `sync_begin` is refused, no bit becomes durable, and the volume fails. The proof cannot see this, since it is a question of liveness. So:

- The map is no longer `Clone`, since a copy has the same bytes and count, and its token would end the original's sync. `kept_by`, which changes the bytes, ends a sync that is running without counting anything as durable; the old token is then ignored, and the pages that sync covered are written again before they count.
- `sync_begin` and the token's type are both `#[must_use]`, with a message. The attribute on the type alone gives no warning, because the token comes inside an `Option`. Neither catches a token that is stored and then lost.
- That every token reaches the `synced` of the map that gave it is a row of §4.4, and so is what the store reports with it.

**What the model leaves out.** The tests of these stay:

- The theorems speak of the map over **all** its pages: a contract about one page does not see a change that uses the wrong one, and no test does either (the defect list). Which header is on the disk beside which bit pages, and the rules by which a start trusts the map, are outside it.
- A crash of the machine while the region is in use is not modelled. `state.rs` refuses a state from another boot.
- The writes to the image and to the copies are not modelled. Stage 2 needs them (§6).

### 4.3 What a caller must still get right

A proof holds only for callers that meet the preconditions, and `skyzfs-local` is not verified. Two rules keep that gap small:

- **Prefer no precondition.** A public function of the crate checks its input and returns an error, or is total.
- **Where one remains,** its documentation states it, the call site has a `debug_assert!`, and the store's tests cover it. The maps already have such a rule: a map that is cleared must be one that nothing names.

`move_words` and `clear_words` take the words to work on from their caller, and the rigs' `serve --plant d-by-c-summary` passes the wrong ones on purpose. They get no precondition and no assertion. Their theorem says what they do with the words they are given. That the words include every one that is not zero is an obligation of the cut state, listed in §4.4 and proved in stage 2 if that comes.

### 4.4 The list of assumptions

`crates/skyzfs-proved/TRUSTED.md` lists every assumption, with what tests it. CI fails when the source holds an `assume`, `admit`, `axiom`, `assume_specification` or any attribute or specification of the `external` family (`external`, `external_body`, external type and trait specifications) that the list does not name.

**That search does not see everything.** A trait that the crate declares and other code implements is an assumption with none of those words in it, and `--no-cheating` accepts it. So is every rule about the order of calls. Those rows are kept by hand: each public trait with its implementations outside the crate, and each rule that the module documentation puts on the caller. The review of a change to the crate checks them.

| Assumption | Why we may believe it | Tested by |
|---|---|---|
| `Region` keeps its contract: a 64-bit store is whole, changes no other word, and the stores of one thread are seen in order by the next process. Implemented outside the crate by `StoreRegion` (over `skyzfs-mapped`), `Plane` and `MemRegion` | Release stores to locked tmpfs pages. The other two are plain memory | `a_death_leaves_every_store_made_before_it` in `skyzfs-mapped`, and the daemon rig's kills |
| A page's write has ended, and ended well, when a sync of the intent map begins and is later reported as good | The store writes the pages by blocking calls on the thread that then begins the sync | `after_a_power_cut_the_next_cut_holds_every_block_changed_since_the_newest_commit`. It fails when the pages are written after the sync. `a_write_into_a_clean_region_begins_only_once_its_bit_is_synced` fails when the store ignores a failed page write |
| The result reported with a token is that of a sync of the intent map's file that covers every page written before the token was given | No page is written between `sync_begin` and the start of the file's sync, in either order, and the store reports what the file's sync returned | `after_a_power_cut_the_next_cut_holds_every_block_changed_since_the_newest_commit` fails when pages are written after the file's sync began and before `sync_begin`. `a_write_into_a_clean_region_begins_only_once_its_bit_is_synced` fails when a failed sync is reported as a good one |
| Every token reaches the `synced` of the map that gave it, while the volume serves | The store is to keep the token beside the sync under way, and every end of a sync goes through one function. A failed write or sync fails the volume for good, so a token lost there changes nothing | `a_write_into_a_clean_region_waits_for_the_map_and_no_other_request_does` for a write's sync, `a_write_behind_a_header_sync_waits_for_it_then_for_a_sync_of_its_own` for a header's, and most of the cut tests for the sync at a start |
| No two maps in one process hold the same sixteen bytes | Every open writes new random bytes before it serves. A store has one intent map, and keeps the token beside it, so a swap would need a mistake as well | **No test.** The chance is about 1 in 2^128 |
| Two writes of one page of the intent map are never in flight together | The same blocking calls: one returns before the next is made | **No test.** It holds by construction, and a change to asynchronous writes would break it |
| The file is synced before a start relies on what `read` found in it | `keep_intent` writes and syncs before it serves | **In part:** `a_start_that_cannot_keep_the_map_is_refused` fails without that sync, because it makes the sync fail. No power-cut test notices. The trial adds one |
| `insert` is called on a map whose summary names every word that is not zero: it returns early on a set bit and repairs nothing | Every function keeps that rule at every store; `move_words` and `clear_words` keep it only when they are given every word that is not zero | The maps' proof, and the cut state's program tests |
| `clear` is called only for a committed cut, with the changes since its instant | The order of calls at a release | `the_store_level_test_notices_each_defect_of_the_intent_map` |
| A map that is cleared is one that nothing names, and `move_words` and `clear_words` get the right words | `CutState`'s order of calls | The cut state's program tests, and the rigs' plant `d-by-c-summary` |
| A completed sync makes the covered writes durable | The device and the file system keep their word | The power-cut and replay rigs |
| A torn page fails its CRC-32C | True but for a collision, about 1 in 4 billion for a random tear | Store tests with torn pages |
| `usize` is 64 bits | We ship amd64 and arm64 only | A compile-time assertion |
| Verus, Z3 and `rustc` are right | Widely used, but not themselves proved | Planted defects (§4.6), and the tests we keep |

We tried the second, third, fourth and seventh row in a scratch copy, by breaking the rule and running the store's 106 cut tests. The shipped code has no token, so a lost one was imitated: from the first loss on, no sync of the map began or ended. Calling `sync_begin` after the file's sync, with no page written between the two, fails no test. That is right, since it does no harm.

Whether `--no-cheating` can be used for the shipped crate depends on whether `crc32c` needs an assumed specification. If it does, the list and its check take its place.

### 4.5 Toolchain and CI

- **One pin for three things:** the Verus release, its Z3 version (4.16.0 today) and the matching `vstd` on crates.io. `vstd` is published only as dated pre-releases, so its version is exact (`=0.0.0-2026-...`). They move together, in a pull request of their own.
- **Two compilers.** Verus brings its own Rust (1.100.1 today). The product goes on being built with our stable toolchain. The crate has to build with both.
- **A job `verify`** in `ci.yml`, amd64 only, since the proofs do not depend on the processor given a 64-bit `usize`. It downloads the pinned release, checks its SHA-256 and runs `cargo verus`. It runs when `crates/skyzfs-proved/`, the pin or the workflow changes.
- **A time budget** of 5 minutes for the job and 10 seconds for a function. The pilots are far below both: their slowest function takes 0.4 seconds. A slow proof is usually a fragile one.
- **Nobody needs Verus to work on the rest.** `cargo test` ignores the proofs. Everybody does build `vstd`, though, and `rust-toolchain.toml` follows stable while `vstd` is pinned. A weekly job builds the crate with beta Rust, so that we hear of a break before it reaches stable (§8).

**Blocking a merge.** Failure of `verify` blocks a merge from the day the crate is on `main`, by the repository's rule that CI is green on the head. Before the first test is deleted it also becomes a required check in the ruleset of `main`, which the project owner sets. A required check has to report on every pull request, so the job then always starts, and passes at once when nothing it covers has changed, as `changes` does.

### 4.6 Is the specification right?

A proof shows that the code meets its specification. A weak specification is met by wrong code, and that happened three times in the pilots (§2.3). Four measures:

1. **Specifications are reviewed as design,** by a reviewer and the project owner. They are kept apart from the proofs, in a file `spec.rs` for each module, and name the design section they state. The review checks that each contract gives the whole value after the call (§4.2).
2. **Someone else writes the list of defects.** It holds every defect that the module's existing tests catch, and what the reviewer adds. The author of the specification does not write it. A defect chosen by the author tests the clauses that are there, not the one that is missing. The proof must reject each, or the list says which test that stays catches it. A test may stand in only for a defect the list marks as outside the theorems (page format, the trust rules, what a compiler has to refuse, the region's layout, and the maps' helpers that stay unproved outside the crate: `set_words`, `weight`, `blocks_from`, `blocks`); where no test catches such a one, the pull request that moves the module adds it. Any other listed defect that the proof accepts is a gap in the specification and is fixed there. Gate 1's "every listed defect rejected" is read by this rule.
3. **The planted defects are kept as patches** outside the product code. The job applies each and requires the proof to fail, except the two of §5.1 that act in code without a theorem.
4. **The conformance suite and the rigs stay.** They judge the whole product from outside and share no assumption with the proofs.

## 5. What happens to the tests

### 5.1 The rule

```mermaid
flowchart TD
    T["A test of a proved module"] --> Q1{"Does it check bytes, an old<br/>version, a cost, or that something<br/>happens in the end?"}
    Q1 -- yes --> KEEP["Keep"]
    Q1 -- no --> Q2{"Does it check something on the<br/>list of assumptions, or outside<br/>the model of §4.2?"}
    Q2 -- yes --> KEEP
    Q2 -- no --> Q3{"Does every assertion in it<br/>follow from a named theorem?"}
    Q3 -- no --> KEEP
    Q3 -- yes --> DEL["Delete, and name the theorem<br/>in the pull request"]
```

- **Every assertion counts, the positive ones too.** A test that says "covered after a sync" needs a theorem that says so. That no bit is wrongly counted is not enough. A test with one assertion left over keeps that part.
- The pull request that deletes tests has a table: each test, the theorem for each of its assertions, or why it stays.
- **No test is deleted before gate 1 has passed** (§6). After that, none is deleted before its theorem is on `main` and the job `verify` has run on it.
- A planted defect used by a rig (`serve --plant`) stays. `d-by-c-summary` reaches the maps through the words its caller passes, and goes on working (§4.3).

**The planted defects of the tests that stay.** Those tests use flags as controls, to show that they still notice. Code that is proved cannot carry a flag that breaks it. So:

- A flag that a wrapper in `skyzfs-local` can imitate moves there. `INTENT_WRITE_UNCOVERED` answers "covered", and `INTENT_CLEARED_CHANGED` passes a wrong answer to `clear`.
- Four flags act inside proved code: `INTENT_SYNC_UNNARROWED` (the defect of §2.1), `INTENT_SET_UNWRITTEN`, `SUMMARY_AFTER_BIT` and `MOVE_CLEARS_FIRST`. Each becomes one of the patches of §4.6. CI applies the patch and requires two things: the proof fails, and the kept test that used the flag fails too. The control lives as long as the test does. It costs a build of `skyzfs-local` for each patch, in a job of its own beside `verify`. Two more act in code that moves without a theorem, the page format and the trust rules: `INTENT_TORN_TRUSTED` and `INTENT_TOKEN_UNCHECKED`. They become patches too, and for them only the kept test must fail.

This is not weakening a test to make it pass. The claim is still checked, by something stronger.

### 5.2 A change to `CONTRIBUTING.md`

The exception is for functions that have a theorem, and for nothing else in the crate. Steps 2 to 4 change together. Proposed text, to be added to each:

> **Step 2.** For a function in `skyzfs-proved` that has a theorem, the failing proof takes the place of the failing test: write the specification first, and see the proof fail. Everything else in that crate is written test first, as here. Formats keep their golden bytes and their cross-version decode tests, proved or not.
>
> **Step 3.** `cargo test --workspace` and, for a change to `skyzfs-proved`, the job `verify` must pass at every commit on `main`.
>
> **Step 4.** Every invariant you touch must name the test or the theorem that verifies it: in the test's doc comment, or in the doc comment of the theorem in the module's `spec.rs`.

### 5.3 How much can go

These are **estimates**, from reading the lists of tests. They are not measurements, and stage 1 exists to correct them.

| Component | Product | Tests | May go |
|---|---|---|---|
| **Reachable as the code is** | | | |
| Cut state, maps, discard | 2.2k | 3.3k | 2.5k |
| Intent map, present map | 1.3k | 1.9k | 1.2k |
| Request translation, uberblock rules | 0.5k | 1.0k | 0.5k |
| Upload verdict, publish rules, row format | 0.8k | 1.5k | 0.8k |
| Agent's planner and retention | 1.2k | 4.4k | 1.5k |
| Parsers and formats | 2.0k | 4.2k | 1.3k |
| **Only after decisions are split from I/O** | | | |
| Rest of the in-place store | 8.7k | 19.2k | 4 to 7k |
| Device lifecycle and pump | 1.7k | 4.7k | 2 to 3k |
| Uploader, lease, sweep, refs mark | 4.7k | 15.5k | 1.5 to 3k |
| **All of it** | **23k** | **56k** | **14 to 22k** |

The first group's rows add up to 7.8k, and we would not claim better than 6 to 9k. The total is 8 to 13% of the 172k lines of Rust tests. These were estimated before the rule of §5.1 asked for every assertion, so they are more likely too high than too low.

**Against it stand the proofs.** The maps pilot needed about four lines of specification and proof for each line of product code, and the systems in the Verus paper about five[^verus]. At those ratios:

| Proved | Product | Proof | Tests that may go |
|---|---|---|---|
| The first two rows | 3.5k | 14 to 18k | 3.7k |
| The whole first group | 8.0k | 32 to 40k | 6 to 9k |

We do not propose to prove the whole first group. A module where a proof adds little over its tests, a parser for instance, is better left tested, and stage 3 decides that for each one.

The rigs (87k lines of Python, shell and C, with 64k more that test them) are not affected at all.

## 6. Plan

```mermaid
flowchart LR
    S0["Stage 0<br/>This FIP"] --> S1["Stage 1: trial<br/>intent map and maps"]
    S1 --> G1{"Gate 1"}
    G1 -- pass --> DEL["Delete the tests<br/>the trial replaced"]
    DEL --> S2["Stage 2<br/>cut state"]
    G1 -- fail --> STOP["Stop: move the code back.<br/>No test was deleted"]
    S2 --> G2{"Gate 2"}
    G2 -- pass --> S3["Stage 3<br/>present map, then others<br/>one at a time"]
    G2 -- fail --> HOLD["Keep stage 1,<br/>go no further"]
```

**Stage 1, the trial.** Two pull requests, so that each can be reviewed and undone alone:

1. The crate, the pin, the job `verify` and `TRUSTED.md`, with the maps moved in and proved.
2. The intent map's rules moved in and proved, and the merge in `sync_begin` replaced by a refusal (§4.2). Reading and writing the page format goes with them. It has no theorem in the trial, so it stays test first.

**Gate 1.** The project owner judges it, with a reviewer, within **25 days** of the start of the trial. All of these, or we stop:

| Criterion | Limit |
|---|---|
| Lines of specification and proof for each line of product code | At most 5. Only functions that have a theorem count as product code. The page format does not, nor do blank lines and comments |
| Time of the job `verify` | At most 5 minutes |
| Defects rejected | Every one on the list of §4.6, the defect of §2.1 and the three of §2.3 among them; a test stands in only as §4.6 allows |
| Assumptions beyond the table in §4.4 | None that the review has not accepted |
| Tests that §4.4 promises | Every row that says the trial adds a test has that test on `main` |
| Throughput | A loss of at most 3%, measured as below |
| Upkeep, done within **18 days** of the start | One change to a proved module and one upgrade of the pin, each without rewriting a proof from the start |

- **Throughput.** The daemon keeps these maps only when it holds cuts, so both builds run with `--hold-cuts` and a releaser (`TB_SKZ_RELEASE=2`, builds named `<ref>+hooks` in `TB_SKYZFSD_REF`). One job runs before, after, after, before, between model rows. Five jobs. The figure is the median over jobs of after to before. The two "before" rows of a job show the noise: if their difference is above 3% in the median, there is no verdict and more jobs run.
- **Upkeep.** We do not wait for a chance. If no change to the two modules has come up after 11 days, the project owner picks one. The upgrade is to the Verus release that is newest then. The author of the change is not the author of the proof, and not the reviewer, who changes no product code.
- **Time.** Days are calendar days. The start is the day that the project owner records in this document, with the three dates that follow from it. No pull request of stage 1 opens before it. If day 18 or day 25 passes with its criterion open, the trial fails. Day 11 is not a deadline of the trial, but the day on which the project owner picks a change.

**After gate 1,** one pull request deletes tests by the rule in §5.1. We expect seven tests, about 190 lines:

| Test | Theorem it needs | What stays |
|---|---|---|
| `the_regions_named_are_counted_as_listed` | `named_count` is the number of regions `named` lists | |
| `a_bit_covers_a_write_only_once_its_write_is_synced` | `covers` is true exactly when every bit is set and durable, with the postconditions of `set`, `clear`, `write_begin` and `synced` | Its last part, which reads the file back, and the control |
| `a_bit_cleared_by_a_later_write_is_not_made_durable_by_an_earlier_sync` | The same, with the narrowing in `write_begin` | |
| `a_bit_cleared_and_set_again_while_one_sync_runs_is_not_made_durable_by_it` | The same | The defect, as a patch |
| `a_sync_covers_only_the_writes_issued_before_it_began` | The postconditions of `sync_begin` and `synced` | |
| `a_bit_is_kept_where_its_region_changed_after_the_base` | `clear` keeps exactly the bits of the regions that changed | |
| `the_first_block_in_a_range_is_found_over_several_words_of_the_summary` | `first_in` returns the smallest block of the maps in the range | |

- The maps' other candidate, `a_map_is_listed_from_any_block_over_several_words_of_summary`, drives `CutState`, so it stays until stage 2.
- The intent map's model test, 465 lines, also exercises the cut state. It stays until stage 2, with its controls.
- The trial is a test of the method and not of the savings.

**The result of gate 1 (2026-12-25).** The owner approved it, as an exception to "all of these, or we stop", with three criteria not closed: one variant of defect T17 (a new function that forges a sync token) was rejected by no proof and no test; one precondition was not named in `TRUSTED.md`; and the upkeep change and pin upgrade had not been made. A CI check and the row are being added (skyzfs/skyzfs#389). The upkeep is still done, as early work of stage 2, because it is the only measure of what a proof costs to keep. The measured table is in the phase 1 notes.

**What is not proved.** Stage 1's theorems do not reach everything: that no function exists which should not (T17), what an unverified caller does, a file format, and that something happens in the end; stage 2 adds the order of calls across threads. From stage 2 on, before the proof of a module starts, its rules are sorted into three lists:

- **Proved:** a theorem.
- **Assumed:** a proof relies on it and does not show it. Each is a row of `TRUSTED.md` (§4.4), with its test or "No test", whether or not it is tested.
- **Checked:** no proof relies on it. A test, a rig or a CI check covers it, and is named.

A rule is left off the first list only when the verifier cannot state it, or when stating it needs a model larger than the code it speaks of, with the reason in one line. **The module's theorem, for stage 2 the one below, and every rule of the module's own code that it needs are never left off** (what it needs of callers and the machine stays in §4.3 and §4.4): if they cannot be proved, the stage stops and goes to the owner. The cost of a proof is no reason to leave a rule off, and gate 1's limit of 5 lines for a line holds as it is. The lists are reviewed with the specification and approved by the owner; a rule moves off the first list afterwards only with the owner's agreement.

For gate 2, a listed defect of a rule that is not proved is rejected by its named test or CI check. This extends §4.6.2 in one way: a CI check may stand in where neither a proof nor a test can fail, as for T17. A defect that nothing rejects fails the gate, unless the owner accepts it by name.

**Stage 2, the cut state.** `state.rs` is where a wrong rule makes a corrupt snapshot, and it has the most tests to retire. It is also the hardest proof: three held cuts, the records of copies, holes, and discards that are kept in memory only. The theorem is the one its first test is named after: every held cut reads as the volume was at its instant, after a death at any store.

That theorem speaks of the content of the image and the copies, so stage 2 first needs a model of their writes: which have ended, and which a death may leave done or not. The model is reviewed as a design change before the proof starts. Gate 2 has the criteria of gate 1 and that model, and gets its time limits when stage 2 starts.

**Stage 3, the rest,** one module per work package, each judged on its own. The second group of §5.3 needs a refactoring first and a proposal of its own.

## 7. Alternatives considered

| Alternative | What it offers | Why not, or not alone |
|---|---|---|
| Tests only, as now | No new tool | Samples schedules. The defect of §2.1 was found by review and not by them |
| Kani, a bounded model checker for Rust | Little annotation, good at parsers and bit arithmetic | Bounds the size of the input, while the maps' rules hold for any size. A good candidate for the parsers in stage 3. Not tried here |
| TLA+ or a similar model of the protocols | Good for the lease, the sweep and the refs, which are concurrent and `async` | Proves a model, not the code. It complements this proposal and may deserve its own |
| Creusot, Prusti or Aeneas | Also verify Rust | Not tried. Verus has published storage systems with crash proofs[^power], which is our case |
| Dafny, Coq or another language with extraction | Mature | A second implementation language in the I/O path |
| Generated mutants (`cargo-mutants`) | Could replace the hand-planted defects outside the proved modules | Checks the tests, not the code. Worth doing in any case, separately |

## 8. Risks

| Risk | What we do |
|---|---|
| The specification is weaker than it looks. It was, three times, in the pilots | §4.6, above all the list of defects written by someone else |
| Verus changes quickly, and an upgrade breaks proofs | An exact pin, upgraded deliberately. An upgrade is part of gate 1 |
| A new stable Rust does not build the pinned `vstd`, and the whole workspace stops building, not only `verify` | The weekly build with beta Rust (§4.5) gives some weeks of warning, and the pin is upgraded in that time. If there is no `vstd` that builds, `rust-toolchain.toml` names the last stable version that does until there is one |
| A proof breaks on a harmless change and blocks a fix | A time budget per function. In an emergency the fix merges with the deleted tests restored in place of the proof, and the proof follows. The project owner decides, case by case |
| Only one session can maintain the proofs | An author who did not write the proof makes the change that gate 1 asks for |
| Proofs are read as a promise about the whole product | `TRUSTED.md`, and the words in release notes: "these rules are proved", never "SkyZFS is verified" |
| Specifications and proofs grow as the tests did | The limit of 5 lines for each line of code, checked at each gate |

## 9. What the reviews settled so far

| Question | Answer |
|---|---|
| A crate of its own, or the modules in place? | A crate of its own (§4.1) |
| Is the crash model enough? | Not as first written. Exactness and the missing assumptions were added (§4.2, §4.4) |
| Are the limits of gate 1 right? | Five lines is reasonable for proved code only, and may be tight for the cut state (§6) |
| Is `verify` a required check? | Yes, before the first test is deleted (§4.5) |
| Who approves a specification? | A reviewer and the project owner, with a list of defects that the author did not write (§4.6) |
| When may tests go? | Not before gate 1 has passed (§5.1) |

**Decided 2026-12-22:** the trial starts that day (`docs/skyzfs-design.md` §10.1, D9).

The decision is recorded in `docs/skyzfs-design.md` §10.1, D9.

## References

- Design of what is to be proved: [`docs/skyzfs-design.md`](skyzfs-design.md) §5.2 (cuts, the intent map) and §4.1 (the block contract).
- As built: the module documentation of `crates/skyzfs-local/src/inplace/intent.rs`, `state.rs` and `state/maps.rs`.

[^verus]: Lattuada et al., "Verus: A Practical Foundation for Systems Verification", SOSP 2024. [Abstract](https://www.microsoft.com/en-us/research/publication/verus-a-practical-foundation-for-systems-verification/): 6.1K lines of implementation and 31K lines of proof over its case studies.
[^power]: LeBlanc et al., "PoWER Never Corrupts: Tool-Agnostic Verification of Crash Consistency and Corruption Detection", OSDI 2025. [Page](https://www.usenix.org/conference/osdi25/presentation/leblanc). It builds CapybaraKV, a crash-safe key-value store, in Verus.
[^features]: The Verus guide, [Supported Rust Features](https://verus-lang.github.io/verus/guide/features.html), as of 2026-05-13.
[^r105]: [skyzfs/skyzfs#105](https://github.com/skyzfs/skyzfs/pull/105), finding D1. The record is in [`docs/skyzfs-impl-notes.md`](skyzfs-impl-notes.md), the review of 2026-11-15.
