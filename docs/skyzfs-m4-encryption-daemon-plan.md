# M4.5f The encryption in the daemon and the tools: plan

Plan only, for the review's vet before any code. Step M4.5f of `docs/skyzfs-m4-encryption-design.md` ("the note" below), §10: the passphrase sources, each read into a buffer sized once; the unlock order and `--slot N` on node B's commands, the recovery-key file's position (§3.1); `remote` v2 and `sb.copy`; the start order before `lock_all_memory`, step 8 without a KDF, the node's KDF lock; `PR_SET_DUMPABLE` and `MADV_DONTDUMP`; `refs.mark` with its rules, the sticky refusal and `accept-refs`, with the four items of the lead's closing ruling on #318's vet; `create`'s defaults, the recovery key file, the race's refusal and the retry; `skyzfsd key add/remove/change/restore-header`; the status and the metrics; `clone`, `delete --clone`, `demote` and `rebase` taking the key; `skyzfs-nodeb --passphrase-file`/`--plain`; the agent's restore and browse; the note's tests 6 (daemon half), 8 (daemon half), 9, 16 and 17 (start, commit and renewal). Written 2026-12-18 against `main` at ab72de21 (M4.5e0 to e5 merged) and, for the meter, against #348's head 778f8d4f (branch `claude/m4.5e6-meter`, M4.5e6, open). Line numbers are at ab72de21, those of `crates/skynbd-store/src/meter.rs` and `crates/skynbd-engine/src/keys.rs` at 778f8d4f. The engine plan (`docs/skyzfs-m4-encryption-engine-plan.md`, "the engine plan") is the model and is cited by section; its §6, "What M4.5f takes from it", and the M4 notes' "M4.5e1" to "M4.5e6: as built" are the hand-over this plan takes in. A choice this plan makes that the note leaves open is marked **(proposal)**, with its question in §8; an assumption to confirm before the first commit, **(check at code)**. Estimate: **L** (the note's size), about 7,550 lines in eleven steps (f0 to f10), each one pull request of two commits, more than half of it tests.

**What M4.5f is not.** The sweep over an encrypted volume is M4.5g: its check of the refs version against the mark, the mark's write before its first delete, its give-up on an authentication failure, the rowless pin's sealed `base` (`crates/skynbd-engine/src/sweep.rs:703`) and the dead slices in plaintext. The rigs are M4.5T1 (node B restore, canary, tampered segment, wrong key, downgrade, create race, replayed and forked refs) and M4.5T2 (GC courses, the soak and the benchmark on the encrypted default); this plan states what each needs from M4.5f as interfaces (§6.3) and builds none of it. The operator documentation is M4.5h. No format changes here: every format M4.5f writes in object storage is M4.5d's; the new formats are local files (`remote` v2, `sb.copy`, `refs.mark`, the recovery key file) and status version 32.

## 1. The design, piece by piece

### 1.1 Passphrase sources, a buffer sized once, the newline and the empty check

**Today.** No program reads a passphrase. `skyzfs_crypt::Passphrase` (`crates/skyzfs-crypt/src/slots.rs:173`) takes a `Vec<u8>` without a copy and clears it on drop; `make_passphrase_slot` (`slots.rs:285`) refuses an empty passphrase first, before the bounds (`slots.rs:292`), and that order is pinned (`crates/skyzfs-crypt/src/tests/slots.rs:745`, the review of #331, item 1). `unlock` (`slots.rs:453`) does not check emptiness.

**The sources (note §4.1).** Every command that opens an encrypted volume takes exactly one of `--passphrase-file PATH`, `--passphrase-env NAME`, `--passphrase-stdin`, and, where §1.2 allows it, `--recovery-key-file PATH`; never a value on the command line. One reader for all, in a new crate (§3, Q1) **(proposal)**:

```rust
pub enum Source { File(PathBuf), Env(OsString), Stdin, Recovery(PathBuf) }
/// The passphrase, read once into a buffer whose capacity is fixed before the
/// read; a trailing newline stripped; refused empty.
pub fn read(source: &Source) -> Result<Unlocking, SourceError>;
```

- **File**: opened with `O_RDONLY | O_NOFOLLOW | O_CLOEXEC`; `fstat` on the descriptor (not the path): a regular file, owned by the effective user, with no group or other bit, else refused (exit 2, saying which). Its length L from that `fstat`, at most 4 KiB **(proposal)**; a `Zeroizing<Vec<u8>>` of capacity L + 1 is made, then filled by `read` calls into its spare capacity until end of file. A read that would pass L (the file grew) is refused, never grown into. The capacity and the pointer are the same before and after (D-T1 checks both).
- **Stdin**: a fixed buffer of 4 KiB, read to end of file; more is refused. **Env**: `var_os` once, copied into a buffer of its length, and the variable is removed from every child's environment (`Command::env_remove`, §1.9); the process's own `/proc/<pid>/environ` keeps it, which is why the note documents the source as weak (Q4 of the note).
- **The trailing newline (the review of #331, item 2)** **(proposal, Q3)**: one trailing `\n`, and a `\r` before it, is stripped from every source; nothing else (a second newline, spaces, other control bytes are the passphrase's). A file written by `echo` or an editor then holds the passphrase the operator typed.
- **The order of the checks, pinned (D-T1)**: the source's own checks (a file's type, owner and mode; a size over the limit), then the read, then the strip, then **the empty check**: a source that is empty after the strip (a file holding only `\n`) is refused (exit 2, "the passphrase is empty") before anything else: no KDF lock opened, no `sb.copy` or `sb/0` read, no request. So the empty check of `make_passphrase_slot` is the second line, for slots, and an unlock never runs a KDF on an empty passphrase.

### 1.2 The unlock: order, `--slot N`, the recovery key file, the node's KDF lock

The crate's `UnverifiedSuperblock::unlock` (`crates/skynbd-format/src/superblock3.rs:427`) runs steps 3 to 5 with a `SlotChoice` (`slots.rs:425`: `At(position)` or `Each`, position order 0 to 7) and an optional `Expectation` (`slots.rs:436`). M4.5f adds what is around it:

- **`--slot N`** (0 to 7) on every command that unlocks, `SlotChoice::At(N)`; without it `Each`. Node B's commands (`skyzfs-nodeb`, `skyzfs-agent restore` and `browse`, and `skyzfsd clone` and `serve` that the agent runs) take it, and the agent passes it to each child (§1.9).
- **The recovery key file** (§1.6 for its format) names its position; `--recovery-key-file PATH` reads the recovery passphrase from it and unlocks with `At(its position)` only, one KDF. Given with `--slot`, the two must agree or the command is refused (exit 2).
- **The KDF lock** (note Q5): an exclusive `flock` on `kdf.lock` in the lock directory, `/run/skyzfs` by default **(proposal, Q5: `--kdf-lock-dir DIR` on every command that runs a KDF, so that tests and rigs use their own)**, held around the whole attempt (every slot tried) and the freeing of the KDF's buffer. The directory is made 0700 where missing, the file opened `O_CREAT | O_NOFOLLOW | O_CLOEXEC` with mode 0600; a directory or file of another owner, with a group or other bit, or a link, is refused (exit 2, saying which). The holder writes its pid, command and volume name into the file under the lock; a waiter says after 5 s who holds it and is refused at `--kdf-lock-wait-s` (1 to 3600, default 300; exit 2, naming the holder). A directory that cannot be made (not root, `/run` read only) runs the KDF unlocked with a warning, and `serve` sets `kdf_unlocked` (§1.12).
- **Every failure of steps 3 to 5 says the same words** ("the passphrase does not open this volume, or its header is damaged") and ends the command with one status, **exit 19** (Q7, decided), new, for every command of `skyzfsd` and `skyzfs-nodeb`, so that the agent and the rigs tell it from a store error (1) and a usage error (2). Not 12: `skyzfsd` exits 12 for `rebase` refused with nothing to rebase (`Exit::NoStop`, `bins/skyzfsd/src/cli.rs:984`), which the agent maps to its own `NO_STOP` (16, `crates/skyzfs-agent/src/program/rebase.rs:427`), so a wrong passphrase given to the agent's `rebase` would read "nothing to rebase". `skyzfsd` uses 0 to 13, 17 and 18 (`Exit::status`, `cli.rs:972` to `:987`); 19 is free there. **The agent** gets its own constant, `exit::DOES_NOT_OPEN` = 19 (`crates/skyzfs-agent/src/program.rs:490`, the `exit` module, beside `NO_SPACE` `:572`): its table uses 0 to 8 and 11 to 18 and keeps clear of 9 and 10 (`program.rs:528` to `:531`), and its 12 is `MOVED` (`:535`). It passes `skyzfsd`'s 19 through with the same meaning, as it does 17 and 18: `exit_of` (`program/rebase.rs:421`) gains `Some(19) => exit::DOES_NOT_OPEN`, outside the `KEEP_STATUSES_AS_ERROR` mutant; restore's and browse's `exit_of` (`crates/skyzfs-agent/src/restore/command.rs:362`) gains an `Error::DoesNotOpen` for a child (`clone`, `serve`, `delete --clone`) that ended with 19, and the restore module's "Exit codes" (`restore.rs:100`) says so. D-T10 pins the mapping. A KDF that could not run (`CryptError::Kdf`, an allocation refused under a memory limit) is not that refusal: exit 1, with its words.

### 1.3 `remote` v2 and `sb.copy`

**`remote` v2.** `bins/skyzfsd/src/remote.rs` reads and writes `skyzfs-remote 1` only (`FIRST_LINE`, `remote.rs:56`); a version 2 file is refused today (pinned by `bins/skyzfsd/src/serve.rs:3349`, which M4.5f changes). Version 2 adds a sixth line, written by `create` and `clone`:

```text
skyzfs-remote 2
endpoint https://objects.example:9000
bucket volumes
volume pg-data
id 4C8DB5WVJ4ZQ9Q5N3V2M1T0R8S
encryption 1 64k 01JF... 1 9b2c...e0
```

`encryption none`, or `encryption SUITE F LINEAGE KEYID KCV` (suite 1, F `64k`, the lineage id as a ULID, the key id in decimal, the KCV as 32 hex digits). A version 1 file is read as `encryption none` (note §4.1): existing volumes stay plain. `Remote` gains `expect: Option<Expectation>`. A plain volume made by a create after M4.5f writes version 2 with `encryption none` (accepted, §7 item 18), so that a daemon from before M4.5f refuses it rather than serve it; one made before keeps version 1. **This is forward-only**: a volume created after M4.5f, plain or encrypted, is not served by a daemon from before it (it refuses `skyzfs-remote 2`, `serve.rs:3349`), and no command writes a `remote` back to version 1.

**`sb.copy`.** The SSUP v3 bytes of the volume's `sb/0` as node A last wrote or verified it, 1131 bytes, written as `remote` is (`sb.copy.new`, sync, rename, directory sync). `create` writes it before its `sb/0` PUT (§1.6), `clone` after the clone's `sb/0` lands, step 8 (§1.4) and the `key` commands (§1.7) after a verified change. It is not in `CREATE_LEFTOVERS` (`crates/skyzfs-local/src/store.rs:36`), and a create given a directory holding one takes it as a retry (§1.6, §7 item 3).

### 1.4 The start of `serve`: before `lock_all_memory`, and step 8

**Today.** `serve` (`serve.rs:1043`) locks all memory at `serve.rs:1058`, right after checking that the directory holds a volume, and only then reads `remote`, in `run` (`serve.rs:1558`) through `uploads_of` (`serve.rs:1166`) and `fetch_of` (`serve.rs:1370`). So the read of `remote` moves before the lock.

**The new order** (note §5, B1; D-T5 records it):

1. `PR_SET_DUMPABLE` 0 (§1.5); the volume file's quick look as today.
2. `remote` read (§1.3). With `encryption none` or version 1, the rest of this list is skipped and serve goes on as today.
3. The passphrase (§1.1); with none given for an encrypted `remote`, exit 2 before anything else.
4. `sb.copy` read and parsed (`UnverifiedSuperblock::parse`, `superblock3.rs:367`), every field bounded (no KDF on a field out of bounds), then `unlock` (`superblock3.rs:427`) under the KDF lock with `SlotChoice` (§1.2) and `remote`'s `Expectation`. The passphrase buffer is dropped (cleared) and the lock released before step 6. **No `sb.copy`** (lost, or a directory restored without it): `sb/0` is read within `PLACE_LIMIT` (`bins/skyzfsd/src/upload.rs`, 30 s) and unlocked the same way, then written as `sb.copy`; where object storage does not answer, there is no key to upload with, and no KDF may run later (step 8): the serve is refused (exit 1, naming the missing file and `key restore-header`) unless `--serve-without-upload` is given, which serves the pool with no uploader **(proposal, Q6)**.
5. `refs.mark` read: one of another volume id, lineage or KCV is refused (exit 2, saying which; note §6); a refusal recorded in it means this serve will not upload (§1.11.6).
6. `lock_all_memory` (`serve.rs:1058`, moved here). Nothing after it runs a KDF.
7. `run`: the uploads (`Uploads::new`, `upload.rs:903`) and the fetcher are made with the key (§1.10); the lease is taken as today.
8. **When object storage answers** (in the uploader's start, before its first refs write, §1.11.2): GET `sb/0`; byte for byte `sb.copy`, nothing to do. Otherwise `UnverifiedSuperblock::verify` (`superblock3.rs:451`, `skyzfs_crypt::verify_header`, no KDF) with the key held and the expectation, and a `generation` above `sb.copy`'s; then `sb.copy` is replaced and `sb_generation` follows. Anything else stops uploads with a state of its own (`sb_refused`, §1.12), as a lost lease does; the pool is still served. A store error or timeout records nothing and is retried with the uploader's backoff.

### 1.5 Not dumpable, not dumped

- **`PR_SET_DUMPABLE` 0** first in every command that reads a passphrase: `create`, `serve` (of any volume with an encrypted `remote`; of every volume, **(proposal)**, so that the tools' cost in §6.3 does not depend on the volume), `clone`, `delete --clone`, `demote`, `rebase`, `accept-refs`, the four `key` commands, and `skyzfs-nodeb` and `skyzfs-agent` when given a source. Through `rustix::process::set_dumpable_behavior` (safe), in the new crate. No test-hooks option turns it off (note §4.1).
- **`MADV_DONTDUMP`** on the memory that holds VK, the KEK and check, and the passphrase. Today `VolumeKey` is 32 bytes inline in `LineageKey` (`crates/skyzfs-crypt/src/keys.rs:72`, `:122`), moved by value at `LineageKey::new` (`keys.rs:169`), and `skyzfs-crypt` forbids unsafe code (`crates/skyzfs-crypt/src/lib.rs:51`), as `skyzfsd` does (`bins/skyzfsd/src/lib.rs:13`); `mmap` and `madvise` need it. **Q2 = (a), decided**: `skyzfs-crypt` gains one module, `secret.rs`, the crate's only `unsafe` (the crate goes from `forbid` to `deny` with one `allow` on that module), Linux only (elsewhere, Windows included, a no-op: the bytes on the heap, zeroed on drop): a page-aligned anonymous mapping per secret, `MADV_DONTDUMP` at allocation, cleared and unmapped on drop; `VolumeKey` and `Passphrase` keep their bytes there. Why it matters on the hosted images: Ubuntu's `apport` sets `fs.suid_dumpable` to 2, under which a process that is not dumpable is still dumped to a root-owned core; the pages marked `dd` are left out. **(check at code)**: the KEK and check are `Zeroizing` arrays on the stack in `slots.rs`; they stay so (the note's §3.2: what `ring` copies is bounded by these settings and by locked memory).
- **What a non-dumpable `serve` takes from other readers of its `/proc/<pid>/`.** Every `serve` is made non-dumpable (above), so its `/proc/<pid>/` entries are owned by root, and those the kernel guards with a ptrace check (`environ`, `fd/`, `fdinfo/`, `io`, `maps`, `smaps`, `mem`, `stack`; `wchan` reads 0) are refused to every user but root (or `CAP_SYS_PTRACE`), the daemon's own user included; the entries of mode 0444 (`stat`, `status`, `comm`, `cmdline`, `task/*/comm`) stay readable by all **(check at code: D-T8 reads each from a user that is not root)**. The readers of another process's `/proc` in the repository, from a grep of `tests/`, `.github/`, `bins/` and `crates/` at ab72de21:

  | Reader | What it reads, of which process | Runs as |
  |---|---|---|
  | `tests/bench/topology-bench.sh:2355`, `:2758`, `:2976` | the daemon's `status`, `task/*/comm` (0444) | root (`:481`; the workflow's `sudo`, `topology-bench.yml:422`) |
  | `TB_SYSCALLS`, `TB_PERF_RECORD` (`topology-bench.sh`) | the daemon, by `strace` and `perf` (ptrace and perf events) | root (§6.3, M4.5T2) |
  | `tests/kernel/replay_check.py:1226` (`stuck`) | `stat`, `wchan`, `stack` of a child a kill did not end | root (`skyzfs-replay-rig.yml:250`, `:364`) |
  | `tests/kernel/control-rig.sh:946` | `task/*/stack` | root (`skyzfs-control-rig.yml:136`) |
  | `tests/obs/m38a-probes.sh:347` | `wchan`, `stack` of a stuck probe | root (`skyzfs-m38a-probes.yml:94`, `:118`) |
  | `tests/kernel/restore_kill.py:361`; `crates/skyzfs-agent/src/restore/system.rs:1893` | every process's `cmdline` (0444), to find the serving daemon | root (the restore rig) |
  | `bins/skyzfs-blkcheck/src/device.rs:119`; `bins/skyzfs-reguid-launch/src/main.rs:486` | `stat`, `status` (0444) | root |
  | `tests/lib/lim.sh:36`, `:43`; `tests/obs/m38a-limit.sh:31`; `tests/kernel/test_replay.py:1337` | `stat` (0444) of a child | any |

  None reads a guarded entry of the daemon as a user that is not root, so no rig or the benchmark changes for it. `tests/kernel/cut-record.sh:2639` runs a client as `nobody`, on the daemon's socket, not its `/proc`. What changes is for a person: `ls -l /proc/<pid>/fd` or `cat /proc/<pid>/io` of a daemon as its own user is refused; M4.5h says so. A reader added later that runs as another user and reads a guarded entry is refused: **(check at code)** at each step, by the same grep.

### 1.6 The encrypted `create`: defaults, recovery key file, the race and the retry

**Today.** `create_with` (`bins/skyzfsd/src/commands.rs:592`) calls `place` first (`upload.rs:452`: `reserve` writes a v2 `sb/0` with `IfNoneMatch`, `upload.rs:618`; then `Engine::create_volume`, `upload.rs:487`), then makes the directory's files and writes `remote`. A directory holding any file outside `CREATE_LEFTOVERS` is refused, and leftovers are removed.

**The options (note §7, "by default").** With `--endpoint`: exactly one of a passphrase source, `--generate-passphrase-file PATH` (32 random bytes as base32, a new file made with `O_EXCL`, mode 0400) and `--no-encryption`; with encryption, exactly one of `--recovery-key-file PATH` and `--no-recovery-key`. Neither choice is exit 2 with nothing read (§6.1, step f10, for when this refusal lands). Without `--endpoint`, every encryption option is refused (exit 2): a local volume has nothing in object storage to encrypt.

**The recovery key file** **(proposal, Q4)**, text, made with `O_EXCL`, mode 0400, synced with its directory:

```text
skyzfs-recovery 1
volume pg-data
id 4C8DB5WVJ4ZQ9Q5N3V2M1T0R8S
position 1
passphrase <52 base32 characters: 32 random bytes>
superblock <base64 of the 1131 bytes of S>
```

The recovery passphrase is the 52 ASCII characters (so a person can type it); `--recovery-key-file` reads that line, not the whole file (§1.2). `key add --new-recovery-key-file` (§1.7) writes the same format with the position it chose.

**The order of an encrypted create** (note §5, B2 and K2; D-T12):

1. Options, `PR_SET_DUMPABLE`, the passphrase (§1.1), the bound as today; the directory checked (it may hold the leftovers, `sb.copy` and `refs.mark`, §7 item 3).
2. **A first attempt** (no `sb.copy`, no file at the recovery path): `VolumeKey::generate`, the KCV; the operator's slot at position 0 (`SlotParams::DEFAULT`) and the recovery slot at 1 (`GENERATED`), each by `make_passphrase_slot` under the KDF lock; `NewSuperblock { generation: 1, .. }.encode` (`superblock3.rs:309`) = S. Write `sb.copy` = S, then the recovery file. Then, within `PLACE_LIMIT`: `put_if(sb/0, S, IfNoneMatch)`; on 412, GET `sb/0`: byte for byte S is this attempt's own lost reply; anything else is "the name is taken by another create" (exit 1), and the files are removed, each only after reading it back and finding S.
3. **A retry** (an `sb.copy` in the directory, or the recovery file at its path): S read from it, steps 3 to 5 with the passphrase given (the operator's with `Each`, or the recovery file's own on its position); a file that does not open is refused and left. No `sb/0`: PUT S with `IfNoneMatch`, no new VK. `sb/0` equal to S, or one that S's VK verifies (`verify`, no KDF) with the same lineage, key id and KCV and a higher generation: go on. Anything else: refused and the files removed as above.
4. `Engine::create_reserved(store, refs, vol, &S, cfg)` (`crates/skynbd-engine/src/lib.rs:1008`) with the key and a sealed refs store (§1.10); `VolumeExists` there is another create's and is refused as in 2.
5. The local volume as today, then `remote` v2, then `refs.mark` with the first refs version (§1.11.1).

`--no-encryption` is today's create, byte for byte and request for request, with `remote` v2 `encryption none`. `--cache-of-head` (test hook, `upload.rs:372`) reads `sb/0` with `Superblock::decode` (`upload.rs:391`): on an encrypted head volume it unlocks `sb/0` as node B does and writes `sb.copy` (the rigs of M3.1c use it).

### 1.7 The `key` commands

Each a process of its own, never in a serving daemon (note §3.5), each with `--dir DIR` (node A's: `remote` v2's expectation and `sb.copy`) **(proposal, Q14)**, and allowed while the volume is served: `sb/0` changes only by `IfMatch`, and the serving daemon's next start finds `sb/0` equal to the `sb.copy` this command wrote.

| Command | What it does | Refused |
|---|---|---|
| `key add --dir D SOURCE [--slot N] (--new-passphrase-file P \| --new-recovery-key-file P)` | `get_versioned(sb/0)`; verify it under the key that SOURCE opens from `sb.copy` (steps 3 to 5) and require it to be `sb.copy` or a verified successor; a new slot at the lowest empty position with fresh salt and `SlotParams::DEFAULT` (`GENERATED` for a recovery key), `make_passphrase_slot` (which checks the new slot's KCV, P10); `change_slot` (`superblock3.rs:571`); `put_if(IfMatch)`; `sb.copy` replaced; a recovery file written with its position | no empty position; a lost `IfMatch` (exit 1, run again); the new passphrase empty |
| `key remove --dir D SOURCE --position N` | as above, `change_slot(N, None)`: the other seven positions byte for byte (P23) | the last slot; an empty position; removing the slot SOURCE opened, unless `--yes` |
| `key change --dir D SOURCE --new-passphrase-file P` | the slot SOURCE opened replaced in place, fresh salt and today's parameters, never the old slot's (review N6) | as `add` |
| `key restore-header --dir D --from FILE [--generation N]` | note §8: `sb.copy` taken where the directory has one, even when `--from` names the recovery file (and says so); from the recovery file, `with_generation` (`superblock3.rs:626`) one above the highest it knows; `IfNoneMatch` where `sb/0` is gone, `IfMatch` where it does not verify; where `sb/0` verifies it refuses (exit 2, nothing written) unless `--yes`; prints the generation and that the slots revert to create's | a file that does not open; a lineage, key id or KCV other than `remote`'s |

Every one prints, and the documentation says, that a slot change revokes nothing (note §3.5).

### 1.8 `clone`, `delete --clone`, `demote` and `rebase` with the key

Each takes the sources and `--slot` (§1.2). The key's origin and use:

- **`clone`** (`bins/skyzfsd/src/clone.rs:278`, `place_within` `:908`). Node B's case: no `sb.copy`. The source's `sb/0` is read first, within a limit, and unlocked **outside** `PLACE_LIMIT` (a ceiling KDF of eight slots takes about a minute, note Q5), under the KDF lock; then `place` runs with the key: a sealed refs store for the source and the clone (one lineage, one instance, engine plan Q3); the source's superblock (`clone.rs:351`, `Superblock::decode` today) taken from the verified one; `vacant` (`:460`, `Superblock::decode` `:482`, `CloneBase::decode` `:501`) and `found` (`:772`, `:790`, `:808`) through `UnverifiedSuperblock::verify` and `CloneBase::open_sealed`; `clone_volume_new` (`:407`, `lib.rs:1178`) with `engine_config(0)` carrying the key. **The ZFS manifest** (`checked_manifest`, `clone.rs:595`): on an encrypted source the object is an `SZMN`, opened with `open_zfs_manifest` (`crates/skynbd-format/src/sealed.rs:316`) for the source's id, and the row's `manifest_len` and `manifest_hash` (of the plaintext) are compared with the plaintext it gives; plain, as today. The plaintext manifest goes to `--manifest-out` on node B's disk, as today (local files are plaintext, note §2; Q20 of this plan). Then the clone's `sb/0` is read back and written as `sb.copy`, `remote` v2 pins the source's lineage, key id and KCV, and a `refs.mark` of another volume there is replaced, saying so (note §6).
- **`delete --clone`** (`bins/skyzfsd/src/clone/delete.rs:356`): `CloneBase::decode` (`:556`) becomes the sealed open; the source's pin release and the clone's refs through a sealed store. With `--dir` it reads that directory's `sb.copy`; without, it unlocks the clone's `sb/0`.
- **`demote`** (`bins/skyzfsd/src/demote.rs:104`) and **`rebase`** (`bins/skyzfsd/src/rebase.rs:301`) read `remote` (`demote.rs:203`, `rebase.rs:442`) and look at head through `look_within` (`rebase.rs:91`; `Engine::open` `:167`; the fetcher `:233`). They unlock from `sb.copy`, build their stores with the key, and **check the refs version they act on against `refs.mark`** (§1.11.2 rules 1 to 4, read only): neither writes refs, but each adopts head (demote as its base, rebase onto `--onto`), so a replayed head would be taken by them. An authenticated failure of a rule is recorded as a refusal, as at a start **(proposal, Q9)**.

### 1.9 Node B and the agent

**`skyzfs-nodeb`** (`bins/skyzfs-nodeb/src/main.rs`): `--passphrase-file PATH`, `--plain` and `--slot N` (a flag beside `--exact`, `main.rs:276`; the others take values). Every command requires exactly one of the two before anything is read (exit 2) **(proposal, Q12)**. `open` (`main.rs:419`) unlocks `sb/0` with no expectation (node B has none; note §4.2) and builds `ObjectRefStore::expecting(store, key)` (`crates/skynbd-refs/src/object_store.rs:318`) in place of `new` (`main.rs:428`); `engine_config` (`main.rs:443`) carries the key. The commands that write refs with no engine open (`move-head`, `rollback`, `move-snap`, `copy-ref`, `lease`, `release`, `set-row`, the reader pins of `pin.rs`) compare the store's `expectation()` with the volume's before their first request (engine plan §6). The raw decodes (`decode_refs_lines`, `main.rs:1918`; `rows_lines`, `bins/skyzfs-nodeb/src/audit.rs:208`) open SREF v2 with the key; `decode-refs --file` of a sealed object needs `--endpoint`, `--bucket`, `--volume` and the source. `snap_row_lines` (`main.rs:842`, GET `:874`) opens the `SZMN` before comparing it with its row. `clone_of_lines` (`main.rs:1832`) verifies `sb/0` and opens the sealed `base`. `put` (`put_image`, `main.rs:462`, `Engine::create_volume`, refused on a sealed config) makes an encrypted volume as `skyzfsd create` does (§1.6 step 2 with no local files, then `create_reserved`), with `--recovery-key-file` or `--no-recovery-key`; its `snapshot_create` (`main.rs:494`) then writes a sealed SSNP and no emap (M4.5e5). `map` (`bins/skyzfs-nodeb/src/map.rs`) labels segment bytes as stored.

**The agent** (`crates/skyzfs-agent`). `restore`, `browse` (`program.rs:975`, parse `:1110`) and `rebase` (`program/rebase.rs:498`, which runs `skyzfsd rebase`) take the sources, `--plain` and `--slot`; the agent runs no KDF. Its children are `skyzfsd clone` (`restore/system.rs:1271`, through `host.rs:294`), `skyzfsd serve` (`system.rs:1341`, `serve_args` `:202`), `skyzfsd delete --clone` of the undo (`system.rs:2052`) and `skyzfsd rebase`. How each gets the source (note §4.2, P16):

| Agent's source | Child's |
|---|---|
| `--passphrase-file PATH` | the same path, `--passphrase-file PATH` |
| `--passphrase-stdin`, `--passphrase-env NAME` | read once by the agent (§1.1); each child given `--passphrase-stdin` and the bytes on a pipe, closed after them; for `serve` its standard input, which is `Stdio::null()` today (`system.rs:1341`) |
| `--recovery-key-file PATH` | the same path |
| `--plain` | `--plain` where the child takes it (`clone`; `serve` reads `remote`) |

Every child is spawned with `env_remove` of an env source's name. `host.rs:294`'s `run` copies its `stdin` argument with `to_vec()` (not cleared): it takes a `Zeroizing` buffer. The undo of a restore cut off (its record at `State::Cloned`) runs `delete --clone` in the next restore's process, so that process needs a source too; the record names no secret.

### 1.10 The uploader, the fetcher and the channel with the key

The engine plan's §6 sites, at ab72de21:

- **`skyzfsd`'s one constructor** `view_of` (`upload.rs:269`, `ObjectRefStore::new` at `:271`), through `connect` (`:229`) and `views_of` (`:256`): each takes `Option<Arc<LineageKey>>` (from the unlock of §1.4) and builds `ObjectRefStore::expecting`. So `create`'s place, `serve`'s three views (cut, lease, publish), the fetcher (`serve.rs:1380`), the channel's `look` (`serve.rs:1449`), `rebase`, `clone`'s pin and `delete --clone`'s release are sealed where the volume is.
- **`engine_config`** (`upload.rs:169`) takes the `Encryption` (`lib.rs:172`); its callers (`upload.rs:487`, `:1197`, `:1223`; `clone.rs:414`, `:868`; `rebase.rs:110`, `:167`) pass it. The uploader's publish then seals its `SZMN` and SSNP with no other change (`crates/skyzfs-upload/src/remote.rs:535`, M4.5e5). The fetcher's `FetchConfig` (`skyzfs-fetch`) carries it in `engine`.
- **The meter's function** (M4.5e6, #348): `Meter::with_crypto(keys::kind_of, keys::crypto_bytes(&enc))` at `connect` and `views_of` in place of `Meter::new` (`upload.rs:230`, `:257`).
- **Stores used without an engine open** (the lease's `Keeper`, `crates/skyzfs-upload/src/lease.rs:175`; `clone`'s pin; `delete --clone`'s release; node B's rig tools and pins): each compares its refs store's `expectation()` with the volume's before its first request (the engine plan's B2), one function at every site.
- **Errors into `auth_failures` by kind** (§1.12): `RefError::Format(Crypt(Auth(Object)))` and `Format(PlainWhereSealed)` of the refs object, sealed object; `EngineError::Crypt(Auth(Frame))`, frame; `Crypt(Auth(Object))` of a manifest or base, sealed object; a superblock that fails its MAC at step 8, superblock; a commit or node that fails its hash, hash. Today `From<EngineError> for RemoteError` (`crates/skyzfs-upload/src/remote.rs:91` to `:101`) sends all but four variants to `Store`: it gains `RemoteError::Auth(AuthKind)` and `SegmentIdReused` (§1.13).
- **The kill stores** count a segment's `put_if`: `--kill-at-upload put:N` counts `put` of `/seg/` only (`bins/skyzfsd/src/kill.rs:571`, `:741`) and passes `put_if` through (`:892`); `clone/kill.rs:112` the same. On an encrypted volume `put:N` would never fire.

### 1.11 `refs.mark`: the rules, the sticky refusal, `accept-refs`

#### 1.11.1 The file

`refs.mark` in the volume's directory, written as `sb.copy` is, encrypted volumes only **(proposal for the layout)**:

```text
skyzfs-refs-mark 1
volume <ULID>  lineage <ULID>  kcv <32 hex>
seq <u64>  body <64 hex>  head <64 hex>
rows <64 hex>  inflight none|<64 hex>
refused none|<seq> <head 64 hex> <rule 1..4>
```

(one key per line in the file; shown two or three to a line here). The running daemon keeps the same in memory, one copy shared by the three views (§1.10).

#### 1.11.2 The four rules, and where they run

**One version, one GET.** `ObjectRefStore::version` (`object_store.rs:331`) gives `seq` and the body's digest, not head or the rows; three reads would judge three versions. So `skynbd-refs` gains `version_view(vol) -> Option<VersionView { seq, digest, rows: RefsRows }>` from one GET **(proposal)**, `RefsRows` the opened object's refs and meta rows.

**The guard.** `ObjectRefStore` gains an optional `Arc<dyn RefsGuard>`, called in `update_inner` (`object_store.rs:461`) and `update_as` (`:526`) after the version is read and opened (so never on a store error or a tag that fails) and before the PUT, and told the version written once the PUT lands:

```rust
pub trait RefsGuard: Send + Sync {
    /// `moves_head`: the commit this write's ops set head to, if any.
    fn admit(&self, vol: VolumeId, read: &VersionView, moves_head: Option<Hash>)
        -> Result<(), Refused>;
    fn landed(&self, vol: VolumeId, written: &VersionView);
}
```

The guard (in `skyzfs-upload`, with the mark) applies rules 1, 2 and 4, and rule 3 in the running form, the note's own (§6 rule 3: "R's head must be H itself, or the commit it has just made on H"): **head ∈ {H} ∪ H′**, where H′ is the set of commits in flight, every commit this daemon has sent made on H whose outcome it has not seen. A commit's transaction enters its commit into H′ in `admit`, before the PUT (as S′ is recorded before a publish's, §1.11.4), from `moves_head`, once rules 1 to 4 pass on the version it read. H moves to a commit of H′, and H′ empties, when that commit is seen as head: by `landed` (the reply came back), or by any later `admit` reading head at it (the compare-and-swap landed and its reply was lost: a timeout or `RefError::Backend`). Emptying H′ then is safe: every commit of H′ expects head at H, so none can land once head has moved off H. While head is still seen at H, H′ is kept, since a commit whose reply was lost may still land. So a commit whose reply is lost leaves head at C1 ∈ H′, and the next guarded write, the lease's renewal, a reader pin's clean-up or the next commit C2 made on C1, reads C1, accepts it and moves H to C1 (D-T14 (k)). H′ is memory only: a start walks from head to H (below), and a commit of H′ descends from H by one parent. Normally H′ holds one commit; each retry made on H after an unknown outcome adds one (the uploader commits one cut at a time). `landed` moves the mark in memory to the written version (`seq`, digest, head; S where node A's own publish or retire landed). Every write of the three views passes it: the commit's transaction, the lease's take, renewal and release, publishes, retires, reader-pin cleanup (`drop_expired_readers`, `crates/skyzfs-upload/src/remote.rs:377`). Reads (`observe`, `look`, the fetcher) are not guarded: what they read is acted on only through a guarded write.

**At a start** (in the uploader's start, before the lease's first take, `bins/skyzfsd/src/upload.rs:805`): step 8 (§1.4), then `version_view`; rules 1, 2 and 4 on it; rule 3 by the walk: from R's head by parent hashes, each commit read by hash and checked (`Resolver::get_commit`, `lib.rs` engine), to H, at most 256 commits; then the in-flight digest settled (§1.11.4); then the mark written with R and the guard armed with H = R's head. A refusal recorded in the file (§1.5 of the start) skips all of it: no refs read, no upload.

**The lazy writes** (note §6): at most once per lease renewal period and at least every 256 commits, at every orderly stop, and synchronously around a publish or retire (§1.11.4). The write is a blocking file write with two syncs on the uploader's runtime, off the I/O path **(check at code)**: the uploader's runtime is current-thread (`upload.rs:180`), so the write stalls its other work for its syncs; `spawn_blocking` if a test shows a renewal late.

#### 1.11.3 Only an authenticated verdict is recorded (closing ruling, item 1)

| What happened | Verdict | Recorded | Counted |
|---|---|---|---|
| The refs GET fails or times out (`RefError::Backend`) | none: retried with the backoff, nothing acted on | no | the uploader's error, as today |
| This daemon could not make its own write: the refs object it built does not encode or seal (`RefError::Encode`, `crates/skynbd-refs/src/lib.rs:238`, #340's split) | none: nothing was read that could be judged, and nothing was sent | no | the uploader's error; not `auth_failures` |
| The refs object fails its tag, or is SREF v1 where v2 is expected (`RefError::Format`) | none: never taken | no | `auth_failures` (sealed object) |
| A commit GET of the walk fails or times out | none: retried | no | the uploader's error |
| A commit of the walk is not found (Q17) | none: retried | no | `refs_walk_missing` (§1.12); a warning naming the commit and its depth in the walk, at each attempt |
| A commit's PUT of the refs lands and its reply is lost, then head is read at that commit (§1.11.2) | accepted: the commit is in H′ | no | nothing |
| A commit of the walk fails its hash | none: not authentic, nothing concluded | no | `auth_failures` (hash) |
| The version opened and authenticated, and rule 1, 2 or 4 fails on what it holds | refused | yes, with a sync, at once | `refs_replay_refusals` by rule |
| The walk read authentic commits only and met a commit with no parent, or 256 without H | refused (rule 3) | yes | `refs_replay_refusals` (rule 3) |

Uploads and sweeps wait while no verdict is reached, as when the store does not answer. A commit not found is no verdict (Q17, decided): a bucket writer who deletes a commit stops the uploads, which availability does not promise against (note §2), and no refusal is recorded that the operator must clear. So that such a stall is seen, each walk that meets a commit not found adds 1 to `refs_walk_missing` and logs a warning naming the commit, its depth from head and the mark's H; `upload_state` reads "waiting: commit … of the refs walk not found" while it lasts.

#### 1.11.4 The in-flight digest is settled at the start (closing ruling, item 2)

Before a publish's or retire's transaction (`crates/skyzfs-upload/src/remote.rs:535`, `:587`), the uploader computes S′, the rows digest of the rows it read with the transaction's ops applied, and writes the mark with S and S′. Once the outcome is known (landed, refused by its compare, or read again after an unknown outcome), it writes S = the outcome's digest and no S′. A start that finds S′ accepts rows whose digest is S or S′ and, before anything else (no commit, publish, retire or sweep), writes the mark with S = the bucket's digest and no S′ (D-T14 (d), P39). The commits in flight, H′ (§1.11.2), are the same idea for head, kept in memory only: a start's walk from head to H covers them.

#### 1.11.5 The rows digest: `snap/<t>` and `skyzfs/snap/<t>` only (closing ruling, item 3)

BLAKE3 over `"skyzfs/refs-mark/rows/v1"`, then each entry in (kind, name) order: kind 1 for a ref whose name starts `snap/` (value: its commit), kind 2 for a meta row whose key starts `skyzfs/snap/` (`SNAP_ROW_PREFIX`, `crates/skyzfs-upload/src/publish.rs:145`; value: its bytes); each as kind (1 byte) ‖ name length (u32 BE) ‖ name ‖ value length (u32 BE) ‖ value **(proposal)**. A positive list: pins (`RefsObject.pins`), `skyzfs/pin/` (`publish.rs:165`), `skyzfs/basepin/` and `skyzfs/reader/` (`crates/skyzfs-upload/src/gc.rs:55`, `:64`), the cut row `skyzfs/cut` (`crates/skyzfs-upload/src/row.rs:53`), the lease and every other row are left out by construction. A ref's generation is left out **(check at code)**: whether a pin bumps it.

#### 1.11.6 The sticky refusal, and a bounded `cache` volume (closing ruling, item 4)

A refusal is written into the mark with a sync, then the uploader enters a new state, `State::RefsRefused { seq, head, rule }`: no commit, no publish, no retire, no renewal (the lease lapses), no sweep; `serve` goes on serving the pool. A start that finds the record does the same before any read. **On a bounded `cache` volume the writes past the bound must be held, not sent to the reserve**: today a driver that rests for good tells the store that no check is to come (`crates/skyzfs-upload/src/driver.rs:97`, `:801`; `uploader.rs:839` to `:842` for `LeaseLost` and `Stopped`), and then `no_check_to_come` (`crates/skyzfs-local/src/inplace/evict.rs:628`) sends a write past the bound into the reserve (`goes_into_reserve`, `evict.rs:648`) rather than hold it. So `RefsRefused` is not such a rest: the driver keeps `check_pending(true)` and eviction not allowed, the writes are `BoundCheck::Held` as when object storage does not answer, and they run once uploads resume and a committed cut lets eviction free space. That needs the resume in the same serve (§1.11.7, Q8). Plant P-D7 tells the store no check is to come.

#### 1.11.7 `accept-refs`

The note: `skyzfsd accept-refs --dir DIR` is a process of its own that reads a passphrase and runs the KDF, refused with exit 5 while the volume is held; it prints the mark beside the bucket's refs (seq, head, whether head descends from H and by how many commits, the snapshot rows added and removed, by name) and only with `--yes` writes the mark from the bucket's version and clears the refusal. That clears a stopped volume only: held writes in a serving one would wait for a stop, which with held requests ends as after `kill -9` (exit 11, `--stop-limit-s`), and the next serve's take-over.

**Q8 = (b) with proof of the key, decided.** One command, `skyzfsd accept-refs --dir D SOURCE [--slot N] [--yes]`, always a process of its own that reads the passphrase and unlocks `sb.copy` (steps 3 to 5) **in its own process**, under the node's KDF lock, and compares the KCV with `remote`'s; a passphrase that does not open it ends with 19 before any request to the daemon. Then:

- **Not served** (no holder): the note's form. It reads the bucket's refs with its key, prints the mark beside them, and with `--yes` writes the mark and clears the refusal; a volume taken between its look and its write: exit 5.
- **Served**: the volume's daemon holds VK, so the client proves to it that it holds VK too, and the daemon runs no Argon2id (only HKDF and HMAC, as the KCV does). On the channel (as `publish` and `look` are, `bins/skyzfsd/src/cli.rs` `Ask`):
  1. `accept-refs-begin`: the daemon answers a challenge, N, 32 bytes from the operating system's generator, one at a time per volume (a new begin replaces it), valid for 60 s, with what it would accept: the mark (seq, head, the refusal record) and the bucket's version V it read (seq, body digest, head, whether head descends from H and by how many commits, the snapshot rows added and removed, by name). The client prints it; without `--yes` it ends there and writes nothing.
  2. With `--yes`, `accept-refs-answer N V.seq V.digest M`, where M = HMAC-SHA256(K_acc, "skyzfs/accept-refs/v1" ‖ volume id ‖ N ‖ V.seq ‖ V.digest) and K_acc = HKDF(VK, `"skyzfs/accept-refs/v1"`), both new functions of `LineageKey` in `skyzfs-crypt` (`keys.rs`, beside `kcv` `:215`), the check by `ring::hmac::verify` (constant time).
  3. The daemon takes N out **before** it checks anything, so a challenge is answered once, right or wrong. A challenge unknown, used or past its 60 s: refused, exit 1, "ask again". M wrong: refused, nothing written, `accept_refs_refused` + 1 (§1.12), the client exits 19. The bucket's version no longer V: refused, exit 1, "the refs changed: run again". Otherwise the daemon writes the mark from V with a sync, clears the refusal, and the uploader leaves `RefsRefused` at its next turn; held writes complete once a cut commits (§1.11.6).

  So clearing a refusal still needs the passphrase, as the note's process form does: a process of the daemon's user that reaches the socket but cannot read VK (the daemon is not dumpable, §1.5) cannot answer, and a recorded answer is of no use again. D-T14 (l), P-D12, P-D13. **This amends the vetted note**: the sentences are listed in §7, "Amendment to the encryption note, to be re-vetted".

#### 1.11.8 A mark that is not this volume's

`create` and `clone` replace a mark whose volume id, lineage or KCV differ (saying so on standard error) and keep one of their own (a retried create); `serve`, `demote`, `rebase` and `accept-refs` refuse it (exit 2, saying which). `refs.mark` is accepted in a directory given to `create` (§7 item 3).

### 1.12 Status version 32 and its metrics

The note's §7 row says version 31; M4.4 took it (`SKYZST31`, 2328 bytes, `crates/skyzfs-ublk/src/status.rs:474` to `:477`), so **version 32** (the engine plan's §7 item 6; its Q17, the note's fix, is the lead's). Appended after byte 2328, each 8 bytes, each in `status::KINDS` (`status.rs:3532`) and the module docs' table, so that the metrics endpoint (`bins/skyzfsd/src/metrics.rs`, rendered from the status by `exposition`) shows each with no code of its own:

| Key | Kind | What |
|---|---|---|
| `encryption` | gauge | 0 plain, 1 suite 1 |
| `key_id` | gauge | the key id; 0 plain |
| `put_bytes_crypto` | counter | `Figures.put_bytes_crypto` (#348): tag, salt and envelope bytes within `put_bytes_*` |
| `auth_failures_frame`, `_object`, `_superblock`, `_hash` | counter | §1.10's mapping |
| `refs_seq_high` | gauge | the highest `seq` accepted this serve |
| `refs_seq_mark` | gauge | the `seq` in `refs.mark` on disk |
| `refs_replay_refusals_seq`, `_body`, `_head`, `_rows` | counter | refusals by rule (1 to 4) |
| `refs_refused` | gauge | 1 while a refusal is recorded |
| `sb_generation` | gauge | `sb.copy`'s generation |
| `sb_refused` | gauge | 1 where step 8 stopped the uploads (§1.4) **(proposal)** |
| `kdf_unlocked` | gauge | 1 where this start ran its KDF without the node's lock |
| `segment_id_reused` | counter | §1.13 (Q10) |
| `refs_walk_missing` | counter | walks that met a commit not found (§1.11.3, Q17): no verdict, uploads waiting |
| `accept_refs_refused` | counter | `accept-refs` answers refused for a wrong MAC (§1.11.7, Q8) |

Twenty keys, counted one per row above with each row that names several keys counted by its names: `encryption`, `key_id`, `put_bytes_crypto` (3); `auth_failures_*` (4, so 7); `refs_seq_high`, `refs_seq_mark` (9); `refs_replay_refusals_*` (4, so 13); `refs_refused`, `sb_generation`, `sb_refused`, `kdf_unlocked`, `segment_id_reused` (18); `refs_walk_missing`, `accept_refs_refused` (20). 20 × 8 = 160 bytes after version 31's 2328: **2488 bytes in all** (the step's table fixes the order). Version 31 is still read. On a plain volume every key is 0. The uploader's `State` (`crates/skyzfs-upload/src/uploader.rs:234` to `:273`) gains `RefsRefused` and `SbRefused`, each with its words in `upload_state` as `Stopped` has.

### 1.13 `SegmentIdReused`: what the uploader does with it

**Today, on an encrypted volume** (none exists outside tests until M4.5f): `put_segment` returns `EngineError::SegmentIdReused(id)` (`lib.rs:2450`) and keeps the segment first in `sealed_order` with its plaintext (`put_sealed`, `lib.rs:2392` to `:2399`). The uploader maps it to `RemoteError::Store` (`remote.rs:99`, `other =>`). At the read stage (`driver.rs:1152`, `:1191`) the stage stays `Read` and the next step calls `put_sealed` again; at the commit (`driver.rs:1304` to `:1313`) the stage stays `Commit { failed: Some(false) }`, the next step's `observe` finds head unmoved and the engine current, and commits again. Either way the same id is PUT again, the 412 read back whole (up to 8 MiB) and found different, **for ever**, at the backoff's cap of five minutes (`uploader.rs:1131`); the cut never commits, the status says only "object storage: …", and on a bounded `cache` volume the writes reach the bound and are held.

**What can cause it.** Ids come from the operating system (M4.5b), so a second draw of one id is not expected. What does make it: a bucket writer that puts other bytes at `seg/<id>` between a PUT whose reply was lost and its retry, or a fault of this program that seals other plaintext under an id already PUT.

| Option | What | Cost |
|---|---|---|
| (a) As today | retry for ever | the volume never uploads again in this serve, and nothing says why |
| (b) Redo the cut | `RemoteError::SegmentIdReused(id)`; the driver `reset`s the remote (drops the engine and its pending writes, as after a give-up, `driver.rs:1245` to `:1248`) and goes back to `Check` with the cut still held, which is read again into new segments under new ids; counted in `segment_id_reused`. A second reuse in a row on the same cut stops the uploads (`State::Stopped`, as `NoRandomness` does, `uploader.rs:1113`) | one cut read and PUT again; the object at the old id is unreferenced and the sweep deletes it by its age rule |
| (c) Stop at once | `State::Stopped` at the first | a bucket writer stops every upload with one PUT |

**(b), decided (Q10)**. It recovers from the one cause a bucket writer can make, keeps the cut's content (the store still holds it), and stops where the cause is this program's own (a second reuse in a row). D-T15 and P-D6.

### 1.14 The `recover_head` gap, carried from M4.5e6

The lead ruled to leave it (the M4 notes' "M4.5e6: as built", #348); this plan records what it is and adds no code **(Q11)**.

- **What `recover_head` does** (`crates/skynbd-engine/src/maintenance.rs:507`, `recover_head_with` `:524`): `refs_agree(Plain)` (a sealed refs store refused before any request), `plain_volume_first` (`:364`: `sb/0` GET first; an encrypted volume's SSUP v3 is `Encrypted`, an absent `sb/0` `Corrupt`), then head, a listing of `commit/` newer than head, the newest by `epoch` and `flush_seq` adopted by head's compare-and-swap, its last request. It never lists or reads `snap/` (e6's `recover_head_writes_last` pins this).
- **The gap**: on a **plain** volume where a bucket writer has put a sealed SSNP under `snap/`, `recover_head` moves head as it would without it. `rebuild_refs` (`:414`) refuses such a volume before any write (e6), and `Engine::gc` returns `SealedWherePlain` before any delete (e5).
- **Who reaches it**: only SkyNBD's provisioner (`crates/skynbd-api/src/provision.rs:769`, on a serve after a prior owner). `skyzfsd`, the uploader, node B and the agent call neither `recover_head` nor `rebuild_refs` (`skynbdctl`, `bins/skynbdctl/src/main.rs:153`, `:183`, is SkyNBD's). **A SkyZFS plain volume's operator sees nothing**: no SkyZFS command adopts a commit by listing. A SkyNBD operator sees the log line "recovered head from the cadence gap" (`provision.rs:779`) as on any gap, then `skynbdctl` rebuild and the API's gc (`crates/skynbd-api/src/lib.rs:1287`, `:1406`) refuse with `SealedWherePlain` and delete nothing until the object is removed.
- **Why it adds nothing**: a plain volume trusts the bucket (note B1); the same writer can move a plain volume's head by writing `refs` directly.
- **What M4.5f does**: D-T20, a source test like `segment_reads.rs`'s `SEGMENT_KEY_SITES`, that names the only non-test callers of `recover_head`, `recover_head_with` and `rebuild_refs` in the workspace (SkyNBD's three) and fails on a new one, so that SkyZFS cannot start adopting commits by listing unnoticed. M4.5h states the gap for SkyNBD's plain volumes.

## 2. Every place that reads or writes what M4.5f changes

"f*n*" is the step of §6 that changes it; "g" is M4.5g; "—" needs no change.

**`bins/skyzfsd`**

| Place | What | Step |
|---|---|---|
| `remote.rs` (`FIRST_LINE` `:56`, `Remote`, `read`, `write`) | `remote` v2, the expectation | f2 |
| `serve.rs:1043`–`:1094` (`serve`, lock `:1058`) | the start order before the lock (§1.4) | f2 |
| `serve.rs:1165`–`:1188` (`uploads_of`), `:1264`–`:1391` (`fetch_of`), `:1448` (`lookup_of`), `:1558` (`run`) | `remote` read once before the lock and passed in; the key to uploads, fetcher, channel | f2, f3 |
| `serve.rs:3349` (test: `skyzfs-remote 2` refused) | flips: version 2 is read | f2 |
| `upload.rs:169` (`engine_config`), `:229`, `:256`, `:269`–`:273` (`connect`, `views_of`, `view_of`) | the key, `ObjectRefStore::expecting`, the meter's function | f3 |
| `upload.rs:372`–`:406` (`head_of`, `Superblock::decode` `:391`) | `--cache-of-head` of an encrypted volume | f5 |
| `upload.rs:452`–`:509` (`place`), `:553`–`:604` (`found`, `:567`), `:618`–`:654` (`reserve`) | plain create kept; the encrypted create beside it | f5 |
| `upload.rs:782`–`:830` (`Start`, `take` `:805`) | step 8 and the mark's start check before the lease's first take | f3, f4 |
| `upload.rs:903`–`:927` (`Uploads::new`), `:1181`–`:1230` (`maker_publishing`, `maker`), `:1576` (`Uploader::new`) | the key and the guard through | f3, f4 |
| `upload.rs:1349`, `:1468` (`shown_of`, `bytes_shown`) | status v32's keys | f3 |
| `commands.rs:572`–`:670` (`create`, `create_with` `:592`) | options, order of §1.6 | f5 |
| `commands.rs:677`–`:700` (`clone_placed`, `clone_with` `:690`), `:876` (`delete_clone`) | sources, `sb.copy`, `remote` v2, the mark replaced | f7 |
| `clone.rs:278` (`place`), `:351`, `:407`, `:414`, `:460`–`:501`, `:595`–`:620` (`checked_manifest`), `:636` (`pin`), `:772`–`:808`, `:868`, `:908`–`:950` (`place_within`) | unlock outside the limit; sealed reads; the `SZMN` opened against its row | f7 |
| `clone/delete.rs:356`, `:556`, `:984`–`:999` | sealed `base`, sealed stores | f7 |
| `demote.rs:104`, `:203`–`:214`; `rebase.rs:91`–`:120`, `:165`–`:167`, `:233`–`:235`, `:301`, `:442` | the key; the mark's check, read only | f7 |
| `kill.rs:571`, `:741`, `:892`; `clone/kill.rs:112`, `:163` (`StepRefs`) | `put_if` of a segment counted; `StepRefs` forwards `expectation()` (since e1) | f3 |
| `cli.rs:896`–`:989` (`Exit`: `DoesNotOpen` = 19), `:162` (`USAGE`), `:1032` (`Create`), `:1064` (`Cloning`), `:1094` (`Deleting`), `:1109` (`Serve`), `:1699` (`Rebasing`), `:1728` (`Demoting`), `:1752` (`Command`) | sources, `--slot`, `--kdf-lock-dir`, `--kdf-lock-wait-s`; `Key`, `AcceptRefs` | f2, f4 to f7 |
| `main.rs:40`–`:120` (dispatch) | the new commands | f4, f6 |
| `metrics.rs` | — (renders the status) | — |

**`crates/skyzfs-upload`** (f3, f4): `remote.rs:91`–`:101` (`From<EngineError>`, new variants), `:377` (`drop_expired_readers`, through the guard), `:535` (`publish`) and `:587` (`retire`) (S′ around each transaction); `driver.rs:1149`–`:1201` (`read`), `:1217`–`:1315` (`commit`): `SegmentIdReused` redone; `driver.rs:790`, `:801` (`check_pending`): unchanged by a refusal; `uploader.rs:234`–`:273` (`State`), `:827`–`:842` (`turn`), `:1113` (`NoRandomness`'s stop); `lease.rs:175` (`Keeper::new`: the expectation compared); new `mark.rs` (the file, the rules, `RefsGuard`, the walk, the rows digest).

**`crates/skynbd-refs`** (f4): `object_store.rs:288` (`RefsVersion`), `:331` (`version`; `version_view` beside it), `:461` (`update_inner`), `:526` (`update_as`): the guard; `lib.rs` (`RefStore`): none (the guard is the object store's).

**`crates/skyzfs-crypt`** (f1): `lib.rs:51` (`forbid` to `deny` and one `allow`), new `secret.rs`; `keys.rs:72` (`VolumeKey` on a secret page), `slots.rs:173` (`Passphrase` the same). (f4): `keys.rs`, beside `kcv` (`:215`): `accept_refs_mac` and its constant-time check (§1.11.7).

**`crates/skyzfs-ublk`** (f3): `status.rs:474`–`:487` (version 32, 31 still read), the module docs' table, `KINDS` (`:3532`).

**`bins/skyzfs-nodeb`** (f8): `main.rs:271`–`:311` (`parse`), `:419`–`:430` (`open`), `:443` (`engine_config`), `:462`, `:494` (`put`), `:842`–`:883` (`snap_row_lines`), `:1832`–`:1861` (`clone_of_lines`), `:1918`–`:1920` (`decode_refs_lines`), `:1955`–`:1990` (dispatch); `audit.rs:208` (`rows_lines`); `map.rs:261`; `pin.rs` (through `open`'s store).

**`crates/skyzfs-agent`** (f9): `program.rs:490`–`:573` (the `exit` module: `DOES_NOT_OPEN` = 19), `:727` (`USAGE`), `:1110`–`:1210` (`restore`); `program/rebase.rs:421`–`:432` (`exit_of`: 19 passed through), `:498`; `restore.rs:100` ("Exit codes"), `restore/command.rs:362` (`exit_of`: `Error::DoesNotOpen`); `restore/system.rs:202` (`serve_args`), `:1271`–`:1300` (`make_clone`), `:1341`–`:1347` (serve's spawn, stdin), `:2052` (undo's delete); `host.rs:294`–`:310` (`run`, stdin's copy).

**SkyNBD** (no change; D-T20 pins the callers): `crates/skynbd-api/src/provision.rs:769`; `bins/skynbdctl/src/main.rs:153`, `:183`.

## 3. Dependencies, and the Q1 exception

#330's Q1 recorded `skynbd-format → skyzfs-crypt` as a deliberate exception to CLAUDE.md's "new code goes in crates named `skyzfs-*`"; #337 (the engine plan's §3, Q2) added `skynbd-engine → skyzfs-crypt` and `skynbd-refs → skyzfs-crypt` the same way. M4.5f adds **no edge from a `skynbd-*` crate to a `skyzfs-*` one**: the guard (§1.11.2) is a trait in `skynbd-refs` with its implementation in `skyzfs-upload`, and `VersionView` holds `skynbd-format`'s rows. The edges it adds:

| Edge | Why | Kind |
|---|---|---|
| new crate `skyzfs-keys` → `skyzfs-crypt`, `skynbd-format`, `skynbd-types`, `rustix`, `zeroize` | the sources, the KDF lock, the unlock wrapper, `sb.copy` and the recovery file **(proposal, Q1)** | new crate, `skyzfs-*` |
| `skyzfsd`, `skyzfs-nodeb`, `skyzfs-agent` → `skyzfs-keys` | each reads a source; the agent reads one to pipe it | `skyzfs-*` to `skyzfs-*` |
| `skyzfsd` → `skyzfs-crypt` (direct) | `LineageKey`, `Expectation`, `SlotChoice` in its types | already in its closure through `skynbd-format` |
| `skyzfs-crypt` → `rustix` (Linux), and one `unsafe` module | §1.5, `MADV_DONTDUMP` (Q2) | new external dependency of the crate; `rustix` is in `Cargo.lock` through `skyzfs-agent` |

Each `Cargo.toml` that gains an edge says why in a comment naming this plan, as the engine plan's did; the M4 notes' "M4.5f: as built" records them. The agent gains `skyzfs-crypt` and `skynbd-format` in its closure through `skyzfs-keys`: every rig that builds the agent builds `skyzfsd` too (`tests/kernel/test_rig_paths.py`, `AGENT_ROOTS`), so no rig's list grows for that.

## 4. The rigs' path lists (`rig_paths.py`, `cut_plan.UPLOAD_PATHS`)

`tests/kernel/test_rig_paths.py` (`PINNED`, `NOT_PINNED`) and `tests/kernel/test_cut_plan.py` compute each pinned rig's closure from the manifests (`rig_paths.closure`) and fail on a crate a rig's `pull_request.paths` misses. A new crate under `skyzfsd`, `skyzfs-nodeb` or the agent is therefore red on CI until it is in:

- `.github/workflows/skyzfs-publish-rig.yml`, `skyzfs-eff-rig.yml` (`DAEMON_ROOTS`), `skyzfs-nodeb-rig.yml` (node B), `skyzfs-agent-rig.yml`, `skyzfs-restore-rig.yml`, `skyzfs-cache-rig.yml` (`AGENT_ROOTS`);
- `tests/kernel/cut_plan.py`'s `UPLOAD_PATHS` (`:33`) and `skyzfs-cut-daemon.yml`'s list.

**The narrow rigs** (`NOT_PINNED`: daemon, replay, control, sweep): their lists are by subject. `serve`'s start now runs `skyzfs-keys` before it locks memory and serves (§1.4), which is the daemon rig's and the replay rig's subject **(proposal, Q18)**: add `crates/skyzfs-keys/**` to `skyzfs-daemon-rig.yml` and `skyzfs-replay-rig.yml` too, and CLAUDE.md's lists of those two rigs (the lead's).

`test_rig_paths.py` does not require a listed path to exist, so **step f0 adds the paths before the crate** (as e0 did, #338), with the test's own control: a copy of each list without the new path fails once the crate is in a closure. These are `tests/kernel/` and workflow files, which the testing session owns; e0's precedent (the lead left it with coding, testing's reviewer judging the paths) is Q18's default. **Wiring through `ObjectRefStore::expecting`**: node B, which every rig drives, builds its one store at `open` (§1.9); the rigs pass `--passphrase-file` or `--plain` on its command line (§6.3), not in code.

## 5. Tests and plants

### 5.1 Tests (red before their code)

D-T numbers are this plan's, mapped to the note's §9.1. Unit tests under each crate's `src/tests/` on a current-thread runtime each (the engine plan's Q15), with `MemoryStore`, `FaultStore`, a recording store and a counting KDF stub (`Counting`, `crates/skyzfs-crypt/src/tests/mod.rs:140`); the daemon's in-process tests drive `serve`'s start through an injected `lock_all_memory` and a recorded order of events.

| Test | What it pins | Note | Step |
|---|---|---|---|
| **D-T1** `a_passphrase_is_read_once_and_sized_once` | each source; a file's type, owner, mode and link refused; a file that grows during the read refused; stdin past 4 KiB refused; the buffer's capacity and pointer unchanged by the read; one `\n` (and `\r\n`) stripped, a second kept; empty after the strip refused **before** the KDF lock, `sb.copy`, `sb/0` or any request (0 KDF runs, 0 requests, no lock file opened); a file of `\n` refused | §4.1, carried item 2; #331 item 2 | f1 |
| **D-T2** `the_unlock_tries_the_slots_it_is_told` | `Each`: ceiling slots at 0 to 6 and the passphrase's at 7, eight KDFs; `--slot 7`, one; a recovery file, its position only; `--slot` and the file disagreeing refused; every failure the same words and exit 19 (`skyzfsd`, `skyzfs-nodeb`) | 6 (daemon half) | f1, f8, f9 |
| **D-T3** `one_kdf_at_a_time_on_a_node` | two openers of one lock file wait in turn; the directory 0700 and file 0600 made; a link, a group bit, another owner refused (exit 2); a waiter names the holder and is refused at its limit; no directory to be made: unlocked, the warning, `kdf_unlocked` 1 | 16 (lock), Q5 | f1, f2 |
| **D-T4** `remote_v2_pins_the_expectation` | v2 written and read; v1 read as `encryption none`; each malformed line refused; an id not its name's refused, as today | §4.1 | f2 |
| **D-T5** `serve_unlocks_before_it_locks_memory` | the order of §1.4 recorded: not dumpable, `remote`, passphrase, `sb.copy`, KDF, lock released, `lock_all_memory`, lease; no KDF after the lock; a `sb.copy` that does not open: exit 19, nothing locked, no request; no `sb.copy` and no answer: refused, or served with no uploader with `--serve-without-upload` | 7 (daemon half) | f2 |
| **D-T6** `step_8_runs_no_kdf` | `sb/0` equal: nothing; a slot added elsewhere (generation + 1): taken, `sb.copy` replaced, `sb_generation` follows; a ceiling slot planted: taken by its MAC, 0 KDF runs; a lower generation, another VK's, a v2: `sb_refused` 1, no commit, the pool served; a store error: nothing recorded, retried | 7 | f3 |
| **D-T7** `downgrades_are_refused` | node A, `remote` v2: `sb/0` v2 or `refs` SREF v1 refused; `remote` v1 and an SSUP v3: refused; node B with a passphrase on a plain volume refused, `--plain` reads, neither: exit 2 with no request | 10 (daemon and node B halves) | f2, f8 |
| **D-T8** `not_dumpable_not_dumped` | `PR_GET_DUMPABLE` 0 after each command's first step (an in-process call per entry function); a test-hooks build paused after its read (`--pause-after-unlock FILE`, Q16): `/proc/<pid>/status` owned by root seen from the test's user, still readable (as `stat`, `comm`, `cmdline`), and `fd/`, `io`, `environ`, `smaps` refused to it (§1.5's table of readers); `/proc/self/smaps` marks the secret page `dd` | 16 | f1, f2 |
| **D-T9** `secrets_are_nowhere` | a captured `tracing` subscriber at trace, the status file, the metrics text and standard output and error of a create, a serve with uploads, a slot change and each refusal of steps 3 to 5: none of VK, a derived key, the passphrase, its length, a slot's check or wrapped key, as bytes, hex or base32 | 16 | f2, f3, f5, f6 |
| **D-T10** `the_agent_hands_no_secret_to_an_environment` | a stand-in `skyzfsd` (a script that records its argv, environment and stdin): no passphrase in any argv or environment, an env source's name removed; a file source passed by path; stdin and env sources piped to each child; `--slot` and `--plain` passed to `clone`, `serve`, `delete --clone` and `rebase`. **The exit mapping (§1.2)**: a stand-in `skyzfsd rebase` that exits 19 (a wrong passphrase): the agent's `rebase` exits 19 (`DOES_NOT_OPEN`, "the passphrase does not open this volume"), not 16 (`NO_STOP`, "nothing to rebase") or 12 (`MOVED`); one that exits 12: still 16; a stand-in `clone` or `serve` that exits 19 in a restore or browse: 19, and the undo runs as after any error | 16, P16 | f9 |
| **D-T11** `create_is_encrypted_by_default` | neither choice: exit 2, nothing read (f10); a source: SSUP v3 in the bucket, `sb.copy` equal, the recovery file 0400 with S and position 1, `remote` v2, `refs.mark`; `--no-encryption`: today's requests and bytes, `remote` v2 `encryption none`; `--generate-passphrase-file`; encryption options without `--endpoint` refused | §7, Q6 of the note | f5, f10 |
| **D-T12** `create_race_and_retry` | `FaultStore` interleavings: two creates with one passphrase and with two, one VK, the loser refused with the same words in both and its files removed after their read-back; cut off after its local files and before the PUT, retried: the file's S PUT, no second VK (the KCV the file's); cut off after the PUT: goes on; retried after another won: refused, files removed; a damaged recovery file: refused and left; `O_EXCL` | 8 (daemon half) | f5 |
| **D-T13** `slot_changes` | `key add`, `remove`, `change`, `restore-header`: the KCV compared before the PUT; a concurrent change loses `IfMatch`; `sb.copy` after the PUT; generation + 1; fresh salt and default parameters; positions kept byte for byte; the last slot refused; restore-header takes `sb.copy` over the recovery file, writes generation 4 from the recovery file with `--generation 3`, says the slots revert | 9 | f6 |
| **D-T14** `the_refs_mark` | the note's test 17, (a) to (j), at the start, the commit and the renewal (the sweep's are M4.5g's), and this plan's (k) and (l): (a) below the mark, running and after a restart from the file; (b) a fork pushed past the mark by a stand-in node B's pin and renewals; (c) the same `seq` with another body; (d) an undone publish and retire refused; a kill between S′ and the transaction accepted at the restart whether it landed or not, and **settled**: the mark holds the bucket's outcome and no S′ before any commit, and a replay to the other outcome refused; (e) sticky across later versions and `kill -9`, until `accept-refs --yes`; `accept-refs` without `--yes` writes nothing; held by a holder that does not answer the channel: exit 5; (f) the pool served during a refusal, no commit, renewal or publish; on a bounded `cache` volume at its bound, writes held (not into the reserve), the volume not failed, completed after `accept-refs --yes` on the channel and the next committed cut; (g) a mark of another volume or lineage replaced by `create` and `clone`, refused by `serve` (exit 2); (h) 200 commits since the mark accepted (200 commit GETs), 257 or another branch refused; (i) a store error and a timeout on the refs GET and on a commit GET of the walk, a commit not found: nothing recorded, retried, accepted once the store answers; a tag that fails: `auth_failures`, nothing recorded; a rule failing in the same run: recorded; (j) node B's pin, renewals and release, `clone`'s pin and `delete --clone`'s release accepted (`refs_replay_refusals` 0); (k) **a commit's reply lost**: a `FaultStore` that applies a commit's compare-and-swap of the refs and answers a timeout, then the lease's renewal, a reader pin's clean-up and the next commit made on the lost one accepted, H moved to it (`refs_replay_refusals` 0, `refs_refused` 0, `refs.mark` with no refusal); the same with the compare-and-swap not applied, the commit made again on H and landed: accepted; a commit of H′ that lands late, after a read saw head at H: accepted; (l) **`accept-refs` proves the key** on a serving daemon: the right passphrase clears the refusal with 0 Argon2id runs in the daemon (counting KDF stub); an answer under another volume's VK (a wrong key's MAC): refused, nothing written, `accept_refs_refused` 1, the client exits 19; the right answer sent twice (a replayed challenge answer): the second refused, exit 1; an answer after 60 s, or to a challenge a later begin replaced: refused; the bucket's version moved between begin and answer: refused; a passphrase that does not open `sb.copy`: 19 before any request on the channel | 17 | f4 |
| **D-T15** `a_reused_segment_id_redoes_the_cut` | a store that answers the first `put_if` of a segment with other bytes there and 412: the cut redone under new ids and committed, `segment_id_reused` 1; the same on the redo: uploads stopped with their words; a plain volume: unchanged | §3.3 | f3 |
| **D-T16** `every_store_agrees_with_its_volume` | with a recording store: `Keeper`, `clone`'s pin, `delete --clone`'s release, node B's rig tools and reader pins, each given a store of the other expectation: refused before any request | engine plan B2 | f3, f7, f8 |
| **D-T17** `status_v32` | the layout (20 keys, 2488 bytes), 31 still read, every key in `KINDS` and the docs' table, the exposition shows each; 0 on a plain volume; `auth_failures` by kind from each error of §1.10, and none from `RefError::Encode`; `refs_walk_missing` 1 per walk that meets a commit not found, with its warning naming the commit and `upload_state`'s words, and `refs_refused` 0; `accept_refs_refused` from D-T14 (l) | §7 | f3 |
| **D-T18** `clones_and_tools_take_the_key` | an encrypted clone made (unlock outside the limit: a stub KDF slower than the limit still clones), its `sb.copy`, `remote` v2 and mark; a sealed manifest opened and checked against its row, one of another length or hash refused; `delete --clone`, `demote` and `rebase` with the key; `demote` and `rebase` on a replayed head refused by the mark | — | f7 |
| **D-T19** `node_b_reads_an_encrypted_volume` | in-process on `MemoryStore`: `put` encrypted, `get`, `map`, `rows`, `snap-row`'s manifest line, `decode-refs`, `clone-of`, a reader's pin; `--plain` on it refused | 10, §4.2 | f8 |
| **D-T20** `no_skyzfs_program_adopts_commits_by_listing` | the workspace's **non-test** callers of `recover_head`, `recover_head_with` and `rebuild_refs` are SkyNBD's three (§1.14); a new one fails it. Not counted: the definitions (`maintenance.rs`) and every file under a `tests/` directory or a `src/tests/` module, which call them on purpose (`crates/skynbd-engine/tests/gc_fsck.rs`, `epoch_fence.rs`, `cadence_recovery.rs`, `read_fanout.rs`; `crates/skynbd-engine/src/tests/rebuild.rs`, `refusals.rs`; `crates/skynbd-api/tests/catalog.rs`) | §1.14 | f3 |
| **D-T21** `the_kill_hooks_count_conditional_segment_puts` | `--kill-at-upload put:N` fires on an encrypted volume at the Nth segment `put_if` that lands | — | f3 |

The plain half of every row is today's tests, unchanged: every existing test of `skyzfsd`, `skyzfs-upload`, `skyzfs-nodeb` and `skyzfs-agent` runs on plain volumes and must pass with only the options a plain volume now needs (`--no-encryption`, `--plain`) added, in f10 and not before.

### 5.2 Plants

The note's plants that are M4.5f's (the engine plan's §5.2: P10, P16, P23's daemon half, P24 to P40; and P5, P8 and P9 in their daemon halves), and this plan's **P-D1 to P-D13**. Each is one mutation behind a `cfg(test)` thread-local or, for the binaries' rigs, the test-hooks `--plant` (a default build refuses it), with a meta-test per crate requiring each named test to fail with the failure it names: `skyzfs-keys`'s for P37, P-D1, P-D2 and P-D4; `skyzfs-upload`'s for the plants in its code (the mark's P27, P30 to P33, P38 to P40 and P-D11 to P-D13, in `mark.rs`; the driver's P-D6 and P-D7); `skyzfsd`'s for the rest of its steps; the agent's for P16.

| Plant | What it breaks | Caught by | Step |
|---|---|---|---|
| P5 `act-before-mac` (daemon half) | `serve` takes `sb.copy`'s size before its MAC | D-T5 | f2 |
| P8 `trust-bucket-scheme` (daemon half) | the expectation taken from `sb/0`, not `remote` | D-T7 | f2 |
| P9 `unconditional-sb` (daemon half) | `create` PUTs `sb/0` with `put` | D-T12 | f5 |
| P10 `no-kcv-check` | `key add` PUTs without the KCV compare | D-T13 | f6 |
| P16 `env-to-child` | the agent hands the passphrase to a child's environment | D-T10 | f9 |
| P23 `slot-renumber` (daemon half) | `key remove` compacts the positions | D-T13 | f6 |
| P24 `create-loser-keeps-file` | a refused create leaves its files | D-T12 | f5 |
| P25 `create-retry-new-vk` | a retry draws a new VK | D-T12 | f5 |
| P26 `kdf-in-step-8` | step 8 opens a slot through the KDF | D-T6 | f3 |
| P27 `mark-memory-only` | `refs.mark` never written | D-T14 (a) | f4 |
| P28 `sb-older-accepted` | step 8 takes a lower generation | D-T6 | f3 |
| P29 `secret-in-log` | the passphrase's length logged | D-T9 | f2 |
| P30 `mark-seq-only` | rule 3 skipped | D-T14 (b) | f4 |
| P31 `mark-same-seq-any-body` | rule 2 skipped | D-T14 (c) | f4 |
| P32 `mark-no-rows` | rule 4 skipped | D-T14 (d) | f4 |
| P33 `refusal-not-sticky` | the refusal held in memory only | D-T14 (e) | f4 |
| P34 `refusal-stops-serve` | a refusal ends `serve` | D-T14 (f) | f4 |
| P35 `mark-foreign-kept` | `create` and `clone` keep another volume's mark | D-T14 (g) | f4, f5 |
| P36 `restore-header-gen-1` | the recovery file's S put back as it is | D-T13 | f6 |
| P37 `kdf-lock-open` | the lock file 0644 and opened without `O_NOFOLLOW` | D-T3 | f1 |
| P38 `refusal-on-store-error` | a store error or timeout recorded as a refusal | D-T14 (i) | f4 |
| P39 `inflight-not-settled` | the start leaves S′ in the mark | D-T14 (d) | f4 |
| P40 `rows-digest-has-pins` | the rows digest covers pins and `skyzfs/pin/` | D-T14 (j) | f4 |
| P-D1 `passphrase-vec-grows` | a source read with `read_to_end` into a growing `Vec` | D-T1 (capacity changed) | f1 |
| P-D2 `empty-before-strip` | the empty check before the newline's strip | D-T1 (a file of `\n` unlocks a stub slot) | f1 |
| P-D3 `kdf-after-lock` | `serve` locks memory before its KDF | D-T5 | f2 |
| P-D4 `slot-hint-ignored` | `--slot N` read and `Each` used | D-T2 (eight KDFs) | f1 |
| P-D5 `plain-view` | `view_of` keeps `ObjectRefStore::new` | D-T16, D-T7 | f3 |
| P-D6 `reused-id-retried` | the driver keeps its engine after `SegmentIdReused` | D-T15 | f3 |
| P-D7 `refusal-says-no-check` | a refusal tells the store no check is to come | D-T14 (f: the writes go into the reserve) | f4 |
| P-D8 `create-place-first` | `create` PUTs `sb/0` before it writes `sb.copy` | D-T12 (a kill after the PUT leaves no file to retry from) | f5 |
| P-D9 `manifest-unchecked` | `clone` takes an opened `SZMN` without its row's length and hash | D-T18 | f7 |
| P-D10 `dumpable-left` | `key add` does not clear `PR_SET_DUMPABLE` | D-T8 | f6 |
| P-D11 `inflight-commit-not-accepted` | the running rule 3 accepts head = H only: no commit is entered into H′ before its PUT | D-T14 (k): the renewal after the lost reply refused by rule 3, `refs_replay_refusals_head` 1 and a refusal recorded in `refs.mark` | f4 |
| P-D12 `accept-mac-unchecked` | the daemon writes the mark on an `accept-refs` answer without checking its MAC | D-T14 (l): the wrong key's answer clears the refusal, `accept_refs_refused` 0 | f4 |
| P-D13 `accept-challenge-reused` | the daemon keeps a challenge after its answer | D-T14 (l): the replayed answer accepted a second time | f4 |

## 6. Build order, sizes, and what each step needs

Each step is one pull request of two commits, as e1 to e6 were: its tests and the plants' meta-test, red (new functions whose bodies say "not built", so that the workspace builds and clippy passes), then the code and the plants. Gates per step: `rustup update stable`; `cargo fmt`; `cargo clippy --workspace --all-targets -D warnings` plain and with `skyzfsd/test-hooks`, `skyzfs-ublk-sys/control-test-program` and `skyzfs-agent-cli/test-hooks`; `cargo test --workspace` plain and with the same features; `cargo check -p skynbd-engine --tests --target x86_64-pc-windows-gnu`, and `-p skyzfs-crypt` and `-p skyzfs-keys` for Windows too (the secret page is Linux only, a no-op elsewhere, design goal of native clients). Rigs: every step touches `skyzfsd` or a crate of its closure and starts the pinned rigs; their verdicts must not change until f10, since every rig still runs plain volumes.

| Step | What | Tests, plants | Lines | Needs |
|---|---|---|---|---|
| **f0** | The new crate's path in every pinned rig's list, `UPLOAD_PATHS` and `skyzfs-cut-daemon.yml`, and (Q18) the daemon and replay rigs' lists; the test's control | the existing `test_rig_paths.py`, `test_cut_plan.py` | ~80 | — |
| **f1** | `skyzfs-crypt`'s secret page (Q2); the crate `skyzfs-keys`: sources (§1.1), KDF lock (§1.2), the unlock wrapper (`SlotChoice`, the recovery file's position), the recovery file's format, the atomic file writer, not dumpable | D-T1, D-T2 (crate half), D-T3, D-T8 (crate half); P37, P-D1, P-D2, P-D4 | ~1,000 | f0, #348 merged |
| **f2** | `serve`'s start (§1.4 steps 1 to 7): `remote` v2, `sb.copy`, the unlock before `lock_all_memory`, not dumpable, `kdf_unlocked`; `--kdf-lock-dir`, `--kdf-lock-wait-s`, `--slot`, the sources on `serve` | D-T3 (serve), D-T4, D-T5, D-T7 (node A), D-T8, D-T9 (serve); P5, P8, P29, P-D3 | ~900 | f1 |
| **f3** | The uploader with the key: `view_of` sealed, `engine_config`, the meter's function, the expectation checks, step 8, `auth_failures`, `SegmentIdReused` redone, the kill stores' `put_if`; **status version 32** with all of §1.12's keys (the `refs_*` keys 0 until f4); D-T20 | D-T6, D-T9 (uploads), D-T15, D-T16 (daemon), D-T17, D-T20, D-T21; P26, P28, P-D5, P-D6 | ~1,000 | f2 |
| **f4** | `refs.mark`: `version_view` and `RefsGuard` in `skynbd-refs`; the file, the rules, the walk, the rows digest, S′ and its settling, the commits in flight H′, the sticky refusal, `RefsRefused` with writes held, `accept-refs` (the unlock in its own process; on the channel with proof of the key, or alone; `accept_refs_mac` in `skyzfs-crypt`), the mark of another volume | D-T14 (with (k) and (l)); P27, P30 to P35, P38 to P40, P-D7, P-D11 to P-D13 | ~1,550 | f3 |
| **f5** | The encrypted `create`: options (the refusal of neither held for f10), the recovery file, the race's refusal, the retry, `--generate-passphrase-file`, `--cache-of-head` | D-T9 (create), D-T11, D-T12; P9, P24, P25, P35 (create), P-D8 | ~800 | f4 |
| **f6** | `key add`, `remove`, `change`, `restore-header` | D-T9 (slot change), D-T13; P10, P23, P36, P-D10 | ~700 | f5 |
| **f7** | `clone`, `delete --clone`, `demote`, `rebase` with the key; the `SZMN` opened against its row; the mark checked by `demote` and `rebase` | D-T16 (clone, delete), D-T18; P-D9 | ~600 | f4 |
| **f8** | `skyzfs-nodeb`: `--passphrase-file`, `--plain`, `--slot`; sealed `open`, raw decodes, `snap_row_lines`, `clone_of_lines`, encrypted `put` | D-T2 (node B), D-T7 (node B), D-T16 (node B), D-T19 | ~600 | f3 (f2's sources) |
| **f9** | The agent: sources, `--plain`, `--slot` on restore, browse and rebase; the children (§1.9); `host.rs`'s stdin cleared | D-T2 (agent), D-T10; P16 | ~450 | f7 |
| **f10** | The switch: `create --endpoint` with neither choice, node B and the agent with neither `--plain` nor a source, refused (exit 2) | D-T7, D-T11 (their "neither" rows) | ~80, and testing's rig changes | f5, f8, f9, and M4.5T1's rigs passing explicit choices |

f8 needs only f3 and can run beside f4 to f7 on its own branch (`skyzfs-coding-m4.5f8`, CLAUDE.md's rule for a second open pull request); the default is one after the other. **f10 waits for testing**: at ab72de21, 30 scripts under `tests/kernel` and `tests/bench` give `--endpoint` and 38 run node B; each must give `--no-encryption`, `--plain` or a source before the refusal lands, or every rig fails at its first create (Q15).

### 6.1 Before f10

Until f10, `create --endpoint` with neither choice makes a plain volume and says on standard error that a later version refuses it; node B and the agent with neither read plain. Both are a step's state, not a release's.

### 6.2 What M4.5g takes from it

`RefsGuard` and the mark's `check(view)` for the sweep's check of the version it reads its roots from (rules 1 to 4, the authenticated-verdict table of §1.11.3); the mark's write before a sweep's first delete (`mark.rs`'s writer); the settling of S′ at the start, done before any sweep; `RemoteError::Auth` and `auth_failures` by kind for the sweep's give-up; the rows digest function (P40's sweep half); `refs_refused` stopping sweeps (already, with uploads).

### 6.3 What M4.5T1 and M4.5T2 take from it (interfaces only)

- **Command lines**: `skyzfsd create … (--passphrase-file P | --passphrase-env N | --passphrase-stdin | --generate-passphrase-file P | --no-encryption) (--recovery-key-file P | --no-recovery-key)`; `serve`, `clone`, `delete --clone`, `demote`, `rebase` with a source, `--recovery-key-file`, `--slot N`, `--kdf-lock-dir D`, `--kdf-lock-wait-s S`; `skyzfsd accept-refs --dir D SOURCE [--slot N] [--yes]` (always unlocks in its own process under the KDF lock; served: proves the key to the daemon on its channel; not served: writes the mark itself, §1.11.7); `skyzfsd key add|remove|change|restore-header` (§1.7); `skyzfs-nodeb … (--passphrase-file P | --plain) [--slot N]`; `skyzfs-agent restore|browse|rebase … (source | --plain) [--slot N]`.
- **Exit statuses**: 2 usage, a source refused, an empty passphrase, neither choice, a foreign mark, the lock refused; **19 the passphrase does not open** (Q7), from `skyzfsd`, `skyzfs-nodeb` and the agent alike (the agent's `DOES_NOT_OPEN`), and from `accept-refs` when the daemon refuses its proof; **20 refs refused by `refs.mark`** (`demote` and `rebase` of an encrypted volume on a replayed head, the refusal recorded until `accept-refs`, nothing done; the review of #361, step f7); 12 stays `skyzfsd rebase`'s nothing to rebase (the agent's 16); 5 `accept-refs` on a volume held by a holder that does not answer the channel; 1 store errors, a create's name taken, a KDF that could not run, an `accept-refs` challenge used, expired or of a version that moved; 10 and 11 as today.
- **Files** in the volume's directory: `remote` v2, `sb.copy`, `refs.mark` (§1.11.1); the recovery file (§1.6).
- **Status keys** (§1.12) and the uploader's states `refs_refused` and `sb_refused`, with words in `upload_state`; `refs_walk_missing` for a stall on a commit not found (Q17).
- **Test hooks** for the rigs **(proposal, Q16)**: `create --slot-params floor` (slots at the floor, a few hundred ms each, so that rigs do not pay 256 MiB and a second per unlock); `--kill-at-create sbcopy|recovery|put|reserved` and `--kill-at-mark inflight|settled|lazy`; `--pause-after-unlock FILE` (D-T8 and the root-only `/proc` checks).
- **For the replayed-refs rig**: an older refs object is put back with any S3 client (node B's `bucket` lists, MinIO's `mc cp` copies); the stand-in node B's pins and renewals come from `skyzfs-nodeb get` with a source.
- **M4.5T2**: a daemon that is not dumpable is traced or recorded only by root: `TB_SYSCALLS` and `TB_PERF_RECORD` (`tests/bench/topology-bench.sh`) run as root, and an empty trace is an error of the row; the KDF's peak is before `lock_all_memory` and under the KDF lock, one per node; `put_bytes_crypto` in the status for the ratio in plaintext; the efficiency harness's `skyzfs-nodeb get --commit` takes a source.

### 6.4 The four items of the lead's closing ruling on #318's vet

Carried here as the engine plan's §6 named them: (1) only an authenticated verdict is recorded: §1.11.3, D-T14 (i), P38 (M4.5g the sweep's half); (2) the in-flight digest settled at the start: §1.11.4, D-T14 (d), P39; (3) the rows digest only `snap/<t>` and `skyzfs/snap/<t>`: §1.11.5, D-T14 (j), P40 (M4.5g the sweep's half); (4) a bounded `cache` volume's writes held during a refusal: §1.11.6, D-T14 (f), P-D7 (this plan's own plant, where the note needed none), and M4.5T1's replayed-refs rig.

## 7. Where the note and the code disagree, and risks

1. **Status version.** The note's §7 and its M4.5f row say version 31; `SKYZST31` is M4.4's (`crates/skyzfs-ublk/src/status.rs:474`). Version 32 here (the engine plan's §7 item 6); the note's two sentences that say 31 are in the amendment below (the engine plan's Q17).
2. **The read of `remote` is after the lock today.** `serve` locks memory at `serve.rs:1058` and reads `remote` in `run` (`serve.rs:1166`, `:1370`); note §5 step 2 requires the passphrase, and so `remote`, before it (§1.4).
3. **`create` places in object storage first.** `create_with` (`commands.rs:592`) calls `place` before any local file, and refuses a directory holding anything outside `CREATE_LEFTOVERS` (`crates/skyzfs-local/src/store.rs:36`), removing leftovers. Note B2 writes `sb.copy` and the recovery file before the `sb/0` PUT, and the retry reads `sb.copy` from the directory: the order changes and `sb.copy` and `refs.mark` are accepted, not removed (§1.6).
4. **`demote` and `rebase` write no refs.** The note §6 lists them among "every `skyzfsd` command that writes this volume's refs from its directory"; they only read (`rebase.rs:101`, `demote.rs:211`), and act on head. This plan has them check the mark read only (§1.8, Q9).
5. **`accept-refs` and writes held at the bound.** The note's `accept-refs` is refused while the volume is held (exit 5), and the closing ruling's item 4 and test 17 (f) have held writes complete after `accept-refs --yes` and the next committed cut; with the process form only, that means a stop with held requests (exit 11) and a take-over. And M3.8's rule (`driver.rs:97`, `uploader.rs:839`) tells the store that no check is to come when the uploader rests for good, which sends writes past the bound into the reserve (`evict.rs:628`, `:648`), not holds them. Q8 (decided: (b) with proof of the key), §1.11.6, §1.11.7.
6. **Node B's children are more than `clone` and `serve`.** The note names the agent's restore and browse and the children `clone` and `serve`; the agent's `rebase` runs `skyzfsd rebase` (`program/rebase.rs:498`) and the restore's undo runs `skyzfsd delete --clone` (`restore/system.rs:2052`), which need the source too (§1.9).
7. **Tests 7 and 10 have no M4.5f row.** The note's M4.5f row lists tests 6, 8, 9, 16 and 17; the engine plan built the engine halves of 7 and 10; their daemon and node B halves (the start order, step 8, the downgrade at node A and node B) have no other home: D-T5 to D-T7 here.
8. **The rows digest's list of what it leaves out** names `refs.pins`, `skyzfs/pin/` and `skyzfs/basepin/`; reader pins are `skyzfs/reader/` rows (`crates/skyzfs-upload/src/gc.rs:64`), written by node B's renewals. The positive list ("only `snap/<t>` and `skyzfs/snap/<t>`") leaves them out, and the code uses it (§1.11.5).
9. **VK on a page marked `MADV_DONTDUMP`** (note §4.1): `VolumeKey` is inline in `LineageKey` (`keys.rs:72`, `:122`) and moved by value; `skyzfs-crypt` and `skyzfsd` forbid unsafe code (`crates/skyzfs-crypt/src/lib.rs:51`, `bins/skyzfsd/src/lib.rs:13`). Q2.
10. **`/run/skyzfs` and `/run/skyzfsd`.** The note's lock directory is `/run/skyzfs`; the daemon's run directory is `/run/skyzfsd` (`bins/skyzfsd/src/cli.rs:82`, `crates/skyzfs-agent/src/restore/command.rs:49`). Two directories by design (the lock is the node's, the run directory may be a test's), kept so with `--kdf-lock-dir` (Q5).
11. **`version()` is not enough for the mark** (`object_store.rs:331`: `seq` and the body's digest); rules 3 and 4 need head and the rows of the same version: `version_view` (§1.11.2).
12. **`SegmentIdReused` is retried for ever** (§1.13): the engine plan's "the commit fails … as after any failed commit" holds for the engine; the uploader's mapping (`remote.rs:99`) and `put_sealed`'s order (`lib.rs:2392`) make it an endless retry of the same id.
13. **Node B's `put` cannot make an encrypted volume** (`main.rs:462`, `Engine::create_volume`, refused on a sealed config since e2): the stand-in needs §1.6's create.
14. **Node B's "neither is refused before anything is read"** (note §4.2) and `decode-refs --file`, which reads a local file and no bucket: a sealed object needs the key, so the bucket's `sb/0` (§1.9).
15. **The engine plan's §6 lines have moved**: `audit.rs:201` is `:208`; the rest of §2 here is at ab72de21.
16. **`host.rs:294`'s stdin is copied** with `to_vec()` and not cleared (§1.9).
17. **The recovery passphrase's representation** ("32 random bytes", note §3.1 and §4.1) is not said; base32 text here (Q4).
18. **A plain `create` after M4.5f writes `remote` v2** (`encryption none`, §1.3) where the note says only that a v1 file reads as none: an older daemon then refuses a new plain volume rather than serve it without knowing what it is. **Accepted, forward-only** (§1.3): a volume created after M4.5f is not served by a daemon from before it, and nothing writes `remote` v1 again; a downgrade of the daemon below M4.5f serves only the volumes created before it.

**Amendment to the encryption note, to be re-vetted.** Q8's decision changes the vetted note; the lead's text change to `docs/skyzfs-m4-encryption-design.md` goes to the review before f4 builds on it. Exactly these sentences change:

- §6, "A refusal is sticky": "`skyzfsd accept-refs --dir DIR` (a process of its own; it reads a passphrase and runs the KDF under the node's lock; refused with exit 5 while the volume is held)" becomes: a process of its own that reads a passphrase and runs the KDF under the node's lock in its own process; while a daemon serves the volume, it proves the key to that daemon on its channel by a MAC under a key derived from VK over a one-use challenge, and the daemon, which runs no KDF, writes the mark; exit 5 only while the volume is held by a holder that does not answer the channel (§1.11.7 here).
- §9.1 test 17 (e): "and with the volume held exits 5" becomes: "on a serving daemon it clears the refusal only with a MAC that proves VK, refuses a wrong key's MAC and a replayed answer, and with the volume held by a holder that does not answer exits 5" (D-T14 (l)).
- §7, the status row: "**version 31**" becomes version 32, after M4.4's 31 (2328 bytes), with this plan's §1.12 keys (`sb_refused`, `segment_id_reused`, `refs_walk_missing` and `accept_refs_refused` added to the row's list), and "30 still read" becomes "31 still read" (the engine plan's Q17).
- §10, the M4.5f row: "status v31 and metrics" becomes "status v32 and metrics".

Nothing else of the note changes: rule 3's running form (note §6, "R's head must be H itself, or the commit it has just made on H") is the note's own, which §1.11.2 now builds as written (B2 of the review of this plan), and exit 19 (Q7) is this plan's, the note naming no number.

**Risks.**

- **#348 (e6) is open**: f1 needs `Meter::with_crypto` and `keys::crypto_bytes` as 778f8d4f has them (`crates/skynbd-store/src/meter.rs:327`, `crates/skynbd-engine/src/keys.rs:151`).
- **Every rig changes at f10**: 30 and 38 scripts (§6); a rig not changed fails at its first create. Testing's pull request and f10 land together.
- **The secret page is the crate's first `unsafe`**: one module, reviewed alone; a mapping per secret costs a page each (a few per process).
- **The KDF before the lock holds up to 1 GiB** (the ceiling, node B only) in a process that then locks all memory: freed before the lock (note §5 step 4: glibc unmaps an allocation of 64 MiB or more); D-T5 records the order, and M4.5T2 measures the peak under `TB_SKYZFSD_MEM`.
- **The mark's synchronous writes on the uploader's current-thread runtime** (two syncs per publish and per retire batch): a slow disk delays renewals; measured by M4.5T1's courses, `spawn_blocking` if a renewal is late.
- **A commit not found stops uploads without a record** (Q17): a bucket writer can stop uploads, which the note accepts (availability is not promised); `refs_walk_missing`, a warning naming the commit and `upload_state` make the stall visible.
- **`accept-refs` on the channel** (Q8) adds a request that changes a guard's state from the socket; the channel's socket is the daemon's user's alone, as for `publish`, and the request is taken only with a MAC that proves VK over a one-use challenge, so reaching the socket is not enough (§1.11.7).
- **The agent pulls `skyzfs-crypt` and `skynbd-format`** into its build through `skyzfs-keys`: larger binary, no new rig path.

## 8. Questions

Each with its default and a recommendation. The lead's answers go in the block after the list.

1. **Where the passphrase, the lock and the unlock live.** (a) A new crate `skyzfs-keys` used by `skyzfsd`, `skyzfs-nodeb` and the agent; (b) a module of `skyzfs-upload` (already in `skyzfsd`'s and node B's closures, so no rig path changes), the agent carrying its own small reader. *Default: (a).* Recommendation: (a): one reader and one lock for three programs, and f0 is small.
2. **`MADV_DONTDUMP`** needs `unsafe` (§1.5). (a) One `secret.rs` in `skyzfs-crypt`, Linux only, the crate's only `unsafe`; (b) drop it and rely on `PR_SET_DUMPABLE`, locked memory and zeroing, a change to the vetted note. *Default: (a).* Recommendation: (a): Ubuntu's `suid_dumpable` 2 still dumps a non-dumpable process.
3. **The trailing newline and the empty check** (#331's item 2). Strip one `\n` (and `\r\n`) from every source, then refuse empty, before any lock, read or request, pinned by D-T1 and P-D2. *Default: this.* Recommendation: this.
4. **The recovery and generated passphrases** are 52 base32 characters of 32 random bytes; the recovery file is the text format of §1.6. *Default: this.* Recommendation: this.
5. **The lock directory**: `/run/skyzfs` as the note says, with `--kdf-lock-dir DIR` on every command that runs a KDF. *Default: this.* Recommendation: this.
6. **An encrypted serve with no `sb.copy` and no answer from object storage**: refused (exit 1), or served with no uploader under `--serve-without-upload`. *Default: this.* Recommendation: this.
7. **One exit status for "does not open"**, every command. The first text said 12, which `skyzfsd rebase` uses (`NoStop`, `cli.rs:984`) and the agent maps to 16 (B1 of the review). *Default: 19.* Recommendation: 19, and 19 for the agent's own `DOES_NOT_OPEN` (§1.2).
8. **`accept-refs` while served** (§7 item 5): (a) the note's process only, exit 5 while held; (b) also a channel request to the serving daemon, which holds VK and runs no KDF, so held writes complete in the same serve. *Default: (b).* Recommendation: (b); without it, test 17 (f) and item 4 rest on a stop with held requests and a take-over. The review: (b) as first written let anyone with the daemon's uid clear a refusal without the passphrase; keep the proof of the key without a KDF in the daemon (§1.11.7).
9. **`demote` and `rebase` check the mark** (read only) and record an authenticated refusal as a start does. *Default: yes.* Recommendation: yes.
10. **`SegmentIdReused`** (§1.13): (a) as today, (b) redo the cut under new ids and stop at a second in a row, (c) stop at once. *Default: (b).* Recommendation: (b).
11. **The `recover_head` gap** (§1.14): left as ruled, documented by M4.5h, with D-T20 pinning that no SkyZFS program adopts commits by listing. *Default: this.* Recommendation: this.
12. **Node B's choice on every command**, `decode-refs` included (it then needs the bucket for a sealed object). *Default: every command.* Recommendation: every command.
13. **The agent's sources**: all four, a file passed by path, stdin and env read once and piped, `--slot` and `--plain` passed to every child including `rebase` and the undo's `delete --clone`. *Default: this.* Recommendation: this.
14. **The `key` commands**: node A's `--dir` only in v1, allowed while the volume is served. *Default: this.* Recommendation: this; node B's slot changes wait for a need.
15. **When the refusal of neither choice lands** (f10): after testing's rigs pass explicit choices, in a pair of pull requests, with a plain default and a warning until then. *Default: this.* Recommendation: this.
16. **Test hooks for the rigs**: `--slot-params floor`, `--kill-at-create`, `--kill-at-mark`, `--pause-after-unlock` (§6.3). *Default: these.* Recommendation: these, each refused by a default build.
17. **A commit not found during the walk** is no verdict: retried, nothing recorded (§1.11.3). *Default: no verdict.* Recommendation: no verdict, by the closing ruling's item 1 (no authenticated content to judge), counted in `refs_walk_missing` and logged so that the stall is seen (the review).
18. **The new crate in the narrow rigs' lists** (daemon, replay) and who builds f0: coding, with testing's reviewer judging the paths, as e0. *Default: both lists, coding.* Recommendation: this.
19. **Status version 32** defined once in f3 with all of §1.12's keys, the `refs_*` keys 0 until f4. *Default: once.* Recommendation: once (one status change, one table).
20. **The plaintext ZFS manifest on node B's disk** (`--manifest-out`, §1.8): accepted, as every local file is plaintext (note §2), and documented by M4.5h. *Default: accepted.* Recommendation: accepted.

**Decided** (the lead's, after the review's vet of ac15c573; the review's other questions take their defaults):

- **Q2 = (a)**: one `secret.rs` in `skyzfs-crypt` for `MADV_DONTDUMP`, the crate's first and only `unsafe`, Linux only, a no-op on Windows and elsewhere (§1.5).
- **Q7 = 19**: "the passphrase does not open this volume" is exit 19 for every command of `skyzfsd` and `skyzfs-nodeb`; the agent's `DOES_NOT_OPEN` is 19 too, `skyzfsd`'s 19 passed through by `exit_of` as 17 and 18 are; 12 stays `rebase`'s `NoStop` (the agent's 16). D-T10 pins the mapping (§1.2, §6.3).
- **Q8 = (b) with proof of the key**: `accept-refs` unlocks in its own process under the KDF lock; on a serving daemon it answers the daemon's one-use challenge with a MAC under a key derived from VK, so clearing a refusal still needs the passphrase and the daemon runs no KDF. This amends the vetted note (§7, "Amendment to the encryption note, to be re-vetted"); D-T14 (l), P-D12, P-D13 (§1.11.7).
- **Q10 = (b)**: redo the cut under new ids; a second reuse in a row on the same cut stops the uploads (§1.13).
- **Q15, Q18: the defaults**. f10 lands with testing's rig changes; f0 adds the crate's path to the pinned rigs' lists and to the daemon and replay rigs', built by coding with testing's reviewer judging the paths.
- **Q17: no verdict, counted and logged**: a commit not found during the walk records nothing and is retried; `refs_walk_missing` (status v32, 20 keys, 2488 bytes) and a warning naming the commit make the stall visible (§1.11.3, §1.12, D-T17).
- **§7 item 18 accepted, forward-only**: a plain create after M4.5f writes `remote` v2 with `encryption none`, which a daemon from before M4.5f refuses (§1.3).
- **B2 of the review**: the running form of rule 3 accepts the commits in flight, H′, recorded before the commit's PUT (§1.11.2); D-T14 (k), P-D11.
- **The note's status version** (the engine plan's Q17): 32, in the amendment's list (§7).
