## Review of design decision D8 (encryption) at 31844a1

Read on `origin/zfs-topology` at `31844a1`: D8 as `da8675b`, `9aa5634` and `38f5c01` left it (design §10.1, the row on line 593), with §4.1, §5, §6.2, §9 and §10 around it; the notes on M2's lease, cut row and publish; the M3 notes N1 and N2 and their amendments; and the object formats with every place that reads or writes them (`crates/skynbd-format`, `crates/skynbd-engine` `keys.rs`, `lib.rs` and `maintenance.rs`, `crates/skynbd-store`, `crates/skynbd-refs`, `crates/skyzfs-upload/src/publish.rs`, `bins/skyzfsd/src/upload.rs`, `remote.rs` and `serve.rs`). Nothing was run: this is a reading. Line numbers are at `31844a1`.

**Verdict: the cipher scheme holds; the decision around it is not ready to build on.** AES-256-GCM with a key per segment and the frame index as nonce is sound as long as no segment id is encrypted twice, and no path in the code does that today ("What held up"). Five things must be decided before the encryption package or its formats are built:

- **B1.** Nothing outside the bucket says that a volume is encrypted, so a writer to the bucket can turn it into a plain one. Certainty high.
- **B2.** The volume key exists once, wrapped in one object that today's create and clone paths write without a condition. Losing that object loses every snapshot. Certainty high.
- **B3.** A clone reads its base's segments, and D8 makes a key for each volume at create. Which key a clone uses, and which "volume" the associated data names, is not decided. Certainty high.
- **B4.** Segment encryption does not bind data to a block of the volume; only the tree does, and trees and commits are plaintext that anyone with write access can make. Two recovery paths adopt a commit found by listing. Certainty high on the mechanism, medium on its reach in SkyZFS, which does not call those paths today.
- **B5.** What stays readable in the bucket is not stated, and one object the product adds itself, the ZFS manifest, carries in clear what D8 hides. Certainty high.

N1 to N13 do not block. N1 (the exact derivation input) and N2 (what keeps segment ids unique) are the two I would write into D8 now, because the nonce argument rests on them. Nits at the end.

**What changes what coding builds next.** Nothing here touches M3.1a (#198): the present map and the volume file are local. Three items bear on M3.1b, and none needs D8's formats:

1. The fetcher opens its base at the commit recorded locally (amendment B3: the present map's header), never at `head` and never at the row as read at a start. A row that names another commit is a mismatch (N5, item 5).
2. The commit and node hash checks that D8 puts in the read path are format-free, and on a `cache` volume they protect a live pool today (N12).
3. The fetcher reads only through `Engine::read`, and nothing else reads segment bytes, so the frame layer lands in one place; F is chosen with the fetcher's figures (N3, nits).

For M3.2 (clone from a ref): write the clone's superblock and `base` object with `IfNoneMatch`, as `reserve()` does (B2), and leave the clone's key as a slot to fill (B3). The restore can check the ZFS manifest's length and hash against the snapshot's row now; it is format-free.

### What held up

- **The nonce and key scheme.** Each key encrypts one segment, a few MiB, far below GCM's limits per key. Within a key each frame index is used once, and the counter blocks of two frames cannot meet (a nonce has 2^32 blocks; a frame is 4096). With AES-256, many keys that share nonce 0 give a multi-key attacker nothing usable. The frame index as nonce and the segment id in the key stop frames being reordered within a segment or moved between segments.
- **No (key, nonce) is used twice in the code as it is**, case by case:
  - *A write, and a write over the same block:* each sealed buffer gets a fresh ULID (`OpenSegment::new`, `crates/skynbd-engine/src/lib.rs:449`), and nothing appends to a sealed segment.
  - *The same segment PUT again:* `put_sealed` and the commit (`lib.rs:1571`, `:1682`) PUT the same frozen `Bytes` on a retry. A deterministic encryption of identical bytes with identical associated data repeats the ciphertext, which leaks nothing.
  - *A re-upload after a crash:* a new process has a new engine and new ids. The PUTs of the dead one are orphans under their old ids.
  - *Truncation:* nothing re-encrypts. A truncated object is a short read and an error (`lib.rs:1443`).
  - *A hole chunk, an all-zero block:* a zero extent in the tree. Nothing is encrypted.
  - *Compaction, or a copy to a new id:* no compaction exists yet (GC only deletes), and a new id is a new key.

  All of it rests on one invariant that D8 does not state (N2).
- **Content-addressed nodes and commits** give integrity once their root is anchored. Refusing content-addressed data objects removes the one place where content addressing exposed data.
- **Key slots around a random volume key** are the right shape. A passphrase change rewrites no segment, two volumes with one passphrase still have unrelated keys, and the passphrase is never on a command line. Argon2id is the right KDF.
- **The scheme in the superblock, not in a segment header**, fits the read path: `Engine::read` has a segment id and an offset and nothing else (`lib.rs:1401`).
- **The pool GUID is rightly absent from the associated data.** A clone changes it (§5.4) and still reads its base's segments.
- **The refs MAC names the volume id**, so a refs object cannot be moved to another volume that shares its key.

### Blocking

**B1. Downgrade: the reader learns from the bucket whether to expect encryption.** D8, "the scheme is per volume, in the superblock (SSUP v3)". Certainty: high.

The superblock is the only place that says a volume is encrypted, and the key that would authenticate it comes out of the superblock's own slots. A writer to the bucket replaces `sb/0` by a version 2 superblock (no scheme) and the refs object by an SREF v1 (no MAC). Then:

- node A, at its next start, opens the volume as plain and uploads every later cut in clear. Every start reads `sb/0` again (`bins/skyzfsd/src/upload.rs:405`; `Engine::open_at_commit` at `lib.rs:810`);
- node B, at a restore, accepts plain refs, commits, nodes and segments that the attacker wrote, and imports a pool of the attacker's making into the kernel module. OpenZFS does not claim to be safe against a crafted pool, so this is a way into the kernel, not only wrong data.

To decide:

- **The expectation lives outside the bucket.** Node A pins it at create in the volume file (scheme, suite, key id, and a check value of the volume key) and refuses a superblock that differs. Node B takes it from the restore's own configuration: a key source given means encryption is required, and a plain volume needs an explicit choice of the operator. A reader that expects encryption refuses SSUP v2, SREF v1 and every object kind that is not authenticated.
- **The order of a start, written down.** (1) Read `sb/0` and bound every field before using it: version, suite, F from a fixed set, the KDF's parameters between a floor and a ceiling, a small maximum of slots. (2) Derive the slot's key and unwrap the volume key (N7). (3) Derive the superblock's MAC key and check the MAC over the whole encoded object. (4) Only then act on any field. Before (3) an attacker can change every field; after it, none. The superblock can only be authenticated by a MAC: "a hash held in an authenticated object" is circular for it, since every other MAC key comes out of it.
- **What the product says about plain volumes:** they trust the bucket for integrity, including what a restore hands the kernel.

**B2. The volume key exists once, in an object written without a condition.** D8, "a random volume key is made at create and stored in the superblock wrapped by one or more key slots" and "changing a passphrase or adding a slot re-wraps the volume key". Certainty: high on the code; the outcome is the loss of every snapshot of the volume.

`sb/0` is written unconditionally by `Engine::create_volume` (`lib.rs:541`) and by `Engine::clone_volume` (`lib.rs:654`). `skyzfsd create` guards it with `reserve()` (`bins/skyzfsd/src/upload.rs:459`), but where a superblock of the same size is already there it goes on to the engine, because "any superblock the engine writes again is the same but for its time". With a random volume key and random salts in the superblock, that stops being true.

Failing scenario: two creates of one name, or one create retried after it died between its superblock and its head, both pass `reserve()`. Each engine makes a volume key and PUTs `sb/0`. The last PUT wins the superblock; the other create wins the head's swap and encrypts every segment under a key that no slot wraps. Every snapshot lists and none reads once that process has ended. A slot change that races another, a slot wrapped under a wrong key, and an operator who deletes `sb/0` all end the same way.

To decide:

- the object that holds the slots is created with `IfNoneMatch` and changed only with `IfMatch`. A create that finds one unwraps and adopts its key, or refuses, and never makes a second key. The engine's unconditional superblock PUTs go, for encrypted volumes;
- a slot change unwraps the new slot and compares a key check value before its PUT;
- whether the slots live in `sb/0`, which is then no longer written once, or in an object of their own;
- a second copy of the key under the user's control (a recovery key shown once at create, as a LUKS header backup or a BitLocker recovery key is), and what the product promises when the passphrase or the object is lost.

**B3. Clones and keys.** D8, "a random volume key is made at create" and "the associated data names volume". Certainty: high.

A clone's tree is its base's (`clone_volume` takes the base's shard index, `lib.rs:672`), and its reads fall through to the base's namespace (`Resolver::get`, `lib.rs:324`). M3 builds this: clone from a ref, and the amendments' B4. A clone given a key of its own cannot decrypt one block of its base. D8 does not say whether a clone shares its base's key (one key per lineage, its slots wrapping the same volume key) or carries the keys of its whole chain, nor which volume the associated data names for a segment found in a base's namespace. Also open: an encrypted clone of a plain base, and the reverse.

My suggestion: one key per lineage, since a clone reads its base in any case and separate keys isolate nothing; "volume" is the namespace the segment was found in; the volume id goes into the key derivation as well (N1); no chain mixes plain and encrypted volumes.

**B4. A commit adopted by listing bypasses every MAC.** D8, "the read path checks commit and node hashes". Certainty: high on the mechanism; medium on reach, since `skyzfsd` does not call these paths today (SkyNBD's provisioner does).

AEAD on segments says "these bytes are frame i of segment s". Which block of the volume they belong to is said only by the tree, and trees and commits are plaintext objects, keyed by their own hash, that anyone with write access can make. A writer without the key builds a commit whose leaves point at genuine segment ranges (any segment of the volume and any plaintext offset in it, since leaves address plaintext offsets) and at zero extents. Nothing in D8 refuses it once a path adopts it without an authenticated name, and two paths do:

- `rebuild_refs` takes as head the commit with the highest (epoch, flush_seq) found by listing, and makes a ref of each `snap/` manifest found by listing (`crates/skynbd-engine/src/maintenance.rs:369` to `:416`);
- `recover_head` rolls head forward to a listed commit that carries the owner's epoch (`maintenance.rs:440` to `:500`). A commit's `epoch` is not authenticated either.

To decide, in one sentence of D8: on an encrypted volume a commit is accepted only by its hash from an authenticated object (the refs object, an authenticated snapshot manifest, an authenticated clone base), and the two recovery paths are refused there, or commits get a MAC. The emap is the same kind of object (a crafted one moves blocks), and D8 already authenticates it.

**B5. What stays readable in the bucket.** D8, "No server-side key management, so the bucket's provider and settings do not matter." Certainty: high.

D8 encrypts segments and authenticates the rest, and the rest stays plaintext. Some of it is what a user would most want hidden:

- **The ZFS manifest** (`skyzfs/manifest/<snap>`, `crates/skyzfs-upload/src/publish.rs:166`): every member's dataset name and GUID and its locally set properties, user properties included. §6.2 names exactly this (names, hierarchy, properties) as what ZFS's own encryption leaves in clear, and D8 now hides it inside segments. The manifest puts it back in the bucket.
- **The refs object:** snapshot names; the lease's holder, by default the host name and the machine id (`bins/skyzfsd/src/serve.rs:825`); the cut and snapshot rows, with cut numbers, groups and the manifest's unkeyed hash.
- **The volume's name.** The volume id is the first 16 bytes of the name's BLAKE3 hash (`bins/skyzfsd/src/remote.rs:88`) and is in every key. Names are short words, and a dictionary recovers them.
- **Nodes and commits:** the volume's whole block map at every commit, which blocks are zero, segment sizes, transaction groups, times, and the ULID time of every segment. The provider sees the pool's write pattern minute by minute.
- **Sizes:** each segment is as large as what ZFS wrote, after its compression.

To decide: which of these are protected and which are said. A cheap line is to encrypt, not only MAC, every small object that is read whole: the refs object, both snapshot manifests, the clone base, and the superblock's fields after its slots. That is no more format work than the MAC D8 already asks for. What remains in nodes, commits, sizes and names is then stated as accepted. Either way the sentence about the provider's settings has to go: settings matter too, since versioning keeps old refs and old superblocks readable (N5, N8).

### Not blocking

**N1. The derivation input and the associated data, exactly.** D8 says "derived from the volume key and the segment id" and names five fields of associated data. Certainty: high.

GCM breaks not only on two plaintexts under one key and nonce but also on one plaintext under two associated data: the two tags give a polynomial in the hash key H, its roots give H, and H gives forgeries for that key. D8's input is enough while every segment id is unique and every volume has a key of its own. With one key per lineage (B3), a segment copied into a clone's namespace under its own id (a flatten) repeats key and nonces with a different "volume" in the associated data. So put the whole context into the key, not only into the associated data:

- K_seg = KDF(VK[key id], label "skyzfs segment v1", suite, volume id, key id, segment id, F), with HKDF-SHA256 or BLAKE3's keyed mode and one label per use;
- nonce = the frame index, 96 bits, big-endian;
- associated data = format version, suite, volume id, key id, segment id, F, frame index, and the last-frame flag if it is kept (N3);
- the MAC keys and the slots' keys from the same KDF under labels of their own, one per object kind.

Absent from the associated data, and harmless: a length (the tag covers the frame's length, and whole-object readers have `SegmentMeta`) and the pool id (above). With the whole context in the key, a field missing from the associated data costs only a clearer error.

**N2. The nonce argument rests on segment ids, and D8 does not say so.** Certainty: high on the facts, low on the likelihood today.

Write the invariant and enforce it:

- a segment id is encrypted once, from its sealed bytes, which do not change; a PUT made again is the same byte for byte; compaction (M4) and any copy take a new id; ids are never derived. An idempotent re-upload by a deterministic id is the natural optimisation that would break this;
- the random part of an id comes from the operating system. `Ulid::new()` draws from rand 0.9's `ThreadRng` (ulid 1.2.1 in `Cargo.lock`), a generator in user space that is not reseeded at a fork or when a VM snapshot is restored; two restores of one snapshot within the same millisecond repeat ids;
- segments are PUT with `IfNoneMatch`, so that a repeated id fails loudly instead of overwriting. A retried PUT whose reply was lost then reads 412 and is settled by comparing content.

**N3. The last-frame flag cannot be set by the reader D8 gives it to, and protects nothing there.** Certainty: high.

`Engine::read` has a segment id, an offset and a length (`lib.rs:1401`), not the segment's length. `ObjectStore::get` returns no object size. `MemoryStore` refuses a range past the end (`crates/skynbd-store/src/lib.rs:180`) while S3 clamps it. So the reader of a full frame cannot tell whether it is the last. On a ranged read a truncation is already a short read and an error. Drop the flag, since readers of whole segments have the length and hash in the commit's `SegmentMeta`, or keep it with a rule for how a reader sets it (for example, the last frame padded to F). Either way the reader asks for a last frame without knowing where the object ends, so the store's answer to a range past the end must be one thing in every implementation.

**N4. Hashes of plaintext in plaintext objects.** Certainty: high on the code.

`segment_meta` hashes the bytes it is given (`lib.rs:1898`), and both PUT sites give it the plaintext buffer they PUT. If the frame layer encrypts inside the PUT, every commit carries an unkeyed BLAKE3 of each plaintext segment, a check for anyone who guesses a segment's content. D8 should say: the length and hash of the stored bytes. That also leaves GC and the closure walks unchanged. The snapshot row's `manifest_hash`, a BLAKE3 of the plaintext manifest in the refs object, is the same case unless the refs object is encrypted (B5).

**N5. What "replay out of scope" gives away beyond a fresh client's view.** D8, "Replay of an older, correctly authenticated refs object ... is not in scope". Certainty: high for items 1 to 4, medium for item 5.

The lease, the head and every snapshot ref live in one object, so a replay rolls them all back together:

1. A restore anywhere gets an older head, finds newer snapshots gone and retired ones back, including one retired to erase data if GC has not run since. It never gets a state that did not exist, nor a mix of two.
2. The lease's epoch repeats. After a replay to `(A, 4, expired)` while A held epoch 5, the next acquire takes epoch 5 again (`crates/skynbd-refs/src/lib.rs:142`), and a restarted A renews at 4 (`:139`). Two owners' commits then carry one epoch, and the fence that "stays monotonic forever" no longer orders them. Recovery by listing relies on that order (B4).
3. A running owner's swaps fail from then on and it stops uploading. Its status should say that its refs went back, not that its lease was lost.
4. A GC that runs on a replayed refs object (M4) deletes the newer history itself.
5. On a `cache` volume, a start that took its fetch base from the row in the refs object, rather than from the present map's header, would make a live pool read old blocks wherever its own are absent. N1 says the base is "the one head's row names"; amendment B3 stores it in the map's header. M3.1b should take it from the header and treat a row that names another commit as a mismatch.

Cheap mitigations for the first version: a counter that only grows, in the authenticated refs body, and a high-water mark kept by each node that refuses anything lower (node A always, node B after its first open); GC refuses to run below the mark. A full answer for node B needs an anchor outside the bucket, which the OpenBao slot type could carry as a check-and-set value. With several targets at once (goal 6), a refs object of one target replays into another, since its MAC names no target.

**N6. The passphrase and the KDF's parameters.** D8 names Argon2id and three sources. Certainty: high.

- The parameters are not stated. RFC 9106's first choice is t=1, m=2 GiB, p=4, its second t=3, m=64 MiB, p=4; LUKS2 tunes to about two seconds within 1 GiB. Choose a floor and refuse a slot below it, since a writer to the bucket can lower them, and a ceiling, since one can raise them to exhaust memory. The daemon locks its memory and runs under memory limits (the benchmark bounds it at 1 GiB), so the KDF runs before the lock or in a helper.
- A new slot takes its parameters from local defaults, never from the slot it replaces, and every wrap has a fresh salt of at least 16 bytes.
- The environment is a poor channel for a passphrase. `/proc/<pid>/environ` is readable by the same user, children inherit it (the agent runs `zfs`), and systemd documents `Environment=` as visible to unprivileged users over D-Bus. Use a file (mode 0400, or systemd credentials) or stdin, and zero the buffer after use.
- A core dump of the daemon holds the volume key. Turn dumps off (`PR_SET_DUMPABLE`).
- Guessing the passphrase offline needs only read access to `sb/0`. Offer a generated key file as the default for an unattended daemon.

**N7. The slot's wrap must commit to its key.** Certainty: medium; the attack needs a difference the attacker can observe.

GCM does not commit to its key. A writer to the bucket can make one slot that unwraps under many candidate passphrases at once (a partitioning oracle: Len, Grubbs and Ristenpart, USENIX Security 2021) and learn which group holds the user's passphrase from whether the client goes on; its next GETs are in the bucket's access log. Make the wrap committing (for example, split Argon2id's output into the key-encryption key and a 32-byte check stored in the slot and compared in constant time before the unwrap). Bind the wrap's associated data to the volume id, the slot's index and type, the KDF's parameters and the key id. Make every failure before the superblock's MAC look the same from outside. For segments the question does not arise: their keys are random, and no reader tries one frame under several keys. D8 should forbid such trial decryption (N8).

**N8. Rotation and revocation.** Certainty: high.

- Changing a passphrase or removing a slot revokes nothing. The old `sb/0` is readable by any reader of the bucket, and versioning keeps it; whoever knew the old passphrase, or unwrapped once through OpenBao, keeps the key. Say so. Only rotating the volume key revokes, and only for new segments.
- A reader needs a segment's key id before it decrypts, and there is no header and no key id in the tree. One key id per volume is fine for the first version. Rotation then needs every segment's key id in an authenticated place: the commit's `SegmentMeta`, or ranges of segment ids per key id in the superblock. No trial decryption across key ids.

**N9. The OpenBao slot, when it comes.** Certainty: medium, a later package. The slot must not name the server or the mount: a writer to the bucket would send node B, with its token, to a server of the writer's choosing. Take both from local configuration. Bind the wrap to the volume (a derived transit key with the volume id as its context). A policy gates future unwraps only (N8).

**N10. The MAC's scope.** Certainty: high. D8 MACs the refs object's "body". `Codec::decode` reads the frame's flags and ignores them (`crates/skynbd-format/src/lib.rs:92`), so a MAC over the body leaves a field that a later version may give meaning to. MAC the whole encoded object, with a label per kind and the volume id; compare in constant time; refuse unknown flags. An emap whose MAC fails falls back to the tree walk, as an unusable emap does today (`lib.rs:1950`).

**N11. The list of unanchored objects.** Certainty: high. D8 names the superblock, the refs object, the emap, the clone base and "the snapshot manifest". The bucket holds two manifests: SkyNBD's (`snap/<id>`, SSNP), which `rebuild_refs` and GC find by listing and which therefore needs its own MAC, since nothing names it; and the ZFS manifest (`skyzfs/manifest/<snap>`), anchored by its row's length and hash. Name both. Also missing from the list: `index/vol/<name>`, outside every volume's prefix (SkyNBD's provisioner writes it, with the name in clear); `obj/<hash>`, which must be refused when read as well as when written, since a plain base in a chain could bring one; the listing's modification times, used as scan bounds (`list_with_mtime`); and the old versions of every object in a versioned bucket.

**N12. The hash checks, for every volume, now.** Certainty: high. Today only the verifying closure walk checks a content address (`check_hash`, `maintenance.rs:45`); `Engine::read` and `open_at_commit` do not. These checks need no format and no key. On a `cache` volume (M3) a substituted node object changes what a live, imported pool reads. M3.1b's read path is the place to add them, for plain volumes as for encrypted ones.

**N13. ZFS's own encryption by default.** §6.2 and M4's deliverables still make ZFS native encryption the default. With D8 that is two keys for the user, and node B needs the datasets' keys too before the restore mounts. Decide which is the default now.

### Nits

- F = 64 KiB and the fetch: a 4 KiB miss costs a frame of 64 KiB, and frames follow a segment's order, not the volume's 1 MiB chunks, so read-ahead over a fragmented chunk pays for many frames. M3.1b's figures should choose F.
- AES on amd64 and arm64 should use the hardware instructions and a constant-time implementation (`ring` is already in the lock file). A software fallback is slow and may not be constant time.
- `crates/skynbd-format/src/lib.rs:6` says that segments carry the `SSEG` magic. They are PUT raw, as D8 says; the comment is stale.
- Segments are PUT at two places (`lib.rs:1575`, `:1682`), and the superblock is read at seven (`lib.rs` 620, 724, 767, 810 and 1909, `prepared.rs:102`, `bins/skyzfsd/src/upload.rs:405`). The frame layer and B1's checks each belong in one function that all of them call.
- LUKS under the daemon's files: dm-crypt allocates in its I/O path, which bears on §10's row on memory pressure, and the one `dm-0` work disk in M1's rounds was the slowest kind of machine. Measure under the 1 GiB bound.

---
_Generated by [Claude Code](https://claude.ai/code)_
