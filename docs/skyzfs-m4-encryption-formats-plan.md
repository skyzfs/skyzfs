# M4.5d The encryption's formats: plan

Plan only, for the review's vet before any code. Step M4.5d of `docs/skyzfs-m4-encryption-design.md` ("the note" below), §10: SSUP v3, SREF v2 with `seq`, SSNP v2, SCLN v2 and `SZMN` v1 on the normative encodings of the note's §3.2; old readers refuse; flags refused; `make_passphrase_slot` refuses an empty passphrase. Written 2026-12-17 against `main` at 7841f683, the note as #328 has it (d4ab102e), and `crates/skyzfs-crypt` as #326 has it (read at 4a78d370, its merge of `main`). Line numbers in `crates/skynbd-*`, `crates/skyzfs-upload` and `bins/` are at 7841f683; in `crates/skyzfs-crypt`, at 4a78d370. A byte the note leaves open and this plan fixes is marked **(proposal)**; an assumption to confirm before the first commit, **(check at code)**. Estimate: **M** (the note's size), about 2,100 lines in 4 steps of 2 commits each, most of them tests.

**What M4.5d is not.** No engine, refs store, daemon or tool calls any of it: `EngineConfig` with a key, the open order, sealing in `ObjectRefStore`, the segment frames at the PUT sites and the refusals of emaps, CAS, `rebuild_refs` and `recover_head` are M4.5e; `remote` v2, `sb.copy`, `refs.mark`, the passphrase sources, the KDF lock and the `key` commands are M4.5f. So **no build that contains M4.5d alone writes or reads any of the five new objects outside its tests**; what M4.5d changes in a running build is that every codec refuses a flag bit (§2.3) and that a plain decoder names an encrypted object as such (§2.1). Segments have no format of their own (the note's §7: SSUP v3's suite and F say their layout); their frames are M4.5c's and their use M4.5e's.

## 1. The formats, byte by byte

### 1.1 What every one of them shares

**The frame** is today's (`crates/skynbd-format/src/lib.rs:45` to `:51`; the version and flags written little-endian at `:48` and `:49`): `magic (4 ASCII) ‖ version (u16 little-endian) ‖ flags (u16 little-endian)`, `FRAME_LEN` = 8 (`lib.rs:15`). It stays little-endian, since every existing object has it so. Every field after the frame that this plan lays out by hand is **big-endian (proposal)**, as §3.2's encodings are, so that the bytes of a lineage id, a key id, F and a slot's m, t and p in an object are the same bytes the derivations and associated data take.

**Flags** are 0 in every object any build writes (`frame(.., 0, ..)` at `lib.rs:88` and `:490` are the only writers in `skynbd-format`). From M4.5d every decoder refuses a nonzero flags field, plain kinds included (§2.3).

**A sealed small object** (SREF v2, SSNP v2, SCLN v2, `SZMN` v1), of plaintext P:

| Offset | Bytes | Field | Who authenticates it |
|---|---|---|---|
| 0 | 4 | magic | in the associated data (the frame header), and checked by the parse |
| 4 | 2 | version, u16 LE | likewise |
| 6 | 2 | flags, u16 LE, must be 0 | likewise; refused by the parse before any crypto |
| 8 | 32 | salt, fresh from the OS at every seal (`object.rs:85` to `:96`) | in the object key's HKDF `info` |
| 40 | \|P\| | AES-256-GCM ciphertext of P | the tag |
| 40 + \|P\| | 16 | GCM tag | — |

Stored length \|P\| + 56 (`FRAME_LEN` + `OBJECT_OVERHEAD`, `object.rs:23`). The object key is HKDF-SHA256(IKM = VK, salt = lineage id, `info` = `"skyzfs/obj/v1"` (13) ‖ kind (1) ‖ volume id (16) ‖ key id (u32 BE) ‖ salt (32)), 66 bytes of `info`; the nonce is twelve zero bytes; the associated data is **the object's own first 8 bytes as stored** ‖ kind ‖ volume id ‖ key id, 29 bytes. That is exactly `LineageKey::seal_object` / `open_object` (`object.rs:85`, `:131`) with `header` = bytes 0 to 8; the format adds the parse around it and nothing to the crypto.

- **Kind**: refs 1, SkyNBD manifest 2, ZFS manifest 3, clone base 4 (`ObjectKind::number`, `object.rs:42`).
- **Volume id**: the one the **reader derived itself**, never a field of the object (§3.2): the volume under whose prefix `skynbd/v1/<vol>/` the reader asked for the key. For the clone base it is the clone's own volume (the `base` object lives at the clone's prefix, `skynbd-engine/src/keys.rs:35`).
- **Key id**: the reader's `LineageKey::key_id()`, from the superblock it verified; the object carries none, and no second key id is tried (N8).
- **P** must be consumed exactly: the body is decoded with `postcard::take_from_bytes` and a remainder is refused (`FormatError::Trailing`) **(proposal)**. Today's `postcard::from_bytes` (`lib.rs:93`) ignores trailing bytes; that is left as it is for plain kinds (Q5).

**Order of a sealed open** (proposal, pinned by tests F-T3 to F-T5): length < 8 → `Truncated`; magic → `BadMagic`; version → `PlainWhereSealed` below the sealed version, `UnsupportedVersion` above it; flags ≠ 0 → `Flags`; then `open_object` (any failure, fewer than 48 bytes after the frame included, is `Crypt(Auth(Object))`); then the body's decode (`Body`, `Trailing`); then the body's own checks (`Mismatch`, `Field`).

### 1.2 SSUP v3, the encrypted superblock (`sb/0`)

The note's §7 allows the body to stay postcard (§3.2, last paragraph). **This plan proposes a fixed layout instead (Q2)**: every SSUP v3 is exactly **1131 bytes**, so step 3's "lengths exact" is one comparison; an empty position has canonical bytes, so a slot change that re-encodes every position from its decoded slots still leaves the other seven byte for byte as they were (K1); and an independent implementation writes the KAT with `struct.pack` and no varint codec.

| Offset | Bytes | Field | Encoding | Notes |
|---|---|---|---|---|
| 0 | 4 | magic | `SSUP` | parse |
| 4 | 2 | version | 3, u16 LE (`03 00`) | parse: exactly 3 |
| 6 | 2 | flags | 0 | parse |
| 8 | 16 | `vol_id` | ULID, 16 bytes BE | after the MAC: must equal the reader's own id, else `Mismatch` |
| 24 | 8 | `size` | u64 BE | v2's fields, `lib.rs:274` |
| 32 | 2 | `format_major` | u16 BE | written 1, as today (`skynbd-engine/src/lib.rs:640`) |
| 34 | 8 | `created_at_ms` | u64 BE | |
| 42 | 8 | `shard_bytes` | u64 BE | |
| 50 | 1 | suite | u8, {1} | `KeyHeader::bounded` (`slots.rs:394`) |
| 51 | 4 | F | u32 BE, {65536} | likewise |
| 55 | 16 | lineage id | 16 bytes | the HKDF salt of every key; node A compares it with `remote` |
| 71 | 4 | key id | u32 BE, 1 in v1 | |
| 75 | 16 | KCV | 16 bytes | checked against VK after the unwrap (`verify_mac_kcv` in `slots.rs`) |
| 91 | 8 | generation | u64 BE, ≥ 1 | parse refuses 0 (`Field`) |
| 99 + 125·k | 125 | position k, k = 0 to 7 | below | |
| 1099 | 32 | MAC | HMAC-SHA256 over bytes [0, 1099) | key HKDF(VK, lineage, `"skyzfs/sb/v1"` ‖ **reader's** volume id ‖ key id), `keys.rs:229` |

A **position** (125 bytes, offsets relative to its start):

| Offset | Bytes | Field | Empty position |
|---|---|---|---|
| 0 | 1 | kind: 0 empty, 1 passphrase | 0 |
| 1 | 4 | Argon2id m, KiB, u32 BE | 0 |
| 5 | 4 | t, u32 BE | 0 |
| 9 | 4 | p, u32 BE | 0 |
| 13 | 32 | the slot's KDF salt | 0 |
| 45 | 32 | the check (the KDF's last 32 bytes) | 0 |
| 77 | 48 | VK wrapped: 32 of ciphertext and the 16-byte tag | 0 |

Bytes 1 to 13 of a position are `SlotParams::be()` (`slots.rs:94`), the same twelve bytes the wrap's associated data takes after the position and kind (`"skyzfs/slot/v1"` ‖ lineage ‖ position ‖ kind ‖ m t p ‖ key id, 48 bytes, `slot_aad`, `slots.rs:240`). The position number is the slot's offset and is written nowhere: a slot copied to another position fails its wrap (the crate's `a_slot_is_an_independent_implementations`, `tests/kat.rs:200`).

**Who authenticates what.** The MAC covers every byte before it, the frame's flags included; its key binds VK, the lineage id read from offset 55 (as the HKDF salt: a changed lineage id changes the key), the key id and **the volume id the reader derived** (§3.2). Nothing is sealed: the superblock must be readable before any key exists (§2's last table). Before the MAC the parse acts on no field but to refuse it (§5, step 3): magic, version, flags, length, each kind byte in {0, 1}, each empty position all zeros, generation ≥ 1; then `skyzfs_crypt::unlock` (`slots.rs:448`) bounds suite, F, "at least one slot" and every slot's parameters before any KDF, and returns `DoesNotOpen` for all of it.

**What today's reader does** with an SSUP v3: `Superblock::decode` (`lib.rs:294`) calls `unframe(.., 2)`, which refuses version 3 with `UnsupportedVersion { got: 3, supported: 2 }` (`lib.rs:71` to `:76`) before it reads a byte of the body. Every engine open reads `sb/0` first (`Engine::open`, `open_ref`, `open_at_commit`, `lib.rs:916`, `:966`, `:1016`), and so does every `skyzfsd` path that reads one (`upload.rs:391`, `:567`, `:648`; `clone.rs:351`, `:482`, `:790`). It fails closed.

### 1.3 SREF v2, the sealed refs object (`refs`)

Frame `53 52 45 46 02 00 00 00` ‖ sealed envelope (§1.1), kind 1, volume = the volume of `skynbd/v1/<vol>/refs` (`object_store.rs:37`).

P = postcard of `RefsObjectV2 { refs, pins, meta, owner, seq: u64 }`, the four fields of v1 (`lib.rs:377` to `:386`) in their order and then `seq`. Since postcard encodes a struct as its fields one after another, **P = postcard(the v1 `RefsObject`) ‖ varint(`seq`)**: a v1 body decoder would read the first four fields and stop, which is why the parse's version check, not the body, tells v1 from v2.

**`seq` (proposal, Q7).** The first SREF v2 a volume has (create's, a clone's own first) holds `seq` = 1; every later write of the object, by any writer (node A's commits and renewals, a reader's pin, release and renewal, GC design §5), writes the version it read with `seq` + 1; a write never sets `seq` otherwise. `open` refuses `seq` = 0 (`Field`); `next_seq` refuses to pass `u64::MAX` (`Field`), which no volume reaches. M4.5d defines the field and the two refusals; raising it at each write is `ObjectRefStore`'s, in M4.5e (`object_store.rs:81`). `seq` is postcard-encoded inside the body, so its length varies (1 to 10 bytes); those bytes are body bytes and are not part of the meter's 48 crypto bytes per sealed object (salt, tag), which the note's §6 counts.

**Hidden** by the seal: every ref name (snapshot names), pin holder, meta row (the snapshot rows `skyzfs/snap/<t>` with their manifests' lengths and hashes, the cut row, pin rows) and the lease's holder, epoch and expiry. **Visible**: the object's size, its listing time and how often it changes (§2, last table).

**What today's reader does**: `RefsObject::decode` (`lib.rs:388`, `VERSION` 1) refuses version 2 with `UnsupportedVersion { got: 2, supported: 1 }`; `ObjectRefStore`'s `VolumeState::decode` turns it into `RefError::Backend` (`object_store.rs:66`), printed "backend error: unsupported version 2 (max supported 1)", and through the engine "refs: backend error: …" (`skynbd-engine/src/lib.rs:78`). Every refs read and every transaction fails: no lease, no pin, no head.

### 1.4 SSNP v2, the sealed SkyNBD manifest (`snap/<SnapId>`)

Frame `SSNP 02 00 00 00` ‖ sealed envelope, kind 2, volume = the volume of the prefix. P = postcard(`SnapshotManifest`) exactly as v1's body (`lib.rs:330` to `:341`): `snap_id`, `vol_id`, `ref_name`, `commit`, `parent_snap`, `kind`, `created_at_ms`.

**After the open (proposal, Q6)**: the body's `snap_id` must be the `SnapId` of the key the reader asked for, and its `vol_id` the reader's own volume id; either differing is `Mismatch`. The associated data does not name the snapshot (§3.2 is normative and names kind, volume and key id only), so without this check one sealed manifest of a volume could be put at another snapshot's key of the same volume and name its commit. The body's ids are compared, never used to derive.

**Who writes and reads it.** Written by `Engine::snapshot_create` (`lib.rs:1163`, reached from `skyzfs-nodeb put`) and by the uploader's publish (`skyzfs-upload/src/remote.rs:542` to `:558`), sealed from M4.5e. Read by `rebuild_refs` (`maintenance.rs:399`, refused on an encrypted volume by B4) and by `Engine::gc`'s `if let Ok(m)` (`lib.rs:1469`, which M4.4b removes): on an encrypted volume no SkyZFS path reads it, and B4's "a commit accepted by a hash read from a sealed SSNP manifest" is what a reader that does read it gets.

**What today's reader does**: `UnsupportedVersion { got: 2, supported: 1 }`; the two readers above **skip** an undecodable manifest silently (`let Ok(m) = .. else { continue }`, `maintenance.rs:399`; `if let Ok(m)`, `lib.rs:1469`). Neither can reach an encrypted volume's manifests in a build from before M4.5e except `rebuild_refs` (§3.3).

### 1.5 SCLN v2, the sealed clone base (`base`)

Frame `SCLN 02 00 00 00` ‖ sealed envelope, kind 4, volume = **the clone's own** volume id (the prefix `base` is under), so a base cannot be moved between clones of one lineage (§2's table). P = postcard(`CloneBase`) as v1 (`lib.rs:356` to `:360`): `base_vol`, `base_commit`, `created_at_ms`.

**After the open (proposal, Q6)**: `base_vol` equal to the clone's own id is `Mismatch` (a clone of itself; today `load_base_chain` catches it as a cycle, `lib.rs:506`, and this makes it a format refusal as well). `base_vol` is authenticated and is the next namespace of the chain; its superblock is verified with VK by M4.5e (§4.3).

**What today's reader does**: `UnsupportedVersion { got: 2, supported: 1 }` from `load_base_chain` (`lib.rs:505`, every engine open of a clone), `clone_volume_new` (`lib.rs:834`), the sweep (`sweep.rs:704`), `skyzfsd clone` (`clone.rs:501`, `:808`) and `delete --clone` (`clone/delete.rs:556`): all fail closed.

### 1.6 `SZMN` v1, the sealed ZFS manifest (`skyzfs/manifest/<SnapId>`)

A new magic, `magic::ZFS_MANIFEST = *b"SZMN"` in `skynbd-format`'s table (`lib.rs:18`). Frame `SZMN 01 00 00 00` ‖ sealed envelope, kind 3, volume = the volume of the prefix (`manifest_key`, `skyzfs-upload/src/publish.rs:206`). **P is the manifest's bytes as the agent gave them** (`Request::manifest`, `publish.rs:228`), with no postcard and no length prefix: the envelope's length gives it.

**Against the snapshot's row.** `open` takes the row's `manifest_len` and `manifest_hash` (`SnapRow`, `publish.rs:375` and `:377`, from the sealed refs object): stored length ≠ `manifest_len` + 56 is `Length` **before** any decryption (this bounds the allocation by the row, which is authenticated, and `MANIFEST_MAX` = 1 MiB bounds the row, `skyzfs-control/src/lib.rs:303`); then the open; then BLAKE3 of P ≠ `manifest_hash` is `Mismatch`. The row's length and hash stay those of the **plaintext** manifest, as the publish computes them today (`publish.rs:990`, `:991`), so the row's format does not change and a swap of two sealed manifests of one volume fails the hash, as the note's §2 says.

**What today's reader does**: `checked_manifest` (`bins/skyzfsd/src/clone.rs:595` to `:620`) compares the object's length with the row's and refuses ("holds N + 56 bytes, and its row says N"). It never gets there: it reads the row from the refs object, which it refuses first (§1.3). Plain volumes keep the raw object (the note's §7).

## 2. Refusals: an old reader and a new object, a new reader and an old object

### 2.1 The rule

**The expectation picks the decoder; no function decodes "either".** `skynbd-format` has, per kind, a plain decoder (today's `Codec::decode`) and a sealed one (§5); none looks at the version to choose between plain and encrypted, and the version is read only to refuse. That is B1 at the format's level: the bucket never tells a reader whether to expect encryption. The caller holds the expectation (node A's `remote`, node B's command line) and calls one or the other (M4.5e, M4.5f).

**New errors** (`FormatError`, `lib.rs:31`; proposal for the words):

| Variant | Display |
|---|---|
| `Flags { magic, flags }` | `unknown flags 0x0004 in an SSUP object` |
| `SealedWherePlain { magic, version }` | `an encrypted SSUP v3 object where a plain volume's is expected` |
| `PlainWhereSealed { magic, version }` | `a plain SREF v1 object where an encrypted volume's is expected` |
| `Length { magic, got, want }` | `an SSUP v3 object of 1130 bytes; it is 1131` |
| `Trailing { magic, extra }` | `3 bytes after an SREF object's body` |
| `Field { magic, what }` | `an SSUP object's empty slot position holds bytes` |
| `Mismatch { magic, what }` | `an SSNP object's snapshot id is not the one asked` |
| `Crypt(skyzfs_crypt::CryptError)` | the crate's words (`error.rs:31` to `:74`), e.g. `a sealed object failed its authentication` |

`UnsupportedVersion { got, supported }` stays, with `supported` the highest version this build knows for the magic (3 for `SSUP`, 2 for `SREF`, `SSNP`, `SCLN`, 1 for `SZMN`). `FormatError` keeps `Clone, PartialEq, Eq` (`CryptError` has them, `error.rs:30`).

### 2.2 The matrix

R0 is a build from before M4.5d (today's `main`); R1 is a build with M4.5d calling a **plain** decoder; R2 the same build calling the **sealed** one. "read" means as today.

| Object found | R0 | R1 (plain decoder) | R2 (sealed decoder) |
|---|---|---|---|
| SSUP v1, v2 | read | read | `PlainWhereSealed` |
| SSUP v3 | `UnsupportedVersion {3, 2}` | `SealedWherePlain` | parse, then `unlock` or `verify` |
| SSUP v4 | `UnsupportedVersion {4, 2}` | `UnsupportedVersion {4, 3}` | `UnsupportedVersion {4, 3}` |
| SREF v1 | read | read | `PlainWhereSealed` |
| SREF v2 | `UnsupportedVersion {2, 1}` | `SealedWherePlain` | open |
| SREF v3 | `UnsupportedVersion {3, 1}` | `UnsupportedVersion {3, 2}` | `UnsupportedVersion {3, 2}` |
| SSNP v1 / SCLN v1 | read | read | `PlainWhereSealed` |
| SSNP v2 / SCLN v2 | `UnsupportedVersion {2, 1}` (skipped by `rebuild_refs` and `gc`, §1.4) | `SealedWherePlain` (likewise skipped until M4.5e/M4.4b) | open |
| raw ZFS manifest | read, row's length and hash | read (unchanged) | `BadMagic` or `Truncated`; one whose first 8 bytes happen to be `SZMN 01 00 00 00` fails its tag |
| `SZMN` v1 | the row's length differs (never reached: SREF v2 first) | the same | open |
| any kind, a flag bit set | read, flag ignored | `Flags` | `Flags` |

**Which tool prints what**, until M4.5f puts its own words on them:

- **R0, any engine open** (`skyzfs-nodeb` `get`, `map`, `pin`, `log`; `skynbdctl`; `skynbd-api`): `format: unsupported version 3 (max supported 2)` (`EngineError::Format`, `lib.rs:80`). **R0 `skyzfsd`** never reaches the bucket on an encrypted volume's directory: its `remote` is version 2 (M4.5f) and is refused first, "a version this daemon does not know (\"skyzfs-remote 2\")" (`remote.rs:163` to `:166`); pointed at one by hand it prints "reading the superblock of NAME: unsupported version 3 (max supported 2)" (`clone.rs:346`, `upload.rs:379`). **R0 `skyzfs-agent restore`** runs its build's `skyzfsd clone`: the same.
- **R1** (M4.5d, before M4.5f): the same sites print the new words, e.g. `format: an encrypted SSUP v3 object where a plain volume's is expected`.
- **From M4.5f**: under an encrypted expectation, any refusal of the superblock in steps 3 to 5 (a v2 found included, since "version 3" is a step-3 bound) prints the note's one sentence, "the passphrase does not open this volume, or its header is damaged" (§5, step 6; the crate's `DoesNotOpen`, `error.rs:37`), and the status counts it under `auth_failures` superblock; the `FormatError` stays distinct inside, for tests and the log at debug (Q3). Under a plain expectation an SSUP v3 needs no such care (no passphrase is involved): M4.5f says "the volume is encrypted: give a passphrase source" on node B and "`remote` says plain and the superblock is encrypted" on node A. Every other kind's refusal under either expectation is printed with its `FormatError` words.

### 2.3 Flags: the fix

`Codec::decode` reads the flags and drops them (`let (_flags, body)`, `lib.rs:92`); so do `Commit::decode` (`lib.rs:154`), `Superblock::decode` (`:295`) and `emap_header_end` (`:501`). The note cites `:92` only. **Fix**: a new `unframe_strict(bytes, magic, max) -> Result<(u16 version, &[u8] body), FormatError>` that refuses flags ≠ 0 after the magic and the version, used by those four and by every new decoder. `unframe` itself keeps returning the flags (its property test passes arbitrary flags, `lib.rs:766` to `:771`, and `skynbd-stream` reads its own frame with it, `skynbd-stream/src/lib.rs:300`, out of scope). Every object any build writes has flags 0 (§1.1), so no object in any bucket changes meaning; one with a bit set, which only a bucket writer or damage makes, is refused instead of read (Q4).

## 3. Upgrade, downgrade, mixed buckets

### 3.1 Upgrade

- **Plain volumes stay plain, and their bytes do not change.** `Superblock` keeps `VERSION` 2 and `RefsObject`, `SnapshotManifest` and `CloneBase` keep 1: a plain `encode` never writes a sealed version, and a test pins today's bytes of each plain kind (F-T16). An SSUP v1 (`V1_SHARD_BYTES`, `lib.rs:286`) stays readable by the plain decoder.
- **"By default" is `create`'s, in M4.5f** (the note's §7): `create --endpoint` with a passphrase source makes an encrypted volume, `--no-encryption` a plain one, neither is refused. M4.5d gives `create` the bytes and nothing else.
- **No in-place conversion.** Nothing turns a v2 superblock into a v3 or a v1 object into a sealed one; converting a plain volume is a new volume (a whole cut), not in v1.

### 3.2 Downgrade to a build from before M4.5d, on an encrypted volume

It **refuses and never reads ciphertext as plaintext**. A segment is reached only through a tree reached from a commit, a commit only from the refs object, a manifest, a clone base or the operator's command line; and every engine open reads `sb/0` before any of them (§1.2), where R0 refuses SSUP v3. So R0 never GETs a segment of an encrypted volume. What R0 **can** still do there needs no key and reads nothing sealed: read commits and nodes (plaintext by design, §2 of the note), list and delete objects (availability is not promised), and one write, below.

### 3.3 Mixed buckets, and the one stray writer

- **Within an encrypted volume** every small object is sealed and its superblock is v3; a plain one found (SREF v1, SSNP v1, SCLN v1, a raw ZFS manifest, SSUP v1 or v2) is refused by R2 as `PlainWhereSealed` or `BadMagic`. That is the downgrade attack of B1 seen from the format, and its test is F-T5 (the note's test 10 is the engine's half, M4.5e).
- **Within a plain volume** nothing changes: v1 small objects and a v1 or v2 superblock, read by the plain decoders.
- **Within a lineage** a base chain is all plain or all encrypted (§4.3): the engine's check in M4.5e, using M4.5d's two decoders.
- **The stray writer: `rebuild_refs` of R0 or R1.** It reads no superblock (`maintenance.rs:356` to `:390`; B4's refusal, which makes it read `sb/0` first, is M4.5e), lists commits, which are plaintext, and CASes `head` into the refs store. Where the encrypted volume's `refs` exists, it is SREF v2 and `refs.list` fails (§1.3): refused. Where `refs` was **deleted**, it would write a fresh **SREF v1** naming the newest listed commit. That object is then refused by every encrypted reader (`PlainWhereSealed`): a loss of availability that a deleting bucket writer had caused already, never a read of plaintext. Only `skynbdctl` and `skynbd-api`'s provisioner call it (`provision.rs:769`); the operator documentation (M4.5h) says not to run them on an encrypted volume.

### 3.4 The expectation outside the bucket (B1), as far as the formats go

The formats hold nothing that says "expect encryption": the version is read to refuse, the decoder is chosen by the caller (§2.1). The pins the expectation needs are SSUP v3's lineage id, key id and KCV at fixed offsets (55, 71, 75), compared with `skyzfs_crypt::Expectation` (`slots.rs:431`) inside `unlock` and `verify` **after** the MAC; `remote` v2's `encryption 1 64k LINEAGE KEYID KCV` line (M4.5f) writes the same values in hex. Node B passes no expectation (`None`) and relies on the MAC under its own volume id.

## 4. Tests and plants

### 4.1 Tests (red before their code, §6)

Each new test is named here; F-T numbers are this plan's, mapped to the note's §9.1 (tests 5, 6 and 10 have a format half, which is this step's). Vectors use the crate's constants (VK = 00..1f, lineage 40..4f, volume 60..6f, other volume 70..7f, `tests/mod.rs`) so that one Python generator serves both crates.

| Test | What it pins | Note |
|---|---|---|
| **F-T1** `kat_*` (one per format) | **Known answers** from an independent implementation (§6, the generator): for SREF v2, SSNP v2, SCLN v2 and `SZMN` v1, a stored byte string with a fixed salt that opens to a given body (the open direction needs no fixed salt in the Rust code: `seal_object_with_salt` stays crate-private, `object.rs:102`); for SSUP v3, the exact 1131 bytes `encode` writes from given fields and given slots (made by the generator under a stand-in KDF, SHA-512 of the passphrase, the salt and m, t, p big-endian, which is the crate's test `Kdf` `Counting`, `tests/mod.rs:140`, and which `skynbd-format`'s tests copy), its MAC, and that `unlock` with the stand-in KDF opens it. The real frame headers are used (`53 52 45 46 02 00 00 00` for SREF v2) | 5, 6 |
| **F-T2** `prop_round_trip_*` | Property: random bodies (rows with random strings and bytes, 0 to 300 rows; `seq` 1 to `u64::MAX`−1; manifests of 0 to 1 MiB; SSUP v3 with each subset of positions filled, non-empty) seal or encode, then open or parse and verify, to equal values; stored length is \|P\| + 56, SSUP v3 is 1131 | 5, 6 |
| **F-T3** `each_flag_bit_is_refused_by_every_decoder` | Each of the 16 flag bits, on an encoded object of every kind (Commit, Node, Superblock v1 and v2, SnapshotManifest, CloneBase, RefsObject, the emap header, and the five new ones): `Flags`; for a sealed kind, before any crypto (a flag bit on an object whose tag is also wrong gives `Flags`, not `Crypt`) | 5, 6 ("a flipped flag bit") |
| **F-T4** `prop_truncated_and_garbage_never_open` | Every prefix of every new object (0 to its length − 1) is refused, never `Ok`; random bytes of 0 to 2 KiB, and random bytes after a valid frame header, never open or parse-and-verify; one byte appended to an SSUP v3 is `Length` | 5, 6 |
| **F-T5** `version_matrix` | §2.2's table, cell by cell, with the exact variant; R0's column is pinned by calling `unframe(bytes, magic, old_max)` as R0's decoders do, as `v2_superblock_is_refused_by_a_v1_reader` does today (`lib.rs:687`) | 10 (format half) |
| **F-T6** `ssup3_parse_bounds_run_no_kdf` | Through `UnverifiedSuperblock::parse` and `unlock` with a counting KDF: length 1130 and 1132, a kind byte of 2, an empty position with one nonzero byte (re-MACed by the test, which holds VK), generation 0, no slot at all, suite 2, F = 128 KiB, m or t or p one below the floor and one above the ceiling at one position: each refused, **0 KDF runs**; the refusals of `unlock` all `DoesNotOpen` | 6 |
| **F-T7** `ssup3_every_bit_is_under_the_mac` | Exhaustive: each of the 8,728 bits of bytes [8, 1099) and the 256 bits of the MAC flipped in turn: `verify` (no KDF) refuses each. Plus the note's named cases: a changed size, a removed slot (its position zeroed, canonical), a lowered generation | 6 |
| **F-T8** `the_volume_is_the_readers` | An SSUP v3 of volume X (made with VK) read as Y: MAC refused. Each sealed kind sealed for X opened as Y: `Crypt(Auth(Object))`, whatever the body's `vol_id` says. An SSUP v3 whose body `vol_id` is X but MACed for Y by the VK holder: `Mismatch` after the MAC | 5, 6 |
| **F-T9** `a_sealed_body_with_bytes_after_it_is_refused` | A body sealed with one extra byte after its postcard: `Trailing` | 5 |
| **F-T10** `ssnp2_names_its_snapshot_and_volume` | A sealed manifest of snapshot A at B's key: `Mismatch`; a body whose `vol_id` differs (sealed by the VK holder for this volume): `Mismatch` | B4 |
| **F-T11** `szmn_is_held_to_its_row` | A manifest of length L against a row of L + 1: `Length`, before any decryption; against a row with another hash: `Mismatch`; two sealed manifests of one volume swapped: `Mismatch`; a 1 MiB manifest round-trips at 1 MiB + 56 bytes | §2 of the note |
| **F-T12** `a_lineages_clones_do_not_share_objects` | Clones C1 and C2 of one lineage (one VK): C1's refs, base, SkyNBD manifest and ZFS manifest put at C2's keys are each refused; SCLN v2 whose `base_vol` is its own volume: `Mismatch` | 12 (format half) |
| **F-T13** `sref2_seq_rules` | `seq` 0 refused at open; `next_seq` at `u64::MAX` refused; two seals of one body differ in bytes 8 to 40 and after (the crate's test 5 at the format, under the real header) | 5, Q7 |
| **F-T14** `slot_changes_touch_one_position` | `change_slot` at k (add, replace, remove): the other seven positions' 875 bytes identical to before, generation + 1, the MAC valid under the same volume id; removing the last slot refused; after removing position 0 and adding at the lowest empty position, the slot at 1 still opens (stand-in KDF). `for_clone`: the eight positions, lineage, key id, KCV and generation copied byte for byte, the plain fields the clone's, the MAC valid under the clone's id and not under the source's. `with_generation`: refused at or below the current generation | 9 (format half), §4.3 |
| **F-T15** doc-tests `compile_fail` | An `UnverifiedSuperblock`'s size, shard size, generation and slots are not reachable before `unlock` or `verify`; there is no function from bytes to "plain or encrypted" | B1, P5 |
| **F-T16** `plain_bytes_do_not_change` | Golden bytes, from a build of 7841f683, of a v2 Superblock, a RefsObject, a SnapshotManifest, a CloneBase, a v2 Commit and a Node: the same bytes encoded after M4.5d, and decoded to the same values | §3.1 |
| crate: `an_empty_passphrase_makes_no_slot` | `make_passphrase_slot` with an empty `Passphrase` is `CryptError::EmptyPassphrase`, with **0 KDF runs** (the crate's `Counting` stub, `tests/mod.rs`), for every position and for `SlotParams::DEFAULT` and `GENERATED` | 6 (carried in) |

The fuzz-style properties are F-T2 and F-T4 (proptest, as the crate's `garbage_objects_never_open`, `tests/objects.rs:157`); with F-T7's exhaustive flips, every byte of every new format is covered by a refusal test.

### 4.2 Plants

This plan's plants are **P-F1 to P-F14**, in addition to the note's forty (P1 to P40), which keep their numbers and their steps: none of the forty is M4.5d's to build (P1 to P4, P6, P7, P20 and P22 are in `skyzfs-crypt` since M4.5c, `plant.rs`; the rest are M4.5e to M4.5g's). M4.5d's tests are the format half that P5 (`act-before-mac`, test 7), P8 (`trust-bucket-scheme`, test 10) and P23 (`slot-renumber`, test 9) lean on later; F-T15 makes P5's format half a compile error rather than a plant. Each P-F plant mutates one thing, behind the same test-only switch as the crate's (`plant.rs`: a thread-local set by the test, compiled out of any other build), in a new `crates/skynbd-format/src/plant.rs`; P-F10 is in the crate's own `plant.rs`. The note's count stays forty; the M4 notes record the P-F plants under M4.5d.

| Plant | What it breaks | Caught by |
|---|---|---|
| P-F1 `flags-ignored` | the plain decoders ignore the flags again (`lib.rs:92`) | F-T3 |
| P-F2 `version-at-most` | a sealed decoder takes any version up to its own (`unframe`'s rule, `lib.rs:71`) | F-T5 (an SREF v1 under the sealed decoder: `Crypt`, not `PlainWhereSealed`) |
| P-F3 `sb-mac-short` | the MAC over bytes [0, 99), not the positions | F-T7 |
| P-F4 `sb-mac-body-volume` | the MAC key's volume id read from offset 8 | F-T8 |
| P-F5 `sb-empty-position-loose` | an empty position's 124 bytes not checked | F-T6 |
| P-F6 `sb-length-loose` | the parse takes the fixed fields and the last 32 bytes as the MAC, whatever the length | F-T6 (1132 bytes, MACed over its first 1100 by the test, is accepted) |
| P-F7 `sealed-trailing-ok` | the body decoded with `postcard::from_bytes` | F-T9 |
| P-F8 `manifest-snap-unchecked` | SSNP v2's `snap_id` not compared | F-T10 |
| P-F9 `zfs-manifest-row-unchecked` | `SZMN`'s hash not compared with the row | F-T11 |
| P-F10 `empty-passphrase-slot` | `make_passphrase_slot` without its empty check (crate) | `an_empty_passphrase_makes_no_slot` |
| P-F11 `sealed-under-lineage` | sealed objects keyed and bound to the lineage id in place of the reader's volume id | F-T12 |
| P-F12 `slot-change-compacts` | `change_slot` removing k moves the later positions down (P23 at the format) | F-T14 |
| P-F13 `generation-kept` | `change_slot` keeps the generation | F-T14 |
| P-F14 `seq-wraps` | `next_seq` with `wrapping_add` | F-T13 |

A test file `crates/skynbd-format/src/tests/plants.rs` runs each test's check with its plant set and requires it to fail, as the crate's `tests/plants.rs` does.

## 5. The public API this step adds (types and functions only)

**`skyzfs-crypt`** (`crates/skyzfs-crypt`):

- `CryptError::EmptyPassphrase` ("an empty passphrase makes no slot"), returned by `make_passphrase_slot` (`slots.rs:283`) **first**, before the bounds, the salt and the KDF. Every slot is made through it (create's two, `key add`, `key change`), so it is the one place (the note's §10, carried in). `open_slot` and `unlock` are unchanged: no slot this code makes opens under an empty passphrase, and M4.5f refuses an empty source at its read (§4.1 of the note).
- `Plant::EmptyPassphraseSlot` (P-F10). Nothing else changes in the crate; `tests/kat.rs:179` and `tests/objects.rs:19` keep their stand-in header, with a comment that it is not SREF v2's (§7, item 1).

**`skynbd-format`** (gains a dependency on `skyzfs-crypt`, Q1), modules `sealed` and `superblock3`, re-exported:

```rust
pub mod magic { pub const ZFS_MANIFEST: [u8; 4] = *b"SZMN"; /* and today's */ }
pub enum FormatError { /* today's, and */ Flags { .. }, SealedWherePlain { .. },
    PlainWhereSealed { .. }, Length { .. }, Trailing { .. }, Field { .. }, Mismatch { .. },
    Crypt(skyzfs_crypt::CryptError) }
pub const SEALED_OVERHEAD: usize = 56;          // FRAME_LEN + OBJECT_OVERHEAD
pub const SSUP_V3_LEN: usize = 1131;
pub fn unframe_strict(bytes: &[u8], magic: [u8; 4], max: u16) -> Result<(u16, &[u8]), FormatError>;
pub fn crypt_id(v: VolumeId) -> skyzfs_crypt::VolumeId;   // the ULID's 16 bytes, BE

// sealed: the four small objects
pub struct SealedRefs { pub rows: RefsObject, pub seq: u64 }
impl SealedRefs {
    pub fn seal(&self, key: &LineageKey, vol: VolumeId) -> Result<Vec<u8>, FormatError>;
    pub fn open(bytes: &[u8], key: &LineageKey, vol: VolumeId) -> Result<Self, FormatError>;
    pub fn next_seq(&self) -> Result<u64, FormatError>;
}
impl SnapshotManifest {
    pub fn seal(&self, key: &LineageKey, vol: VolumeId) -> Result<Vec<u8>, FormatError>;
    pub fn open_sealed(bytes: &[u8], key: &LineageKey, vol: VolumeId, snap: SnapId)
        -> Result<Self, FormatError>;
}
impl CloneBase {
    pub fn seal(&self, key: &LineageKey, clone: VolumeId) -> Result<Vec<u8>, FormatError>;
    pub fn open_sealed(bytes: &[u8], key: &LineageKey, clone: VolumeId) -> Result<Self, FormatError>;
}
pub fn seal_zfs_manifest(manifest: &[u8], key: &LineageKey, vol: VolumeId) -> Result<Vec<u8>, FormatError>;
pub fn open_zfs_manifest(bytes: &[u8], key: &LineageKey, vol: VolumeId,
    row_len: u32, row_hash: &[u8; 32]) -> Result<Vec<u8>, FormatError>;

// superblock3: SSUP v3
pub struct NewSuperblock { pub plain: Superblock, pub generation: u64,
    pub slots: [Option<Slot>; SLOT_POSITIONS] }          // suite, F, lineage, key id, KCV from the key
impl NewSuperblock { pub fn encode(&self, key: &LineageKey, vol: VolumeId) -> Result<Vec<u8>, FormatError>; }
pub struct UnverifiedSuperblock { /* private: bytes, KeyHeader, Superblock */ }
impl UnverifiedSuperblock {
    pub fn parse(bytes: &[u8]) -> Result<Self, FormatError>;
    pub fn unlock(self, kdf: &dyn Kdf, pass: &Passphrase, vol: VolumeId, choice: SlotChoice,
        expect: Option<&Expectation>) -> Result<(VerifiedSuperblock, LineageKey), FormatError>;
    pub fn verify(self, key: &LineageKey, vol: VolumeId, expect: Option<&Expectation>)
        -> Result<VerifiedSuperblock, FormatError>;     // step 8: no KDF
}
pub struct VerifiedSuperblock { /* private */ }
impl VerifiedSuperblock {
    pub fn plain(&self) -> &Superblock;  pub fn key_header(&self) -> &KeyHeader;
    pub fn generation(&self) -> u64;     pub fn bytes(&self) -> &[u8];
    pub fn change_slot(&self, key: &LineageKey, vol: VolumeId, at: SlotPosition,
        slot: Option<Slot>) -> Result<Vec<u8>, FormatError>;
    pub fn for_clone(&self, key: &LineageKey, clone: Superblock) -> Result<Vec<u8>, FormatError>;
    pub fn with_generation(&self, key: &LineageKey, vol: VolumeId, generation: u64)
        -> Result<Vec<u8>, FormatError>;
}
```

`NewSuperblock::encode` refuses a key whose suite or F is not in the fixed sets, no slot, a slot out of bounds, generation 0, and `plain.vol_id ≠ vol`. `unlock` is `skyzfs_crypt::unlock` on the parsed header with `HeaderMac { volume: crypt_id(vol), signed: bytes[..1099], mac: bytes[1099..] }`, then the body's `vol_id` check; a KDF that could not run passes through as `Crypt(Kdf(..))` (not a verdict, the crate's `only_kdf`). `verify` is `skyzfs_crypt::verify_header`; the caller compares generations (step 8 requires a higher one). `change_slot` copies the other positions' bytes as they are, raises the generation by one (checked) and re-MACs: the note's §3.5 at the byte level; whether the new slot wraps the same VK is the crate's check inside `make_passphrase_slot` (P10's test 9 is M4.5f's). `with_generation` is `key restore-header` from the recovery file (§8 of the note).

**`skynbd-refs`, `skynbd-engine`: nothing.** Every type they will need is above; their wiring is M4.5e's, and an unused type there would only be read twice. The workspace gains `skyzfs-crypt = { path = "crates/skyzfs-crypt" }` in `[workspace.dependencies]`.

## 6. Build order, sizes, and what the next steps need

Each step is two commits: its tests, red (the new functions present with a body that returns `Err(FormatError::Encode("not built"))`, so the workspace builds and clippy passes), then the code that turns them green.

| Step | Commits | What | Lines | Needs |
|---|---|---|---|---|
| d1 | 2 | `skyzfs-crypt`: `EmptyPassphrase`, its test, P-F10; the stand-in header's comment | ~80 | #326 merged |
| d2 | 2 | `skynbd-format`: `unframe_strict`, the flags fix at its four sites, the new `FormatError` variants, `plant.rs`; F-T3, F-T16, P-F1 | ~300 | — |
| d3 | 2 | `sealed`: the envelope's parse, SREF v2, SSNP v2, SCLN v2, `SZMN` v1, the plain decoders' `SealedWherePlain`; the generator's sealed half (`tests/vectors/m4_formats_kat.py`, Q8) and its vectors; F-T1 (sealed), F-T2, F-T4, F-T5 (sealed rows), F-T8 to F-T13; P-F2, P-F7 to P-F9, P-F11, P-F14 | ~800 | d2, #328 merged (the encodings) |
| d4 | 2 | `superblock3`: SSUP v3's layout, parse, `unlock`, `verify`, `encode`, `change_slot`, `for_clone`, `with_generation`; the generator's SSUP half; F-T1 (SSUP), F-T5 (SSUP rows), F-T6, F-T7, F-T8 (SSUP), F-T14, F-T15; P-F3 to P-F6, P-F12, P-F13 | ~900 | d2, d1 |

d1 and d2 are independent; d3 and d4 each need d2 and not each other, and land in that order so that one pull request holds every format change (the note's §10: "every format change (d) in one pull request, vetted with its format"). Gates per step: `cargo fmt`, `cargo clippy -D warnings` and the tests of `skynbd-format`, `skyzfs-crypt` and the workspace, after `rustup update stable`; the two feature builds of CLAUDE.md are untouched but run as usual. No rig: nothing here reaches a kernel or a bucket.

**What M4.5e needs from it**: `SealedRefs::{open, seal, next_seq}` in `VolumeState::decode` and `encode` (`object_store.rs:65`, `:81`), with `seq` raised at every write; `UnverifiedSuperblock` and `verify` at the three engine opens (`lib.rs:916`, `:966`, `:1016`) and for each base of a chain (§4.3); `CloneBase::open_sealed` in `load_base_chain` (`lib.rs:505`) and `clone_volume_new` (`:834`), and `seal` and `NewSuperblock` there in place of its two conditional PUTs (`:817`, `:833`); `SnapshotManifest::seal` in `snapshot_create` (`:1163`); `LineageKey` shared behind an `Arc` (it is not `Clone`, `keys.rs:121`); the two decoders chosen by `EngineConfig`'s key-or-plain. **M4.5f**: `NewSuperblock::encode` for `create` (and its bytes for `sb.copy` and the recovery file), `UnverifiedSuperblock::unlock` at step 4 and 5 and `verify` at step 8, `bytes()` for the byte-for-byte compare with `sb.copy`, `change_slot` for `key add/remove/change`, `with_generation` for `key restore-header`, `for_clone` for `skyzfsd clone`, `generation()` for status `sb_generation`, the `SZMN` pair at the publish (`skyzfs-upload/src/remote.rs:536`) and the clone (`clone.rs:602`), `SnapshotManifest::seal` at the publish (`remote.rs:551`), and the uniform words over `FormatError` (§2.2). **M4.5g**: `CloneBase::open_sealed` in the sweep (`sweep.rs:704`). The meter's `put_bytes_crypto` (M4.5f) counts 48 bytes per sealed SREF, SSNP or SCLN over its plain encoding, 56 per `SZMN` over the raw manifest, and 16 per frame begun.

## 7. Where the note and the code disagree, and risks

1. **The crate's stand-in frame header is not SREF v2's.** `tests/kat.rs:179` and `tests/objects.rs:19` (crate) use `b"SREF\x00\x02\x00\x00"`, whose version bytes `00 02` are 512 little-endian; `frame` writes the version little-endian (`lib.rs:48`), so SREF v2's header is `53 52 45 46 02 00 00 00`. Harmless for the crate (the header is an opaque input to its associated data), but the vector is not a real object's. **Fix**: d3's KAT uses the real header; the crate's comment says "a stand-in header" (Q9).
2. **The sealed object's overhead.** The note's §6 says "about 64 bytes per sealed object (salt, tag, frame)". It is exactly **56** with the frame, and **48** over the plain v1 object, which has the 8-byte frame already (`SZMN`: 56 over the raw manifest). **Fix**: the lead's wording in §6 (Q11).
3. **"The frame header, the only field of varying length"** (§3.2): in `skynbd-format` the frame is always `FRAME_LEN` = 8 bytes (`lib.rs:15`), so a sealed object's associated data is a fixed 29 bytes. No change needed; the crate keeps taking the header as a slice.
4. **Flags ignored at four sites**, not one: `lib.rs:92`, `:154`, `:295`, `:501` (§2.3).
5. **Trailing bytes**: `postcard::from_bytes` (`lib.rs:93`, `:157`, `:170`, `:298`, `:307`, `:515`, `:520`) accepts bytes after a body; the new formats refuse them, the old are left (Q5).
6. **SSUP v3's body**: the note's §7 says postcard; this plan proposes the fixed layout of §1.2 (allowed by §3.2's last paragraph; Q2).
7. **The ZFS manifest's old reader** (§7's table): it "reads it as a manifest and fails its row's length and hash check (`clone.rs:605`)". True, but it never gets there: it reads the row from the refs object, refused first (§1.6). Both refuse.
8. **The stray SREF v1** of `rebuild_refs` on a volume whose `refs` was deleted (§3.3): possible in R0 and R1 until M4.5e's B4 refusal; availability only. Not in the note.
9. **`make_passphrase_slot` has no empty check** (`slots.rs:283` to `:291`): the carry-in, as expected. Its refusal tells the operator the passphrase's length is 0, at their own `create` or `key add`; test 16's "no line gives the passphrase's length" is about logs, status and metrics, where it does not appear.

**Risks.**

- **`skynbd-format` then builds `ring` and `argon2` for every SkyNBD crate.** `ring` is in `Cargo.lock` already; `argon2` adds a little build time. The alternative, a new crate (`skyzfs-format`) between `skynbd-format` and its users, splits the magic table and the frame code across two crates and makes `Superblock` and its v3 live apart (Q1).
- **A sealed object binds no object name** (§3.2 is normative): the snapshot id is checked in the body (SSNP v2), the row's hash binds the ZFS manifest, and `refs` and `base` have one name per volume. If a later format adds a name to the associated data it is a new version.
- **No key id in a sealed object.** A reader uses its superblock's; VK rotation (not v1, §3.5 of the note) will need a field and a version bump. Stated, not built.
- **F-T7 is 8,984 HMAC verifications**: well under a second in a debug build (check at code); if not, it runs on every byte and one bit per byte by default and all bits under `--ignored`.
- **The generator is outside CI** (Q8): a vector that the Rust code and the generator both got wrong the same way would pass. The generator is written from the note's §3.2 and this plan's §1, not from the Rust code, by whoever did not write the codec where possible.

## 8. Questions for the lead (default first)

1. **Where the codecs live.** *Default: in `skynbd-format`, modules `sealed` and `superblock3`, with a dependency on `skyzfs-crypt`*: one magic table, one frame, `Superblock` and its v3 side by side. The alternative is a crate `skyzfs-format` that `skynbd-refs` and `skynbd-engine` would depend on (CLAUDE.md puts new code in `skyzfs-*` crates; this is a format of the existing engine, which design §3.1 keeps and changes). **This is a deliberate exception to CLAUDE.md's rule**, recorded here on the review's ask: the codecs share the one magic table and the one frame with the formats they extend, `skynbd-refs` and `skynbd-engine` already depend on `skynbd-format`, and a second crate would split one format's reader across two crates and invite the two to disagree on a magic or a version; the cost (building `ring` and `argon2` for every SkyNBD crate, §7) is accepted.
2. **SSUP v3's body fixed-width, big-endian, 1131 bytes**, not postcard (§1.2). *Default: fixed.*
3. **A plain superblock under an encrypted expectation** gets the note's one sentence (step 6) from M4.5f, with the distinct `FormatError` only in tests and debug logs. *Default: yes, as the note.* The alternative says "a plain superblock where an encrypted one is expected", which tells a bucket writer nothing it does not know but departs from §5 step 6.
4. **Flags refused on every kind**, plain included (§2.3). *Default: yes.*
5. **Trailing bytes** refused in the new formats and left alone in the old plain ones. *Default: left alone* (plain volumes trust the bucket; a change there is not this package's).
6. **Body checks after the open**: SSNP v2's `snap_id` and `vol_id`, SCLN v2's `base_vol` not its own, SSUP v3's `vol_id`. *Default: yes; the associated data stays as §3.2 fixes it.*
7. **`seq`**: 1 for the first SREF v2, + 1 at every write by any writer, 0 and an overflow refused. *Default: these.*
8. **The KAT generator** committed as `tests/vectors/m4_formats_kat.py` (Python `cryptography`, as M4.5c's vectors were made), run by CI, which compares its output with the Rust vectors (a job step that runs the generator and diffs; a vector that differs fails the build, so the Rust side and the independent implementation cannot drift); the crate's own vectors are regenerated by it too. *Default: commit it and run it in CI.*
9. **The crate's stand-in header** (§7, item 1): leave its vectors and fix the comment, or recompute them with the real header. *Default: leave and comment; d3 adds real-header vectors.*
10. **An empty passphrase** refused at `make_passphrase_slot` (M4.5d) and at the source's read (M4.5f), not in `open_slot`. *Default: these two places.*
11. **The note's §6 overhead sentence** to say 48 bytes over a plain object (56 for `SZMN`) instead of "about 64". *Default: the lead changes it with the next note commit.*
