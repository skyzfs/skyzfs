# M4.5 encryption: design note (for the review's vet before any build)

Work package M4.5 of `docs/skyzfs-m4-notes.md` asks for the encryption package's own design before it is built: design decision D8 (§10.1 of `docs/skyzfs-design.md`, decided 2026-12-03) is marked **not ready to build on** until the review's blocking items B1 to B5 (commit comment 212989217 on 38f5c01) are settled. This note settles them, takes in the review's non-blocking items N1 to N13 where they bear on a format, and says what the build is. It changes no format and no code. Every statement about code was read at `origin/main` 391349f4; line numbers are at that commit. A statement marked **(check at code)** is an assumption the build confirms first.

The one-paragraph answer: a volume made by `skyzfsd create` is encrypted unless `--no-encryption` is given. A random 256-bit volume key per *lineage* (a volume and every clone made from it) is wrapped in key slots inside an authenticated superblock (SSUP v3), written once by a conditional put and changed only by `IfMatch`; node A pins what it expects in its local `remote` file, so the bucket never tells a reader whether to expect encryption. Segments are AES-256-GCM in frames of 64 KiB plaintext, each with its 16-byte tag, under a key derived per segment and per namespace; the refs object, both snapshot manifests and the clone base are sealed (encrypted and authenticated); commits and tree nodes stay plaintext, authenticated by the hash chain from the sealed refs object; every path that adopts a commit by listing or takes an emap is refused on an encrypted volume. Commits, nodes, segment sizes and object names stay visible, and the product says so.

## 1. Where D8 and the code disagree

D8's build notes were written before M3 and M4 changed the code. Each row is a fix this note makes to D8's text.

| D8 says | The code | Fix |
|---|---|---|
| "the frame layer sits in `put_sealed` and in the resolver's ranged read" | Segments are PUT at **two** sites, `put_sealed` (`crates/skynbd-engine/src/lib.rs:1775`) and the commit (`lib.rs:1882`). The only segment GET is `Engine::read` through `Resolver::get` (`lib.rs:1640`, `:338`); the closure walks only probe existence (`maintenance.rs:174`), node B only deletes (`bins/skyzfs-nodeb/src/main.rs:3746`). | One function seals a segment and both PUT sites call it; the open side is one function called from `Engine::read`. The "read only through `Engine::read`" invariant holds today and is pinned by a test (§9). |
| "…so the index, overlay, `place()` and GC do not change" | `Engine::gc` marks with `maintenance::closure(.., verify = false)` (`lib.rs:1416`), which reads commits and nodes **without** checking their hashes (`maintenance.rs:99` to `:143`: `check_hash` only when `verify`). | GC changes: its mark checks every hash (§6). |
| "the read path checks commit and node hashes" | Done for `Resolver::get_commit` and `get_node` (`lib.rs:368` to `:393`). Not for the emap: `load_commit_state` takes one where it is in the bucket (`lib.rs:2144`), `use_emap` defaults to `true` (`lib.rs:257`), and `skyzfsd`'s `engine_config` (`bins/skyzfsd/src/upload.rs:166`) and node B (`EngineConfig::default()`, `main.rs:1026`, `:1293`, `:1328`) keep that default. Only the fetcher turns it off (`crates/skyzfs-fetch/src/lib.rs:291`). SkyZFS writes no emap, so any emap in a SkyZFS volume was put there by someone else, and nothing ties its columns to the tree (`lib.rs:169` to `:177`). | Every SkyZFS open sets `use_emap: false`, plain volumes included (§10, M4.5b); an encrypted engine refuses emaps outright. |
| "the associated data names … a last-frame flag" | `Engine::read` has a segment id, an offset and a length, not the segment's length (`lib.rs:1601`); `ObjectStore::get` returns no size; `MemoryStore` refuses a range past the end (`crates/skynbd-store/src/lib.rs:180`) where S3 clamps it (`s3.rs:197` to `:233`). The reader cannot set the flag. | The flag is dropped (review N3). The store contract for a range past the end is made one thing (§3.4). |
| "the superblock … authenticated by a MAC or by a hash held in an authenticated object" | Every other key comes out of the superblock's slots. | The superblock is authenticated by a MAC only (review B1). |
| "the refs object gets a MAC (SREF v2) over its body and the volume id" | `Codec::decode` reads the frame's flags and ignores them (`crates/skynbd-format/src/lib.rs:92`), so a MAC over the body leaves the flags free. | The whole encoded object is authenticated; and the refs object is **sealed** (encrypted as well), per B5 (§2). |
| "Object names and the plain parts of the metadata (snapshot names, the manifest's name, the lease holder) stay visible" | — | Snapshot names, rows, pins and the lease holder are inside the sealed refs object and hidden; the ZFS manifest is sealed. What stays visible is §2's last table. |
| "the segment key is derived from the volume key and the segment id" | A clone reads its base's segments in the base's namespace (`Resolver::get`, `lib.rs:349`); with one key per lineage (B3) the same id could be keyed twice. | The derivation input is the whole context (review N1, §3.2). |
| (silent) | A commit's `SegmentMeta` hashes the bytes `segment_meta` is given (`lib.rs:2095`), and both sites give it the plaintext (`lib.rs:1779`, `:1884`). | `SegmentMeta.len` and `blake3` describe the **stored** bytes (review N4). |
| "M3.2 writes the clone's superblock and base with a conditional put" | Done (`Engine::clone_volume_new`, `lib.rs:789` to `:815`). `Engine::create_volume` still PUTs `sb/0` unconditionally (`lib.rs:618`); `skyzfsd create` guards it with `reserve()` (`upload.rs:614`), whose argument is that "any superblock the engine writes again is the same but for its time" (`upload.rs:603` to `:609`). With a random key and salts in the superblock that is false. | B2 (§5). |

## 2. What is encrypted, what is authenticated, what stays plain

**Threat model of v1.** An adversary reads the bucket and may write to it (a compromised credential, a provider insider, an operator mistake). The promise: the adversary learns nothing of the volume's *contents*, nor the names, rows and manifests listed as sealed below; and nothing it writes is taken by a reader as the volume's data or metadata (it can delete, and it can replay an older authenticated refs object, §8). Availability is not promised: whoever can write can delete. The local files of a volume on node A are plaintext (D8: LUKS under them is the operator's). Plain volumes keep trusting the bucket for integrity, including what a restore hands the kernel, and the documentation says so (B1).

**Two mechanisms.** *Sealed*: AES-256-GCM over the whole object, with a fresh 32-byte salt per write from which the object's key is derived (§3.2), associated data naming kind, volume and key id; confidentiality and authentication. *Anchored*: plaintext, content-addressed by BLAKE3, and accepted only by a hash read from a sealed or anchored object; authentication only. Plus the superblock's own MAC.

| Object | Key | v1 | How it is authenticated |
|---|---|---|---|
| Segment | `seg/<ULID>` | Encrypted, frames of F = 64 KiB plaintext, 16-byte tag each | GCM tag per frame under the segment key (§3.3); its place in the volume is said only by the tree, which is anchored |
| Tree node | `node/<blake3>` | **Plaintext** | Its name is BLAKE3 of its bytes, checked on every read (`lib.rs:380`) and in GC's mark (§6); reached only from an anchored commit |
| Commit | `commit/<blake3>` | **Plaintext** | As a node (`lib.rs:368`); accepted only by a hash from the sealed refs object, a sealed manifest or a sealed clone base (B4) |
| Refs object (refs, pins, meta rows, lease) | `refs` | **Sealed** (SREF v2) | GCM, associated data names the volume and key id |
| SkyNBD snapshot manifest | `snap/<SnapId>` | **Sealed** (SSNP v2) | GCM; GC no longer reads it (its liveness comes from the snapshot row, GC design §3 root 8) |
| ZFS manifest | `skyzfs/manifest/<SnapId>` | **Sealed** (new envelope `SZMN` v1) | GCM; then its plaintext length and BLAKE3 against the snapshot row, as `clone.rs:605` to `:613` does now |
| Clone base | `base` | **Sealed** (SCLN v2) | GCM, associated data names the clone's own volume, so a base cannot be moved between clones of one lineage |
| Superblock and its key slots | `sb/0` | **Plaintext + MAC** (SSUP v3) | HMAC-SHA256 under a key derived from the volume key, over the whole encoded object (§5, B1) |
| Emap | `emap/<commit>` | **Refused** | Not written by SkyZFS; an encrypted engine never reads one |
| CAS object | `obj/<hash>` | **Refused**, on write and on read | `attach_cas` (`lib.rs:1557`) and a leaf naming `DataRef::Cas` (`lib.rs:1685`) are errors on an encrypted volume |
| Name index | `index/vol/<name>` | Not written by SkyZFS | SkyNBD's provisioner only (`keys.rs`, `vol_index`) |

**What stays visible to a reader of the bucket, stated as accepted in v1:**

- **The volume's name.** Its id is the first 16 bytes of BLAKE3 of the name (`bins/skyzfsd/src/remote.rs:88`), and short names fall to a dictionary. The id cannot be keyed: node B needs it to find `sb/0` before it has any key. The documentation advises names that say nothing.
- **Commits and nodes:** the volume's block map at every commit, which blocks are zero or discarded, each commit's parent, flush count, ZFS group, time and lease epoch, and the segments it introduced with their sizes. So the provider sees which blocks the pool writes, cut by cut. Hiding this means sealing nodes and commits under keyed names, which touches every content-address check and GC; it is a later format (Q2).
- **Sizes and times:** each segment's size (what ZFS wrote, after its compression), the ULID time of each segment, the refs object's size and how often it is rewritten, every object's listing time.
- **The superblock:** size, shard size, creation time, suite, F, lineage id, key id, and each slot's KDF parameters, salt and wrapped key (it must be readable before any key exists).
- **Old versions** of every object in a versioned bucket (the operator documentation already requires an unversioned bucket or a lifecycle rule, GC design §6); a changed passphrase does not hide an old `sb/0` (§8).

## 3. Keys

### 3.1 The hierarchy

- **Volume key VK**: 32 random bytes from the operating system (`getrandom`), made once per lineage at `create`, never stored unwrapped, never on disk, never exported by any command in v1.
- **Key id**: a u32, 1 for the volume key made at create. It is in every derivation and every frame's associated data, so that rotation (later) adds key ids without a format change. A reader never tries a second key id on a failed frame (review N8: no trial decryption).
- **Lineage id**: the volume id of the volume where VK was made. A clone records its source's lineage id (B3).
- **Key slots**: each wraps VK under a key-encryption key (KEK). v1 has **one slot kind**, `passphrase` (D8): Argon2id(passphrase, salt of 32 random bytes, parameters stored in the slot) gives 64 bytes, split into the KEK (first 32) and a **check** (last 32) stored in the slot and compared in constant time *before* any unwrap (review N7: the wrap commits to its key, so one slot cannot open under many candidate passphrases). The wrap is AES-256-GCM with nonce 0 (the KEK is fresh per salt) and associated data `"skyzfs/slot/v1" ‖ lineage id ‖ slot index ‖ slot kind ‖ KDF parameters ‖ key id`. At most 8 slots.
- **Recovery key**: a `passphrase` slot whose passphrase is 32 random bytes made by `create` and written to a file the operator names (§4.1). The same code path as any slot; no second slot kind in v1.
- **Key check value (KCV)**: the first 16 bytes of HMAC-SHA256(HKDF(VK, `"skyzfs/kcv/v1"`), lineage id ‖ key id). In the superblock (under its MAC) and pinned locally on node A (§4.1). It lets a slot change prove, before its PUT, that the new slot wraps the same VK (B2), and lets node A tell a different VK from a damaged header.
- **Later, not v1**: an OpenBao transit slot kind (D8); the server and mount come from local configuration, never from the slot (review N9), and the wrap is bound to the lineage id as context.

### 3.2 Derivation and associated data

HKDF-SHA256 with VK as input key material and the lineage id as salt, one label per use (review N1: the whole context goes into the key, not only into the associated data):

| Key | `info` |
|---|---|
| Segment key | `"skyzfs/seg/v1"` ‖ suite ‖ namespace volume id ‖ key id ‖ segment id ‖ F |
| Sealed small object | `"skyzfs/obj/v1"` ‖ kind (refs, ssnp, zfs manifest, clone base) ‖ volume id ‖ key id ‖ the object's 32-byte salt |
| Superblock MAC | `"skyzfs/sb/v1"` ‖ volume id ‖ key id |
| KCV | `"skyzfs/kcv/v1"` |

**Segment frames:** nonce = the frame index as 96 bits big-endian; associated data = format version ‖ suite ‖ namespace volume id ‖ key id ‖ segment id ‖ F ‖ frame index. The *namespace volume id* is the volume under whose prefix the segment was found, which the resolver knows (`Resolver::get`'s loop index, `lib.rs:349`); that answers "what does *volume* name" (B3). **Small objects:** nonce 0 (the key is single-use, from the salt); associated data = the object's frame header (magic, version, flags) ‖ kind ‖ volume id ‖ key id. A sealed object copied to another key, kind or volume fails its tag. Nothing is bound to the pool GUID, which a clone changes (§5.4 of the design) while still reading its base.

**Suite 1** is AES-256-GCM with HKDF-SHA256 and HMAC-SHA256, from `ring` (already in `Cargo.lock`, `ring` 0.17.14: hardware AES on amd64 and arm64, constant time), and Argon2id from the RustCrypto `argon2` crate (a new dependency).

### 3.3 Frames

A segment of n plaintext bytes is cut into ⌈n/F⌉ frames of F bytes, the last of n − F·(⌈n/F⌉ − 1) bytes (1 to F); each frame is stored as its ciphertext followed by its 16-byte tag. So plaintext offset o is in frame i = ⌊o/F⌋, whose stored bytes start at i·(F + 16), and a segment is stored in n + 16·⌈n/F⌉ bytes. **F = 64 KiB** in v1, recorded in SSUP v3 from a fixed set that is {64 KiB} for now (Q1). A full 8 MiB segment (`segment_max_bytes`, `lib.rs:250`) has 128 frames and 2 KiB of tags (0.024%); a 4 KiB segment carries 16 bytes (0.39%).

**Uniqueness of (key, nonce)** (review N2), the invariant written into D8: a segment id is sealed once, from its sealed plaintext, which never changes; a PUT made again sends the same bytes (the sealing is deterministic, so a retry leaks nothing); compaction and any copy take a new id; ids are never derived. Enforced three ways: the segment id's random part comes from the operating system, not from `ulid`'s user-space generator (`Ulid::new()`, `lib.rs:526`, draws from rand's `ThreadRng`, which a VM snapshot restore repeats); the segment key includes the namespace (§3.2); and on an encrypted volume segments are PUT with `IfNoneMatch`, where a 412 is settled by reading the object back and comparing it with the bytes the PUT would write (equal: an earlier attempt landed; different: an id was reused, and the cut fails).

### 3.4 The ranged read

`Engine::read` coalesces store-resident pieces into `ColdRange`s (`lib.rs:1662` to `:1704`) and GETs each with a range (`lib.rs:1635`). On an encrypted engine each range [a, b) of plaintext is widened to frames ⌊a/F⌋ to ⌊(b−1)/F⌋, fetched as one GET of stored bytes [⌊a/F⌋·(F+16), (⌊(b−1)/F⌋+1)·(F+16)), opened frame by frame, and sliced; adjacent `ColdRange`s that meet in a frame are merged first so that a frame is fetched once per read. The last frame of a segment is short and the reader does not know the segment's length, so **the store contract becomes: a range whose start is inside the object and whose end is past it returns the bytes to the end; a start at or past the end is `BadRange`.** S3 already does this (a 416 only for a start past the end, `s3.rs:224` to `:233`); `MemoryStore` changes to clamp (`lib.rs:180`), with a conformance case run through both. The reader then checks that every frame but the last returned is exactly F + 16 bytes and the last at least 17, and the existing short-read check (`lib.rs:1641`) applies to the plaintext. A truncated segment reads as an error where the tree points past the cut; it can never read as other data.

**Cost**: a lone 4 KiB miss of a `cache` volume fetches 64 KiB + 16 bytes (review nit), and frames follow a segment's order, not the volume's 1 MiB chunks of the present map (`crates/skyzfs-local/src/inplace/present.rs:191`, 256 blocks), so a read over a fragmented chunk can pay for many frames. How much the fetcher asks for per miss is **(check at code)**. The cost is measured by the benchmark rows of §9, not assumed, and Q1 takes its F from them.

### 3.5 Rotation

- **A slot change** (a new passphrase, a slot added or removed) re-wraps VK and rewrites no segment (D8): `get_versioned` of `sb/0`, unwrap VK through a slot the caller opens, build the new slot with **fresh salt and today's default parameters, never the replaced slot's** (review N6), unwrap the new slot again and compare the KCV, then `put_if(IfMatch)`; and node A's local copy of the header (§4.1) is replaced after the PUT lands. A slot change **revokes nothing** (review N8): whoever read an old `sb/0` and knew the old passphrase keeps VK. The command and the documentation say so.
- **Rotating VK itself** (key id 2 for new segments, so that a leaked VK stops reading new data) needs each segment's key id in an authenticated place, which v1 does not have: **not in v1.** v1's answer to a leaked VK is a new volume (§8).

## 4. Where keys live, and how node B and a clone get them

### 4.1 Node A

- **The passphrase** comes from `--passphrase-file PATH` (refused unless a regular file owned by the daemon's user with no group or other permission bits; systemd credentials are such a file), `--passphrase-env NAME` (D8's direction; documented as weak: `/proc/<pid>/environ`, children inherit it, systemd's `Environment=` is visible over D-Bus; review N6) or `--passphrase-stdin`. Never a value on the command line. The buffer is zeroed after the KDF. Every command that opens the volume in object storage takes the same three options: `create`, `serve`, `clone`, `delete --clone`, `demote`, `rebase`.
- **The expectation**, pinned outside the bucket (B1): `create` writes `remote` version 2 (`bins/skyzfsd/src/remote.rs`, today `skyzfs-remote 1`, five lines) with an `encryption` line: `encryption none`, or `encryption 1 64k LINEAGE KEYID KCV` (suite, F, lineage id, key id, KCV). A version 1 file is read as `encryption none`: existing volumes stay plain, and an encrypted superblock found for one is refused, as a plain superblock is for a version 2 file that names encryption.
- **A copy of the superblock** as node A last wrote or verified it, `sb.copy` in the volume's directory, written as `remote` is (new file, sync, rename, directory sync). It lets `serve` unwrap VK at its start without object storage (a store that does not answer at a start is served today, and the uploader takes the lease later), before memory is locked (§5, B1), and it is a header backup should `sb/0` be lost.
- **VK** lives only in the daemon's memory, which is locked (`serve.rs:1058`), on a page marked `MADV_DONTDUMP`, with `PR_SET_DUMPABLE` cleared at the start (review N6: a core dump would hold it).
- **The unattended daemon** keeps its passphrase in a protected file, which is only as safe as that file and the machine's root (D8, and the documentation says so). For that case `create --generate-passphrase-file PATH` writes 32 random bytes, base32, to a new file (mode 0400, made with `O_EXCL`) and uses it, so that offline guessing from `sb/0` is hopeless; a person's passphrase is for attended use (Q13).

### 4.2 Node B

Node B (`skyzfs-agent restore` and `browse`, which run `skyzfsd clone` and `skyzfsd serve`, `crates/skyzfs-agent/src/restore.rs`; the rig tool `skyzfs-nodeb`) has only the bucket and what its operator gives it. Its expectation comes from its own command line (B1): a passphrase source given means **encryption required**; a plain volume needs `--plain`, given on purpose; neither is refused (exit 2) before anything is read. A reader that expects encryption refuses SSUP v2, SREF v1 and every object kind §2 does not authenticate. The agent passes the source to its children by path or by an inherited pipe on standard input, never in their environment (plant P16).

### 4.3 A clone (B3)

**One volume key per lineage.** A clone reads its base's segments in any case (`Resolver::get` falls through, `lib.rs:349`), so separate keys would isolate nothing. `skyzfsd clone` opens the source's superblock with the given passphrase, verifies it, and makes the clone's SSUP v3 with the source's lineage id, key id and KCV and **a copy of the source's slots** (Q7); the clone's own MAC names the clone's volume id. The clone's `remote` pins the same expectation. "Volume" in a segment's derivation and associated data is the **namespace the segment was found in** (§3.2), so a segment of the base is opened as the base's, and one the clone writes as the clone's. At every open the engine verifies the superblock of each volume of the base chain with VK and refuses a chain whose lineage, key id or KCV differ, or that mixes plain and encrypted volumes: a clone of a plain base is plain, a clone of an encrypted base is encrypted. `load_base_chain` (`lib.rs:491`) reads sealed `base` objects.

## 5. B1 to B5, closed

**B1. Downgrade.** *Decision:* the expectation lives outside the bucket (node A's `remote` v2, node B's command line, §4) and is an input of every engine open: `EngineConfig` carries either a verified volume key or an explicit "plain"; an open whose superblock disagrees is refused before any other object is read, and a plain open never adopts a v3 superblock nor an encrypted one a v2. **The order of a start**, for every command that opens the volume in object storage:

1. Read the local expectation (`remote`, or the command line).
2. Read the passphrase (before memory is locked; for `serve`, before `lock_all_memory`, `serve.rs:1058`).
3. Read `sb.copy` (node A) or GET `sb/0` (node B, or node A with no copy), and **bound every field before using any**: version 3, suite in {1}, F in the fixed set, at most 8 slots, each slot's Argon2id parameters between the floor and the ceiling (Q5), lengths exact. Out of bounds: refused, no KDF run.
4. Run Argon2id (a heap buffer of m KiB, which the allocator maps and unmaps whole, so that nothing of it is locked by the `mlockall(MCL_CURRENT)` that follows: **(check at code)**; where it is not so, the KDF runs in a child process), compare the slot's check in constant time, unwrap VK.
5. Derive the superblock's MAC key and check the MAC over the whole encoded object (constant time). Then compare lineage id, key id and KCV with the expectation.
6. Only now act on any field. Every failure in 3 to 5 says the same words ("the passphrase does not open this volume, or its header is damaged"), so that the outside sees no difference (review N7).
7. Lock memory; take the lease (the refs object is sealed, so the lease needs VK); open the engine.
8. When object storage answers, GET `sb/0` and require it **byte for byte** equal to `sb.copy`, or, where it differs, that it passes steps 3 to 5 with VK and names the same lineage, key id and KCV (a slot change made elsewhere); then replace `sb.copy`. Anything else stops uploads with a status of its own, as a lost lease does.

Before step 5 an attacker can change every field; after it, none.

**B2. The volume key's first write.** *Decision:* the superblock that holds the slots is created with `IfNoneMatch` and changed only with `IfMatch`; the engine's unconditional superblock PUTs (`lib.rs:618`, and `:818` for the unconditional clone) are refused on an encrypted volume, and `create` writes `sb/0` itself, then calls an engine create that takes the superblock there. A `create` that finds an SSUP v3 with no head and no lease (a create cut off, or another running) opens it with its passphrase: where it opens and its size and shards are the asked ones, the create **adopts that VK** and goes on; where it does not open, it is refused ("another create of the name, with another passphrase"). So two creates of one name never make two keys: whoever loses `IfNoneMatch` either holds the winner's VK or stops. A found v2 superblock under a create that asks for encryption is refused, and the reverse. **Recovery key**: `create` requires `--recovery-key-file PATH` (or `--no-recovery-key`, said on purpose; Q6); it writes the file with `O_EXCL` *before* the `sb/0` PUT, holding the recovery passphrase and a copy of the superblock as made (a header backup, as a LUKS header backup). A retried create given the same file reads it and requires that its passphrase open the recovery slot of the superblock there. Slots live **in `sb/0`**, one object under one MAC, which is then no longer write-once (GC treats `sb/0` as a fixed key in any case, GC design §3 root 8). Slot changes: §3.5. What the product promises when the passphrase or `sb/0` is lost: §8.

**B3. Clones and keys.** *Decision:* one key per lineage; "volume" is the namespace the segment was found in, and the namespace volume id is in the key derivation as well as the associated data; a chain never mixes plain and encrypted volumes (§4.3).

**B4. Commits adopted by listing.** *Decision:* on an encrypted volume a commit is accepted **only by a hash read from a sealed object** (the refs object, a sealed SSNP manifest, a sealed clone base) or given by the operator on the command line (`skyzfs-nodeb get --commit HEX`, `map`; the operator vouches for the hash, and M4.T0's harness takes its hashes from `log`, which follows parents from head). `rebuild_refs` (`maintenance.rs:356`) and `recover_head` (`maintenance.rs:440`), which adopt the newest listed commit by its unauthenticated `epoch` and `flush_seq`, read `sb/0` first and **refuse an encrypted volume**. No SkyZFS program calls either (only `skynbd-api`'s provisioner, `provision.rs:769`, and `skynbdctl`), so nothing SkyZFS does is lost. The emap, the other unanchored kind, is refused (§1). Commits get no MAC of their own: the hash chain from a sealed root makes one unnecessary, and a MAC would not stop the replay of §8.

**B5. Plain metadata.** *Decision:* the review's "cheap line" is taken: every small object read whole is sealed (refs, both manifests, clone base), which costs no more format work than the MAC D8 already asked for; the superblock stays plaintext under its MAC; commits, nodes, sizes, times and names stay visible and are stated (§2, last table). D8's sentence that the provider's settings do not matter goes: versioning keeps old superblocks and refs objects readable.

## 6. Garbage collection (M4.4) and the meter

The sweep of `docs/skyzfs-m4-gc-design.md` runs in the uploader holding the lease, at rest (its §4); that process holds VK, so it can read everything it must.

- **What the sweep reads, and how each is authenticated.** The roots come from **one GET of the sealed refs object** (GC design §3, roots 1 to 5 and 8), opened and authenticated as one version: refs, pin rows, base pin rows, reader pins, snapshot rows. Commits and nodes are walked by hash from those roots and every hash is checked: today's `gc` walks with `verify = false` (`lib.rs:1416`), which M4.4b changes for every volume (a substituted node could otherwise make a sweep delete live segments). Segments are only probed for existence (`maintenance.rs:174`), never decrypted. Manifests are not read: their liveness follows the snapshot rows (GC design §3 root 8, §6), so today's `if let Ok(m)` that skips an undecodable `snap/` manifest (`lib.rs:1443`) goes with that change. A rowless pin's clone `base` object (GC design §3 root 3) is sealed under the same lineage VK and opened as such.
- **On an authentication failure anywhere in the mark** (the refs object's tag, a hash, a clone base's tag, a sealed object that does not open) **the sweep gives up with nothing deleted**, as GC design §3 root 7 already does for a young commit whose walk fails; the status counts it with the sweeps given up, by kind.
- **Roots and pins with a sealed refs object (SREF v2).** Nothing in the pin protocol changes (GC design §5): a reader pin is still a `transact` with a `MetaCas` of a row onto itself, now on a sealed object, so a reader that pins needs VK, which node B has. The cut row, the snapshot rows (`manifest_len`, `manifest_hash` of the plaintext manifest) and the pin rows keep their formats inside the sealed body.
- **The age rule** takes its reference from the listing's `LastModified` of `refs` (GC design §4). Listing times are not authenticated; that is accepted because the rule protects the sweep against its own races, not against an adversary who can delete objects outright.
- **The replay of an older refs object** would make a sweep delete newer history (review N5 item 4). v1 adds the cheap guard of Q9: the sealed refs body carries a counter that every write raises, the daemon keeps the highest it has seen, and **a sweep refuses a refs object below that mark**. This guards a running daemon, not a fresh start (§8).
- **The meter.** M4.1 counts at the store boundary, below the engine and the refs store (`view_of`, `upload.rs:265` to `:269`; `MeteredStore::put`, `crates/skynbd-store/src/meter.rs:445`). So `put_bytes_segment`, `_node`, `_commit`, `_refs` and `_other` (status from byte 1816, `crates/skyzfs-ublk/src/status.rs:349`) count **stored bytes: ciphertext and tags**, and the efficiency criterion's U (M4 plan, criterion 1, taken by a proxy that also sees ciphertext) does too, while L is plaintext from `zdb`. The difference is 16 bytes per frame begun (at most 0.39% for a 4 KiB segment, 0.024% for a full one) and about 64 bytes per sealed object (salt, tag, frame), which the ratio's figures state; rows of an encrypted run are labelled so, and not compared with plain ones as the same configuration. One status key is added, `put_bytes_crypto` (the tag, salt and envelope bytes within `put_bytes_*`), so the ratio can be read in plaintext as well.
- **Sweep thresholds** (GC design §4: bytes PUT since the last sweep against a quarter of the store's bytes, at least 1 GiB) compare stored bytes with stored bytes and do not change. The **dead-slice report** (GC design §6) takes Tₛ from the listing's sizes, which are stored sizes: it converts each to plaintext by §3.3's rule (n = T − 16·⌈T/(F+16)⌉) so that D stays in the plaintext bytes it is compared with.

## 7. Formats and versions

| Format | Today | v1 of encryption | What an old reader does |
|---|---|---|---|
| Superblock `SSUP` | v2 (`format/src/lib.rs:290`) | **v3** for encrypted volumes: frame ‖ postcard(v2's fields, lineage id, suite, F, key id, KCV, slots) ‖ 32-byte HMAC over everything before it. Plain volumes, new or old, keep **v2**, so an older daemon still reads a plain volume made by a newer one | Refuses v3 (`unframe`, `UnsupportedVersion`): fails closed |
| Refs object `SREF` | v1 (`lib.rs:390`) | **v2**: frame ‖ salt ‖ GCM(postcard(v1's fields + `seq`)) ‖ tag. Plain volumes keep v1 | Refuses v2 |
| SkyNBD manifest `SSNP` | v1 | **v2** sealed, encrypted volumes only | Refuses v2 |
| Clone base `SCLN` | v1 | **v2** sealed, encrypted volumes only | Refuses v2 |
| ZFS manifest | raw bytes (`publish.rs:206`) | new envelope **`SZMN` v1**, sealed, encrypted volumes only; plain stays raw | Reads it as a manifest and fails its row's length and hash check (`clone.rs:605`): refused |
| Segment | raw bytes, no header | frames (§3.3); the layout is SSUP v3's suite and F, not a header | Has no way in: it refuses SSUP v3 first |
| Commit `SCMT` v2, node `SNOD` v1 | unchanged | unchanged; `SegmentMeta` of stored bytes on encrypted volumes | — |
| `remote` file | `skyzfs-remote 1` | **`skyzfs-remote 2`** with the `encryption` line; v1 read as `encryption none` | An older daemon refuses a version 2 file (it does not guess, `remote.rs` module docs) |
| `sb.copy` | — | new file in the volume's directory | Ignored by an older daemon, which refuses the v2 `remote` anyway |
| Status | `SKYZST30`, 2048 bytes (`status/tests.rs:241`) | **version 31**: `encryption` (0 plain, 1 suite 1), `key_id`, `put_bytes_crypto`, `auth_failures` by kind (frame, sealed object, superblock, hash), `refs_seq_high`; 30 still read | — |
| Metrics (M4.1) | text exposition | the same keys as counters | — |

Every sealed format refuses unknown flags (review N10). **"By default"** means: `skyzfsd create --endpoint …` makes an encrypted volume when given a passphrase source, a plain one only with `--no-encryption`, and refuses with neither (exit 2), so that no create falls into plain by forgetting an option; the operator documentation and the rigs give one or the other. Existing volumes stay plain; converting a plain volume is a new volume (a whole cut), not in v1.

## 8. Lost keys, leaked keys, and replay

- **Passphrase lost, recovery key kept**: the recovery slot opens VK; `skyzfsd key add` adds a new passphrase slot and `skyzfsd key remove` the old (§3.5). Nothing is re-uploaded.
- **Both lost**: every snapshot in the bucket is unreadable, for good; the product says so at `create`. A running node A still serves its local pool (its local files are plaintext), and its data can be made a new volume (create with a new passphrase and upload a whole cut). No command exports VK from a running daemon in v1: that would be a path for an attacker too.
- **Slot or superblock damaged or deleted**: the MAC fails or `sb/0` is missing; every open refuses. `skyzfsd key restore-header --from FILE` puts back a superblock from `sb.copy` or the recovery key file, only after it passes §5's steps 3 to 5 with a slot the caller opens and names the pinned lineage, key id and KCV, by `IfNoneMatch` where `sb/0` is gone and `IfMatch` where it is damaged.
- **A passphrase leaked**: with read access to the bucket, the holder unwraps VK from the current `sb/0` or any older version: treat it as a leaked VK. A slot change helps only if the holder never read any `sb/0`.
- **VK leaked**: everything uploaded under it, and everything uploaded later, is readable by whoever also reads the bucket; v1 has no rotation (§3.5). The answer in v1 is a new volume made from the local pool and the old one deleted.
- **Replay of an older, correctly authenticated refs object** by someone who can write the bucket is **not in scope of v1** (D8): a fresh reader (node B, a restarted daemon) takes the older head, finds newer snapshots gone and retired ones back, and never a state that did not exist; the lease's epoch can repeat (review N5 items 1 to 3). v1's only guard is the counter of Q9, held in the running daemon's memory: it refuses to commit, renew or sweep on a refs object below its mark and says so in its status. A full answer needs an anchor outside the bucket (a later OpenBao check-and-set value, review N5). The documentation says this plainly.

## 9. Tests, plants and rigs

### 9.1 Unit and property tests (first, red before each build step)

1. **Frames, property**: for random segment lengths (0 to 9 MiB, every boundary around multiples of F) and random plaintext ranges, seal then the widened ranged open returns exactly the plaintext; the stored length is n + 16·⌈n/F⌉.
2. **Frames, tamper**: flipping any one stored byte, swapping two frames, moving a frame to another segment, to another namespace or to another key id, truncating at and inside a frame boundary: each read is an authentication error or a short read, never other bytes.
3. **Equal plaintext**: two frames of one segment with equal plaintext, and two segments with equal plaintext, have different ciphertext.
4. **Store contract**: a range past the end clamps and a start past the end is `BadRange`, on `MemoryStore`, `FaultStore` and (CI's MinIO case) `S3Store`.
5. **Small objects**: seal and open; a refs body opened as a manifest, under another volume id, another key id, or with a flag bit set, is refused.
6. **Superblock**: each field out of bounds is refused before the KDF runs (a counting KDF stub); a slot whose check differs is refused before any unwrap; a MAC over the whole object (a flipped flag bit, a changed size, a removed slot each refused); all failures of steps 3 to 5 give the same error.
7. **Start order**: with a recording store, an encrypted open GETs nothing but `sb/0` before step 5 passes.
8. **Create race** (`FaultStore` interleavings): two creates with one passphrase end with one VK, both adopting it; with two passphrases, one wins and the other is refused; a create cut off after `sb/0` and retried adopts its key and its recovery file.
9. **Slot change**: a new slot that does not unwrap to the KCV is not PUT; a concurrent slot change loses `IfMatch`; `sb.copy` follows the PUT.
10. **Downgrade**: `sb/0` replaced by v2 and `refs` by SREF v1: node A refuses (expectation in `remote`), node B with a passphrase refuses, node B with `--plain` reads; and the reverse (v3 under a `remote` v1).
11. **B4**: `rebuild_refs` and `recover_head` refuse an encrypted volume; a planted emap is ignored by every SkyZFS open, plain included; a `DataRef::Cas` leaf and `attach_cas` are refused.
12. **Clones**: a clone reads its base's segments under the base's namespace; a base chain with another lineage, or mixing plain and encrypted, is refused at open; a sealed `base` copied from another clone of the lineage is refused.
13. **Segment ids**: a forced id collision under `IfNoneMatch` fails the cut; a retried PUT whose reply was lost is settled by comparison.
14. **GC**: a sweep over an encrypted volume (in-process, M4.4's tests 1, 5, 6, 7 run with encryption on) keeps exactly the closure; a tampered node, refs object or clone base makes it give up with nothing deleted; a refs object below the counter's mark is refused.
15. **Meter**: `put_bytes_segment` equals the stored segment bytes; `put_bytes_crypto` equals the tag and envelope bytes.
16. **Secrets**: the passphrase never in argv or in a child's environment; `PR_SET_DUMPABLE` is 0 in `serve`.

### 9.2 Plants (mutants, each with the test that must catch it)

| Plant | What it breaks | Caught by |
|---|---|---|
| P1 `nonce-zero` | every frame's nonce 0 | 3 |
| P2 `aad-no-index` | frame index out of nonce and associated data | 2 (swap) |
| P3 `key-no-namespace` | namespace volume id out of the segment key | 2 (move to another namespace), 12 |
| P4 `last-frame-flag` | D8's flag kept, set by the reader as "short frame" | 1 (a segment of a multiple of F) |
| P5 `act-before-mac` | a superblock field used before the MAC | 7 |
| P6 `kdf-before-bounds` | Argon2id run on unbounded parameters | 6 |
| P7 `wrap-not-committing` | slot check skipped | 6 |
| P8 `trust-bucket-scheme` | expectation taken from `sb/0` | 10 |
| P9 `unconditional-sb` | `create` PUTs `sb/0` without `IfNoneMatch` | 8 |
| P10 `no-kcv-check` | slot change PUT without the KCV compare | 9 |
| P11 `plaintext-seg-meta` | `SegmentMeta` over plaintext | 15 and a check that `blake3(stored) == meta` |
| P12 `rebuild-allowed` | `rebuild_refs` on an encrypted volume | 11 |
| P13 `emap-taken` | `use_emap: true` in a SkyZFS open | 11 |
| P14 `cas-allowed` | CAS leaf read | 11 |
| P15 `seg-put-overwrite` | segments PUT without `IfNoneMatch` | 13 |
| P16 `env-to-child` | the agent hands the passphrase to a child's environment | 16 |
| P17 `memory-store-refuses-tail` | `MemoryStore` keeps refusing a range past the end | 4, 1 |
| P18 `gc-unverified-walk` | the mark with `verify = false` | 14 |
| P19 `gc-skip-bad-root` | an unopenable refs object or clone base skipped, not given up | 14 |
| P20 `trial-key-ids` | a failed frame retried under another key id | 2 (the key id case must fail, not succeed on retry) |
| P21 `mixed-chain` | a plain base under an encrypted clone accepted | 12 |

### 9.3 Rigs (testing's packages)

Each with MinIO on the runner, on Ubuntu 26.04 and 26.04-arm:

- **Node B restore of an encrypted volume**: the node B rig (`skyzfs-nodeb-rig.yml`) and the agent's restore course with a passphrase file; the pool imports and the files match the source's digests.
- **Plaintext canary**: a dataset with `compression=off` holds a 1 MiB pattern; after its cut is uploaded, no object in the bucket contains any 64-byte window of it, and with `--no-encryption` the control finds it (the control must be caught, so the rig shows it can see plaintext).
- **A tampered segment**: one byte of one segment flipped in MinIO; node B's read fails with an authentication error and the pool is never imported; a `cache` volume's fetch of that block fails the read and not the data.
- **A wrong key**: restore and clone refused at the superblock step, nothing pinned and nothing written.
- **A downgrade attempt**: `sb/0` and `refs` replaced by plain versions; `serve` refuses with its status, node B refuses, node B with `--plain` imports nothing it did not ask for.
- **Create racing create**: two `skyzfsd create` against MinIO at once, with one passphrase and with two; one VK in the end.
- **GC over an encrypted volume**: M4.4's courses and the soak's final account (M4 plan: the soak runs the encrypted default build once M4.5 is in) with encryption on; a tampered node makes the sweep give up and delete nothing.
- **The daemon, cut and publish rigs on the encrypted default**: unchanged verdicts.
- **Benchmark**: rows encrypted and plain on one runner (CPU cost of AES-GCM and of the widened fetch), and the Argon2id peak under `TB_SKYZFSD_MEM`.

**What only a rig shows**: MinIO's `IfNoneMatch` and range clamping on the real path; the hardware AES paths of `ring` on both architectures and their cost; the KDF's peak memory before `mlockall` under a memory cgroup; that the bytes in the bucket hold no plaintext; that the kernel imports a pool decrypted on another machine; the agent's whole restore with a passphrase file.

## 10. Build plan

Test-first: each step's tests (§9.1) land red before its code. Sizes: S under a day, M two to four days, L a week.

| Step | What | Size | Needs |
|---|---|---|---|
| **M4.5a** | This note, vetted; D8's text amended (§1); the review's items answered | S | — |
| **M4.5b** | Format-free hardening, for plain volumes too: `use_emap: false` in every SkyZFS open; the store's range clamp in `MemoryStore` with its conformance case; segment ids from the OS; the "read only through `Engine::read`" test. GC's verified mark goes into M4.4b | S | a |
| **M4.5c** | Crypto primitives (a new crate `skyzfs-crypt`, no I/O): HKDF derivations, frame seal and widened open, small-object envelope, Argon2id slots with the check, KCV, bounds; tests 1 to 3, 5, 6 | M | a |
| **M4.5d** | Formats: SSUP v3, SREF v2 with `seq`, SSNP v2, SCLN v2, `SZMN` v1; old readers refuse; flags refused | M | c |
| **M4.5e** | Engine: the key or "plain" in `EngineConfig`; open order and chain verification; one sealing function at both segment PUT sites, `SegmentMeta` of stored bytes, `IfNoneMatch` on segments; the widened read; refusals (emap, CAS, `rebuild_refs`, `recover_head`, unconditional superblock PUTs); create taking a reserved superblock; clone with the lineage's slots; sealed refs in `ObjectRefStore` and the counter's mark; tests 7, 8 (engine half), 10 to 13, 15 | L | b, d |
| **M4.5f** | Daemon and tools: passphrase sources; `remote` v2 and `sb.copy`; the start order before `lock_all_memory`; `PR_SET_DUMPABLE` and `MADV_DONTDUMP`; `create` defaults, recovery key file, adopt-or-refuse; `skyzfsd key add/remove/change/restore-header`; status v31 and metrics; `clone`, `delete --clone`, `demote`, `rebase` taking the key; `skyzfs-nodeb --passphrase-file`/`--plain`; the agent's restore and browse; tests 8 (daemon half), 9, 16 | L | e |
| **M4.5g** | GC over encrypted volumes: give-up on authentication failure, the counter's guard, dead slices in plaintext; test 14 | S | e, M4.4b to d |
| **M4.5T1** | Rigs: node B restore, canary, tampered segment, wrong key, downgrade, create race | M | f |
| **M4.5T2** | GC courses and the soak on the encrypted default; benchmark rows | M | g, M4.T1 |
| **M4.5h** | Documentation: threat model, what stays visible, passphrase sources and their limits, lost keys, replay; the operator's runbook for `key` commands | S | f |

M4.5b, c and the formats' tests can run beside M4.4; e waits for d, g for M4.4's build. The order puts every format change (d) in one pull request, vetted with its format.

## 11. Questions

1. **F.** 64 KiB in v1, the fixed set {64 KiB}, chosen again only if the benchmark's fetch rows show the widening matters. *Default: 64 KiB.*
2. **Nodes and commits** stay plaintext in v1 (the block map and write pattern are visible); sealing them under keyed names is a later format. *Default: plaintext in v1, said plainly.*
3. **Seal, not only MAC**, the refs object and both manifests, so that snapshot names, rows and the lease holder are hidden: this changes D8's sentence on plain metadata. *Default: seal.*
4. **The environment as a passphrase source** (D8 names it; the review advises against it). *Default: kept, documented as weak, never used by the agent for its children.*
5. **Argon2id parameters.** New slots m = 256 MiB, t = 3, p = 4; floor m = 64 MiB, t = 3 (RFC 9106's second choice); ceiling m = 1 GiB, t = 10, p = 16; generated passphrases (recovery, unattended) at the floor. *Default: these.*
6. **Recovery key required at create** (`--recovery-key-file`, or `--no-recovery-key` on purpose). *Default: required.*
7. **A clone's slots** are a copy of its source's (one passphrase and one recovery key per lineage until changed per volume). *Default: copy.*
8. **ZFS native encryption by default** (§6.2 of the design, review N13): two keys for the user, and node B needs the datasets' keys before it mounts. *Default: this package's encryption is the default; ZFS native encryption becomes the operator's option, and §6.2's row changes.*
9. **The refs counter** with a high-water mark in the running daemon (commits, renewals and sweeps refuse a lower one): a cheap partial guard against replay, promising nothing to a fresh reader. *Default: in v1.*
10. **Node B's explicit plain choice**: restore, browse, clone and `skyzfs-nodeb` refuse with neither a passphrase source nor `--plain`, which changes every rig's command line. *Default: yes.*
11. **Volume names** recoverable by a dictionary from the volume id: accepted and documented. *Default: accept.*
12. **The format-free hardening of M4.5b on plain volumes** (no emap, clamp contract, OS-random segment ids) lands before M4.4b. *Default: yes.*
13. **The unattended daemon's passphrase**: `create --generate-passphrase-file` writes a random one, recommended for every unattended volume. *Default: offered and recommended, not forced.*
