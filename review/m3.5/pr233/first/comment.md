## First look, head e8fa9a2 (base zfs-topology 33a782d)

**One finding blocks the merge (D1).** The rest do not. At 07:30 UTC the head was still e8fa9a2; every check run had passed except the daemon rig on ubuntu-26.04 (run 47491265554), still running, and two jobs skipped by design. I say nothing about that rig until it ends.

What I judged as asked: the order of the deletes, whether every `clone:NAME` pin is found, the in-use refusals and their exit 5, and the change to `clone`.

### Defects, most severe first

**D1 (blocks). A served clone that is deleted and whose name is cloned again can never be cloned a second time under that name** (`bins/skyzfsd/src/clone.rs:462` and the Conflict arm at `clone.rs:366`). Delete keeps the old lease row on purpose (the PR's open question 1). `unserved_or_deleted` lets a name with a lease row through only while it has no head. Once the first re-clone has placed a head, the same `clone N` again goes to `unserved`, which refuses any name with a head and a lease row.
- Scenario: clone N from source/t and serve it; stop the daemon; `delete --clone N`; `clone N` (accepted: no head, lease not live); `clone N` again, to finish one cut off after placing, or the FindOnly path at `clone.rs:313` that a record in DIR leads to.
- Result: refused with "has been served: its lease names node-a at epoch 1. The name is another volume's", though the new clone was never served. It lasts until something serves the name.
- Why it matters: the restore's undo is "delete, then restore again"; a retry cut off after its clone is placed cannot be re-run. The test `a_served_clone_is_deleted_and_its_name_cloned_again` clones again only once and never re-runs the clone, so it misses this. The reviewer reproduced it with a scratch test.
- Certainty: high (I read the code at the lines above; the failure is reproduced). The fix is a design choice for the lead: delete takes the lease under a reserved holder that `check_holder` (`cli.rs:1327`) cannot spell, bumping the epoch, with `unserved` treating that holder as not served; or delete records the epoch it deleted at, and a lease at or below it counts as no serve.

**D2 (medium). The lease check is check-then-act, with no fence and no margin for clock skew** (`delete.rs:213` to `228`). After delete has seen a run-out lease, the holder whose lease ran out can still renew it (renew succeeds on the (holder, epoch) row whether or not it expired; reproduced: Renewed epoch 1). The re-clone is then refused with "no head and a live lease" for as long as that daemon runs. I found no way to lose data: that daemon's next upload meets "no head" or a CAS conflict, and the cache volume's descent check stops it uploading onto a later clone. The module doc says a daemon that served the deleted clone "is fenced"; that is true only once a later serve takes the lease at epoch+1, not at the delete. `now_ms()` is wall time with no skew margin. Taking the lease (`lease::acquire` under a reserved holder) and deleting through `transact_as` would settle D1 and D2 together.

**D3 (low to medium). With the base-then-superblock order, `create` can take a half-deleted name, and the source then keeps a pin nothing removes** (`delete.rs:346` to `361`). A never-served clone's delete is cut off after the head and base are gone; `create N` returns Ok(Made); `delete --clone N` then refuses ("has a head and no clone base"); the pin `clone:N` stays on source/t and blocks `retire t`. Delete the superblock before the base; the lead should also decide whether `create` should refuse a name that has stray pins or a deleted served name's lease row.

**D4 (low). `--dir`** (`commands.rs` about 802 to 840): on a DIR that is not a volume directory the `lock` file is created and left, exit 0, though the help (`cli.rs:340`) says "nothing in DIR is changed". The record is read before the lock is taken; endpoint and bucket are not compared with the record; a DIR that is a symlink to a directory is refused; a ublk device waiting for this volume is not checked.

**D5 (low). Wording and codes.** If the SDK retries a head transaction that had already landed, the result is a CAS conflict and the command says InUse, "Nothing was deleted", exit 5, though the head is gone (a re-run finishes it). "Nothing left in object storage" ignores the commits and segments that are kept. Refused and Failed both exit 1. The help does not say that a head that moved is status 5. `pins_of` (`delete.rs:395`) fetches the whole refs object once per `snap/*` ref (N+1 GETs; fine today).

### What holds

- Refusals all come before anything is deleted. With the pins last, a delete cut off at any step leaves nothing unsafe for data (the only leak is D3); a re-run finishes it, and on a name with nothing left prints "nothing to delete" and exits 0.
- Every `clone:NAME` pin is found: rows and refs matched exactly, names cannot contain `/`, the refs object is read whole, and what writes the pins and what delete reads agree (the SkyNBD provisioner uses the same `clone:{name}` holder).
- The `--dir` lock is the flock that serve and create use, held for the whole delete. Exit 5 is as described.
- `clone/tests.rs` only changes visibility; nothing was weakened. No new `unwrap()` outside tests, no swallowed errors, no secrets in logs.
- Gates, run locally: fmt clean; clippy `-D warnings` clean plain and with `test-hooks`; tests 223 lib + 3 plain, 282 + 3 with hooks.

### Test gaps (plants, not defects in the code)

26 faults planted one at a time in `bins/skyzfsd`, tests run after each, file restored: 17 caught, 9 survived. The PR's "16 of 16" were its own plants.
- **Caught:** pins first; only the first pin row or source ref read; lease check removed or moved after the head step; held lock taken as no lock, or let go at once; exit 5 changed to 1 (InUse and `--dir`); not-a-clone refusals moved after the head step; Failed mapped to exit 0; clone accepting a live lease; head branch removed; superblock-alone check ignoring pins; source equals clone; `&&` for `||` in the record check; kill hook told before the pins land.
- **Survived:** the head-moved CAS conflict treated as success (nothing tests the exit 5 "head moved" case the PR claims); a swallowed storage error in the clone-base delete, the pins transaction or the head transaction (no test injects a failure, so "Ok only when every step landed" is unpinned, and the last would leave a head with no base and the pins released); `delete_within` replaced by `Ok(nothing)` (what `main.rs` calls has no test and no rig covers it); a clone taking a name that has a head and a released or run-out lease; pin found by prefix match (no sibling-name test such as `pg` and `pg-clone`); pins looked for on refs other than `snap/*`.

No rig, workflow or integration test runs `delete --clone`; the PR says the testing session's kill rig will cover it later.

### Decisions for the lead

D1 and D2 (which fence the delete should use, so the lease and head agree about a deleted name), and D3's question of whether `create` refuses a name with stray pins.

---
_Generated by [Claude Code](https://claude.ai/code)_
