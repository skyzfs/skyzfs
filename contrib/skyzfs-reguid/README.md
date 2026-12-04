# skyzfs-reguid (M3.4 spike)

The offline session of a clone (design §5.4, M3 notes N4): a C program
that imports a copy of a pool's data device from a configuration its
caller wrote, removes the log, cache and spare devices, changes the
pool's GUID and exports it, without opening any device of the pool it
was copied from. It links `libzpool` from a pinned OpenZFS release
statically and is CDDL (see `LICENSE`); it is not part of the cargo
workspace.

This is the spike: the agent does not call it yet, and the subcommands
`create` and `config` exist for the trials only (the agent writes the
configuration with its own codec, `crates/skyzfs-nvlist`). `config`,
`golden` and `repack` are also how that codec is held to libnvpair:
its goldens come from `config` and `golden`, and an ignored test of it
runs `repack` (`crates/skyzfs-nvlist/golden/README.md`).

## Build

```
contrib/skyzfs-reguid/build.sh [WORKDIR]
```

Fetches `zfs-2.4.1.tar.gz` from the OpenZFS release, checks its
sha256, configures the tree for userland without udev (libudev has no
static archive on Ubuntu), builds its libraries and links
`WORKDIR/skyzfs-reguid` and `WORKDIR/skyzfs-reguid-unguarded` (the same
program without its resolver, for the trials' negative controls only),
both statically, and `WORKDIR/zdb` from the same release for the
trials. About 45 s on four CPUs. Needs a C toolchain and the
static archives of libblkid, libuuid, libtirpc, zlib and libcrypto
(Ubuntu: `libblkid-dev uuid-dev libtirpc-dev zlib1g-dev libssl-dev`).

## What keeps the original's devices closed

Three things, found by the trials below:

1. **The configuration.** For each top-level vdev other than the clone
   (log devices), a leaf with the vdev's GUID and the vdev type the
   pool's own configuration gives it, and a path that cannot resolve.
   With any other leaf, libzpool takes the path from the pool's own
   configuration and opens the original's device (cases A, B).
2. **The resolver.** libzpool opens files only through
   `zfs_file_open`; the program wraps it at link time and refuses
   every path that is not a leaf's path in the configuration, before
   any stat or open. This is the only guard inside the process for the
   cache and spare devices, which libzpool opens from the pool's own
   lists during the load, before any configuration could name them
   (case E). With it, the original's files are never even named (G).
3. **The mount namespace.** Run alone in a fresh root whose only
   device node is the clone's (plus `/dev/random` and `/dev/urandom`,
   which libzpool opens at start), nothing of the original can be
   reached (N without the resolver, R with it).

And it leaves nothing behind that names them: the pool's own lists of
cache and spare devices are written empty (otherwise a later import of
the clone opens the original's cache and spare devices, which the
trials' second import checks), and no cache file is written or
removed (`spa_config_path` is empty, the import has an altroot and
`cachefile=none`; without this the import truncated or unlinked
`/etc/zfs/zpool.cache`). libzpool still looks for
`/boot/zfs/zpool.cache` at start, a read that only the mount namespace
keeps from the host's file.

## Trials (userland, no kernel module)

```
contrib/skyzfs-reguid/trials.sh WORKDIR/skyzfs-reguid WORKDIR/zdb TRIALDIR [CASE...]
```

Root, `strace` and `unshare` needed; `build.sh` builds the `zdb` from
the same OpenZFS release. The table of cases and the expected outcome of each is
at the top of the script; it exits 0 when every case comes out as
expected.
