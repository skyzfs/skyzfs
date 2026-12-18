# M4.5e The encryption's engine: plan

Plan only, for the review's vet before any code. Step M4.5e of `docs/skyzfs-m4-encryption-design.md` ("the note" below), §10: the key or "plain" in `EngineConfig`; the open order and the chain's verification; one sealing function at both segment PUT sites, `SegmentMeta` of stored bytes, `IfNoneMatch` on segments; the widened read; the refusals (emap, CAS, `rebuild_refs`, `recover_head`, unconditional superblock PUTs); create taking a reserved superblock; clone with the lineage's slots; sealed refs in `ObjectRefStore` with `seq`; `write_emap` refused; the note's tests 7, 8 (engine half), 10 to 13 and 15. Written 2026-12-17 against `main` at 72ebbb32 (d1 to d3 merged: `crates/skynbd-format/src/sealed.rs`), and against #336's head ce4ad950 (branch `claude/m4.5d4-ssup3`, d4, in review) for `crates/skynbd-format/src/superblock3.rs`. Line numbers are at 72ebbb32, those of `superblock3.rs` at ce4ad950. The formats plan (`docs/skyzfs-m4-encryption-formats-plan.md`, "the formats plan") is the model and is cited by section. A choice this plan makes that the note leaves open is marked **(proposal)**, and the lead's decision on each is beside its question in §8; an assumption to confirm before the first commit, **(check at code)**. Revised after the review's vet (issue comment 7806343587 on #337): the agreement of the engine's and the refs store's expectations (B2: §1.7, E-T6, P-E14), the classification of every rig in step e0 (B1: §4, #338), the four items of #318's closing ruling named in §6's hand-off, E-T8's missing base stated for sealed chains only, and the lead's answers to §8's questions (Q6: base superblocks are read on sealed configs only). Estimate: **L** (the note's size), about 4,150 lines in seven steps (e0 to e6), each one pull request of two commits, more than half of it tests.

**What M4.5e is not.** No program passes a key yet: `skyzfsd`, the uploader's wiring, node B, the agent, the passphrase sources, the KDF and its lock, `remote` v2, `sb.copy`, `refs.mark` and its rules, `accept-refs`, the `key` commands, the status keys and the metrics are M4.5f; the sweep over an encrypted volume (its give-up on an authentication failure, the rowless pin's sealed base at `sweep.rs:703`, the dead slices in plaintext) is M4.5g. So **no build that contains M4.5e alone writes or reads an encrypted volume outside the tests of `skynbd-engine` and `skynbd-refs`**. What M4.5e changes in a running build, on plain volumes: `rebuild_refs` and `recover_head` read `sb/0` first, a few free functions take the expectation as an argument (Q7), every open and create compares the refs store's expectation with the config's (§1.7, no request), and `RefError` gains a variant (Q4). A plain open reads no base's superblock, as today (Q6). Every plain object keeps its bytes, and plain segments keep their unconditional `put` (Q10).

## 1. The design, piece by piece

### 1.1 The expectation in `EngineConfig`

`EngineConfig` (`crates/skynbd-engine/src/lib.rs:129` to `:182`) gains one field **(proposal, Q1)**:

```rust
#[derive(Debug, Clone, Default)]
pub enum Encryption {
    #[default]
    Plain,                         // the plain decoders; refuses every sealed object
    Sealed(Arc<LineageKey>),       // a verified volume key with its context
}
pub struct EngineConfig { /* today's fields, and */ pub encryption: Encryption }
```

`LineageKey` is not `Clone` (`crates/skyzfs-crypt/src/keys.rs:122`) and must not be copied (its `VolumeKey` is cleared on drop), so the engine, the refs store and the fetcher share one `Arc`. `EngineConfig::default()` stays plain (`lib.rs:251` to `:263`): every sealed object is refused by a plain decoder (`SealedWherePlain`, the formats plan §2.2), so an encrypted volume opened by a caller that forgot the key fails closed at its superblock; the converse, a key given for a plain volume, fails closed too (`PlainWhereSealed`). The note's B1 asks for "an explicit plain": SkyZFS's two engine configs (`bins/skyzfsd/src/upload.rs:169`, `bins/skyzfs-nodeb/src/main.rs:443`) will name it in M4.5f, and SkyNBD's callers keep the default. `EngineConfig::tuning()` (`lib.rs:225`), which builds a config from defaults, **carries the encryption**: it is not geometry, and an auxiliary reader of an encrypted volume opened plain would only fail. The fetcher's base open (`crates/skyzfs-fetch/src/lib.rs:287` to `:292`) already takes `..self.config.engine.clone()` and so carries it.

The engine never sees a passphrase or runs a KDF: it is handed a `LineageKey` that M4.5f unwrapped (note §5, steps 3 to 5), and it **verifies** with it, never unlocks (`UnverifiedSuperblock::verify`, `superblock3.rs:451`, the step-8 function: no KDF; `expect` is `None`, since `verify_header` already requires the superblock's suite, F, lineage id, key id and KCV to be the key's).

### 1.2 The open order and the chain

**Every open** (`Engine::open`, `open_ref`, `open_at_commit`, `lib.rs:915`, `:959`, `:1009`) does, in this order, and nothing before (note §5 step 5, "before step 5 an attacker can change every field"; test 7's engine half):

1. GET `sb/0` of the volume.
2. Plain: `Superblock::decode` (today's `:917`, `:967`, `:1017`). Sealed: `UnverifiedSuperblock::parse`, then `.verify(key, vol, None)`; the plain fields are read only from the `VerifiedSuperblock` (the type makes the other order a compile error, F-T15).
3. The base chain (`load_base_chain`, `lib.rs:495`), each link under the same expectation: the clone's `base` object by `CloneBase::decode` (plain) or `CloneBase::open_sealed(bytes, key, cur)` (`sealed.rs:269`; `cur` is the volume whose prefix holds the `base`, never a field of the object), then, **on a sealed config only (Q6, decided), the base's own `sb/0`**, parsed and verified under the base's id. An encrypted chain therefore holds encrypted volumes of one lineage only: a plain base under an encrypted clone fails `PlainWhereSealed` at its superblock (the formats plan §3.3), a base whose `sb/0` is gone is refused, and a base of another lineage or key fails `verify` (its MAC is under another VK; `key_is_its` compares lineage, key id and KCV). Today no base's superblock is read at an open, and a plain open still reads none: plain volumes trust the bucket (threat model, the note's B1), so a GET per base and a new failure (a base with no `sb/0`) would buy plain nothing. An encrypted base under a plain clone is refused where the engine makes a clone (`clone_with` decodes the source's `sb/0` at `:779` to `:780`, and a plain decoder refuses an SSUP v3 as `SealedWherePlain`); one that a bucket writer makes by hand is that writer's to choose, as every plain object is.
4. Only then `refs.get(vol, ref)` (through the sealed refs store of §1.7, whose expectation was checked against the config's before step 1), and the head commit.

Today `Engine::open` reads `head` from the refs store before the base chain (`:919` to `:924`); the new order moves the chain before the refs read, so that no object but superblocks and bases is fetched before every superblock of the chain has passed. On a plain config the order changes and the count of requests does not. `Resolver::for_volume` (`lib.rs:328`), used by every free function that has no engine (`fsck_with`, `maintenance.rs:302`; `rebuild_refs`, `:361`; `recover_head_with`, `:494`; `commit_extents`, `:573`; `sweep_volume`, `sweep.rs:1043`; `fsck_exact`, `sweep.rs:1080`), takes the expectation as a parameter and runs steps 1 to 3 on a sealed config (Q7); the plain `Resolver::for_volume` reads no `sb/0`, and the three functions that adopt commits by listing GET `sb/0` themselves first (§1.8).

### 1.3 Create from a reserved superblock; the unconditional PUTs refused

B2 (note §5): the superblock that holds the slots is created with `IfNoneMatch` by `create` itself (M4.5f: it writes `sb.copy` and the recovery file first), then "an engine create that takes the superblock there". So **(proposal, Q11)**:

- `Engine::create_volume` (`lib.rs:621`) PUTs `sb/0` unconditionally (`:644` to `:646`): on a sealed config it is refused before any request, `EngineError::Encrypted("create_volume writes its superblock unconditionally")`.
- A new `Engine::create_reserved(store, refs, vol, reserved: &[u8], cfg)`, sealed configs only: GET `sb/0`; absent is refused ("no superblock reserved"); present, it must be **byte for byte** `reserved` and pass `parse` and `verify` for `vol`, else refused ("the superblock there is another create's"); then the empty shard index, the first commit and the head's compare-and-swap from none, as `create_volume` does (`:648` to `:678`), the head going into a sealed refs object with `seq` 1 (§1.7). It never PUTs `sb/0`. A refused create writes nothing. The geometry is the verified superblock's (`plain().size`, `plain().shard_bytes`), never the config's.
- `Engine::clone_volume` (unconditional, `lib.rs:714`; its PUTs `:843` to `:848`) is refused on a sealed config, as `create_volume` is; `clone_volume_new` (§1.4) is the one clone.

`skyzfsd`'s `reserve` (`bins/skyzfsd/src/upload.rs:617` to `:653`, a v2 superblock with `IfNoneMatch`) stays the plain create's (its doc's argument, "any superblock the engine writes again is the same but for its time", holds only for plain); the encrypted create is M4.5f's.

### 1.4 Clones with the lineage's slots

`clone_with` (`lib.rs:769`) on a sealed config, `conditional` only (B2, B3, note §4.3; the formats plan §5's `for_clone`):

1. The base's `sb/0` (`:779` to `:780` today) parsed and verified under `base_vol` with the key: the clone's key is the lineage's, so the source's superblock must verify under it.
2. The base's chain loaded and verified (§1.2) and the base commit read by hash (`:793` to `:797`, unchanged).
3. The clone's superblock: `VerifiedSuperblock::for_clone(key, plain)` (`superblock3.rs:613`): the source's suite, F, lineage id, key id, KCV, generation and eight positions byte for byte, the clone's plain fields, MACed for the clone's id. PUT with `put_where_none` (`lib.rs:476`). Where one is there, it is taken **(proposal, Q12)** where it parses and verifies under the key for the clone's id and its size, format and shard size are this clone's (as today's compare, `:818` to `:830`, but after the MAC); its slots and generation may differ from this attempt's (a slot change between two attempts). Anything else is `VolumeExists`, as today.
4. The clone base: `CloneBase { .. }.seal(key, clone)` (`sealed.rs:259`), with `put_where_none`; one there is opened with `open_sealed(bytes, key, clone)` and compared on `(base_vol, base_commit)` (`:833` to `:841` today).
5. The first commit and the head, as today; the head into the clone's sealed refs object, `seq` 1.

A clone's segments are written under its own namespace and its reads of the base's segments are opened under the base's (§1.6): one key, two namespaces, and the segment key's `info` names the namespace (note §3.2, review K4).

### 1.5 Segments: one sealing function, `SegmentMeta` of stored bytes, `IfNoneMatch`

The two PUT sites are `put_sealed` (`lib.rs:1838`, PUT at `:1841` to `:1843`) and the commit (`commit_inner`, PUT at `:1948` to `:1950`); M4.5b's `SEGMENT_KEY_SITES` (`crates/skynbd-engine/tests/segment_reads.rs:261`) lists both. Each calls **one** new function **(proposal)**:

```rust
/// The stored bytes of segment `id` (plain: the plaintext itself) and its
/// SegmentMeta, of those stored bytes; then the PUT: plain `put`, sealed
/// `put_if(IfNoneMatch)` with a 412 settled by reading the object back.
async fn put_segment(&self, id: SegmentId, plain: &Bytes) -> Result<SegmentMeta>;
```

- **Sealing**: `key.seal_segment(&crypt_id(self.vol_id), &id.0.to_bytes(), plain)` (`crates/skyzfs-crypt/src/frames.rs:190`): the namespace is the engine's own volume, which is where the segment is PUT. Deterministic (note §3.3), so a commit retried after a failure seals the same bytes again; `pending_segments` keeps the plaintext, which reads of an unPUT segment take from memory (`place`, `lib.rs:1737` to `:1747`), unchanged.
- **`SegmentMeta`** (`segment_meta`, `lib.rs:2162`): `len` and `blake3` of the **stored** bytes (review N4; plant P11). On a plain volume stored is plaintext, so nothing changes there.
- **`IfNoneMatch`** on a sealed config only (Q10). A `PreconditionFailed` is settled by a GET of the whole object: equal to the bytes this PUT sent, an earlier attempt landed (its reply lost) and the segment counts as PUT; different, an id was reused, and the commit fails with a new `EngineError::SegmentIdReused(id)`, the head not swapped and the engine's writes kept, as after any failed commit (`commit_with`'s doc, `:1889` to `:1896`). The GET of a segment is a new place that names a segment's key: M4.5b's `the_places_that_name_a_segments_key_are_known` gets the line, and `no_path_but_read_gets_a_segment` (which counts segment GETs outside `Engine::read`) gets the case of a 412 as its one known exception, read whole and compared, never decrypted.

### 1.6 The widened read

`Engine::read` (`lib.rs:1665`) builds `ColdRange`s (`place`, `:1726`) and GETs each through `Resolver::get` (`:1704`). On a sealed config:

1. A `ColdRange` of a segment is widened by `FrameSize::widen` (`frames.rs:107`): frames ⌊a/F⌋ to ⌊(b−1)/F⌋, stored bytes [first·(F+16), end·(F+16)).
2. Ranges of one segment whose frame ranges **share a frame** are merged into one GET before the fetch (note §3.4: "a frame is fetched once per read"); the pieces of `out` each fills are kept with it. Ranges that only touch stay apart, as plain ones do.
3. The GET goes through a new `Resolver::get_in(store, make_key, range) -> (VolumeId, Bytes)` that returns **the namespace the object was found in** (`vols[i]` of the loop at `:353`, or the cached index at `:349` to `:351`), and the frames are opened with `key.open_segment_range(&crypt_id(namespace), &segment, plain_range, &stored)` (`frames.rs:228`). The store's range past the end is clamped (M4.5b's contract), so a short last frame comes back whole.
4. The crate checks the frames (every frame but the last F + 16 bytes, the last at least 17, never more than asked); the engine keeps its short-read check (`:1705` to `:1711`) on the plaintext, and maps `CryptError::Auth`, `Short` and `Frames` to a new `EngineError::Crypt(CryptError)`, which keeps the `AuthKind` for M4.5f's `auth_failures` by kind.

`DataRef::Cas` pieces are refused (§1.8). The plain read is unchanged. The fetcher (`skyzfs-fetch`) reads through `Engine::read` (`crates/skyzfs-fetch/src/lib.rs:320`) and so is widened with no change; its `final_kind` (`:263` to `:274`) sends `EngineError::Crypt` to `Other`, final and not retried, which is right (a tag that fails does not pass on a retry); naming it `InvalidData` is one line, in e3.

### 1.7 Sealed refs in `ObjectRefStore`, with `seq`

`ObjectRefStore` (`crates/skynbd-refs/src/object_store.rs:202`) gains **(proposal, Q3)** `ObjectRefStore::sealed(store, Arc<LineageKey>)` beside `new(store)`; the expectation is the instance's, for every volume it is asked about (one lineage's volumes share the key; another lineage's refs fail their tag).

- `VolumeState` (`:57`) gains `seq: u64`, 0 where there is no object or the store is plain. `decode` (`:65`) takes the volume: plain `RefsObject::decode` (`:66`, which refuses SREF v2 as `SealedWherePlain` since d2/d3), sealed `SealedRefs::open(bytes, key, vol)` (`sealed.rs:183`, which refuses SREF v1 as `PlainWhereSealed`). `encode` (`:81`) on a sealed store writes `SealedRefs { rows, seq }` with `seq` = 1 where `load` found no object (`:309`, the `IfNoneMatch` case) and `SealedRefs::next_seq()` (`sealed.rs:195`) of the version read otherwise. **Every** write goes through `update_inner` (`:328`, encode at `:367`) or `update_as` (`:393`, encode at `:413`): compare and swap, transactions, `transact_as`, the lease's acquire, renewal and release, and the cadence tier's `replace_volume` (`:286`, `:294`); so `seq` rises at each, by any writer, as the formats plan's Q7 and note §6 require. An etag race re-reads and seals the next `seq` of the version it lost to.
- **Errors (Q4).** Every decode or open failure of the refs object is today `RefError::Backend(e.to_string())` (`:66`), the same variant as a store that does not answer. Note §6 needs the two apart (a refs object that fails its tag is counted in `auth_failures` and never recorded; a store error reaches no verdict and is retried). So `RefError` (`crates/skynbd-refs/src/lib.rs:216`) gains `Format(skynbd_format::FormatError)`, used for every refusal of the object's bytes, plain or sealed; `Backend` stays the store's. Matchers that name `Backend`: `skyzfs-fetch/src/lib.rs:266` (retries `Backend` only, so a `Format` becomes final, which is right); the uploader's mapping of refs errors is M4.5f's.
- **The refs store's expectation agrees with the engine's (B2 of the vet).** The engine's expectation is its config's (Q1) and the refs store's is its instance's (Q3), set apart, and M4.5f builds refs stores at two constructors that every other site goes through (`skyzfsd`'s `view_of`, `bins/skyzfsd/src/upload.rs:271`, and node B's `open`, `bins/skyzfs-nodeb/src/main.rs:428`; §6 lists the sites). A sealed engine handed a plain refs store would read an SREF v1 that a bucket writer put there and **adopt a head from an unauthenticated object**, which is what the note's B1 and B4 close, chosen by the bucket. So **(proposal)**:
  - `RefStore` (`crates/skynbd-refs/src/lib.rs:237`) gains `fn expectation(&self) -> RefExpectation`, with `RefExpectation { Plain, Sealed { lineage: VolumeId, key_id: KeyId } }` and a default body that answers `Plain`. `ObjectRefStore::new` is `Plain`, `ObjectRefStore::sealed` is `Sealed` of its key's `lineage()` and `key_id()`; `MemoryRefStore` and `RedbRefStore` are `Plain`; the wrappers forward their inner store's: `Arc<T>` (`lib.rs:434`), `ActingRefStore` (`acting.rs:49`) and `CadencedRefStore` (`cadence.rs:196`, its authority's). e1.
  - The engine compares `cfg.encryption` with `refs.expectation()` **before any request** at every open (`open`, `open_ref`, `open_at_commit`) and every create (`create_volume`, `create_reserved`, `clone_volume`, `clone_volume_new`), and so do the free functions that take a refs store and the expectation (`fsck`, `fsck_with`, `sweep_volume`, `fsck_exact`; Q7): `Plain` agrees with `Plain` only, `Sealed(key)` with `Sealed` of the key's lineage and key id only. Anything else is a new `EngineError::RefsExpectation { engine, refs }`, and nothing is read or written. One function does the comparison at every site, so plant P-E14 removes it at all of them. e2.
  - `rebuild_refs` and `recover_head(_with)` take no key and serve plain volumes only (§1.8), so they refuse a refs store whose expectation is `Sealed`, before any request. e5.
  - A wrapper that does not forward answers `Plain`: a sealed engine over it is refused, which fails closed. The wrappers outside `skynbd-refs` (`bins/skyzfsd/src/clone/kill.rs:163`'s `StepRefs`, the tests' wrappers) forward since e1, which was widened to every wrapper of the workspace; M4.5f checks its own refs stores used without an engine open the same way (§6).
- **What M4.5f needs from it (Q5).** `ObjectRefStore::version(vol) -> Result<Option<RefsVersion>>`, one GET: `seq` and the BLAKE3 of the plaintext body, for `refs.mark` (note §6). The mark's guard on every write (rules 1 to 4) needs a hook inside `update_inner`'s loop; that hook, its rules and their tests are M4.5f's, and M4.5e adds no unused seam.

### 1.8 Refusals

On a sealed config, each of these is `EngineError::Encrypted(what)` before any request, unless said otherwise:

| What | Where | Rule |
|---|---|---|
| `write_emap` | `lib.rs:1402` | refused (note §1, test 11) |
| `snapshot_create`'s emap | `lib.rs:1178` | not called: the snapshot writes no `emap/` object |
| an emap at open | `load_commit_state`, `lib.rs:2208` to `:2218`; `load_emap`, `:2223` | never read, whatever `use_emap` says (Q8): test 11 says "ignored by every SkyZFS open", and a refused open would only make every sealed config spell `use_emap: false` |
| `fsck`'s emap check | `maintenance.rs:313` | skipped on a sealed config |
| `attach_cas` | `lib.rs:1621` | refused (note §2's table) |
| a leaf naming `DataRef::Cas` | `place`, `lib.rs:1750`; `read` | the read fails (`Encrypted("a CAS extent")`), never a GET of `obj/` |
| prepared sessions | `prepared.rs:86` (and its `attach_cas` at `:312`, its plain `Superblock::decode` at `:102` to `:103`, its plain manifest at `:436` to `:452`) | `PreparedSession::create` and `open_existing` refused: ingestion is CAS objects (Q9) |
| `Engine::gc`, the old mark-and-sweep | `lib.rs:1421` | refused (Q9): it walks with `verify = false` (`:1442`) and keeps a `snap/` manifest only `if let Ok(m) = SnapshotManifest::decode` (`:1469`), so on an encrypted volume it would **delete every sealed manifest**; the sweep (M4.4) is SkyZFS's GC and M4.5g's |
| `rebuild_refs`, `recover_head(_with)` | `maintenance.rs:356`, `:440`, `:451` | **no key needed**: they GET `sb/0` first, before `Resolver::for_volume` (today `:361`, which reads `base` objects first) and before any listing; `Superblock::decode` refusing it as `SealedWherePlain` is turned into `Encrypted("rebuild_refs adopts commits by listing")`; an absent `sb/0` is refused too (Q13); a refs store whose expectation is `Sealed` is refused before any request (§1.7). B4, plant P12 |
| `create_volume`, `clone_volume` | `lib.rs:621`, `:714` | refused (§1.3) |

`volume_size` (`lib.rs:2172`, SkyNBD's provisioner only, `crates/skynbd-api/src/provision.rs:445`) stays plain: it refuses an SSUP v3 by its decoder. `has_history` (`maintenance.rs:229`) reads commits and lists, all plaintext: unchanged. `delete_volume_top_down` (`sweep.rs:1139`) lists and deletes: unchanged.

### 1.9 The manifests the engine writes

An SSNP is written at four places, not one: `snapshot_create` (`lib.rs:1161` to `:1166`), `snapshot_alias` (`:1256` to `:1261`), `rpo_advance` (`:1358` to `:1363`) and `PreparedSession::publish` (`prepared.rs:446` to `:452`, refused with the session). The three engine ones call one helper that writes `manifest.encode()` (plain) or `manifest.seal(key, vol)` (`sealed.rs:210`). No engine path reads an SSNP once `rebuild_refs` and the old `gc` are refused on a sealed config; the uploader's publish (`crates/skyzfs-upload/src/remote.rs:550` to `:566`) and its ZFS manifest (`:544` to `:549`, `seal_zfs_manifest`) are M4.5f's.

### 1.10 The meter's crypto bytes (test 15)

The meter counts at the store boundary (`MeteredStore::put`, `crates/skynbd-store/src/meter.rs:445`; `put_if`, `:478`), so `put_bytes_segment` and the rest count stored bytes once §1.5 is in, with no change: test 15's first half is a check. Its second half, `put_bytes_crypto`, cannot be told from a key and a length by `skynbd-store` alone. **(proposal, Q14)**: `Meter` takes an optional function `(key, stored_len) -> crypto bytes`, which `skynbd-engine` supplies for a sealed volume of frame size F: a segment's `stored − plain_len(stored)` (`frames.rs:92`), 48 for the refs object, an SSNP and an SCLN, 56 for an `SZMN`, 0 for the rest (`sb/0`'s MAC and slots are not envelope bytes); `Figures` gains `put_bytes_crypto`. The status key and the metric are M4.5f's. A 412 on a segment's `put_if` is booked by the meter as `raced` (`:482` to `:484`), which its ledger reads as a lost race of the refs object, not a resend: **(check at code)** how the partition `sum(put_bytes) = committed + lost_resent + lost_cut + abandoned + …` (`meter.rs:30`) books it, and book a segment's 412 as a resend.

### 1.11 New errors

`EngineError` (`lib.rs:75`) gains `Encrypted(&'static str)` (refused on an encrypted volume, with what), `SegmentIdReused(SegmentId)`, `Crypt(skyzfs_crypt::CryptError)` and `RefsExpectation { engine, refs }` (the refs store's expectation is not the config's, §1.7); `RefError` gains `Format(FormatError)` (§1.7). Superblock, base and manifest refusals stay `EngineError::Format`, with the formats plan's words.

## 2. Every place that reads or writes the formats M4.5d added

So that no later step misses one. "e*n*" is the step of §6 that changes it; "f" and "g" are M4.5f and M4.5g; "—" needs no change (plaintext, or SkyNBD only and refused by its decoder).

**`crates/skynbd-engine`**

| Place | What it reads or writes | Step |
|---|---|---|
| `lib.rs:129`–`:182`, `:225`, `:251` | `EngineConfig`, `tuning()`, `Default` | e2 |
| `lib.rs:328`, `:342`–`:366` | `Resolver::for_volume`; `Resolver::get` (the namespace, `:349`–`:353`) | e2, e3 |
| `lib.rs:476`, `:495`–`:520` | `put_where_none`; `load_base_chain` (`CloneBase::decode` `:505`; no base's `sb/0` today) | e2 |
| `lib.rs:621`–`:703` | `create_volume`: `sb/0` PUT `:644`–`:646`, head CAS `:671` | e2 |
| `lib.rs:621`, `:714`, `:746`, `:915`, `:959`, `:1009` | the refs store's expectation compared with the config's at every create and open (§1.7) | e2 |
| `lib.rs:714`, `:769`–`:909` | `clone_volume`; `clone_with`: base `sb/0` `:779`–`:780`, clone `sb/0` `:817`–`:830`, `base` `:833`–`:841`, unconditional `:843`–`:848` | e2, e4 |
| `lib.rs:915`–`:917`, `:966`–`:967`, `:1016`–`:1017` | the three opens' `sb/0` | e2 |
| `lib.rs:1161`–`:1166`, `:1178`; `:1256`–`:1261`; `:1358`–`:1363` | SSNP PUTs; `snapshot_create`'s emap | e5 |
| `lib.rs:1402`–`:1413` | `write_emap` | e5 |
| `lib.rs:1421`–`:1535` | `Engine::gc`: unverified walk `:1442`, `SegmentMeta.len` `:1449`–`:1450`, SSNP decode `:1469` | e5 |
| `lib.rs:1621`, `:1750` | `attach_cas`; a CAS piece in `place` | e5 |
| `lib.rs:1665`–`:1720`, `:1726`–`:1769` | `read` (GET `:1704`, short check `:1705`); `place` | e3 |
| `lib.rs:1838`–`:1849`, `:1945`–`:1952`, `:2162`–`:2168` | segment PUTs and `SegmentMeta` | e3 |
| `lib.rs:2172` | `volume_size` (`sb/0`, plain) | — |
| `lib.rs:2185`–`:2251` | `load_commit_state`'s emap, `load_emap` | e5 |
| `maintenance.rs:35`–`:42`, `:90`–`:198` | `DataKey`; `closure` (`SegmentMeta` `:106`) | — (plaintext; M4.5g for the sweep's use) |
| `maintenance.rs:296`–`:333` | `fsck_with` (`for_volume` `:302`, emap `:313`) | e2, e5 |
| `maintenance.rs:356`–`:418` | `rebuild_refs` (`for_volume` `:361`, SSNP decode `:399`) | e5 |
| `maintenance.rs:451`–`:508` | `recover_head_with` (commit `:463`, `for_volume` `:494`) | e5 |
| `maintenance.rs:513`–`:566`, `:568`–`:599` | `emap_extents`; `commit_extents` (`for_volume` `:573`) | e5; e2 |
| `sweep.rs:548`, `:550` | the mark's segment and CAS keys | g |
| `sweep.rs:703`–`:704` | a rowless pin's `base` (`CloneBase::decode`) | g |
| `sweep.rs:936`–`:948` | dead slices from the listing's stored sizes | g |
| `sweep.rs:1035`–`:1044`, `:1074`–`:1080` | `sweep_volume`, `fsck_exact` (`for_volume`) | e2 (the parameter), g |
| `prepared.rs:86`, `:102`–`:103`, `:312`, `:436`–`:452` | prepared sessions | e5 |
| `keys.rs` | the keys and the meter's kinds | — |

**`crates/skynbd-refs`**: `object_store.rs:37` (`refs_key`), `:57`–`:62` (`VolumeState`), `:65`–`:79` (`decode`, `RefsObject::decode` `:66`), `:81`–`:104` (`encode`), `:202`–`:237` (constructors), `:306`–`:312` (`load`), `:328`–`:383` (`update_inner`, PUT `:367`), `:393`–`:429` (`update_as`, PUT `:413`): e1. `lib.rs:216`–`:229` (`RefError`): e1. `lib.rs:237` (`RefStore`, the new `expectation()`), `:434` (`Arc<T>`), `:664` (`MemoryRefStore`), `acting.rs:49`, `cadence.rs:196`, `redb_store.rs:208`: e1 (§1.7). `cadence.rs` (hydration through `volume_rows` and `replace_volume`): inherits, e1's conformance run covers it.

**`crates/skynbd-store`**: `meter.rs:307`–`:330` (`offered`), `:445`–`:448` (`put`), `:478`–`:485` (`put_if`, `raced`): e6. `fault.rs:207`–`:211` gates `put_if` as a PUT already: —.

**`crates/skyzfs-fetch`**: `lib.rs:102`–`:104` (`FetchConfig`'s engine, plain by default), `:263`–`:274` (`final_kind`), `:282`–`:292` (the base's open, carries `..self.config.engine`): e3 for `final_kind`, f for the key.

**`crates/skyzfs-upload`** (all f): `remote.rs:460`–`:465` (`Engine::open` with the uploader's config); `remote.rs:544`–`:549` (raw ZFS manifest PUT → `seal_zfs_manifest`), `:550`–`:566` (SSNP → `seal`); `lease.rs:345` (a test's `ObjectRefStore::new`; the lease's refs store in production is `skyzfsd`'s `view_of`, below); `publish.rs:206` (`manifest_key`), `:375`, `:377`, `:401`–`:402`, `:432`–`:433` (`SnapRow`'s plaintext `manifest_len` and `manifest_hash`), `:258`–`:259` (the row compared with the manifest); `gc.rs:333`–`:334`, `:363`–`:364` (manifest keys as roots, never read), `:414` (the refs object's listing time).

**`bins/skyzfsd`** (all f): `upload.rs:169`–`:175` (`engine_config`), `:271` (`ObjectRefStore::new`), `:388`–`:399` and `:564`–`:582` (`sb/0` decoded, `base` probed), `:470`, `:487` (the create path), `:617`–`:653` (`reserve`, a v2 with `IfNoneMatch`), `:687`; `clone.rs:348`–`:351` (source `sb/0`), `:407` (`clone_volume_new`), `:472`–`:501` (clone `sb/0` and `base` checked), `:595`–`:620` (`checked_manifest` → `open_zfs_manifest`), `:787`–`:808` (`sb/0`, `base`), `:868` (`open_at_commit`); `rebase.rs:167` (`Engine::open`); `clone/delete.rs:547`–`:559` (`base`, `sb/0`), `:729` (`delete_volume_top_down`); `kill.rs:571`, `:741` (`--kill-at-upload put:N` counts `put` of `seg/` only) and `:892` (`put_if` passed through uncounted: on an encrypted volume `put:N` would never fire); `clone/kill.rs:112` (the same), `:163` (`StepRefs`, which must forward `expectation()`, §1.7).

**`bins/skyzfs-nodeb`** (all f): `main.rs:419`–`:430` (`open`, `ObjectRefStore::new` `:428`), `:443`–`:448` (`engine_config`), `:462` (`create_volume`, unconditional), `:494` (`snapshot_create`, which writes an emap on plain), `:842`–`:883` (`snap_row_lines`, raw ZFS manifest GET `:874`), `:1082`, `:1228` (`Engine::open`), `:1429` (`open_at_commit`), `:1832`–`:1861` (`clone_of_lines`: `Superblock::decode` `:1838`, `CloneBase::decode` `:1850`), `:1874`–`:1905` (`put_manifest_on`, raw PUT `:1901`), `:1918`–`:1920` (`decode_refs_lines`, `RefsObject::decode`); `audit.rs:111` (`fsck`), `:152` (`fsck_exact`), `:199`–`:201` (`rows_lines`, `RefsObject::decode`), `:215`; `map.rs:244`–`:265` (`base` probed, `Superblock::decode` `:261`), `:288`–`:289` (`SegmentMeta.len`, stored bytes on an encrypted volume), `:370` (`commit_extents`); `pin.rs` (reader pins through the refs store: sealed with the store).

**SkyNBD** (plain only, refused by their decoders on an encrypted volume; no change): `crates/skynbd-api/src/provision.rs:445` (`volume_size`), `:769` (`recover_head_with`), `:1008` (`write_emap`); `bins/skynbdctl/src/main.rs:153`, `:183` (`rebuild_refs`).

## 3. Dependencies, and CLAUDE.md's rule on new code (item b)

#330's Q1 recorded `skynbd-format → skyzfs-crypt` as a deliberate exception to CLAUDE.md's "new code goes in crates named `skyzfs-*`" (the formats plan §8, Q1; `crates/skynbd-format/Cargo.toml`'s comment). M4.5e adds **two more edges of the same kind** and no crate:

- `skynbd-engine → skyzfs-crypt`: `LineageKey` in `EngineConfig`, `seal_segment`, `FrameSize::widen`, `open_segment_range`, `CryptError` in `EngineError::Crypt`.
- `skynbd-refs → skyzfs-crypt`: `LineageKey` in `ObjectRefStore::sealed`.

Each could be hidden behind a re-export from `skynbd-format`, which is the same dependency under another name; **(proposal, Q2)** they are direct, each with a comment in its `Cargo.toml` naming this plan and #330's Q1, and the M4 notes' "M4.5e: as built" records them as the same exception: the code is in the SkyNBD crates that design §3.1 keeps and extends ("`skynbd-engine`: kept and extended"), and putting it in a `skyzfs-*` crate would mean a second engine or a second refs store. `skynbd-store` gains no edge: the meter's crypto count is a function the engine hands it (§1.10). No crate's closure changes for the rigs: `skyzfs-crypt` is in every SkyZFS binary's closure since d2, through `skynbd-format`, and 9cc1df0d put it in the rigs' path lists (but the publish rig's, §4).

## 4. The rigs' path lists, and a test that pins them (item a)

`.github/workflows/skyzfs-publish-rig.yml`'s `pull_request.paths` (`:57` to `:78`) names `bins/skyzfs-nodeb`, `bins/skyzfsd`, `crates/skyzfs-upload`, `-control`, `-local`, `-fetch`, `crates/skynbd-engine`, `-refs`, `-store`, and not the other crates `skyzfsd` and `skyzfs-nodeb` build with. Computed with `test_cut_plan.py`'s own `closure()` from the manifests at 72ebbb32, the missing ones are **nine**, not four: `crates/skynbd-format`, `skynbd-tree`, `skynbd-types`, `skyzfs-crypt`, and also `skyzfs-blk`, `skyzfs-mapped`, `skyzfs-uberblock`, `skyzfs-ublk`, `skyzfs-ublk-sys`. So a pull request that changes only `skynbd-format` (d2, d3, #336's d4) never ran the publish rig. The same computation finds the node B rig missing `skynbd-tree`, `skynbd-types`, `skyzfs-upload`, `-control`, `-local`, `-blk`, `-mapped`, `-uberblock`, and the agent rig `skyzfs-nvlist`; the restore and cache rigs miss nothing; the cut rig on the daemon is already pinned.

**How it is pinned today.** Only the cut rig on the daemon: `tests/kernel/test_cut_plan.py`'s `test_every_crate_under_the_uploader` computes the closure of `UPLOAD_ROOTS` from the manifests (`closure()`, every workspace dependency and build dependency, on every target, not dev) and requires each crate in `cut_plan.UPLOAD_PATHS` and in the workflow's `pull_request.paths` (`in_workflow()`), and `test_the_closure_from_cargo` checks that closure against `cargo metadata` where cargo is at hand. `ci.yml:102` runs it on every pull request. No other rig's list is pinned; `test_m39_restore.py` and the `test_cache_*_record.sh` read their workflows for wording only.

**The pin (Q16, decided): step e0, #338.** A new `tests/kernel/test_rig_paths.py`, run by `ci.yml` beside `test_cut_plan.py`, with one table:

| Workflow | Roots | Pinned |
|---|---|---|
| `skyzfs-publish-rig.yml` | `bins/skyzfsd`, `bins/skyzfs-nodeb` | yes |
| `skyzfs-nodeb-rig.yml` | `bins/skyzfs-nodeb` | yes |
| `skyzfs-agent-rig.yml`, `skyzfs-restore-rig.yml` | `bins/skyzfs-agent`, `bins/skyzfsd`, `bins/skyzfs-nodeb` | yes |
| `skyzfs-cache-rig.yml` | `bins/skyzfsd`, `bins/skyzfs-nodeb` | yes |
| `skyzfs-cut-daemon.yml` | (pinned by `test_cut_plan.py`) | — |
| `skyzfs-daemon-rig.yml`, `skyzfs-replay-rig.yml`, `skyzfs-control-rig.yml`, `skyzfs-sweep-rig.yml` | — | no: their lists are by subject on purpose (CLAUDE.md names each; the sweep rig names `sweep.rs` alone), each listed with that reason |

**Every rig is classified (B1 of the vet, and the review of #338).** The test enumerates every workflow whose `pull_request.paths` names `bins/` or `crates/` and fails on one that is in neither column, so a new rig must be put in one or the other. The table above was this plan's first sketch and missed some: the eff rig (`skyzfs-eff-rig.yml`, which builds `skyzfsd` and `skyzfs-nodeb` and measures PUT counts that e3's `put_segment` and e6's meter touch on plain volumes too), the reguid rig (`skyzfs-reguid-rig.yml`), `k3s-smoke.yml` and `images.yml`. Each is pinned with its roots or listed narrow with its reason; #338 is the record of which column each is in.

For each pinned row, every crate in the roots' closure must start the workflow (`in_workflow()` generalized to a workflow's path), and `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml` and the workflow file itself must be in its list. `closure()`, `in_workflow()` and `workflow_paths()` move from `test_cut_plan.py` to a small shared module (`tests/kernel/rig_paths.py`) that both tests import, so the two cannot disagree; `test_cut_plan.py` keeps its own `UPLOAD_PATHS` checks. The test's own control: a copy of the publish rig's list without `crates/skynbd-format/**` fails it. Step e0 adds the nine paths to the publish rig, the eight to the node B rig and `skyzfs-nvlist` to the agent rig, and the test, red first (it fails on today's three lists). That is a change to `tests/kernel/` and the workflows, which testing owns; the lead left e0 with the coding session, which had built it (#338), and the testing session's reviewer judges the paths (Q16).

## 5. Tests and plants

### 5.1 Tests (red before their code)

E-T numbers are this plan's, mapped to the note's §9.1. Unit tests in `crates/skynbd-engine/src/tests/` and `crates/skynbd-refs/src/tests/` (so that the plants of §5.2, `cfg(test)` thread-locals, reach them; each on a current-thread runtime, Q15), on `MemoryStore`, `FaultStore` and a recording store. A sealed volume in a test is made with a fixed `VolumeKey` (00..1f, as the crate's vectors), a slot from a stand-in KDF like the crate's own test one (`Counting`, `skyzfs-crypt/src/tests/mod.rs:140`), and `NewSuperblock::encode`.

| Test | What it pins | Note | Step |
|---|---|---|---|
| **E-T1** `the_sealed_refs_store_passes_the_conformance` | `exercise_ref_store` on `ObjectRefStore::sealed`, and on the cadence tier over it | 5 | e1 |
| **E-T2** `seq_rises_at_every_write` | the first object `seq` 1; +1 at each of CAS, `transact`, `transact_as`, lease acquire, renew, release, `replace_volume`, a `MetaCas` of a row onto itself (a reader's pin); two writers racing on the etag both land with consecutive `seq`; a write never repeats or skips one | Q7, §6 | e1 |
| **E-T3** `the_refs_store_reads_only_what_it_expects` | a sealed store finding SREF v1 refuses it (`PlainWhereSealed`) and writes nothing; a plain store finding SREF v2 refuses (`SealedWherePlain`) and writes nothing; SREF v2 of volume X at Y's key, or under another VK, refused; `expectation()` is `Plain` for `new`, `MemoryRefStore` and `RedbRefStore`, `Sealed` of the key's lineage and key id for `sealed`, and the inner store's through `Arc`, `ActingRefStore` and the cadence tier | 10 (refs half), 5 | e1 |
| **E-T4** `a_refs_tag_failure_is_not_a_store_error` | one flipped byte of the refs object: `RefError::Format(Crypt(Auth(Object)))`; a store that fails: `RefError::Backend`; `version()` gives `seq` and the body's digest | §6 | e1 |
| **E-T5** `an_encrypted_open_reads_nothing_before_the_mac` | recording store: for each open and for `clone_volume_new`, the first request is the GET of `sb/0`; a `sb/0` with one flipped bit, a v2 one, or one of another VK makes **no other request at all**; the chain's links are each superblock-checked before the refs GET | 7 (engine half) | e2 |
| **E-T6** `the_expectation_is_the_configs` | plain config on SSUP v3: `SealedWherePlain`; sealed on SSUP v2: `PlainWhereSealed`; sealed on a v3 of another lineage: refused; a config made by `tuning()` from a sealed one opens the volume; **the refs store agrees (B2 of the vet)**: an encrypted volume whose bucket also holds an SREF v1 naming another head, put there by a bucket writer: a sealed engine over a plain `ObjectRefStore` is refused `RefsExpectation` at `open`, `open_ref`, `open_at_commit`, `create_reserved` and `clone_volume_new` with **no request at all** (recording store), so it never reads that head; the converse, a plain engine over a sealed store, refused the same way, at `create_volume` too; a sealed engine over a sealed store of another lineage, or of the lineage under another key id, refused | 10 (engine half) | e2 |
| **E-T7** `an_encrypted_create_takes_the_superblock_there` | `create_volume` with a key refused, no request; `create_reserved` with no `sb/0`, or with another create's `sb/0`: refused, nothing written; with its own: index, commit, sealed refs `seq` 1, and no PUT of `sb/0`; two creates racing (`FaultStore` interleavings, each PUTting its own S with `IfNoneMatch` as M4.5f's create will): one VK in `sb/0`, the loser's engine create writes nothing | 8 (engine half) | e2 |
| **E-T8** `a_chain_is_one_lineage_all_plain_or_all_encrypted` | **sealed chains**: a base of another VK; a plain base under an encrypted clone; a base whose `sb/0` is gone; each refused at open. **Plain chains** (Q6: a plain open reads no base's `sb/0`): a plain clone of an encrypted source refused by `clone_volume` at the source's `sb/0` (`SealedWherePlain`), nothing written; a plain chain opens as before, with the same requests, **also when a base's `sb/0` is gone** (the missing-base refusal is sealed chains' only) | 12 | e2 |
| **E-T9** `the_free_functions_take_the_expectation` | `fsck`, `commit_extents`, `sweep_volume`, `fsck_exact` on an encrypted clone: open with the key, refused plain; `fsck`, `sweep_volume` and `fsck_exact` given a refs store whose expectation differs: refused `RefsExpectation`, no request | — | e2 |
| **E-T10** `encrypted_reads_equal_the_model` | property: random writes, `put_sealed`, commits, reopenings and reads around every k·F − 1, k·F, k·F + 1 on a sealed engine equal a model of the volume; each stored segment is n + 16·⌈n/F⌉ bytes | 1 (engine half) | e3 |
| **E-T11** `segments_are_sealed_and_their_meta_is_of_stored_bytes` | each `SegmentMeta` is the stored object's length and BLAKE3; no 64-byte window of the written plaintext is in any object of the store (the in-process canary); the meter's `put_bytes_segment` is Σ `SegmentMeta.len` | 15, the canary | e3 |
| **E-T12** `a_tampered_segment_never_reads_as_data` | a flipped byte at a frame's edge, two frames swapped, a segment cut inside a frame: `EngineError::Crypt`, never other bytes | 2 (engine half) | e3 |
| **E-T13** `segment_puts_are_conditional` | another object at a segment's id: the commit fails `SegmentIdReused`, head unmoved, writes kept; a PUT that landed with its reply lost: the retry's 412 is read back, equal, and the commit lands; a plain engine still PUTs with `put` | 13 | e3 |
| **E-T14** `a_frame_is_fetched_once_per_read` | two cold ranges of one segment that share a frame: one GET; ranges in frames apart: two; the last frame short and clamped | §3.4 | e3 |
| **E-T15** `a_clone_reads_its_bases_segments_in_the_bases_namespace` | a clone of a written base (and a clone of that clone) reads every block equal to the base's; one segment id with equal plaintext under two namespaces stores different bodies | 12, 3 (engine half) | e4 |
| **E-T16** `a_clones_superblock_and_base_are_its_own` | the clone's `sb/0` verifies under the clone's id and not the source's, with the source's positions byte for byte; its `base` is sealed for the clone: another clone's sealed `base` of the lineage copied in is refused at open; `clone_volume` with a key refused; a clone cut off after its `sb/0`, after its `base`, and retried, goes on; one cut off and retried after a slot change of the source goes on (Q12) | 12, 8 | e4 |
| **E-T17** `no_emap_on_an_encrypted_volume` | `write_emap` refused; `snapshot_create` leaves no `emap/`; a planted emap of another commit is never GET (recording store) with `use_emap` true or false; `fsck` skips it | 11 | e5 |
| **E-T18** `no_cas_on_an_encrypted_volume` | `attach_cas` refused; a hand-made leaf naming `DataRef::Cas` fails the read with no GET of `obj/`; prepared sessions refused | 11 | e5 |
| **E-T19** `rebuild_and_recover_refuse_an_encrypted_volume` | no key given: the first request is `sb/0`'s GET, then refused, no listing, no CAS; with `refs` deleted, no SREF v1 is written (the formats plan §3.3's stray writer); `sb/0` absent: refused; a sealed refs store given: refused before any request; plain volumes as before | 11 (B4) | e5 |
| **E-T20** `every_manifest_an_encrypted_engine_writes_is_sealed` | `snapshot_create`, `snapshot_alias`, `rpo_advance`: each `snap/` object opens with `open_sealed` for its `SnapId` | B5 | e5 |
| **E-T21** `the_old_gc_is_refused_on_an_encrypted_engine` | `Engine::gc` refused, nothing deleted | §6 | e5 |
| **E-T22** `the_meter_counts_crypto_bytes` | `put_bytes_crypto` is 16 per frame begun plus 48 per sealed refs, SSNP and SCLN (56 per `SZMN`, through the function alone) on a sealed volume, 0 on a plain one; a segment's 412 is booked as a resend | 15 | e6 |
| **E-T23** `the_rigs_path_lists_hold_their_closures` | §4: every workflow whose `pull_request.paths` names `bins/` or `crates/` is pinned or listed narrow with its reason; each pinned one's list holds its roots' closure | — | e0 (#338) |

Every existing test of `skynbd-engine`, `skynbd-refs` and `skynbd-store` runs unchanged on plain volumes, which is the plain half of every row above; those that count an open's GETs (`lazy_open.rs`, `open_walk.rs`) keep their counts, since a plain open reads no base's `sb/0` (Q6, decided); the open's order changes (the chain before the refs read, §1.2), and **(check at code)** whether either pins the order: if one does, it is changed with the reason in the commit.

### 5.2 Plants

The note's plants that are M4.5e's (the others: P1 to P4, P6, P7, P20, P22 in `skyzfs-crypt` since M4.5c; P17 since M4.5b; P10, P16, P23's daemon half, P24 to P40 M4.5f; P18, P19 M4.5g; P23's format half is d4's P-F12), and this plan's **P-E1 to P-E14**. Each is one mutation behind a `cfg(test)` thread-local, as in `skyzfs-crypt` and `skynbd-format` (`plant.rs`), in new `crates/skynbd-engine/src/plant.rs` and `crates/skynbd-refs/src/plant.rs`, and a meta-test per crate (`src/tests/plants.rs`) requires each named test to fail with the failure it names, as d4's last commit made the formats' meta-test do.

| Plant | What it breaks | Caught by | Step |
|---|---|---|---|
| P5 `act-before-mac` (engine half) | an open reads `head` or a `base` before `sb/0`'s MAC | E-T5 | e2 |
| P8 `trust-bucket-scheme` (engine half) | the decoder chosen by `sb/0`'s version, not the config | E-T6 | e2 |
| P9 `unconditional-sb` (engine half) | `create_volume` PUTs `sb/0` on a sealed config | E-T7 | e2 |
| P21 `mixed-chain` | a plain base under an encrypted clone accepted | E-T8 | e2 |
| P11 `plaintext-seg-meta` | `SegmentMeta` over the plaintext | E-T11 | e3 |
| P15 `seg-put-overwrite` | segments PUT with `put` on a sealed config | E-T13 | e3 |
| P12 `rebuild-allowed` | `rebuild_refs` on an encrypted volume | E-T19 | e5 |
| P13 `emap-taken` (encrypted half) | a sealed open takes an emap where `use_emap` | E-T17 | e5 |
| P14 `cas-allowed` | a CAS leaf read on a sealed config | E-T18 | e5 |
| P-E1 `refs-seq-kept` | a write seals the `seq` it read | E-T2 | e1 |
| P-E2 `refs-seq-restarts` | every write seals `seq` 1 | E-T2 | e1 |
| P-E3 `refs-auth-as-backend` | a refs object that fails its tag is `RefError::Backend` | E-T4 | e1 |
| P-E4 `base-sb-unread` | `load_base_chain` reads no base's `sb/0` on a sealed config | E-T8 (another VK's base opens) | e2 |
| P-E5 `tuning-drops-key` | `tuning()` returns a plain config | E-T6 | e2 |
| P-E6 `seg-412-taken` | a segment's 412 taken as landed without the read-back | E-T13 (the reused id is committed) | e3 |
| P-E7 `frames-fetched-twice` | cold ranges that share a frame fetched apart | E-T14 | e3 |
| P-E8 `read-not-widened` | the plaintext range GET as stored offsets | E-T10 | e3 |
| P-E9 `namespace-own` | a segment opened under the reader's own volume, not the namespace it was found in | E-T15 | e4 |
| P-E10 `clone-sb-copied` | the clone's `sb/0` the source's bytes, MAC included | E-T16 | e4 |
| P-E11 `manifest-plain` | `snapshot_alias` writes SSNP v1 on a sealed config | E-T20 | e5 |
| P-E12 `old-gc-allowed` | `Engine::gc` runs on a sealed config | E-T21 (its sealed manifests are deleted) | e5 |
| P-E13 `crypto-by-kind-off` | the crypto function counts a plain volume's bytes, or 56 for an SSNP | E-T22 | e6 |
| P-E14 `refs-store-unchecked` | the engine's comparison of the refs store's expectation with the config's removed (§1.7) | E-T6 (a sealed engine over a plain refs store opens at the SREF v1's head) | e2 |

E-T23 (e0) has its control in the test itself (§4). P3 `key-no-namespace` stays the crate's; P-E9 is the engine's mistake beside it.

## 6. Build order, sizes, and what each step needs

Each step is one pull request of two commits, as d1 to d4 were: its tests, red (new functions with bodies that return `Err(EngineError::Encrypted("not built"))` or `RefError::Backend("not built")`, so that the workspace builds and clippy passes), then the code; the plants with the code, and the meta-test in the red commit with every row failing for "not built". Gates per step: `rustup update stable`; `cargo fmt`; `cargo clippy --workspace --all-targets -D warnings` plain and with `skyzfsd/test-hooks`, `skyzfs-ublk-sys/control-test-program` and `skyzfs-agent-cli/test-hooks`; `cargo test --workspace` plain and with the same features; `cargo check -p skynbd-engine --tests --target x86_64-pc-windows-gnu` (M4.5c's carried item: the engine's tests build for Windows). Rigs: every step that touches `skynbd-engine`, `-refs`, `-store` or `Cargo.lock` starts the publish, cut-on-the-daemon (upload job), node B, agent, restore and cache rigs (and, with `Cargo.lock`, the daemon, replay and control rigs); their verdicts must not change, since every rig runs plain volumes until M4.5f.

| Step | What | Tests, plants | Lines | Needs |
|---|---|---|---|---|
| **e0** | **#338** (built, in review). The rig path lists and their pin (§4): `rig_paths.py`, `test_rig_paths.py`, `ci.yml`'s line, three workflows' lists; and, per the review of #338, every workflow whose `pull_request.paths` names `bins/` or `crates/` classified, pinned with its roots or narrow with its reason | E-T23 | ~200 | — |
| **e1** | `skynbd-refs`: `ObjectRefStore::sealed`, `VolumeState.seq`, sealed `decode`/`encode` at both write paths, `RefError::Format`, `version()`; `RefStore::expectation()` and `RefExpectation`, forwarded by the wrappers (§1.7); `plant.rs`; the edge `skynbd-refs → skyzfs-crypt` (§3) | E-T1 to E-T4; P-E1 to P-E3 | ~600 | d3 (merged) |
| **e2** | `skynbd-engine`: `Encryption` in `EngineConfig` and `tuning()`; the open order and the chain (`load_base_chain`, `Resolver::for_volume` with the expectation, the free functions' parameter); `create_reserved`; `create_volume` and `clone_volume` refused; the refs store's expectation compared at every open and create and in the free functions, `EngineError::RefsExpectation` (§1.7, B2 of the vet); `EngineError::Encrypted`; `plant.rs`; the edge `skynbd-engine → skyzfs-crypt`; SkyNBD's callers pass `Plain` | E-T5 to E-T9; P5, P8, P9, P21, P-E4, P-E5, P-E14 | ~1,000 | e1, d4 (#336) merged |
| **e3** | Segments: `put_segment` at both PUT sites, `SegmentMeta` of stored bytes, `IfNoneMatch` and the read-back, `SegmentIdReused`; the widened read, `Resolver::get_in`, the frame merge, `EngineError::Crypt`; `SEGMENT_KEY_SITES` and `no_path_but_read_gets_a_segment` updated; the fetcher's `final_kind` | E-T10 to E-T14; P11, P15, P-E6 to P-E8 | ~1,000 | e2 |
| **e4** | Clones: `clone_with` on a sealed config (`for_clone`, the sealed `base`, the retry rule) | E-T15, E-T16; P-E9, P-E10 | ~550 | e3 (a written base to read) |
| **e5** | Refusals and manifests: emap (write, read, `snapshot_create`, `fsck`), CAS (`attach_cas`, the read, prepared sessions), `Engine::gc`, `rebuild_refs` and `recover_head` reading `sb/0` first and refusing a sealed refs store; the sealed manifest helper at the three writers | E-T17 to E-T21; P12, P13, P14, P-E11, P-E12 | ~550 | e2 (e3 for snapshots of written volumes) |
| **e6** | The meter: the crypto function, `Figures.put_bytes_crypto`, a segment's 412 booked as a resend; the engine's function for a sealed volume | E-T22; P-E13 | ~250 | e3, e5 |

e0 (#338) is independent and lands first, so that every later step that touches only `skynbd-format` or `skyzfs-crypt` (none is planned, but a fix may) starts the publish rig. e1 can start now; e2 waits for #336. e5 needs only e2 and could run beside e3 and e4 on its own branch (`skyzfs-coding-m4.5e5`, CLAUDE.md's rule for a second open pull request); the default is one after the other.

**What M4.5f takes from it**: `Encryption::Sealed(Arc<LineageKey>)` in `skyzfsd`'s and node B's `engine_config`; **a sealed refs store at every refs store `skyzfsd` and node B build for a volume**, through `ObjectRefStore::expecting(store, key)` (built in e1: `new` for `None`, `sealed` for `Some`), so that M4.5f leaves no bare `ObjectRefStore::new` on an encrypted volume's path; the sites, at e1's head:

- **`skyzfsd`**: one constructor, `view_of` (`bins/skyzfsd/src/upload.rs:269`–`:273`, `ObjectRefStore::new` at `:271`), which every refs store of the daemon goes through: `connect` (`:229`) and `connect_views` (`:250`, the cut, lease and publish views; the lease's `Keeper` takes the lease view), and so `create`'s place and head (`upload.rs:352`, `:360`), `serve`'s fetcher and the channel's `look` (`serve.rs:1380`, `:1449`), `rebase` (`rebase.rs:93`, `:165`, `:235`), **`skyzfsd clone`'s pin** (`clone.rs:916`, the pin at `:636`) and **`delete --clone`'s release** (`clone/delete.rs:999`, its pins read at `:943`). `view_of`, `connect` and `connect_views` take the volume's key (from `remote` v2) and pass it.
- **Node B**: one constructor, `open` (`bins/skyzfs-nodeb/src/main.rs:419`–`:430`, `ObjectRefStore::new` at `:428`), which every command goes through (`main.rs:506` to `:1908`, `audit.rs:225`, `:234`, `:249`, `map.rs:435`), **the rig tools that write refs with no engine open** among them: `move-head` (`main.rs:974`, `move_head_on` `:1069`), `rollback` (`:1201`, `rollback_on` `:1222`), `move-snap` (`:1239`, `move_snap_on` `:1264`), `copy-ref` (`:1797`, `copy_ref_on` `:1749`), and the reader pins (`pin.rs`, `Refs<S>` at `:152`, over `open`'s store). `open` takes the key that `--passphrase-file` or `--plain` gives.
- **Node B's raw decodes of the refs object**, with no refs store: `rows_lines` (`bins/skyzfs-nodeb/src/audit.rs:199`–`:201`, `RefsObject::decode` at `:201`, reached by `rows_on`'s GET at `:215`) and `decode_refs_lines` (`main.rs:1918`–`:1920`, `RefsObject::decode` at `:1920`). Each takes the volume's expectation and opens an encrypted volume's object with `SealedRefs::open(bytes, key, vol)`, or reads through the sealed refs store; a plain decode of an SREF v2 is refused (`SealedWherePlain`) and must not be printed as "not a refs object" of a plain volume.
- The tests' `ObjectRefStore::new` sites (`skyzfs-upload/src/lease.rs:345`, node B's `mod tests`, the engine's and the daemon's tests) stay plain unless a test is of an encrypted volume.

**The agreement of expectations (B2 of the vet, §1.7)**: the engine checks the refs stores it is handed (e2), but every store above that is used without an engine open (the lease's `Keeper`, node B's rig tools and reader pins, `clone`'s pin, `delete --clone`'s release) is the same risk, so M4.5f compares each store's `expectation()` with the volume's before its first request; the wrappers (`StepRefs`, `clone/kill.rs:163`, and the tests') forward `expectation()` since e1. And: `create_reserved` after its own `sb/0` PUT; `clone_volume_new` with the key; `version()` for `refs.mark`, and the guard hook in `update_inner`; `RefError::Format` and `EngineError::Crypt` into `auth_failures` by kind; `Figures.put_bytes_crypto` into status version 32 and the metrics; the kill stores counting a segment's `put_if` (`kill.rs:892`, `clone/kill.rs:112`); the uploader's sealed manifests. **M4.5g**: the sweep's sealed `base` (`sweep.rs:703`), its give-up on `RefError::Format` and `EngineError::Crypt`, dead slices converted to plaintext.

**The four items of the lead's closing ruling on #318's vet** (the note §6 and §10; M4.5f carries them, M4.5g the sweep's part), named here so that none is lost at the hand-off:

1. **Only an authenticated verdict is recorded.** M4.5e supplies what it rests on: `RefError::Format` apart from `RefError::Backend` (a refs object that fails its tag is never taken, is counted in `auth_failures` and is not recorded; a store error reaches no verdict and is retried), and, for the descent walk's commit GETs, `EngineError::Store` apart from `EngineError::Corrupt` and the new `EngineError::Crypt`. M4.5f at the start, the commit and the renewal, M4.5g at the sweep's check; test 17 (i), plant P38.
2. **The in-flight digest S′ is settled at a start**, before the uploader commits, publishes, retires or sweeps. Needs nothing from the engine. M4.5f; test 17 (d), plant P39.
3. **The rows digest covers only the `snap/<t>` refs and the `skyzfs/snap/<t>` rows**, never a pin. Needs nothing from the engine (`version()`'s digest is of the whole body, for the mark's rule 2). M4.5f, and M4.5g for the sweep's check; test 17 (j), plant P40.
4. **On a bounded `cache` volume, writes are held at the bound during a refusal**, never failed. Needs nothing from the engine. M4.5f; test 17 (f) and M4.5T1's replayed-refs rig; no plant of its own.

## 7. Where the note and the code disagree, and risks

1. **The note's line numbers are at 391349f4**; the code has moved. At 72ebbb32: `create_volume`'s `sb/0` PUT is `lib.rs:644`, not `:618`; `put_sealed`'s PUT `:1842`, not `:1775`; the commit's `:1949`, not `:1882`; `segment_meta` `:2162`, not `:2095`; the old `gc`'s unverified walk `:1442`, not `:1416`, and its manifest decode `:1469`, not `:1443`; `Resolver::get`'s loop `:353`, not `:349`; `load_commit_state`'s emap `:2208`, not `:2144`; `write_emap` `:1402`, `attach_cas` `:1621`, `load_base_chain` `:495`. §2 gives them all.
2. **"`gc` walks with `verify = false`, which M4.4b changes"** (note §1, §6): M4.4 built a new verified sweep (`sweep.rs`, `named_by`) and left `Engine::gc` as it was, for SkyNBD's API. On an encrypted volume it would delete every sealed SSNP (its `if let Ok(m)` skips what it cannot decode, so they are not live). The note does not list it among the refusals; this plan refuses it (§1.8, P-E12).
3. **One SSNP writer named, four in the code**: `snapshot_create`, `snapshot_alias`, `rpo_advance`, `PreparedSession::publish` (§1.9).
4. **B4's order**: `rebuild_refs` builds its resolver, reading `base` objects, before anything else (`maintenance.rs:361`); B4's "read `sb/0` first" must come before that line, or an encrypted clone fails on its sealed `base` with a format error instead of the refusal B4 names (§1.8).
5. **The refs store cannot tell a tag failure from a store error** (`object_store.rs:66`, `RefError::Backend` for both); note §6 needs them apart. `RefError::Format` (§1.7).
6. **Status version 31 is taken**: M4.4 made `SKYZST31` (2328 bytes, `crates/skyzfs-ublk/src/status.rs:474`); the note's §7 row "version 31" for the encryption's keys is version 32. M4.5f's, recorded here for the lead's next note commit.
7. **`put_bytes_crypto`** is a status key (M4.5f), but test 15 is M4.5e's: the count is built in the meter here and shown in M4.5f (§1.10).
8. **The publish rig's path list misses nine crates, not four** (§4), and the node B and agent rigs miss some too.
9. **A segment's 412 is booked as a refs race** by the meter (`meter.rs:482`); note §3.3 calls it a resend or a reused id (§1.10).
10. **`--kill-at-upload put:N` counts `put` only** (`bins/skyzfsd/src/kill.rs:571`, `:741`) and passes `put_if` through (`:892`): with `IfNoneMatch` segments it would never fire on an encrypted volume. M4.5f's, before any rig runs an encrypted upload course.
11. **The base's superblock is not read at an open today**, so "at every open the engine verifies the superblock of each volume of the base chain" (note §4.3) is new work; it is done on sealed configs only, and a plain open reads no base's superblock (Q6, decided).

**Risks.**

- **#336 is in review**: e2 to e4 call `UnverifiedSuperblock::verify` and `VerifiedSuperblock::for_clone` as ce4ad950 has them; a change there moves e2 and e4.
- **Memory and CPU at the PUT**: sealing a full 8 MiB segment allocates its 8 MiB + 2 KiB of stored bytes beside the plaintext until the PUT ends, and AES-GCM runs on the async task that commits (a few ms per segment with hardware AES). One segment is PUT at a time per engine today; **(check at code)** whether the seal belongs in `spawn_blocking`, measured by M4.5T2's benchmark rows.
- **A retried commit seals again** (deterministic, so the same bytes): CPU only.
- **The widened read** fetches 64 KiB + 16 for a lone 4 KiB miss of a `cache` volume (note §3.4); the fetcher's cost is M4.5T2's measurement.
- **A 412 costs a GET of the whole segment** (up to 8 MiB) to compare; it happens only after a lost reply or a reused id.
- **Thread-local plants need a current-thread runtime**: a test on a multi-thread runtime would lose its plant on another worker and pass for the wrong reason; the meta-test's "the failure it names" rule catches a plant that did nothing.
- **Q7 changes the signatures** of `fsck`, `fsck_with`, `commit_extents`, `sweep_volume` and `fsck_exact` for every caller, SkyNBD's included (`skynbd-api`, `skynbdctl`, node B's `audit.rs`, `map.rs`); mechanical, but each caller is touched in e2.
- **Sealed opens of a clone do one GET more per base** (Q6); a long chain over a slow store pays it at each open, once. Plain opens do not.
- **`RefError::Format` is a new variant** of a public enum: every exhaustive `match` on `RefError` must name it **(check at code)**; a `match` that sends unknown variants to a retry would retry a tag failure for ever (the fetcher's does not, §1.7).

## 8. Questions: decided

The lead's answers (2026-12-17), after the review's vet (issue comment 7806343587 on #337). Each question as it was put, then the decision. Q17 alone stays open, and it is the lead's, not coding's.

1. **The expectation's type**: `EngineConfig.encryption: Encryption { Plain, Sealed(Arc<LineageKey>) }`, `Plain` by default (fails closed on any sealed object), carried by `tuning()`. **Decided: the default**, with B2's agreement check (§1.7).
2. **The two new edges** `skynbd-engine → skyzfs-crypt` and `skynbd-refs → skyzfs-crypt`, direct, recorded in each `Cargo.toml` and in the M4 notes as the same exception as #330's Q1 (§3). **Decided: the default**, direct and recorded.
3. **One expectation per `ObjectRefStore` instance** (`ObjectRefStore::sealed(store, key)`), not one per volume. **Decided: the default**, per instance, with B2's agreement check (§1.7).
4. **`RefError::Format(FormatError)`** for every refusal of the refs object's bytes, plain or sealed, `Backend` left to the store. **Decided: the default** (item 1 of #318's closing ruling rests on it, §6).
5. **What M4.5e gives `refs.mark`**: `ObjectRefStore::version()` (`seq` and the body's digest); the guard hook in the write loop is M4.5f's, built with its rules. **Decided: the default.**
6. **Plain opens read each base's superblock** (one GET per base), so that a plain clone over an encrypted base is refused rather than read as ciphertext. **Decided: no, sealed configs only.** A sealed open reads and verifies each base's `sb/0`; a plain open reads none, as today. Plain volumes trust the bucket (threat model, the note's B1), so the GET per base and the new failure (a base with no `sb/0`) buy plain nothing, and `lazy_open.rs`, `open_walk.rs` and SkyNBD's open cost are unchanged. §1.2, E-T8, §5.1's note on the existing tests and §7 follow it.
7. **The free functions take the expectation as a parameter** (`fsck`, `fsck_with`, `commit_extents`, `sweep_volume`, `fsck_exact`), not sealed twins beside them. **Decided: the default**, a parameter.
8. **Emaps on an encrypted engine**: never read whatever `use_emap` says, `write_emap` refused, none at `snapshot_create`, `fsck`'s check skipped. **Decided: the default.**
9. **SkyNBD-only paths on an encrypted engine**: `Engine::gc` and prepared sessions refused; `snapshot_alias` and `rpo_advance` seal their manifests; `volume_size` stays plain. **Decided: agreed**; `Engine::gc` is refused on an encrypted engine (the old `gc` would delete every sealed SSNP).
10. **`IfNoneMatch` on segments of encrypted volumes only**; plain segments keep `put`, so a plain volume's requests do not change. **Decided: the default**, encrypted only.
11. **`create_reserved`** reads `sb/0` and requires the bytes it is given, byte for byte; the engine never PUTs `sb/0` of an encrypted volume. **Decided: the default.**
12. **A retried clone** takes a clone superblock there that verifies under the key for the clone's id with this clone's size, format and shard size, whatever its slots and generation. **Decided: the default.**
13. **`rebuild_refs` and `recover_head` with no `sb/0`**: refused, since plain cannot be told from encrypted. **Decided: the default**, refused.
14. **The crypto bytes counted in the meter** through a function the engine supplies (by kind and stored length, with F), the status key in M4.5f. **Decided: the default.**
15. **Plants as `cfg(test)` thread-locals** with the new tests as unit tests under `src/tests/`, current-thread runtime. **Decided: the default.**
16. **The rigs' path pin** (§4): `test_rig_paths.py` over the publish, node B, agent, restore and cache rigs, the narrow rigs listed as such; the publish, node B and agent lists fixed in the same step; who builds e0. **Decided: e0 stays with the coding session, which has built it (#338)**; the testing session's reviewer judges the paths. Per the review of #338, e0 classifies every workflow whose `pull_request.paths` names `bins/` or `crates/` (§4).
17. **The note's fixes**: status version 32, not 31 (§7, item 6); the old `Engine::gc` and prepared sessions among the refusals, and the four SSNP writers among the sealed writers (items 2 and 3). **Open, the lead's**: the lead makes these fixes in its own docs pull request, vetted as a note change is (CLAUDE.md). Nothing for coding.
