# SkyZFS

[![ci](https://github.com/skyzfs/skyzfs/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/skyzfs/skyzfs/actions/workflows/ci.yml)
[![e2e](https://github.com/skyzfs/skyzfs/actions/workflows/e2e.yml/badge.svg?branch=main)](https://github.com/skyzfs/skyzfs/actions/workflows/e2e.yml)
[![tests](https://github.com/skyzfs/skyzfs/raw/badges/main/tests.svg)](https://github.com/skyzfs/skyzfs/actions/workflows/coverage.yml?query=branch%3Amain)
[![coverage](https://github.com/skyzfs/skyzfs/raw/badges/main/coverage.svg)](https://github.com/skyzfs/skyzfs/actions/workflows/coverage.yml?query=branch%3Amain)

<!-- tests = tests passed in main's coverage run; coverage = library line
     coverage. coverage.yml renders both SVGs onto the `badges` branch
     (scripts/ci/publish-badges.sh) and checks that this README embeds
     each exactly once: keep both, and add no other badge that names
     tests.svg or coverage.svg. -->

OpenZFS on a block device that a node-local Rust daemon serves, with the
pool's history kept in object storage: a snapshot every minute, the last
*n* kept, and any of them restored on another Linux machine (the macOS and Windows clients are
the goal).

> **Status: a Linux prototype under active development. Not for
> production data.** The daemon, the upload path, restore and the
> operator tools are built and are tested against the kernel in CI. The
> macOS and Windows clients are design only. Read the Status row and §9 of
> [`docs/skyzfs-design.md`](docs/skyzfs-design.md) before you rely on
> anything here.

## What is here

- **`skyzfsd`**, the daemon: a ublk block device on top of a local
  in-place store, with a hold-and-upload path that sends consistent cuts
  of the pool to S3-compatible object storage (`bins/skyzfsd`).
- **`skyzfs-agent`**, the operator tool on the node: publish a snapshot,
  restore a volume on another machine (with background hydration),
  `rebase` a clone onto a new base, keeping or discarding its local
  writes (`bins/skyzfs-agent`).
- **The SkyNBD engine**, which the object formats, refs and commit
  protocol come from (`crates/skynbd-*`, `bins/skynbd*`). SkyNBD's own
  README is [`docs/skynbd-README.md`](docs/skynbd-README.md).
- **The rigs**: kernel tests that drive the daemon through ublk and ZFS,
  and cut every write of a pool to check what it would be after a crash
  (`tests/kernel/`, `.github/workflows/skyzfs-*.yml`).

## What you need to run it

Linux 6.11 or later (Ubuntu 24.04 needs its HWE kernel) with the
`ublk_drv` kernel module and OpenZFS, and root. Cloud
containers, and most CI containers, have neither; the project's kernel
tests run on GitHub-hosted Ubuntu 24.04 and 26.04 runners, amd64 and
arm64. Everything measured so far used 4 KiB pages.

```sh
sudo apt-get update && sudo apt-get install -y --no-install-recommends \
    libdevmapper-dev libudev-dev libclang-dev
cargo build --release -p skyzfsd -p skyzfs-agent-cli
./target/release/skyzfsd --help
```

How each part behaves, what the rigs and the benchmark showed, and the
exit codes of every command are in the notes (below), by milestone.

A volume in object storage is encrypted on the node before it is
uploaded when `create` is given a passphrase source, and plain only with
`--no-encryption`; every command that opens one takes the passphrase, or
says plain. Read
[`docs/skyzfs-encryption.md`](docs/skyzfs-encryption.md) before you create
one: it says what stays visible in the bucket, where a passphrase may come
from, and what to do when one is lost.

## Documentation

| Doc | What it is |
|---|---|
| [`docs/skyzfs-design.md`](docs/skyzfs-design.md) | **Architecture, roadmap and decisions.** The current milestone and its exit criteria are in §9. |
| [`docs/skyzfs-impl-notes.md`](docs/skyzfs-impl-notes.md) | For each milestone and work package: the design as built, what the rigs and the benchmark measured, and the review record. |
| [`docs/skyzfs-m3-notes.md`](docs/skyzfs-m3-notes.md) | M3 (restore on another machine, the cache, hydration, `rebase --keep-local`): design notes, as-built and exit runs. |
| [`docs/skyzfs-m4-notes.md`](docs/skyzfs-m4-notes.md) | M4 (efficiency and hardening: metrics, discard tracking, garbage collection, encryption): the plan, and each package as built. |
| [`docs/skyzfs-encryption.md`](docs/skyzfs-encryption.md) | **The operator's guide to encryption**: what it promises and what a reader of the bucket still sees, passphrase sources and their limits, the node's KDF lock, the `key` commands, lost keys, replay and `accept-refs`, the exit statuses. |
| [`docs/skyzfs-m4-encryption-design.md`](docs/skyzfs-m4-encryption-design.md) | The encryption's design note (vetted): threat model, keys, formats, the refs mark, lost keys and replay. |
| [`docs/skynbd-postgres-study.md`](docs/skynbd-postgres-study.md) | The I/O study behind the design (§10). |
| [`docs/skynbd-README.md`](docs/skynbd-README.md) | The SkyNBD engine this repository began as. |
| [`CONTRIBUTING.md`](CONTRIBUTING.md) | The test-first workflow and the ground rules. |
| [`CLAUDE.md`](CLAUDE.md) | How the project's working sessions are organised, and the rigs' rules. |

## Developing

```sh
cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace   # pure Rust; no kernel features needed
```

Some cargo features hold code that the workspace's tests do not build
(`skyzfsd --features test-hooks`, `skyzfs-ublk-sys --features
control-test-program`, `skyzfs-agent-cli --features test-hooks`);
`CLAUDE.md` lists them and says how to run each.
Start with `CONTRIBUTING.md`: *no code without a failing test first*.

## License

Copyright 2026 Sky Computing LLC. Licensed under the Functional Source
License, Version 1.1, ALv2 Future License (`FSL-1.1-ALv2`). See
[`LICENSE`](LICENSE) for the full text. Each version becomes available
under the Apache License, Version 2.0 on the second anniversary of its
release.
