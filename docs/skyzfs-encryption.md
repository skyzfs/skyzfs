# SkyZFS encryption: the operator's guide

This guide is for whoever creates, serves, restores and looks after an
encrypted SkyZFS volume. It says what the encryption promises and what it
does not, what a reader of the bucket still sees, where passphrases may
come from and what each costs, how to run the `skyzfsd key` commands, and
what to do when a key is lost or leaked or the bucket's refs are replayed.

It describes the build as it is at M4.5h (work package M4.5h of
[`docs/skyzfs-m4-notes.md`](skyzfs-m4-notes.md)). SkyZFS is a prototype
(see the README); nothing here is a promise for production data.

Where the reasons are:

- [`docs/skyzfs-m4-encryption-design.md`](skyzfs-m4-encryption-design.md),
  the design note, vetted by review (#318): the threat model (§2), the
  keys (§3), where keys live (§4), the order of a start (§5, B1), the
  refs mark (§6), the formats (§7), lost keys and replay (§8). This guide
  cites it as "the note".
- [`docs/skyzfs-m4-encryption-daemon-plan.md`](skyzfs-m4-encryption-daemon-plan.md),
  the plan of the daemon and the tools (M4.5f): the command lines and exit
  statuses (§6.3), the KDF lock (§1.2), not dumpable (§1.5), `refs.mark`
  and `accept-refs` (§1.11).
- [`docs/skyzfs-m4-notes.md`](skyzfs-m4-notes.md), the sections
  "M4.5f1: as built" to "M4.5f9: as built": what each command does, as
  built and tested, with every deviation from the plan.
- [`docs/skyzfs-design.md`](skyzfs-design.md) §10.1, decision D8: the
  owner's choice of client-side encryption and key slots.
- `skyzfsd help`, `skyzfs-agent help` and the module documentation of
  `bins/skyzfs-nodeb/src/main.rs`: every option and exit status.

## 1. What is promised

**The threat** (the note §2). Someone reads the bucket and may write to it:
a leaked credential, an insider at the provider, an operator's mistake.

**The promise.** That reader learns nothing of the volume's contents, nor
of the snapshots' names, rows and manifests, the pins or the lease holder,
which are sealed. Nothing that reader forges is taken by any SkyZFS reader
as the volume's data or metadata: every object a reader takes is opened
under the volume key, MACed under it, or reached by hash from one that is.

**Not promised:**

- **Availability.** Whoever can write the bucket can delete it, and so end
  every restore.
- **Freshness for a reader with no memory of the volume.** A bucket writer
  can put back an older, correctly authenticated refs object or `sb/0`.
  Node A notices most of these (section 9); node B and a new machine do
  not.
- **The local files.** A volume's directory on node A (the image, the
  copies, `remote`, `sb.copy`, `refs.mark`, the cut state) and every file
  a restore writes on node B are plaintext. Put them on an encrypted
  filesystem (LUKS) if the machine's disk needs it (D8). On node B that
  includes the ZFS manifest that `skyzfsd clone --manifest-out PATH`
  writes, which is the plaintext of the sealed manifest in the bucket
  (the daemon plan's Q20, accepted).
- **Plain volumes.** A volume made with `--no-encryption` trusts the bucket
  for integrity as well as for secrecy, including the bytes a restore
  hands the kernel (the note §2, B1).

## 2. What a reader of the bucket still sees

Accepted in this version, and stated here as the note §2 asks:

- **The volume's name.** The volume id is the first 16 bytes of BLAKE3 of
  the name, and node B needs it before it has any key, so a short or
  guessable name falls to a dictionary. Give volumes names that say
  nothing.
- **Commits and tree nodes**, which stay plaintext: the block map at every
  commit, which blocks are zero or discarded, each commit's parent, flush
  count, ZFS transaction group, time and lease epoch, and the segments it
  added with their sizes. The provider sees which blocks the pool writes,
  cut by cut.
- **Sizes and times**: each segment's size, the extent of every written
  record (so **each ZFS record's compressed size**), the refs object's
  size and how often it is rewritten, every object's time. Where an
  attacker controls part of a record beside a secret (several tenants in
  one dataset, a secret next to text the attacker chose), the sizes are a
  compression oracle: set `compression=off` on such datasets, or use ZFS
  native encryption on them with care (its records' sizes show too).
- **The superblock `sb/0`**: size, creation time, suite, frame size,
  lineage id, key id, and each slot's KDF parameters, salt and wrapped key.
  It must be readable before any key exists.
- **Old versions** of every object in a versioned bucket, `sb/0` included.
  Use an unversioned bucket, or a lifecycle rule that expires noncurrent
  versions; otherwise a removed passphrase still opens an old `sb/0`
  (section 8).

## 3. Choosing encrypted or plain

Every command that opens a volume in object storage takes a choice of
encryption, and the choice comes from the operator, never from the bucket
(the note §4, B1):

| Command | Encrypted | Plain |
|---|---|---|
| `skyzfsd create --endpoint ...` | a passphrase source, or `--generate-passphrase-file PATH`; and one of `--recovery-key-file PATH` and `--no-recovery-key` | `--no-encryption` |
| `skyzfsd serve`, `demote`, `rebase`, `delete --clone` | a passphrase source, or `--recovery-key-file PATH` | nothing: the volume's `remote` says plain, and a source given is refused (status 2) |
| `skyzfsd accept-refs`, `key ...` | a passphrase source, or `--recovery-key-file PATH` | not supported: a plain volume has no key and no refs mark, and the command exits 2 ("the volume is not encrypted") |
| `skyzfsd clone` | a source that opens the snapshot's volume | nothing: a clone is encrypted exactly when its source is (no `--plain`) |
| `skyzfs-agent restore`, `browse`, `rebase` | a source | `--plain` |
| `skyzfs-nodeb put` | `--passphrase-file PATH`, and exactly one of `--recovery-key-file PATH` (where to save the volume's recovery key) and `--no-recovery-key` (decline it); without one of the two, or with both, exit 2 | `--plain` |
| `skyzfs-nodeb`, every other command | `--passphrase-file PATH` | `--plain` |

**Give one choice every time.** Since M4.5f10 (#369) a `create --endpoint`
with neither, and a node B or agent command with neither, is refused with
status 2 before anything is read, so that nobody makes or reads a plain
volume by forgetting an option. A build from M4.5f5 to M4.5f9 takes
neither as plain (`create` says on standard error that a later version
refuses it). A source given for a plain volume, or `--plain` for an
encrypted one, is refused (status 2), never guessed around.

**A plain node B `put` that was cut off** after it reserved `sb/0` and
before its refs leaves a plain `sb/0` of the volume's size. A retry is
refused "exists already" (status 2), nothing written, because node B
cannot tell that superblock from another volume's of the same name and
size. If it is the cut-off put's, delete `sb/0` from the bucket and put
again.

Volumes made before M4.5f5 stay plain. There is no conversion: a plain
volume becomes encrypted only as a new volume made from the local pool (a
whole cut).

## 4. Passphrase sources and their limits

A passphrase is never taken on a command line. Each source is read into
one buffer sized before the read, on a page left out of core dumps, and
cleared after use (the note §4.1; notes "M4.5f1: as built"). For every
source: one trailing newline (and a carriage return before it) is
stripped; then an empty passphrase is refused (status 2) before any lock,
KDF or request; more than 4096 bytes is refused (status 2).

| Source | What it requires | Its limits |
|---|---|---|
| `--passphrase-file PATH` | A regular file (opened with `O_NOFOLLOW`: not through a link), owned by the user that runs the command, with no group or other permission bit, at most 4096 bytes. Anything else is status 2, saying which. | As safe as the file and the machine's root. The design note counts systemd credentials (`LoadCredential=`) as such a file; no rig runs one. |
| `--generate-passphrase-file PATH` (`create` only) | A new file, made with `O_EXCL`, mode 0400, holding 32 random bytes as 52 base32 characters and a newline. A file already there is taken only in exactly that form (an earlier run of the same create cut off); anything else is refused and left. | **Recommended for every unattended volume** (the note Q13): offline guessing from `sb/0` is hopeless. Serve it afterwards with `--passphrase-file PATH`. |
| `--passphrase-stdin` | Read from descriptor 0, at most 4096 bytes. | For a person, or a supervisor that pipes it. |
| `--passphrase-env NAME` | The variable `NAME`, read once. | **Weak** (the note §4.1, Q4): it sits in the environment of whatever started the command, children inherit it unless removed, and systemd's `Environment=` is readable over D-Bus. `skyzfs-agent` removes it from every child it starts and hands `skyzfsd` the passphrase on a pipe instead (notes "M4.5f9: as built"). Prefer a file. |
| `--recovery-key-file PATH` | A recovery key file (section 6), checked as a passphrase file. It opens the slot at the position the file names (1 for the one `create` makes). | Opens the volume when the passphrase is lost. Keep it off the node (section 6). |

`skyzfs-nodeb` takes only `--passphrase-file`. `skyzfs-agent` takes all
four and passes a file or recovery key file to its `skyzfsd` children by
path (unread), a standard input or environment source on a pipe.

**`--slot N`** (0 to 7) tries one slot instead of each in turn. One failed
attempt otherwise costs one KDF per slot, up to eight; on node B, where a
bucket writer chooses the slots' parameters, `--slot` bounds that to one.
With `--recovery-key-file`, `--slot` must be the file's position or is
refused (status 2).

**Status 19** means "the passphrase does not open this volume, or its
header is damaged", with the same words for every cause (a wrong
passphrase, a damaged or substituted superblock, a key other than the one
`remote` pins), and nothing was locked, served or written. It is the same
number from `skyzfsd`, `skyzfs-nodeb` and `skyzfs-agent` (the plan's Q7).

## 5. The node's KDF lock, memory, and not dumpable

### 5.1 `--kdf-lock-dir`

Every command that runs the KDF (Argon2id) takes an exclusive lock on the
file `kdf.lock` in the lock directory, so that one KDF runs at a time on a
node and N starts cost one KDF's memory, not N (the note Q5). The
directory is `/run/skyzfs` unless `--kdf-lock-dir DIR` says otherwise. It
is a different directory from the daemon's run directory `/run/skyzfsd`
(the plan §7 item 10). The rules (notes "M4.5f2: as built" and "M4.5f5:
as built", carried to this guide):

- **The directory must be owned by the user that runs the command and
  open to no one else**: not a link, no group or other permission bit
  (mode 0700). The file `kdf.lock` in it the same, mode 0600. Anything else
  is **status 2**, saying which: there the lock would be someone else's.
  This holds for `create` as for `serve`, and for every other command
  that unlocks (`clone`, `delete --clone`, `demote`, `rebase`,
  `accept-refs`, the `key` commands, `skyzfs-nodeb`).
- **Root:** use `/run/skyzfs`, owned by root, mode 0700. A command makes it
  0700 where it is missing. To have it before any unit starts:

  ```
  # /etc/tmpfiles.d/skyzfs.conf
  d /run/skyzfs 0700 root root -
  ```

  A unit's `RuntimeDirectory=skyzfs` with `RuntimeDirectoryMode=0700` also
  makes it, but systemd removes a runtime directory when the unit stops
  unless `RuntimeDirectoryPreserve=yes` is set; a directory removed while
  another daemon holds the lock lets a second KDF start beside it.
- **A user that is not root:** where `/run/skyzfs` exists and is root's (a
  root daemon or tool made it first), its start is refused with status 2
  ("the KDF lock's directory is owned by uid 0, not by this process's
  user"). Where it is missing and `/run` is root's, the directory cannot
  be made, and the KDF runs **without the lock, with a warning** on
  standard error (and, in `serve`, the status key `kdf_unlocked` 1). Such
  a user gives `--kdf-lock-dir` a directory of its own, for example
  `$XDG_RUNTIME_DIR/skyzfs`, and gives the same one to every daemon and
  tool it runs on the node. All of a node's daemons should run as one
  user, so that one lock bounds them all.
- **Waiting:** a command that finds the lock held says after 5 s who holds
  it (pid, command, volume) and gives up after `--kdf-lock-wait-s N` (1 to
  3600, 300 unless given) with status 2, naming the holder. Run it again.

### 5.2 Memory

The KDF runs before the daemon locks its memory, and its buffer is freed
before the lock, so it never stays locked (the note §5 step 4). A slot
made today costs m = 256 MiB, t = 3, p = 4 (about half a second to a
second per slot on a server core), however the passphrase came, a
generated one included; only a recovery key's slot is 64 MiB. A unit's memory limit (`MemoryMax=`) must leave room
for that beside the daemon. On node B, a bucket writer can set slots at
the ceiling (1 GiB, t = 10, p = 16; about 7 s each) and so make a restore
hold the node's lock for up to eight such KDFs, about a minute, which
delays node A's starts on the same node by as much. `--slot N` makes it
one.

### 5.3 Not dumpable

Every `serve` (plain volumes too), and every other command that reads a
passphrase, makes itself not dumpable (`PR_SET_DUMPABLE` 0) before it
reads anything, so no core dump holds a key; the pages that hold the
volume key and the passphrase are also marked `MADV_DONTDUMP` (the plan
§1.5). What that changes for a person:

- The process's `/proc/PID/` entries belong to root. Those the kernel
  guards with a ptrace check (`environ`, `fd/`, `fdinfo/`, `io`, `maps`,
  `smaps`, `mem`, `stack`; `wchan` reads 0) are refused to every user but
  root, **the daemon's own user included**: `ls -l /proc/PID/fd` or
  `cat /proc/PID/io` of a daemon as its own user is refused. `stat`,
  `status`, `comm`, `cmdline` and `task/*/comm` stay readable by all.
- `strace`, `perf trace` and `perf record` of the daemon need root (or
  `CAP_SYS_PTRACE`). No option turns this off.

## 6. The files of an encrypted volume

In node A's volume directory, beside the image:

- **`remote`**, version 2: where the volume is in object storage and the
  line `encryption 1 64k LINEAGE KEYID KCV` (or `encryption none`). This is
  the expectation: a superblock that does not match it is refused (19).
  Every volume made from M4.5f5 on has version 2, plain ones too; a daemon
  from before M4.5f5 refuses it, so going back past such a create is not
  supported.
- **`sb.copy`**: the superblock as node A last wrote or verified it. A
  start unlocks from it without asking object storage. With none, `serve`
  reads `sb/0` (within 30 s) and writes it; storage that does not answer
  refuses the serve (status 1) unless `--serve-without-upload`. It is also
  the header backup that `key restore-header` puts back first.
- **`refs.mark`**: the refs version node A last accepted, and any refusal
  (section 9). Copied from another volume's directory it is refused
  (status 2); `create` and `clone` replace such a mark and say so.

**The recovery key file** (`create --recovery-key-file PATH`, or
`key add --new-recovery-key-file PATH`): mode 0400, never replaced, made
with `O_EXCL`; its first line is `skyzfs-recovery 1`, and it holds the
recovery passphrase, its slot's position and the superblock as made (a
header backup, as a LUKS header backup is). **Move it off the node at
once** and keep it where the passphrase is not: on node A it adds nothing
against that machine's root, and it is the one thing that opens the
volume when the passphrase is lost. `create` requires either it or
`--no-recovery-key`, said on purpose (the note Q6).

## 7. The `key` commands: a runbook

```
skyzfsd key add --dir DIR SOURCE [--slot N] (--new-passphrase-file PATH | --new-recovery-key-file PATH)
skyzfsd key remove --dir DIR SOURCE [--slot N] --position N [--yes]
skyzfsd key change --dir DIR SOURCE [--slot N] --new-passphrase-file PATH
skyzfsd key restore-header --dir DIR --from FILE [--generation N] [--yes] [SOURCE [--slot N]]
```

`SOURCE` is one of `--passphrase-file`, `--passphrase-env`,
`--passphrase-stdin` and `--recovery-key-file`; each command also takes
`--kdf-lock-dir` and `--kdf-lock-wait-s`. What they share (notes
"M4.5f6: as built"):

- They run on **node A**, with the volume's directory (`--dir`): its
  `remote` must be version 2 and encrypted (else status 2). `add`,
  `change` and `remove` also need its `sb.copy` (else status 1: serve the
  volume once, which writes it); `restore-header` does not (below). They
  may run while the volume is served: the daemon already
  holds the volume key, and the command writes `sb.copy` itself.
- `SOURCE` opens `sb.copy` under the node's KDF lock: status 19 before
  anything is asked of object storage.
- A new slot gets a fresh salt and today's default parameters (a new
  recovery key's slot 64 MiB, as at a create), never the old slot's. Every other position is kept byte for byte. The generation
  goes up by one. The new slot is opened again and checked against the
  volume's key before anything is written.
- `sb/0` is written only if it has not changed since it was read: status 1
  ("sb/0 changed since it was read ... run again") if another node changed
  it meanwhile; nothing is kept. `sb.copy` is written after `sb/0`.
- Each costs three KDFs at the default parameters (the unlock, the new
  slot, its check), a few seconds.
- **A slot change revokes nothing.** Whoever read an older `sb/0` and
  knows a passphrase that opened it keeps the volume key (section 8).

**Add a passphrase** (a second operator, a second machine):
`skyzfsd key add --dir DIR --passphrase-file OLD --new-passphrase-file NEW`.
The slot goes to the lowest empty position.

**Change a passphrase**: `skyzfsd key change --dir DIR --passphrase-file
OLD --new-passphrase-file NEW`. The slot that `OLD` opened is replaced in
place. Refused (status 1) where another node changed that slot since
`sb.copy`.

**Remove a passphrase**: `skyzfsd key remove --dir DIR --passphrase-file
KEPT --position N`. The last slot is never removed; removing the slot that
`SOURCE` itself opened needs `--yes`; an empty position is status 2.
Refused (status 1) where the slot at N was replaced by another node since
`sb.copy`.

**Make a new recovery key** (the old one lost or exposed):
`skyzfsd key add --dir DIR --passphrase-file P --new-recovery-key-file
NEW`, move `NEW` off the node, then `key remove --position N` the old
recovery slot (1 for the one `create` made). The new file is written
before `sb/0`; if the PUT loses, the file is removed only where `sb/0`
read back shows it lost, and kept otherwise (the safe side: remove it
yourself once `sb/0` is known not to hold its slot).

**Put `sb/0` back** (missing, or damaged so that every open is refused):
`skyzfsd key restore-header --dir DIR --from RECOVERY-FILE [SOURCE]`.

- `--from` is read first, and must be a valid recovery file of this
  volume (its name and ID are those of the directory's `remote`), whether
  or not an `sb.copy` is there; any other is refused (status 2), nothing
  done. `DIR` must hold the encrypted `remote`. With both header copies
  missing (no `sb/0` in the bucket and no `sb.copy`), serving once cannot
  help, since there is no `sb/0` to write it from: this command with the
  matching recovery file is the way back.
- Where `DIR` has an `sb.copy`, that is what is put back (the newest header
  node A verified), whatever header `--from` holds, and the command says so. An
  `sb/0` equal to it is "nothing to restore" (status 0); an authentic
  `sb/0` of a higher generation (a later change from another node) is
  refused (status 1).
- With no `sb.copy` (restoring from another machine), the recovery file's
  superblock is opened with its own passphrase (or `SOURCE`) and written
  at a generation one above the highest known: the file's, an `sb/0` the
  key verifies, and `--generation N`. Give `--generation` node A's status
  key `sb_generation` (`skyzfsd status`) so that node A, which refuses
  any `sb/0` below its `sb.copy`'s generation, takes it.
- From the file **the slots revert to those it holds**: a slot added since
  is gone, and one removed since is back. Where `sb/0` still verifies
  under the volume's key, that is refused (status 2, nothing written)
  unless `--yes` is given. Afterwards run `key remove` again for any
  passphrase that was removed because it leaked.

Statuses of the `key` commands: 0 done; 1 an error, `sb.copy` missing, or
`sb/0` changed (run again); 2 the command line, a plain volume, an empty
or refused passphrase source, a refused lock directory, an empty
position, the last slot; 19 the passphrase does not open the volume.

## 8. Lost keys and leaked keys

From the note §8:

| What happened | What to do |
|---|---|
| **Passphrase lost, recovery key kept** | Open with the recovery key file: `key add --dir DIR --recovery-key-file R --new-passphrase-file NEW`, then `key remove` the lost slot. Nothing is uploaded again. |
| **Passphrase and recovery key both lost** | Every snapshot in the bucket is unreadable, for good. A node A that still serves the volume serves its local pool (its files are plaintext): make a new volume from it (a new create and a whole cut). No command exports the volume key from a running daemon. |
| **`sb/0` missing or damaged** | `key restore-header` (section 7). |
| **A passphrase leaked** | With read access to the bucket, its holder can unwrap the volume key from the current `sb/0` or any older version: treat it as a leaked volume key. A slot change helps only if the holder never read any `sb/0`. |
| **The volume key leaked** | Everything uploaded under it, and everything uploaded later, is readable by whoever also reads the bucket. This version has no rotation of the volume key: make a new volume from the local pool and delete the old one. |
| **A clone's passphrase** | A clone copies its source's slots (one passphrase and one recovery key per lineage until changed per volume, the note Q7); a change on the source does not reach its clones, nor the reverse. |

## 9. Replay of the bucket's refs, and `accept-refs`

**What a bucket writer can do** (the note §8): put back an older,
correctly authenticated `refs` object or `sb/0`. A reader with no memory
of the volume (node B, a new machine, a volume directory restored from a
backup) takes it as current: an older head, newer snapshots gone, retired
ones back, a removed slot back. It never sees a state that did not exist.

**Node A's guard** is `refs.mark` (the note §6): the highest refs `seq`
accepted, that version's digest, its head (a later head must descend from
it), and the digest of the snapshot rows. A refs version that fails one of
these is refused, and the refusal is **sticky**: written into `refs.mark`
at once, it holds across restarts and `kill -9`. While it holds:

- the uploader commits, renews, publishes, retires and sweeps nothing; the
  local pool is still served;
- on a bounded `cache` volume, writes past the bound are held (never
  failed) until uploads resume and a cut is committed;
- `skyzfsd status` says `refs_refused 1` and `upload_state refs_refused`,
  with the rule that failed counted in `refs_replay_refusals_*`;
- `skyzfsd demote` and `rebase` of the volume end with **status 20**
  ("refs refused by refs.mark: see accept-refs; nothing was done"), and
  `skyzfs-agent rebase` passes the 20 through.

A refusal is recorded only on an authenticated verdict: a store error, a
timeout, or a commit not found during the walk (`refs_walk_missing`)
records nothing and is retried; a refs object that fails its tag is
counted in `auth_failures_object` and not recorded.

**What it does not catch**: a node with no mark; after a kill of node A, a
replay to a version between the mark on disk and the last one seen, with
the same snapshot rows (a window of one lease renewal period, or 256
commits); a fork that keeps node A's head and rows but drops another
writer's pin (a reader's, a clone's), after which node A's sweep may
delete what that pin held. A full answer needs an anchor outside the
bucket, which this version does not have.

**The operator's own moves end in a refusal too, by design**: a rollback,
`skyzfs-nodeb`'s `move-head`, `move-snap`, `copy-ref` and `rollback`, or
the volume served from another machine and back. `accept-refs` is how
they are taken.

**Runbook for a refusal** (notes "M4.5f4: as built"):

1. `skyzfsd status --dir DIR`: `refs_refused 1` and which rule.
2. `skyzfsd accept-refs --dir DIR --passphrase-file P` (no `--yes`): it
   unlocks in its own process and prints the mark beside the bucket's
   version: both `seq` and head, whether the bucket's head descends from
   the mark's and by how many commits, and the snapshot rows added,
   removed and changed, by name. Nothing is written.
3. Decide. If the bucket's state is one you made (a rollback, a move), or
   one you accept, run the same command with `--yes`: the mark is written
   from the bucket's version and the refusal cleared. If not, find who
   wrote the bucket before anything else; do not accept.
4. A served volume takes it in the same serve: `accept-refs` proves the
   key to the daemon on its channel (the daemon runs no KDF), the daemon
   writes its mark, and uploads resume at the uploader's next turn.

Statuses of `accept-refs`: 0 said (and with `--yes`, written); 1 the
challenge was used or past its 60 s, or the bucket's refs moved meanwhile
(run again); 2 the command line, a plain volume, or a mark of another
volume; 5 a daemon holds the volume and does not answer its channel; 19
the passphrase does not open the volume, or the daemon refused its proof.

**A replayed or foreign `sb/0`** (a slot change made elsewhere is fine: its
generation is higher and the key verifies it). When a serve's uploads
begin, before the lease is first taken, the uploader compares `sb/0` with
`sb.copy` (retrying while object storage does not answer); one that is not
the same and not a verified successor (a lower or equal generation with
other bytes, another key's, a plain one, none at all) stops uploads for
that serve:
`sb_refused 1`, `upload_state sb_refused`, the pool still served. Put
`sb/0` back with `key restore-header` and serve the volume again. Node B
has no `sb.copy` and takes an older `sb/0`; that brings back a removed
slot, which revoked nothing in any case.

## 10. SkyNBD's tools on a SkyZFS bucket

`skynbdctl`'s rebuild and `skynbd-api`'s provisioner adopt the newest
listed commit (`rebuild_refs`, `recover_head`) instead of a hash read from
a sealed object. On an encrypted volume both are refused. **Do not run
SkyNBD's tools on a SkyZFS bucket.** No SkyZFS program calls either, and a
test (D-T20 of the plan) fails if one starts to.

One gap is left on purpose (the plan §1.14, Q11): on a **plain** volume
where a bucket writer has put a sealed snapshot manifest under `snap/`,
SkyNBD's provisioner's `recover_head` moves head as it would without it.
A SkyZFS operator sees nothing of this (no SkyZFS command adopts a commit
by listing); a SkyNBD operator sees "recovered head from the cadence gap",
and then `skynbdctl`'s rebuild and the API's gc refuse with
`SealedWherePlain` and delete nothing until the object is removed. It adds
nothing to what a bucket writer can do to a plain volume anyway: a plain
volume trusts the bucket, and the same writer can move its head by
writing `refs`.

## 11. Exit statuses, in one place

| Status | `skyzfsd` | `skyzfs-nodeb` | `skyzfs-agent` |
|---|---|---|---|
| 1 | an error: object storage, a create's name taken, a KDF that could not run, `sb.copy` missing for a `key` command, an `accept-refs` challenge used, expired or moved | an error | an error (a restore's or browse's run is undone) |
| 2 | the command line; a source refused or empty; neither choice (from M4.5f10); a source for a plain volume; a mark of another volume; the KDF lock refused | the same, and a passphrase for a plain volume | the same (no child is run) |
| 5 | `accept-refs` on a volume held by a daemon that does not answer its channel (and the existing holds) | — | — |
| 19 | the passphrase does not open this volume, or its header is damaged | the same | a child's 19, passed through |
| 20 | refs refused by `refs.mark` (`demote`, `rebase`): see `accept-refs` | — | a child's 20, passed through |

The full tables are in `skyzfsd help` and `skyzfs-agent help`.
