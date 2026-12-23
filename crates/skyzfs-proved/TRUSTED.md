# What the proofs assume

Every assumption under the proofs of this crate, and what tests it
(FIP-0001 §4.4, `docs/fip-0001-verus.md`). A proof says that the code
does what its `spec.rs` states **if** the rows below hold.

The last section names each place where the source assumes a statement in
so many words, or calls one that does. `scripts/ci/verus_trusted.py`
compares it with the source in CI, in both directions.

**That comparison does not see everything.** A trait that is implemented
outside the crate, and a rule about the order of calls, are assumptions
with no such word in them, and `--no-cheating` accepts them. The rows of
the first table are kept by hand: a change to the crate that adds a public
trait, a precondition, or a rule for the caller in a module's
documentation adds its row here, and the review checks that.

## Assumptions

| Assumption | Why we may believe it | Tested by |
|---|---|---|
| `Words` and `Region` (`src/region.rs`) keep their contract: a load returns the word last stored, a 64-bit store is whole and changes no other word, and the stores of one thread are seen in order by the next process. Implemented outside the crate by `Loads` and `Stores` in `skyzfs-local` (`inplace/state/maps.rs`), which pass each call on to `StoreRegion` (over `skyzfs-mapped`), `Plane` or `MemRegion` | Release stores to locked tmpfs pages. The other two are plain memory | `a_death_leaves_every_store_made_before_it` in `skyzfs-mapped`, and the daemon rig's kills |
| The region holds the maps: `Maps::end` words at least. It is the one precondition of the functions that read or store | `state.rs` gives its region, and `discard.rs` its plane, a length computed with `Maps::words` | A debug assertion at every call from `skyzfs-local` (`inplace/state/maps.rs`), so every test of the cut state |
| Nothing else stores into the region during a call | A call has the region by `&mut`, and one daemon at a time has the volume: a second is refused by its lock. A `MemRegion` can be shared, by tests alone | `a_second_instance_is_refused_on_real_files` in `skyzfs-local` for the lock, the compiler for the rest |
| `insert` is called on a map whose summary names every word that is not zero: it returns early on a set bit and repairs nothing | Every function keeps that rule at every store; `move_words` and `clear_words` keep it only when they are given every word that is not zero | The maps' proof, and the cut state's program tests |
| A map that is cleared is one that nothing names, and `move_words` and `clear_words` get every word of the map that is not zero | `CutState`'s order of calls | The cut state's program tests, and the rigs' plant `d-by-c-summary` |
| `usize` is 64 bits | We ship amd64 and arm64 only | A compile-time assertion in `src/lib.rs` |
| Verus, Z3, `rustc` and `vstd` are right, with what `vstd` assumes of the standard library (here `Vec`, slices, `trailing_zeros`, `is_multiple_of`) | Widely used, but not themselves proved | The planted defects (`defects/`), and the tests we keep |

## Assumptions that come with the intent map

These rows of FIP-0001 §4.4 are about code that is not in the crate yet.
The pull request that moves the intent map in moves them to the table
above, with their tests:

- a page's write has ended when a sync of the intent map begins;
- the result reported with a token is that of a sync of the intent map's
  file that covers every page written before the token was given;
- every token reaches the `synced` of the map that gave it, while the
  volume serves;
- no two maps in one process hold the same sixteen bytes;
- two writes of one page of the intent map are never in flight together;
- the file is synced before a start relies on what `read` found in it;
- `clear` (the intent map's) is called only for a committed cut, with the
  changes since its instant;
- a completed sync makes the covered writes durable;
- a torn page fails its CRC-32C.

## Words in the source

One row for each line of `src/` that has, outside comments and strings,

- a word of the families `assume`, `admit`, `axiom`,
  `assume_specification` or `external`;
- `exec_allows_no_decreases_clause` or its like: a loop that never ends
  would prove anything;
- a `cfg` other than `#[cfg(verus_keep_ghost)]`: the verifier does not see
  what is compiled under another configuration.

The row has the file, the line as it stands (for an attribute, with the
line that it is on), and why it is there.

| File | Line | Why |
|---|---|---|
| `src/maps/proof.rs` | `axiom_u64_trailing_zeros(x);` | Which bit `trailing_zeros` finds. An axiom by its name alone: `vstd` proves it |
