# FIP-0001: Verify the crash-critical core with Verus

| | |
|---|---|
| FIP | 0001 (SkyZFS Improvement Proposal) |
| Status | **Draft, for review.** Nothing here is decided or built |
| Asks for | Approval of the trial in §6, stage 1, and of the rules in §4 and §5 |
| Touches | `skyzfs-local` first. `CONTRIBUTING.md`, one CI job, one new crate |
| Figures | Taken at `main` 875a30c. Rust counts are lines of code, without comments and blank lines |

## 1. Summary

A small part of SkyZFS decides whether a pool survives a crash: which blocks changed, which copy a held cut reads, which bit may be counted as durable. That code is mostly synchronous, does no I/O, and already states its rules in prose. We propose to prove those rules with Verus[^verus], a verifier for Rust, on the code we ship.

- **What we gain.** A proof covers every input and every crash point. A test covers the ones it tries.
- **What it costs.** A verifier to pin and upgrade, a CI job, and proof text to maintain.
- **What it does not do.** It does not shrink the repository. We estimate that it can retire 8 to 13% of the Rust test code over time, and that it adds at least as many lines of proof (§5.3).

We ask for a trial on two modules, with conditions under which we stop.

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

The tests did not find this. The review recorded that the test named for the rule did not test it, and that the model test could not reach the case. Both were then extended, and they catch it now. The next hole of this kind has to be found the same way. A proof of the rule fails on that first draft, whatever schedule anyone thinks of. We checked this (§2.3).

### 2.2 What the tests do today

The project already tests these rules hard: random programs against a model, a death at every store, and planted defects (`Mutants`) that show the tests notice. It is the right method for tests, and it has a price:

| | Product | Tests |
|---|---|---|
| Rust, whole workspace | 102k | 172k, in 3,653 tests |
| Cut state, maps, discard | 2.2k | 3.3k |
| Intent map and present map | 1.3k | 1.9k |

The planted defects also live in product code: 330 flag constants and 362 checks of them. For a proved rule, neither the model nor the flags are needed, because the proof itself fails when the code breaks the rule.

### 2.3 What the pilots showed

Three pieces were transcribed from the shipped code and proved. Every planted defect was rejected, each with one failed obligation.

| Pilot | What is proved | Lines in total | Time | Defects rejected |
|---|---|---|---|---|
| Maps: `insert`, `move_into` and their helpers | After **every store**, the map is one the protocol allows, so a death anywhere is safe | 379, for 78 of product code | 2.2 s | 4 of 4 |
| Request translation (`translate`) | It accepts exactly what the block contract allows, for all inputs | 58 | 1.1 s | 4 of 4 |
| Intent map's durability rule, one word of one page | A bit counted as durable is in every image a power cut may leave | 96 | under 12 s | 3 of 3, one of them the first draft of §2.1 |

All three pass with `--no-cheating`, which refuses unproved assumptions. The maps and the translator also build with stable Rust 1.97, and one unit test ran the translator there.

**Limits of this evidence.** The pilots are transcriptions, not the shipped files. They leave out the `Mutants` switches and the listing functions of the maps, and the maps pilot adds one bounds check. The translator's proof does not say which refusal is given. The intent pilot models one word, not the file format. `CutState`, the largest target, has not been tried. The pilots' source is in the description of the pull request that adds this document.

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
        MEM["Region: a word store is whole<br/>and stores keep their order"]
        DISK["A completed sync is durable<br/>and a torn page is noticed"]
        TOOLS["Verus, Z3, rustc, vstd"]
    end
    PUMP --> STORE
    STORE --> INTENT
    STORE --> MAPS
    INTENT -.-> DISK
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

A caller cannot make a store that would leave a bad state, so there is no crash point left to test. The permission is erased when the code is compiled.

**A power cut.** The intent map is a file. A ghost sequence holds every page image that the disk may be left with: the newest one known to be synced, and each one written since. The theorem for a page is the comment that the module already carries, made exact:

```rust
// A bit counted as durable is in every image a power cut may leave.
forall|i: int| 0 <= i < self.disk@.len() ==> within(self.durable, self.disk@[i])
```

### 4.3 What a caller must still get right

A proof holds only for callers that meet the preconditions, and `skyzfs-local` is not verified. Two rules keep that gap small:

- **Prefer no precondition.** A public function of the crate checks its input and returns an error, or is total.
- **Where one remains,** its documentation states it, the call site has a `debug_assert!`, and the store's tests cover it. The maps already have such a rule: a map that is cleared must be one that nothing names.

### 4.4 The list of assumptions

`crates/skyzfs-proved/TRUSTED.md` lists every assumption, with what tests it. CI fails when the source holds an `assume`, `admit`, `external_body`, `axiom` or `assume_specification` that the list does not name.

| Assumption | Why we may believe it | Tested by |
|---|---|---|
| A 64-bit store to the region is whole, and the stores of one thread are seen in order by the next process | Release stores to locked tmpfs pages (`skyzfs-mapped`) | The daemon rig's kills |
| A completed sync makes the covered writes durable | The device and the file system keep their word | The power-cut and replay rigs |
| A torn page fails its CRC-32C | True but for a collision, about 1 in 4 billion for a random tear | Store tests with torn pages |
| `usize` is 64 bits | We ship amd64 and arm64 only | A compile-time assertion |
| Verus, Z3 and `rustc` are right | Widely used, but not themselves proved | Planted defects (§4.6), and the tests we keep |

Whether `--no-cheating` can be used for the shipped crate depends on whether `crc32c` needs an assumed specification. If it does, the list and its check take its place.

### 4.5 Toolchain and CI

- **One pin for three things:** the Verus release, its Z3 version (4.16.0 today) and the matching `vstd` on crates.io. `vstd` is published only as dated pre-releases, so its version is exact (`=0.0.0-2026-...`). They move together, in a pull request of their own.
- **Two compilers.** Verus brings its own Rust (1.100.1 today). The product goes on being built with our stable toolchain. The crate has to build with both.
- **A job `verify`** in `ci.yml`, amd64 only, since the proofs do not depend on the processor given a 64-bit `usize`. It downloads the pinned release, checks its SHA-256 and runs `cargo verus`. It runs when `crates/skyzfs-proved/`, the pin or the workflow changes.
- **A time budget** of 5 minutes for the job and 10 seconds for a function. A slow proof is usually a fragile one.
- **Nobody needs Verus to work on the rest.** `cargo test` ignores the proofs.

Failure of `verify` blocks a merge from the first deleted test onwards. The ruleset on `main` requires only the check `changes`, so this rests on the lead's rule that CI is green on the head, unless the owner adds the check to the ruleset.

### 4.6 Is the specification right?

A proof shows that the code meets its specification. A weak specification is met by wrong code. Three measures:

1. **Specifications are reviewed as design.** They are kept apart from the proofs, in a file `spec.rs` for each module, and name the design section they state.
2. **A few planted defects remain,** as patches outside the product code. The job applies each and requires the proof to fail. One per clause of the specification is enough, since they check the specification and not coverage.
3. **The conformance suite and the rigs stay.** They judge the whole product from outside and share no assumption with the proofs.

## 5. What happens to the tests

### 5.1 The rule

```mermaid
flowchart TD
    T["A test of a proved module"] --> Q1{"Does it check bytes,<br/>an old version, or a cost?"}
    Q1 -- yes --> KEEP["Keep"]
    Q1 -- no --> Q2{"Does it check something<br/>on the list of assumptions?"}
    Q2 -- yes --> KEEP
    Q2 -- no --> Q3{"Does a named theorem<br/>imply what it asserts?"}
    Q3 -- no --> KEEP
    Q3 -- yes --> DEL["Delete, and name the theorem<br/>in the pull request"]
```

- The pull request that deletes tests has a table: each test, the theorem that replaces it, or why it stays.
- A test is never deleted before its theorem is on `main` and the job `verify` has run on it.
- A planted defect used by a rig (`serve --plant`) stays. None of those flags is in the two modules of the trial.
- The store's own tests also plant the intent map's defects to show that they notice. In the trial those flags move to a wrapper in `skyzfs-local`, so those tests keep their controls. The two flags of the maps (`SUMMARY_AFTER_BIT`, `MOVE_CLEARS_FIRST`) break a rule between two stores, which a wrapper cannot do: they go, and the proof's own planted defects (§4.6) take their place.

This is not weakening a test to make it pass. The claim is still checked, by something stronger.

### 5.2 A change to `CONTRIBUTING.md`

The guide says that every invariant names the test that verifies it. Proposed text:

> Every invariant you touch must name the test or the theorem that verifies it. Code in `skyzfs-proved` is written specification first: the failing proof takes the place of the failing test.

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

The first group's rows add up to 7.8k, and we would not claim better than 6 to 9k. The total is 8 to 13% of the 172k lines of Rust tests. Against it stand the proofs: the maps pilot needed about four lines of specification and proof for each line of product code, and the systems in the Verus paper about five[^verus]. For the first group alone we expect 18 to 21k lines.

The rigs (87k lines of Python, shell and C, with 64k more that test them) are not affected at all.

## 6. Plan

```mermaid
flowchart LR
    S0["Stage 0<br/>This FIP"] --> S1["Stage 1: trial<br/>intent map and maps"]
    S1 --> G1{"Gate 1"}
    G1 -- pass --> S2["Stage 2<br/>cut state"]
    G1 -- fail --> STOP["Stop: remove the crate,<br/>restore the tests"]
    S2 --> G2{"Gate 2"}
    G2 -- pass --> S3["Stage 3<br/>present map, then others<br/>one at a time"]
    G2 -- fail --> HOLD["Keep stage 1,<br/>go no further"]
```

**Stage 1, the trial.** Three pull requests, so that each can be reviewed and undone alone:

1. The crate, the pin, the job `verify` and `TRUSTED.md`, with the maps moved in and proved.
2. The intent map's rules moved in and proved. Reading and writing the page format goes with them, but a proof of the format is optional.
3. The deletions, by the rule in §5.1.

The trial deletes little: about 260 lines (six tests of the intent map and two of the maps). The intent map's model test, 465 lines, also exercises the cut state, so it stays until stage 2. The trial is a test of the method and not of the savings.

**Gate 1.** All of these, or we stop:

| Criterion | Limit |
|---|---|
| Lines of specification and proof for each line of product code | At most 5 |
| Time of the job `verify` | At most 5 minutes |
| Planted defects rejected | All, the defect of §2.1 among them |
| Assumptions beyond the table in §4.4 | None that the review has not accepted |
| Throughput | No loss in the topology benchmark that exceeds the spread of its model rows |
| Upkeep | One real change to a proved module, and one upgrade of the pin, each done without rewriting a proof from the start |

**Stage 2, the cut state.** `state.rs` is where a wrong rule makes a corrupt snapshot, and it has the most tests to retire. It is also the hardest proof: three held cuts, the records of copies, holes, and discards that are kept in memory only. The theorem is the one its first test is named after: every held cut reads as the volume was at its instant, after a death at any store. Its gate is the same as gate 1.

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
| The specification is weaker than it looks | §4.6 |
| Verus changes quickly, and an upgrade breaks proofs | An exact pin, upgraded deliberately. An upgrade is part of gate 1 |
| A proof breaks on a harmless change and blocks a fix | A time budget per function. In an emergency the fix merges with the restored tests in place of the proof, and the proof follows. The owner decides, case by case |
| Only one session can maintain the proofs | A reviewer who did not write a proof makes the change that gate 1 asks for |
| Proofs are read as a promise about the whole product | `TRUSTED.md`, and the words in release notes: "these rules are proved", never "SkyZFS is verified" |
| Specifications and proofs grow as the tests did | The limit of 5 lines for each line of code, checked at each gate |

## 9. Questions for reviewers

1. **Is the boundary right?** We propose a crate of its own. The alternative is to verify the modules in place, which moves less code but brings `vstd` into `skyzfs-local`.
2. **Is the crash model enough?** It treats a store to the region as whole and ordered. It says nothing about a crash of the machine while the region is in use. We believe that is covered, since a new boot id makes the state untrusted.
3. **May a second sync of the intent map begin while one runs?** `sync_begin` merges the two, and the pilot forbids it. In the store we read two callers, the start and the background sync, and the second begins none while one runs. If that holds, the merge can go. If not, the proof has to cover it.
4. **Are the limits of gate 1 right,** above all 5 lines of proof for each line of code?
5. **Should `verify` be a required check** in the ruleset once tests have been deleted?
6. **Who approves a specification?** We propose the reviewer and the lead, as for a design change.

If this is accepted, the decision is recorded in `docs/skyzfs-design.md` §10.1.

## References

- Design of what is to be proved: [`docs/skyzfs-design.md`](skyzfs-design.md) §5.2 (cuts, the intent map) and §4.1 (the block contract).
- As built: the module documentation of `crates/skyzfs-local/src/inplace/intent.rs`, `state.rs` and `state/maps.rs`.

[^verus]: Lattuada et al., "Verus: A Practical Foundation for Systems Verification", SOSP 2024. [Abstract](https://www.microsoft.com/en-us/research/publication/verus-a-practical-foundation-for-systems-verification/): 6.1K lines of implementation and 31K lines of proof over its case studies.
[^power]: LeBlanc et al., "PoWER Never Corrupts: Tool-Agnostic Verification of Crash Consistency and Corruption Detection", OSDI 2025. [Page](https://www.usenix.org/conference/osdi25/presentation/leblanc). It builds CapybaraKV, a crash-safe key-value store, in Verus.
[^features]: The Verus guide, [Supported Rust Features](https://verus-lang.github.io/verus/guide/features.html), as of 2026-05-13.
[^r105]: [skyzfs/skyzfs#105](https://github.com/skyzfs/skyzfs/pull/105), finding D1. The record is in [`docs/skyzfs-impl-notes.md`](skyzfs-impl-notes.md), the review of 2026-11-15.
