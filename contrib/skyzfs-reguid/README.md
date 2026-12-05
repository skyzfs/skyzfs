# skyzfs-reguid (M3.4 spike)

The offline session of a clone (design §5.4, M3 notes N4): a C program
that imports a copy of a pool's data device from a configuration its
caller wrote, removes the log device, empties the pool's lists of cache
and spare devices, changes the pool's GUID and exports it, without
opening any device of the pool it was copied from. It links `libzpool`
from a pinned OpenZFS release statically and is CDDL (see `LICENSE`);
it is not part of the cargo workspace.

```
skyzfs-reguid run CONFIG MAJOR:MINOR EXPECTED_POOL_GUID NEW_POOL_GUID NEW_NAME
```

`MAJOR:MINOR` is the clone's device number. The clone is identified by
it and not by its path: until its GUID changes, ZFS cannot tell the
clone from the original's data device.

This is the spike: the agent does not call it yet. `skyzfs-reguid` has
the subcommand `run` alone. The subcommands `create`, `create-mirror`
and `config` that the trials make their pools and configurations with
are only in a separate build, `skyzfs-reguid-trials`, which has no
resolver (the agent writes the configuration with its own codec,
`crates/skyzfs-nvlist`). That build's `config`, `golden` and `repack`
are also how the codec is held to libnvpair: its goldens come from
`config` and `golden`, and an ignored test of it runs `repack`
(`crates/skyzfs-nvlist/golden/README.md`).

## Build

```
contrib/skyzfs-reguid/build.sh [WORKDIR]
```

Fetches `zfs-2.4.1.tar.gz` from the OpenZFS release, checks its
sha256, configures the tree for userland without udev (libudev has no
static archive on Ubuntu), builds its libraries and links, statically,
`WORKDIR/skyzfs-reguid` (`run` alone, with the resolver),
`WORKDIR/skyzfs-reguid-unguarded` (the same without its resolver, for
the trials' negative controls only) and `WORKDIR/skyzfs-reguid-trials`
(the trials' subcommands, without the resolver), and `WORKDIR/zdb`
from the same release for the trials. It fails unless `skyzfs-reguid`
and `skyzfs-reguid-unguarded` refuse each of the trials build's
subcommands by name (status 2, the usage, nothing made) and the trials
build takes one, so a subcommand that reaches a build the agent runs
fails every build. About 45 s on four CPUs. Needs a
C toolchain and the static archives of libblkid, libuuid, libtirpc, zlib and libcrypto
(Ubuntu: `libblkid-dev uuid-dev libtirpc-dev zlib1g-dev libssl-dev`).

## What keeps the original's devices closed

Two means, each sufficient alone (cases G and N below):

1. **The resolver.** libzpool opens leaves only through
   `zfs_file_open`; the program wraps it at link time and refuses every
   path but the clone's, before it is opened. The clone's path is the
   one leaf the configuration may have: a configuration with any other
   leaf, or an interior vdev, is refused before the import (case L),
   and so is a one leaf that is a log device (`is_log` set: the clone
   would be a copy of the original's log, case O). The clone itself is
   opened with `O_EXCL`, so while anything holds it exclusively, a
   pool the kernel has imported on it above all, the open fails with
   EBUSY and the import with it, having written nothing (case X).
   This is the only guard inside the process for the log, cache and
   spare devices, which libzpool opens by the paths in the pool's own
   configuration during the load, whatever the given configuration
   says (cases A and E). With it, the original's devices are never
   even named (G).
2. **The mount namespace.** Run alone in a fresh root whose only
   device node is the clone's, `/dev/clone` (plus `/dev/random` and
   `/dev/urandom`, which libzpool opens at start), nothing of the
   original can be reached (N without the resolver, R and P with it).
   The namespace also covers libzpool's own reads, which do not go
   through `zfs_file_open`: when the cache file it is given (the tool
   gives it none, below) cannot be read, it reads
   `/boot/zfs/zpool.cache` at start. The agent runs the tool through
   `skyzfs-reguid-launch` (`bins/skyzfs-reguid-launch`), which makes
   this root and also gives the tool PID, network and IPC namespaces
   of its own (it runs as their PID 1), user and group ids of its own
   (not 0 and not nobody's, refused while a process holds the user id;
   the agent's `--reguid-ids`, 65533:65533 by default) with no
   supplementary group, and no capability at all: an empty bounding,
   permitted, effective, inheritable and ambient set, with
   `no_new_privs`. The clone's node and the files the launcher stages
   are owned by those ids. The tool ends when its launcher does: it
   takes its ids before `PR_SET_PDEATHSIG`, and the launcher takes the
   same ids after the start. The launcher closes every descriptor it
   inherited above 2 and takes only a pipe or the null device as 0, 1
   and 2 (a terminal too with `--terminal`, for a person who runs it).
   The trials here build their own root and do not use the launcher;
   its own root-only test (`tests/in_namespace.rs` there) runs a probe
   in its place.

And the clone is checked to be the clone: `stat(2)` of the leaf's path
must give a block device with the device number the tool was given,
before `kernel_init`, so a wrong file is refused before `spa_import`
and never opened (case I); the wrapper checks the file it opened with
`fstat(2)` again. The tool does not set `zfeature_checks_disable`: a
pool with an active feature the pinned release does not know is
refused by the import.

It leaves nothing behind that names the original's devices. The
configuration gives the root vdev empty `spares` and `l2cache` arrays,
which `spa_import` installs in place of the pool's own lists, so the
session's syncs write them empty (otherwise a later import of the
clone, a kernel tryimport included, opens the original's cache and
spare devices, which the trials' second import checks); `run` refuses a
configuration without them. After its last sync the tool reads the
pool's log, cache and spare lists back from the MOS and refuses unless
all three are empty (`lists ok log=0 cache=0 spare=0`). No cache file
is written or removed (`spa_config_path` is empty, the import has an
altroot and `cachefile=none`; without this the import truncated or
unlinked `/etc/zfs/zpool.cache`).

## Trials (userland, no kernel module)

```
contrib/skyzfs-reguid/trials.sh WORKDIR/skyzfs-reguid WORKDIR/zdb TRIALDIR [CASE...]
```

Root, loop devices, `losetup`, `strace` and `unshare` needed; `build.sh`
builds the `zdb` from the same OpenZFS release. The table of cases and
the expected outcome of each is at the top of the script; it exits 0
when every case comes out as expected. Case G, the resolver alone, is
the one every change of the pinned release and the arm64 build must
pass (design §5.4).
