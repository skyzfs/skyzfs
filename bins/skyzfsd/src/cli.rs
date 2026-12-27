//! The command line of `skyzfsd`, and its exit statuses.
//!
//! ```text
//! skyzfsd create --dir DIR --size BYTES [--run-dir DIR] [--zero-fill]
//!                [--endpoint URL --bucket BUCKET --volume NAME]
//!                [--passphrase-file PATH | --passphrase-env NAME | --passphrase-stdin
//!                 | --generate-passphrase-file PATH | --no-encryption]
//!                [--recovery-key-file PATH | --no-recovery-key]
//!                [--kdf-lock-dir DIR] [--kdf-lock-wait-s N]
//! skyzfsd clone  --dir DIR --endpoint URL --bucket BUCKET --volume NAME
//!                --from SOURCE --snapshot T [--bound BYTES] [--manifest-out PATH] [--without-manifest]
//!                [--run-dir DIR]
//! skyzfsd delete --clone --endpoint URL --bucket BUCKET --volume NAME --from SOURCE [--dir DIR]
//! skyzfsd serve  --dir DIR [--run-dir DIR] [--acknowledge-failure] [--kernel-has-async-delete]
//!                [--queues 1] [--depth N] [--io-threads N] [--hold-cuts]
//!                [--intent-region-mib N] [--no-intent-header-sync]
//!                [--holder NAME] [--lease-ttl-s N] [--serve-without-upload]
//!                [--read-ahead-kib N] [--stop-limit-s N] [--hydrate[=MIB]]
//!                [--metrics-listen IP:PORT | --metrics-socket[=PATH]]
//!                [--passphrase-file PATH | --passphrase-env NAME | --passphrase-stdin
//!                 | --recovery-key-file PATH] [--slot N]
//!                [--kdf-lock-dir DIR] [--kdf-lock-wait-s N]
//! skyzfsd detach --dir DIR [--run-dir DIR] [--kernel-has-async-delete]
//! skyzfsd demote --dir DIR [--bound BYTES] [--run-dir DIR] [--dry-run]
//! skyzfsd status --dir DIR [--run-dir DIR]
//! skyzfsd accept-refs --dir DIR [--run-dir DIR] [--yes]
//!                (--passphrase-file PATH | --passphrase-env NAME | --passphrase-stdin
//!                 | --recovery-key-file PATH) [--slot N]
//!                [--kdf-lock-dir DIR] [--kdf-lock-wait-s N]
//! skyzfsd key add --dir DIR SOURCE [--slot N]
//!                (--new-passphrase-file PATH | --new-recovery-key-file PATH)
//! skyzfsd key remove --dir DIR SOURCE [--slot N] --position N [--yes]
//! skyzfsd key change --dir DIR SOURCE [--slot N] --new-passphrase-file PATH
//! skyzfsd key restore-header --dir DIR --from FILE [--generation N] [--yes] [SOURCE [--slot N]]
//!                (each key command also [--kdf-lock-dir DIR] [--kdf-lock-wait-s N];
//!                 SOURCE: --passphrase-file PATH | --passphrase-env NAME
//!                 | --passphrase-stdin | --recovery-key-file PATH)
//!                (clone, delete --clone, rebase and demote of an encrypted volume
//!                 also take SOURCE [--slot N] [--kdf-lock-dir DIR] [--kdf-lock-wait-s N])
//! skyzfsd help
//! ```
//!
//! `--queues` takes only 1: this milestone serves one queue.
//!
//! There is no choice of a store: M1.3t removed the log store, and
//! M1.3t-d the option `--store` that was left of the choice. Given, it
//! is an option serve does not have.
//!
//! An option is `--name value` or `--name=value`, and is given at most
//! once. Numbers are decimal. Anything else is a usage error, which is
//! exit status 2 and changes nothing.
//!
//! # Options that are for tests
//!
//! Two overrides of the deployment rules (design §4.1), named so that
//! nobody uses them in production by accident:
//! `--unsafe-allow-unlocked-memory` and `--unsafe-allow-any-filesystem`,
//! on `serve`.
//!
//! And the fault hooks of the kernel rig, which exist only in a build
//! with the cargo feature `test-hooks`. In a default build each of them
//! is a usage error:
//!
//! - `create --base-pattern SEED`: a base that is not zeros;
//! - `create --cache-of-head` (with `--endpoint --bucket --volume`): a
//!   `cache` volume whose base is that volume's head in object storage,
//!   which uploads to it (M3.1c's rigs), and with it `--bound BYTES`,
//!   the bound of that `cache` volume, as `clone` takes it (M3.8); of
//!   an encrypted head, with a passphrase source (and `--slot N`) that
//!   opens its superblock (M4.5f step f5);
//! - `create --slot-params floor`: an encrypted create's slots made at
//!   the KDF's floor, and `create --kill-at-create
//!   recovery|sbcopy|put|reserved`: killed right after that step, as
//!   `kill -9` would (M4.5f step f5, the plan's Q16);
//! - `serve --fail-log-after N`: the volume fails, as after a failed
//!   sync of its image, once N requests that change it are completed:
//!   writes, write-zeroes and discards. Reads and flushes do not count.
//!   (The name is the log store's, which the rigs still use.);
//! - `serve --hold-one-request SECONDS:read:OFFSET`,
//!   `SECONDS:write:OFFSET` or `SECONDS:flush`: the first request of
//!   that kind that covers that byte is held for so long;
//! - `serve --hold-read-in-store SECONDS:OFFSET`: the first read that
//!   covers that byte is held in the store for so long, and not let go
//!   at a stop: an orderly stop waits for it up to `--stop-limit-s` and
//!   then ends as forced (exit 11). The daemon says on stderr when it
//!   begins to hold it (`skyzfs_local::inplace`'s `hold.rs`);
//! - `serve --boot-id-file PATH`: read the boot id from this file and
//!   not from the kernel;
//! - `serve --commit-delay-ms N`: every request's result is given to
//!   the kernel N ms after the store completed it. Nothing else waits;
//! - `serve --request-log PATH`: every request the kernel hands over
//!   and every answer it is given is appended to `PATH`, one line each
//!   (the format is in `record.rs`). With
//!   `--request-log-content whole`, every write's bytes are appended to
//!   `PATH.data` as well; `hash`, the default, keeps only a hash of each
//!   block a write covers;
//! - `serve` takes `SIGUSR2` as a command about held cuts, read from the
//!   volume's run directory (`cut_commands.rs`).

use std::path::PathBuf;
use std::time::Duration;

use crate::remote::Remote;
use skyzfs_local::inplace::IoMode;
use skyzfs_ublk::features::ASYNC_DELETE_OPTION;
use std::process::ExitCode;

/// Where the daemon keeps its notes and records unless told otherwise.
pub const DEFAULT_RUN_DIR: &str = "/run/skyzfsd";

/// The depth of a queue unless told otherwise: the contract's bound on
/// requests in flight.
pub const DEFAULT_DEPTH: u16 = 64;

/// The most a ublk queue takes (`UBLK_MAX_QUEUE_DEPTH`).
pub const MAX_DEPTH: u16 = 4096;

/// The most queues `serve` takes: one. M1 serves one queue; the option
/// is there so that it need not be added later, and any other number
/// is a usage error until more are served.
pub const MAX_QUEUES: u16 = 1;

/// The most I/O threads `--io-threads` gives the in-place store: the
/// store's own bound (`IoMode::MAX_THREADS`).
pub const MAX_IO_THREADS: u16 = io_threads(IoMode::MAX_THREADS);
/// The in-place store's I/O threads unless `--io-threads` is given: the
/// store's own default (`IoMode::DEFAULT_THREADS`). It rests on the
/// benchmark's slow-sync machines only and may change after a round on
/// the merged daemon; it is that one constant, and the help says it
/// (a test holds the two together).
pub const DEFAULT_IO_THREADS: u16 = io_threads(IoMode::DEFAULT_THREADS);
/// The longest holder's name `--holder` takes, in bytes: what the
/// status file's text holds.
pub const MAX_HOLDER: usize = 128;
/// A region of the intent map unless `--intent-region-mib` is given, in
/// MiB: the store's default.
pub const DEFAULT_INTENT_REGION_MIB: u64 = skyzfs_local::inplace::DEFAULT_INTENT_REGION >> 20;
/// The smallest region `--intent-region-mib` takes: 1 MiB, above the
/// store's own smallest.
pub const MIN_INTENT_REGION_MIB: u64 = 1;
/// The largest region `--intent-region-mib` takes: the store's.
pub const MAX_INTENT_REGION_MIB: u64 = skyzfs_local::inplace::MAX_INTENT_REGION >> 20;
/// The smallest read-ahead `--read-ahead-kib` takes: 64 KiB (the lead's
/// ruling on M3.1b).
pub const MIN_READ_AHEAD_KIB: u64 = 64;
/// The largest read-ahead `--read-ahead-kib` takes: 1 MiB, the store's.
pub const MAX_READ_AHEAD_KIB: u64 = skyzfs_local::inplace::MAX_READ_AHEAD >> 10;
/// The read-ahead of a `cache` volume unless `--read-ahead-kib` is
/// given: the store's, 256 KiB.
pub const DEFAULT_READ_AHEAD_KIB: u64 = skyzfs_local::inplace::DEFAULT_READ_AHEAD >> 10;
/// The smallest cap `--read-ahead-cap-mib` takes: 1 MiB, a window of
/// the largest read-ahead (M3.8, step 7).
pub const MIN_READ_AHEAD_CAP_MIB: u64 = 1;
/// The largest cap `--read-ahead-cap-mib` takes: 16 GiB, above the most
/// the read-ahead could hold before it had a cap (about 3 x the largest
/// depth x the largest window, 12 GiB).
pub const MAX_READ_AHEAD_CAP_MIB: u64 = 16 << 10;
/// The least rate `--hydrate=MIB` takes: 1 MiB of blocks a second.
pub const MIN_HYDRATE_MIB: u64 = 1;
/// The largest rate `--hydrate=MIB` takes: 4 GiB of blocks a second.
pub const MAX_HYDRATE_MIB: u64 = 4096;
/// The rate of a bare `--hydrate`: the store's, 32 MiB a second
/// (`skyzfs_local::inplace::DEFAULT_HYDRATE_RATE`).
pub const DEFAULT_HYDRATE_MIB: u64 = skyzfs_local::inplace::DEFAULT_HYDRATE_RATE >> 20;
/// The cap on a `cache` volume's read-ahead under way unless
/// `--read-ahead-cap-mib` is given: the store's, 256 MiB (the lead's
/// ruling on the review of #240).
pub const DEFAULT_READ_AHEAD_CAP_MIB: u64 = skyzfs_local::inplace::DEFAULT_READ_AHEAD_CAP >> 20;
/// How long a stop waits for the requests the store holds unless
/// `--stop-limit-s` is given: 10 s (the lead's ruling on finding 8 of
/// #203's review).
pub const DEFAULT_STOP_LIMIT_S: u64 = 10;
/// The shortest limit `--stop-limit-s` takes.
pub const MIN_STOP_LIMIT_S: u64 = 1;
/// The longest limit `--stop-limit-s` takes: an hour.
pub const MAX_STOP_LIMIT_S: u64 = 3600;

/// A count of the store's I/O threads as the command line takes it;
/// one that does not fit does not compile.
const fn io_threads(n: usize) -> u16 {
    assert!(n <= u16::MAX as usize, "more I/O threads than a u16");
    n as u16
}

/// One mebibyte: a volume's size is a multiple of it.
const MIB: u64 = 1 << 20;

/// What is printed with a usage error ([`usage`]).
pub const USAGE: &str = "usage:
  skyzfsd create --dir DIR --size BYTES [--run-dir DIR] [--zero-fill]
                 [--endpoint URL --bucket BUCKET --volume NAME]
                 [--passphrase-file PATH | --passphrase-env NAME | --passphrase-stdin
                  | --generate-passphrase-file PATH | --no-encryption]
                 [--recovery-key-file PATH | --no-recovery-key]
                 [--kdf-lock-dir DIR] [--kdf-lock-wait-s N]
  skyzfsd clone  --dir DIR --endpoint URL --bucket BUCKET --volume NAME
                 --from SOURCE --snapshot T [--bound BYTES] [--manifest-out PATH]
                 [--without-manifest] [--run-dir DIR]
  skyzfsd delete --clone --endpoint URL --bucket BUCKET --volume NAME --from SOURCE [--dir DIR]
  skyzfsd serve  --dir DIR [--run-dir DIR] [--acknowledge-failure] [--queues 1] [--depth N]
                 [--io-threads N] [--hold-cuts] [--intent-region-mib N] [--no-intent-header-sync]
                 [--holder NAME] [--lease-ttl-s N] [--serve-without-upload]
                 [--read-ahead-kib N] [--read-ahead-cap-mib N] [--stop-limit-s N]
                 [--sweep] [--sweep-first-s N] [--sweep-floor-s N] [--sweep-limit-s N]
                 [--hydrate[=MIB]] [--kernel-has-async-delete]
                 [--metrics-listen IP:PORT | --metrics-socket[=PATH]]
                 [--passphrase-file PATH | --passphrase-env NAME | --passphrase-stdin
                  | --recovery-key-file PATH] [--slot N]
                 [--kdf-lock-dir DIR] [--kdf-lock-wait-s N]
                 (one queue is all this version serves)
  skyzfsd detach --dir DIR [--run-dir DIR] [--kernel-has-async-delete]
  skyzfsd rebase --dir DIR --discard-local --pool-exported[=agent] [--onto HEAD --yes]
                 [--run-dir DIR]
  skyzfsd rebase --dir DIR --keep-local --pool-exported[=agent] [--onto HEAD --yes]
                 [--run-dir DIR]
  skyzfsd rebase --dir DIR --keep-local --abort --yes [--run-dir DIR]
  skyzfsd demote --dir DIR [--bound BYTES] [--run-dir DIR] [--dry-run]
  skyzfsd status --dir DIR [--run-dir DIR]
  skyzfsd cuts   --dir DIR [--run-dir DIR]
  skyzfsd publish --dir DIR --name T --attachment HEX --state HEX --after C --group G
                 [--manifest FILE] [--expiry-s N] [--run-dir DIR]
  skyzfsd publish-progress --dir DIR --name T [--run-dir DIR]
  skyzfsd withdraw --dir DIR --name T [--run-dir DIR]
  skyzfsd look   --dir DIR --name T [--run-dir DIR]
  skyzfsd retire --dir DIR --name T --commit H [--run-dir DIR]
  skyzfsd volume --dir DIR [--run-dir DIR]
  skyzfsd read   --dir DIR --offset O --length L --out FILE [--run-dir DIR]
  skyzfsd sweep  --dir DIR [--force] [--run-dir DIR]
  skyzfsd accept-refs --dir DIR [--run-dir DIR] [--yes]
                 (--passphrase-file PATH | --passphrase-env NAME | --passphrase-stdin
                  | --recovery-key-file PATH) [--slot N]
                 [--kdf-lock-dir DIR] [--kdf-lock-wait-s N]
  skyzfsd key add --dir DIR SOURCE [--slot N]
                 (--new-passphrase-file PATH | --new-recovery-key-file PATH)
  skyzfsd key remove --dir DIR SOURCE [--slot N] --position N [--yes]
  skyzfsd key change --dir DIR SOURCE [--slot N] --new-passphrase-file PATH
  skyzfsd key restore-header --dir DIR --from FILE [--generation N] [--yes] [SOURCE [--slot N]]
                 (each key command also [--kdf-lock-dir DIR] [--kdf-lock-wait-s N];
                  SOURCE: --passphrase-file PATH | --passphrase-env NAME
                  | --passphrase-stdin | --recovery-key-file PATH)
                 (clone, delete --clone, rebase and demote of an encrypted volume
                  also take SOURCE [--slot N] [--kdf-lock-dir DIR] [--kdf-lock-wait-s N])
  skyzfsd help";

/// The test hooks, which a build with the feature `test-hooks` takes and
/// lists after [`USAGE`] and [`HELP`], and a default build refuses (see
/// the module documentation). The kernel rig reads this list to see
/// what a build takes (`serve --help`, a usage error, prints it).
pub const HOOKS_USAGE: &str = "test hooks of this build (feature test-hooks):
  skyzfsd create ... [--base-pattern SEED] [--cache-of-head [--bound BYTES]]
                 [--slot-params floor] [--kill-at-create recovery|sbcopy|put|reserved]
  skyzfsd clone  ... [--kill-at pin|superblock|clone-base|commit|head|manifest|record|volume]
                 (manifest with --manifest-out only)
  skyzfsd delete ... [--kill-at lease|head|superblock|clone-base|objects|pins]
  skyzfsd serve  ... [--fail-log-after N] [--hold-one-request SECONDS:read|write:OFFSET]
                 [--hold-one-request SECONDS:flush] [--boot-id-file PATH]
                 [--commit-delay-ms N] [--request-log PATH] [--request-log-content hash|whole]
                 [--refuse-one-commit read|write:OFFSET] [--refuse-one-commit flush]
                 [--refuse-one-fetch start|recovery]
                 [--kill-at-upload put:N|swap:N|manifest:N|publish:N|retire:N]
                 [--kill-at-upload carry-put:N|carry-swap:N]
                 [--kill-at-upload pending:N|advance:N]
                 [--hold-read-in-store SECONDS:OFFSET]
                 [--kill-at-evict mark:N|page:N|sync:N|punch:N]
                 [--kill-at-promote new|rename|sync|remove] (with --hydrate)
                 [--plant hold-error|no-fallback|no-evict|no-wake|no-start-check|punch-first]...
                 [--plant promote-map-first|hydrate-evicts|hydrate-overwrites]... (with --hydrate)
                 (--plant again for more than one, each name once; three pairs are refused)
                 [--plant discard-keeps-on-write|give-no-mask|d-not-cleared-at-let-go]...
                 [--plant d-by-c-summary|rewind-keeps-d|rewind-not-whole]...
                 [--plant no-rewind-start-check]... [--kill-at-freeze mark]
                 (discard tracking's, M4.2: on a complete volume that holds cuts)
                 [--plant no-import-check]... (on a volume that holds cuts)
                 [--kill-at-sweep manifest:N|commit:N|node:N|seg:N] (M4.4)
                 [--plant sweep-parent-not-rooted|sweep-pins-not-rooted]...
                 [--plant sweep-reader-not-rooted|sweep-reader-never-expires]...
                 [--plant sweep-bottom-up|sweep-lost-ignored|sweep-unsure-ignored]...
                 [--plant sweep-basepin-not-rooted|sweep-known-not-rooted]...
                 [--plant sweep-ready-not-rooted|sweep-per-round]... (with --sweep, M4.4)
                 [--pause-after-unlock FILE] (M4.5f: pid written to FILE once the start
                 is done, the serve going on once FILE is removed)
  skyzfsd rebase ... [--kill-at-rebase record|begun|token|slots|map|punch|removed]
                 (with --discard-local)
  skyzfsd rebase ... [--kill-at-rebase record|begun|fetch:N|firm|batch:N|copies|token]
                 [--kill-at-rebase rebased|removed] (with --keep-local)
                 [--kill-at-rebase abort|removed] (with --keep-local --abort)
                 [--plant keep-base-early|keep-evict-early|keep-copies-first]...
                 [--plant keep-no-slot-check|keep-no-refusal]... (with --keep-local)
                 (--plant again for more than one, each name once)
  skyzfsd demote ... [--kill-at-demote token|map|synced|new|rename|sync]
                 [--plant demote-switch-first|demote-block-absent|demote-named-taken]...
                 [--plant demote-unnamed]...
                 (--plant again for more than one, each name once)";

/// What a usage error prints: [`USAGE`], and in a build with the test
/// hooks [`HOOKS_USAGE`] after it.
pub fn usage() -> String {
    with_hooks(USAGE)
}

/// What `help` prints: [`HELP`], and in a build with the test hooks
/// [`HOOKS_USAGE`] after it.
pub fn help() -> String {
    with_hooks(HELP)
}

fn with_hooks(text: &str) -> String {
    if cfg!(feature = "test-hooks") {
        format!("{text}\n\n{HOOKS_USAGE}")
    } else {
        text.to_string()
    }
}

/// What `help` prints: the usage, and what an operator has to know
/// before using a command.
pub const HELP: &str = "skyzfsd: one volume of the local store, served as a ublk device.

  It needs Linux 6.11 or later with the ublk driver: the driver's
  features UBLK_F_USER_RECOVERY, UBLK_F_USER_RECOVERY_REISSUE and
  UBLK_F_CMD_IOCTL_ENCODE, its command UBLK_U_CMD_GET_FEATURES (6.5),
  and its asynchronous delete UBLK_U_CMD_DEL_DEV_ASYNC, without which
  the daemon cannot give up a failed volume's device. The kernel's
  header names that command from 6.9, but its driver executes it from
  6.11 (the drivers of 6.9 and 6.10 answer it ENOTSUPP).
  serve, before it locks the volume, opens its store or adds or takes
  over a device, and detach, once it has the volume's lock and has
  found a record of a device of this boot and before it looks at or
  deletes that device, ask the driver for its features and read the
  kernel's release (uname -r). They refuse, naming what is missing, on
  a kernel that lacks a feature or whose release is below 6.11 or
  does not begin with a major and a minor number. A refused serve
  leaves a device of the volume that waits for a server as it is.
  The asynchronous delete has no feature bit. A kernel whose ublk
  driver executes it under an older release (a distribution kernel
  with the driver backported, or a 6.9.y or 6.10.y that carries the
  fix) is served when the operator says so with
  --kernel-has-async-delete, given to serve and to detach: the release
  is then not read, and the features are still checked. Say it only of
  a kernel whose driver is known to execute the command: nothing
  checks it before a delete needs it, and a delete it does not know
  fails and leaves the device.

  skyzfsd create --dir DIR --size BYTES [--run-dir DIR] [--zero-fill]
                 [--endpoint URL --bucket BUCKET --volume NAME]
                 [--passphrase-file PATH | --passphrase-env NAME | --passphrase-stdin
                  | --generate-passphrase-file PATH | --no-encryption]
                 [--recovery-key-file PATH | --no-recovery-key]
                 [--kdf-lock-dir DIR] [--kdf-lock-wait-s N]
      Make a new, empty volume in DIR. DIR is made if it is missing
      (its parent must exist) and must hold no volume and no file but
      what an interrupted create leaves (lock, home.new, home.img,
      volume.new: files under exactly these names are removed, whoever
      put them there); a create that fails removes a DIR it made. The
      file volume, made last, says what the volume is. BYTES is a multiple of 1 MiB. One
      line is printed: the size, the volume's id and the store's
      identity.
      --zero-fill writes the new image with zeros and syncs it, so that
      no later write of the in-place store allocates, and says how long
      that took. Without it the image is a hole, and the first write to
      each block allocates it.
      If a volume in DIR failed in this boot, create warns: the note
      of that failure stays, and counts for the new volume.
      --endpoint URL --bucket BUCKET --volume NAME (all three or none)
      make the volume NAME in object storage first, empty, and write
      its place in the file remote in DIR: serve then uploads the
      pool's cuts to it. NAME is 1 to 63 characters of A-Z, a-z, 0-9,
      '.', '-' and '_', beginning with a letter or a digit. Where the
      volume NAME is there already, create takes it only as a create
      leaves it (the same size, empty, not a clone, never served), and
      otherwise refuses (status 1) and makes nothing in DIR; a create
      of the name under way, or one that stopped before the volume's
      head, counts as a volume of its size, and the refusal names the
      object whose deletion frees the name. The keys
      are AWS_ACCESS_KEY_ID and AWS_SECRET_ACCESS_KEY where both are
      set and AWS_SESSION_TOKEN is not, else the AWS SDK's own chain
      (which takes all three); they are never written. The region is
      AWS_REGION, or us-east-1 where it is unset. The line
      printed names the volume in object storage. A volume created
      without these options is served with no upload, and cannot be
      given a place later.
      With --endpoint, one choice of encryption: a passphrase source
      (--passphrase-file PATH, --passphrase-env NAME or
      --passphrase-stdin, read as serve reads it),
      --generate-passphrase-file PATH (32 random bytes as 52 base32
      characters, written to a new file of mode 0400; a file there
      already is taken only in that form, as the passphrase of an
      earlier run of the same create, and anything else is refused),
      or --no-encryption. Encrypted, the volume in object
      storage is sealed under a new volume key, opened by the
      passphrase's slot (position 0) and, with --recovery-key-file PATH,
      by a recovery slot (position 1) whose passphrase is written, with
      the superblock, to a new file at PATH (mode 0400, never
      replaced); --no-recovery-key makes no recovery slot. One of the
      two is required. The superblock is kept in DIR as sb.copy, the
      key's expectation in remote and the refs version in refs.mark;
      each slot is made under the node's KDF lock (--kdf-lock-dir DIR,
      /run/skyzfs unless given, a directory of this user's only;
      --kdf-lock-wait-s N, 1 to 3600, 300 unless given). A create cut
      off is made by the same command again, from the files it left:
      the same key, never a new one. A create that finds the name taken
      by another create refuses (status 1) with the same words whatever
      the passphrases, and removes its own files; a passphrase that does
      not open the files left is refused with status 19, and they are
      left. A refs.mark of another volume in DIR is replaced, and said.
      --no-encryption is the plain create, its remote of version 2 with
      encryption none. A create with --endpoint and no choice of
      encryption is refused (status 2), nothing read and nothing made.
      Every option of the key needs --endpoint (status 2 without), and
      create makes itself not dumpable (PR_SET_DUMPABLE 0) first.

  skyzfsd clone --dir DIR --endpoint URL --bucket BUCKET --volume NAME
                --from SOURCE --snapshot T [--bound BYTES] [--manifest-out PATH]
                [--without-manifest] [--run-dir DIR]
      Make the volume NAME in object storage a clone of the snapshot T
      that the volume SOURCE in the same bucket published, and a cache
      volume of it in DIR (as create makes DIR) that serve serves by
      fetching each block it does not hold. A clone is made only of a
      published snapshot: one with no ref, or whose row cannot be read,
      is refused, as is one whose ZFS manifest does not have the length
      and hash its row records. The snapshot is pinned for the clone
      (holder clone:NAME), in one step with a check that it was not
      withdrawn or published again meanwhile; delete --clone takes away
      the pin of a clone that was made (one left by a clone that was
      refused past it is released by the same command run again, or by
      delete --clone). A pin keeps T from being retired only where
      every skyzfsd and skyzfs-agent that retires SOURCE's snapshots is
      of this version or later: an older one retires T without looking
      for pins. NAME's first commit is the snapshot's data,
      and the volume in DIR is made from it, with the pool's four labels
      read from it and held, so that the first serve reads them with no
      fetch. The size is SOURCE's. Where NAME is there already, clone
      takes it only as a clone of the same snapshot leaves it (never
      served, of the same size, with no data of its own) and otherwise
      refuses (status 1) and makes nothing in DIR: a clone cut off in
      object storage is made by the same command again. So is one cut
      off in DIR: DIR must be missing or empty, or hold only what this
      command left there; another clone's record, a volume with no
      record, a file remote that names another place, or anything else
      is refused before T is pinned. Where DIR holds the record of this
      clone, clone only finds NAME and its pin on T, which the run that
      wrote the record placed, and where they are not there it refuses
      and pins and makes nothing. A clone killed as it wrote its record
      can leave a file clone.new.HEX (clone.new from the version
      before): DIR may hold it, nothing reads or removes it, and the
      clone names it when it is done; remove it once no clone runs into
      DIR. Two refusals come after the place:
      another clone's record that lands in DIR after clone looked (two
      clones made into one DIR at once), which keeps the pin and the
      NAME this run placed; and a record of NAME whose commit, first
      commit or manifest is not of the clone object storage holds,
      which adds neither. delete --clone removes a pin and NAME so
      kept; the same clone into another DIR takes them. NAME and SOURCE
      follow create's rule for a name, and T is 1 to 128 of A-Z, a-z,
      0-9, '.', '-' and '_'. --manifest-out PATH writes the checked
      manifest to PATH (replacing a file there, synced), before DIR is
      made. A snapshot published with no manifest is refused unless
      --without-manifest is given: it is then cloned as best effort,
      the line says so, and --manifest-out writes an empty file;
      skyzfs-agent's restore refuses such a clone. The keys and the
      region are create's. One line is printed:
      the size, the volume's id and identity, NAME, the snapshot's
      commit, and the pool's transaction group of the cut it was
      published from.
      --bound BYTES gives the cache volume a bound: the most bytes on
      this node's flash it may hold, its image, the copies of held cuts
      and its state together. It is recorded in DIR with the node's
      zfs_dirty_data_max, read from
      /sys/module/zfs/parameters/zfs_dirty_data_max where the volume is
      to be made (a clone with --bound then refuses with status 1,
      naming that file, where it cannot be read; a run again that finds
      its volume reads nothing). BYTES must be at least the least this
      node allows for the clone's size: 3 x zfs_dirty_data_max rounded
      up to whole 4 MiB regions, the copies' bound, the state's files
      and the labels' 1 MiB. A bound under it is refused, once the
      snapshot's size is read and before anything is pinned or made,
      with status 2 and the least in words. This version records the
      bound, and status shows it with what the volume holds (its cache_
      lines), but nothing is evicted: the volume is served as one with
      no bound. Without --bound the volume has none, and
      zfs_dirty_data_max is not read.

  skyzfsd delete --clone --endpoint URL --bucket BUCKET --volume NAME --from SOURCE [--dir DIR]
      Delete the clone NAME of the volume SOURCE in object storage: its
      head with the row of its last upload, its superblock and its
      clone base, and then every pin clone:NAME on SOURCE's snapshots
      with its row, in that order, so that a delete cut off leaves at
      worst a pin with no clone, which keeps blocks of SOURCE and loses
      none. The same command deletes what is left; on a name with
      nothing left it says so and exits 0. A name under which only
      a pin is left is accepted. NAME is deleted for every instance
      that served it. With the head go NAME's own base pin row
      (skyzfs/basepin/HOLDER, of the daemon that last held NAME's
      lease); another instance's base pin row does not refuse the
      delete: it is left, and said as stray with the age of the commit
      it names, and the objects under NAME that it names are deleted
      with the rest. A reader pin past its expiry and 15 s of the
      store's clock (left by a reader killed mid-read) is set aside
      first. NAME's commits, nodes, segments and manifests are deleted,
      top-down, before the pins on SOURCE are let go. NAME's lease is
      taken first, at a newer epoch where NAME was served, which fences
      the daemon that served it, and let go at the end; the lease row is
      kept, so that a later serve of the name takes it at a newer epoch
      still. clone and create take the name again once the delete has
      let its lease go, and refuse it while the delete holds it (a delete
      under way or cut off: run it again). Refused with nothing deleted, status
      5: a NAME whose lease is live (a daemon serves it, or was killed
      less than a lease's time ago), or whose head moved or lease was
      taken while it was being deleted. Refused with nothing deleted,
      status 1: a NAME that is not a clone of SOURCE (a volume create
      made, a clone of another volume, a superblock alone with no pin on
      SOURCE); a clone with refs other than its head (snapshots of it
      published) or rows other than that of its last upload, base pin
      rows and reader pin rows; a clone a reader still pins (a reader
      pin not yet past its expiry and 15 s); DIR a symbolic link or not
      a directory. Object
      storage failing is status 1 too, and says what was deleted before.
      With --dir DIR, the volume in DIR is locked for the whole delete,
      and refused while a daemon serves it (status 5) or where DIR holds
      the record of another clone (status 1); nothing in DIR is changed
      or removed, and a DIR that is missing, or holds no volume lock, is
      not locked. The keys and the region are create's. One line is
      printed: what was deleted.

  skyzfsd serve --dir DIR [--run-dir DIR] [--acknowledge-failure] [--queues 1] [--depth N]
                [--io-threads N] [--hold-cuts] [--intent-region-mib N] [--no-intent-header-sync]
                [--holder NAME] [--lease-ttl-s N] [--serve-without-upload]
                [--read-ahead-kib N] [--read-ahead-cap-mib N] [--stop-limit-s N]
                [--sweep] [--sweep-first-s N] [--sweep-floor-s N] [--sweep-limit-s N]
                [--hydrate[=MIB]] [--kernel-has-async-delete]
                [--metrics-listen IP:PORT | --metrics-socket[=PATH]]
                [--passphrase-file PATH | --passphrase-env NAME | --passphrase-stdin
                 | --recovery-key-file PATH] [--slot N]
                [--kdf-lock-dir DIR] [--kdf-lock-wait-s N]
      Serve the volume until SIGTERM. When the device serves, one line
      is printed: ready /dev/ublkbN.
      If another instance holds the volume, serve tries again for 2 s
      (20 times, 100 ms apart) and then exits with status 5.
      If the volume's own device is still shown as live by the kernel
      (the server before this one was killed a moment ago), serve asks
      again for up to 5 s before it gives up with status 5.
      A volume that failed in this boot (a write or sync of its image)
      is not served again (status 4). If no client held its device,
      --acknowledge-failure serves it: what was acknowledged to nobody
      may be gone. If a client held the device, the volume is not
      served again before a reboot, whatever is given.
      One queue is all this version serves.
      The volume is served from its home image alone: each write is
      written where it belongs, and a flush syncs the image. At a power
      cut it keeps what the block contract asks (a volatile-cache
      disk): what a completed flush covered is there, and any other
      block may hold its content as of the last flush, any version
      written since, or a mix of those within the block. A failure is
      final. The start syncs the image and drops the kernel's cache of
      it, so that it serves only what the disk holds: it refuses the
      volume where pages stay cached or the kernel cannot count them
      (cachestat, Linux 6.5), and the first reads after it are cold.
      The image is read and written by direct I/O (O_DIRECT), past the
      kernel's cache: the start refuses a file system that offers none,
      or whose unit for it (STATX_DIOALIGN) is above 4 KiB.
      --io-threads N (1 to 64, 8 unless given) does the reads and
      writes on N threads of their own, so that up to N reach the disk
      at once.
      --depth N (1 to 4096) is how many requests the queue of a device
      this serve adds takes at once; a device taken over keeps its own.
      Unless given it is 64, but on a cache volume with a bound (clone
      --bound), whose writes the bound may hold, each keeping its
      request: there it is the next power of two at or above
      zfs_vdev_max_active (the most I/Os ZFS keeps in flight to one
      leaf vdev), read from /sys/module/zfs/parameters/zfs_vdev_max_active
      at the start, at least 64 and at most 256, and 256 where it
      cannot be read. The depth costs memory: each request the queue
      takes has two buffers of 1 MiB, so about 2 MiB of memory locked
      per request while serve runs: 128 MiB at depth 64, 512 MiB at
      256, 8 GiB at 4096. The read-ahead has a cap of its own
      (--read-ahead-cap-mib, below).
      SIGTERM or SIGINT stops serve in order: nothing more is taken,
      what the store holds is completed and answered, and serve ends
      with status 0. A request the store holds may wait for long (a read
      of a cache volume while object storage is out of reach): the stop
      waits for such requests for N seconds at most (--stop-limit-s, 1
      to 3600, 10 unless given), then ends as after a kill, without
      answering them, with status 11. The device then waits for the
      next server, which the kernel hands those requests again.
      A volume made by a daemon with a log store (before M1.3t) is
      refused, as is a directory whose file volume is missing or
      damaged: none of these fails the volume. Create it again.
      --hold-cuts holds the pool's newest cuts as they were (design
      §5.2): before a write changes a block a held cut reads, the block
      is copied into copies.img beside the image, up to a bound of
      1/256 of the volume (at least 256 MiB). The cuts' state is kept
      in the run directory's volume directory (cuts.state, on tmpfs),
      allocated and locked in memory at the start: 146 MiB for each
      TiB of the volume, and at least 1 MiB. A start that cannot
      allocate or lock it is refused (exit 1) before a device is
      touched, and says what limit refused it. A later start in the
      same boot takes the state up if the copies file syncs and no
      failure is acknowledged; otherwise it begins a new one. A held
      cut is let go once it is uploaded (below), or by the test hooks
      in a build that has them. Off unless given; a volume that is
      uploaded holds its cuts without it.
      With --hold-cuts the volume also keeps intent.map beside the
      image: a bit for each region, set and synced before the first
      write into a region that was clean since the newest cut
      committed, so that after a restart of the machine, or a failure
      that is acknowledged, the next cut holds only the regions it
      names. --intent-region-mib N (a power of two from 1 to 1024, 4
      unless given) sets the size of a region; only with --hold-cuts.
      A start with another size than the map's counts the whole volume
      once. A start that cannot write and sync the map is refused
      (exit 1); a write that cannot fails the volume. When a cut is
      committed the map's header names it, and a sync of the map begins
      once the header is written, beside the device's requests. The
      release does not wait for it, but one sync of the map runs at a
      time: a write into a region the release has just cleared waits
      for it to end, then for a sync of its own. One that fails fails
      the volume. With --no-intent-header-sync (only with --hold-cuts)
      the header is written without a sync: a power cut that loses it
      costs one whole upload. The status says which (intent_header_sync).
      A volume created with --endpoint (it has the file remote) is
      uploaded: its cuts are held as with --hold-cuts, and a thread
      uploads each to the volume in object storage and lets it go. The
      upload holds the volume's lease there, as NAME (--holder; unless
      given, the host's name, a colon and /etc/machine-id, and a start
      with no machine id is refused), for N seconds (--lease-ttl-s, 3
      to 3600, 30 unless given), renewed every third of that. A NAME
      must mean one daemon: the lease cannot tell two of one name
      apart. Never serve a copy of a volume's files under the name of
      the original, a copy in a cloned VM image included (a clone
      copies the machine id): give the copy its own --holder. The
      lease is taken after the store opens and before a device is
      added or taken over, within 10 s. Where another holder has it,
      serve refuses (status 10) and adds or takes over no device;
      --serve-without-upload serves the volume all the same, with no
      upload. Where object
      storage cannot be reached in time, the volume is served and the
      lease taken when it can. A lease lost while serving stops the
      uploads, and the volume is served on. SIGTERM lets the lease go;
      any other end keeps it until its time runs out. status shows the
      upload. The three options are refused (status 1) for a volume
      with no file remote.
      An encrypted volume (its file remote, version 2, names the
      encryption and pins its key) is unlocked before memory is
      locked: its passphrase is read from one source, never the
      command line: --passphrase-file PATH (a regular file of the
      daemon's user with no group or other permission, opened as
      itself and not through a link), --passphrase-env NAME (weak: the
      process's environment keeps it), --passphrase-stdin, or
      --recovery-key-file PATH (the slot the file names); one trailing
      newline is stripped, and an empty passphrase is refused (status
      2). The volume's superblock, the file sb.copy in DIR, is opened
      with it: each slot in turn, or the one --slot N (0 to 7) names,
      under the node's KDF lock, the file kdf.lock in --kdf-lock-dir
      DIR (/run/skyzfs unless given; made 0700 where missing, and
      refused, status 2, where it or its file is a link, another
      user's, or open to its group or others), for which a start waits
      --kdf-lock-wait-s N (1 to 3600, 300 unless given) and then is
      refused (status 2) naming who holds it; where the directory
      cannot be made, the KDF runs without the lock, with a warning.
      A passphrase that does not open it, a damaged superblock, or one
      that is not the key remote pins, is refused with status 19 and
      the same words for each. With no sb.copy, the superblock is read
      from object storage (within 30 s) and written as sb.copy; where
      storage does not answer or holds none, serve is refused (status
      1), unless --serve-without-upload serves the volume with no
      upload (a cache volume is refused all the same). The source and
      --slot are refused (status 2) for a volume that is not
      encrypted, and so is a file sb.copy beside such a volume's
      remote. Every serve makes itself not dumpable (PR_SET_DUMPABLE
      0) first: no core dump holds a key, and its /proc/PID files
      belong to root.
      --sweep has the uploader sweep the volume's objects in object
      storage (M4.4): it deletes what no ref, pin, base pin, reader pin
      or publish under way keeps, at rest between two cuts, under the
      lease. Without it nothing is deleted. The first sweep is due
      --sweep-first-s after the lease is first held (600 unless given),
      none sooner than --sweep-floor-s after the last began (600 unless
      given), and each stops within --sweep-limit-s (60 unless given);
      the three are taken only with --sweep (status 2 otherwise). A
      volume whose refs are moved by tools other than the daemon's own
      (move-head, copy-ref, rollback, move-snap) is served without it.
      A cache volume (one made from a commit: clone makes one) reads each block it does not hold from that
      commit, in its place in object storage (its file remote), and with
      it, as far as storage answers, the blocks around it: the aligned
      window of N KiB that holds the miss (--read-ahead-kib, 64 to 1024
      and a multiple of 4, 256 unless given). The blocks read so beyond
      the reads' own, the read-ahead under way, are capped for the
      volume whatever the depth: --read-ahead-cap-mib N (1 to 16384,
      256 unless given). A miss whose window would take the read-ahead
      past the cap reads its own blocks only: its read-ahead is
      dropped, never waited for, and no read or write waits for the
      cap. A read's own blocks are held in memory while it waits, as
      its request is. A read waits while storage
      is out of reach; one the commit cannot answer (a block not there,
      or a commit or tree node that fails its hash check) fails, and the
      volume is served on. A block around a miss that cannot be read
      fails no read but its own. A cache volume takes cuts and uploads
      as any volume: a cut of it holds only the blocks it holds, and
      goes onto head only where head descends from the commit it was
      made from; where head does not, uploads stop and status says why
      (no_descent). --read-ahead-kib and --read-ahead-cap-mib are
      refused (status 1) for a volume that is not a cache volume, and a cache volume with no
      file remote is refused (status 1).
      --hydrate[=MIB] hydrates a cache volume in the background and
      promotes it: the blocks it does not hold are read from object
      storage in order, at MIB MiB a second at most (1 to 4096, 32
      unless given), below the reads and writes of the device: nothing
      is asked while a read waits for storage or a write is held, nor
      while the file system's free bytes are under the reserve and a
      headroom (the reserve again, at least 64 MiB). A write to a block
      keeps its data: what the walk reads never goes over it. Eviction
      is off while it hydrates. Once every block is held, the volume
      file is rewritten to say complete (a new file, synced, renamed,
      the directory synced), then the present map is removed: from the
      next start the volume is a complete volume, and nothing is
      fetched or evicted from then on. While a cut that counts the whole
      volume is held, the volume file is rewritten only once that cut is
      committed: a line says so, and cache_hydrate stays running with
      cache_hydrated at cache_hydrate_total. status shows it (cache_hydrate:
      idle, running, held, waiting while storage is out of reach,
      promoted, stopped). A complete volume has nothing to hydrate:
      --hydrate is taken there and does nothing. A bounded cache volume
      whose bound cannot hold every block is refused (status 1). It is
      taken with --serve-without-upload: it reads, and uploads nothing.
      --metrics-listen IP:PORT or --metrics-socket[=PATH] answers GET
      /metrics with the status's numbers in Prometheus's text format
      (0.0.4): each as skyzfs_<key> with the label volume (the volume's
      directory), a counter's name ending in _total, a state as its code
      and skyzfs_<key>_info{value=WORD} 1, no text, the start token as
      the label start of skyzfs_start_info, and the bytes PUT as
      skyzfs_put_bytes_total{kind}, skyzfs_committed_bytes_total{kind},
      skyzfs_lost_bytes_total{reason}, skyzfs_not_a_cut_bytes_total{source}
      and skyzfs_put_bytes_sdk_extra_total{bucket}. Off unless given, and
      one of the two at most. IP is a literal (no name is looked up) of a
      loopback address, 127.0.0.0/8 or ::1, and any other is a usage
      error (status 2). The socket is of mode 0600, at PATH or, bare, at
      metrics in the volume's run directory; something there that is not
      a socket, or a socket that answers, is left and refused. One that
      cannot be listened on refuses the serve (status 1) before a device
      is touched. It shows what the status file shows, as of its last
      write, from a thread of its own: one scrape at a time, its request
      within 2 s and its answer within 2 s, or it is dropped. The
      counters start at 0 at each start: the bytes PUT between the last
      scrape and a kill -9 are never seen.

  skyzfsd detach --dir DIR [--run-dir DIR] [--kernel-has-async-delete]
      Delete the volume's device if no server serves it. It never stops
      a daemon: stop the daemon first (SIGTERM).
      Export the pool first. A pool whose device is deleted under it
      stays suspended, and the device keeps its number for as long as
      the pool holds it: detach then waits up to 5 s for the number to
      come free before it says so, with exit status 6.

  skyzfsd rebase --dir DIR --discard-local --pool-exported[=agent] [--onto HEAD --yes]
                 [--run-dir DIR]
      The way out of a cache volume's stop for want of a descent
      (status no_descent: head is neither the volume's base nor the
      commit of its pending cut). Offline only: refused with status 5
      while a daemon holds the volume or any device of this boot sits
      under its recorded number (a server is live, a device waits for
      one, or a deleted device is still held open by a pool that was
      not exported): stop the daemon, export the pool and detach first.
      --discard-local (else --keep-local, below; exactly one is given,
      status 2 otherwise): what this node
      holds of the volume and object storage does not is given up, the
      held cuts and every present block, and the volume becomes a cache
      volume of head as it is now: its base is head, no block is held,
      and the next serve's first cut goes up whole onto head. While
      no_descent holds the volume still serves, so what is to be kept
      can also be copied out of the live pool by hand before a discard. Nothing is written to object storage.
      --pool-exported is the caller's statement that the pool on the
      volume's device is exported, and is not checked: given by hand
      (bare) it is the operator's; the agent's form,
      --pool-exported=agent, which skyzfs-agent passes after it checked
      the pool, is the supported one. The record of the rebase says
      which was given.
      Without --yes it only reads and prints, one `key value` per line:
      head and its parent, the base and the pending cut as the stored
      present map has them, head's row, the lease in object storage,
      the bytes of the held cuts and the present bytes that a discard
      drops, and the command that approves it; then exits 2. Head is
      read without the lease. With --yes, --onto HEAD must name head as
      it is read again then (64 hexadecimal digits): where head moved
      since, it refuses with status 2 and changes nothing. The row read
      with head then is approved with it: a row that cannot be read is
      refused with status 2. Refused with status 12 where head descends
      from the base, or is its pending cut's commit (the next serve
      advances to it): nothing to rebase.
      The discard is recorded first (rebase.record in DIR), and every
      step of it can be run again: a rebase cut off is ended by the
      same command run again with --onto the recorded head and --yes
      (another --onto is refused, status 2), and serve refuses the
      volume until then (status 13). The image's blocks are deallocated
      at the end; a file system that cannot deallocate keeps them, and
      the line printed says so. One line is printed: the head, and the
      bytes dropped.

  skyzfsd rebase --dir DIR --keep-local --pool-exported[=agent] [--onto HEAD --yes]
                 [--run-dir DIR]
  skyzfsd rebase --dir DIR --keep-local --abort --yes [--run-dir DIR]
      The other way out of that stop (M3.10): the volume's content
      wins, whole. Every block the cache never held is fetched from the
      old base (the volume's base) and written into the image, and the
      volume's base becomes head as approved, so that the next serve's
      first cut, whole, goes up as a child of head whose content is
      exactly what this volume's pool holds. There is no merge: head's
      own changes are not in it. Nothing in object storage is deleted
      by it: the other writer's commits stay head and its ancestors, and
      where head does not descend from the old base this volume's own
      commits after the fork leave head's chain. The uploader's sweep
      (M4.4) keeps head, its parent and the commits a snapshot or a pin
      names, and collects the others. Offline only, refused with status 5 as the discard
      is, and the same refusals and dry run, with these besides: exit
      17 where the old base cannot be read (one block of it is
      fetched), nothing changed (discard instead); exit 18 where the
      file system has less free space than the volume needs with every
      block present, plus its copies' bound and state, less what the
      image holds already, plus the reserve (zfs_dirty_data_max) and
      hydration's headroom, nothing changed. The dry run prints, after
      the discard's lines: absent_bytes (fetched by the keep),
      first_cut_upload_bytes (the whole volume), free_needed_bytes,
      free_found_bytes (unknown where the file system cannot say),
      chain_to_ancestor (head's and the old base's commits back to
      their common ancestor, or none within the limit), history,
      liveness_warning (the first cut is whole and, under writes, may
      be abandoned at the copies' bound again and again; until it
      lands the volume stays over its bound and evicts nothing), and
      other_writer (stop it first: its lease refuses the first serve
      with status 10). With --yes, --onto HEAD as for the discard. The
      keep is recorded first and every step of it can be run again:
      one cut off is ended by the same command (a keep record is ended
      only by --keep-local, a discard's only by --discard-local:
      status 2), and serve refuses the volume until then (status 13).
      While it fetches it says `keep: batch N firm` on standard error
      each time the blocks fetched so far are made durable (every
      1 GiB, and at the end). Exit 17 or 18 while it fetches keeps the
      record: run it again once the cause is gone, or abort. A run
      that fails or is killed loses at most what it fetched since its
      last batch. Then the held cuts are given up (a new start token),
      the base becomes head, and the record is removed. One line is
      printed: the head and the bytes fetched.
      --keep-local --abort --yes rolls a keep back while its held cuts
      are still there: the volume's base and pending cut as they were,
      the record removed, the blocks fetched kept (they are the old
      base's); the volume serves again and stops for want of a descent
      as before. Refused with status 2 once the keep has given the
      held cuts up, and for a discard's record: run it again to end it.

  skyzfsd demote --dir DIR [--bound BYTES] [--run-dir DIR] [--dry-run]
      Make a complete volume a cache volume (M3.7), every block still
      held here, so that a bound can later give blocks back to object
      storage. Offline only: refused with status 5 while a daemon holds
      the volume or any device of this boot sits under its recorded
      number, as rebase is. The volume must be a committed cut's: its
      intent map kept by the last serve, naming a committed cut and no
      region (serve it with its uploads until every cut is up and status
      says intent_named 0, then stop it); head in object storage, read
      without the lease, must be that cut's commit, its row naming the
      cut. Head becomes the base, which what is evicted is read back
      from. Refused with status 2 where any of that does not hold, 4 on
      a volume marked failed, 1 with no file remote; a refusal changes
      nothing. --bound BYTES is the cache volume's bound, as clone takes
      it (zfs_dirty_data_max is read, and a bound under the least is
      refused with status 2); without it the volume is unbounded and
      nothing is evicted. The steps: the intent map and the start token
      renewed, the map naming every region (the next serve takes up the
      map, not the held cuts; head may hold holes of discards over
      blocks the image still holds, so the first serve uploads every
      block and evicts nothing until that cut is committed), the
      present map written with every block present and synced, then the
      volume file rewritten to say cache (a new file, synced, renamed,
      the directory synced). Cut off before the rename is durable the
      volume is complete, and its next start removes the half-made map;
      after, it is cache with every block present. Cut off after a step
      or inside the first (the intent map renewed, the token not yet)
      while complete, demote is refused with status 2 until the volume
      has been served and a cut taken since has been uploaded
      (intent_named 0). One line is printed: the
      base, the blocks and the bound, and with a bound the image's bytes
      (every block present) against its share of the bound (the bound
      less the copies' bound and the state) and how far over it the
      volume starts: a bound under about the volume's size leaves it
      over its share until eviction, once allowed, brings it down. serve
      --hydrate promotes it to complete again, with no fetch.
      --dry-run checks every one of the above, object storage included,
      and changes nothing: it prints the line the demotion would print,
      prefixed would demote, a line that says every region will be
      named and a whole upload follows, and a line that says nothing was
      changed,
      and exits 0; where the demotion would be refused (2, 4 or 5) it
      says why and exits 2; where it cannot tell (1: no file remote,
      object storage not answering, zfs_dirty_data_max unreadable) it
      exits 1. Not with --kill-at-demote.

  skyzfsd status --dir DIR [--run-dir DIR]
      Print the volume's state and the serving daemon's counters, one
      `key value` per line. It opens no store and asks no daemon.
      `cuts` counts the pool's transaction groups whose uberblock the
      daemon wrote and then saw a flush cover, from 0 at each start, and
      `cut_group` is the newest one's group. `cut_opens` says whether an
      import of the device as it was at that cut would open that group
      (`itself`), or open only with a rewind to it (`rewind`), as the
      uberblocks on the device were: the daemon reads them at its start.
      A pool made on a partition of the device, not on the whole device,
      makes no cuts.

  skyzfsd cuts --dir DIR [--run-dir DIR]
  skyzfsd publish --dir DIR --name T --attachment HEX --state HEX --after C --group G
                  [--manifest FILE] [--expiry-s N] [--run-dir DIR]
  skyzfsd publish-progress --dir DIR --name T [--run-dir DIR]
  skyzfsd withdraw --dir DIR --name T [--run-dir DIR]
  skyzfsd look --dir DIR --name T [--run-dir DIR]
  skyzfsd retire --dir DIR --name T --commit H [--run-dir DIR]
  skyzfsd volume --dir DIR [--run-dir DIR]
  skyzfsd read --dir DIR --offset O --length L --out FILE [--run-dir DIR]
  skyzfsd sweep --dir DIR [--force] [--run-dir DIR]
      Ask the daemon serving the volume, through its channel (the socket
      control in the volume's run directory, made before the daemon
      prints ready; a daemon answers only its own user and root), and print
      its answer, one line. Status 0 for an answer, 1 for a refusal
      (refused CODE TEXT) or no answer.
      cuts prints `cuts attachment=A state=S count=C group=G opens=O`:
      the attachment the daemon serves, the store's cut state (named
      from the daemon's start), its count of cuts, and the newest cut's
      group and whether it opens as itself or with a rewind (none
      before the first).
      publish asks that the first cut of state S counted after C whose
      group is G or later and that opens as itself be published as the
      snapshot snap/T in object storage, with FILE's bytes (at most
      1 MiB; none unless given) as its ZFS manifest. Read A, S and C with
      cuts before taking the pool's snapshot T, and give its createtxg
      as G. It waits at most N seconds (1 to 3600, 600 unless given) for
      such a cut. T is 1 to 128 of A-Z, a-z, 0-9, '.', '-' and '_'.
      `accepted` says only that it pends: publish-progress says how it
      stands (pending, done commit=H, expired, withdrawn, unknown, or
      refused), and withdraw ends it unless it is made already. Asking
      the same publish again is asking it once. unknown: not asked of
      this daemon, or long ended, or retired since.
      look prints what the snapshot snap/T is in object storage, read
      there when asked: absent; or snap commit=H state=S number=N
      group=G manifest-len=L manifest-hash=X, the commit it names and
      the cut and ZFS manifest its publish recorded; or unreadable
      commit=H why=W, a snap/T whose record cannot be read as its own
      (W: no-row, version, length or other-commit). Object storage that
      fails is refused store, never absent.
      retire deletes the snapshot snap/T from object storage, its ref
      and its record in one transaction, where the ref still names the
      commit H (64 hexadecimal digits): `retired`. `gone` where there is
      no snap/T; refused other where snap/T names another commit (the
      text names it), which is left as it is. A retire goes through the
      uploader, under its lease: refused stopped once the uploader has
      stopped, and no answer while it is in a long step. A monitor
      treats `retired` as repeatable: asked again after its answer was
      lost, the same retire answers `gone`.
      volume prints `volume id=V size=Z block=B uploads=U base=X`: the
      volume's id, its size and block size in bytes, whether the daemon
      uploads (yes or no), and the commit it was made from (none: it
      began empty).
      read writes the volume's L bytes from offset O to FILE, as the
      daemon's store holds them, and prints `data len=L`. O and L are
      multiples of 4096, and L is at most 1 MiB. Every write the daemon
      acknowledged before is in them, and none in part. refused range:
      not inside the volume; refused disk: the disk failed the read.
      sweep asks the uploader for a sweep of the volume's objects in
      object storage (M4.4) at its next step: `accepted`. Without
      --force it waits until --sweep-floor-s has passed since the last
      sweep began; with --force it does not. Neither waits for the
      first sweep's delay (--sweep-first-s), and either runs only with
      the lease held and the volume at rest (no cut under upload).
      refused no-upload: the
      daemon sweeps nothing (served without --sweep); refused stopped: its uploader
      has stopped. status says how the sweep went (sweep_last_ended).
      A daemon with no place in object storage, or serving without
      upload, answers volume and read, and refuses each other request
      no-upload.

  skyzfsd accept-refs --dir DIR [--run-dir DIR] [--yes]
                 (--passphrase-file PATH | --passphrase-env NAME | --passphrase-stdin
                  | --recovery-key-file PATH) [--slot N]
                 [--kdf-lock-dir DIR] [--kdf-lock-wait-s N]
      Accept the bucket's refs of an encrypted volume as those of its
      mark (refs.mark in DIR), which clears a refusal the mark recorded
      (status says refs_refused 1; rebase and demote exit 20). The
      passphrase is always asked: the volume is unlocked in this
      process, under the node's KDF lock as serve's start does, and a
      passphrase that does not open sb.copy is exit 19 before anything
      else. It prints the mark's seq and head beside the bucket's,
      whether the bucket's head descends from the mark's and by how many
      commits, and the snapshot rows added, removed and changed, by
      name. Without --yes nothing is written. With --yes the mark is
      written from the bucket's refs: give it only for a state you made
      (a rollback, a move of a ref, the volume served from another
      machine and back) or know; otherwise find who wrote the bucket
      first. Where no daemon holds the volume, accept-refs takes its
      lock and writes the mark itself; where a daemon serves it, it asks
      that daemon on its channel and proves the key with a MAC of the
      daemon's challenge (the daemon runs no KDF), and the daemon writes
      its mark and its uploads resume. Exit 0 said (and with --yes,
      written); 1 the challenge was used or past its 60 s, or the
      bucket's refs moved meanwhile (run again); 2 the command line, a
      plain volume, or a mark of another volume; 5 a daemon holds the
      volume and does not answer its channel; 19 the passphrase does not
      open the volume, or the daemon refused its proof.

  skyzfsd key add --dir DIR SOURCE [--slot N]
                 (--new-passphrase-file PATH | --new-recovery-key-file PATH)
  skyzfsd key remove --dir DIR SOURCE [--slot N] --position N [--yes]
  skyzfsd key change --dir DIR SOURCE [--slot N] --new-passphrase-file PATH
  skyzfsd key restore-header --dir DIR --from FILE [--generation N] [--yes] [SOURCE [--slot N]]
      Change the slots of an encrypted volume's superblock in object
      storage (sb/0), or put it back, each in a process of its own: the
      volume may be served meanwhile. DIR is node A's directory of the
      volume, whose file remote pins its key and whose sb.copy is the
      superblock node A last verified. SOURCE (--passphrase-file,
      --passphrase-env, --passphrase-stdin or --recovery-key-file, with
      --slot N, --kdf-lock-dir and --kdf-lock-wait-s as serve takes them)
      opens sb.copy under the node's KDF lock; a passphrase that does not
      open it is exit 19 before anything is asked of object storage.
      sb/0 must then be sb.copy, or a later superblock the key verifies.
      add makes a slot at the lowest empty position, with a fresh salt
      and today's parameters: of the passphrase in --new-passphrase-file
      (read as --passphrase-file is), or of a generated recovery
      passphrase written with its position to a new file at
      --new-recovery-key-file (mode 0400). remove empties --position N;
      the last slot is never removed, and the slot SOURCE opened only
      with --yes. change replaces the slot SOURCE opened, in place, by a
      slot of the passphrase in --new-passphrase-file, with a fresh salt
      and today's parameters, never the old slot's. Every other position
      is kept byte for byte, and the generation is raised by one. A new
      slot is opened again and its key's check value compared with the
      volume's before sb/0 is written; sb/0 is written only if it has not
      changed since it was read (exit 1 if it has: run again), and
      sb.copy only after it. restore-header puts sb/0 back where it is
      missing or damaged: sb.copy where DIR has one (said, rather than
      the file --from names), else the superblock in the recovery key
      file FILE, opened with the recovery passphrase in it (or SOURCE)
      and written at a generation one above the highest known: the
      file's, sb/0's where the key verifies it, and --generation N (node
      A's status key sb_generation, when restoring from another
      directory). From the file, the slots revert to those it holds: a
      slot added since is gone, and one removed since is back; run key
      remove again for a passphrase removed because it leaked. Where
      sb/0 verifies under the key, a restore from the file is refused
      (exit 2, nothing written) unless --yes is given, since sb/0 is
      not damaged and its slots would revert. A slot
      change revokes nothing: whoever read an older sb/0 and knows a
      passphrase that opened it keeps the volume key.

Exit statuses: 0 done; 1 an error; 2 the command line is wrong;
3 the volume failed while it was served, or at its start; 4 refused, the volume failed in this boot; 5 refused,
another instance or a live server holds the volume; 6 detach deleted
the device and a client still holds it open; 7 the kernel's driver broke its rule
(it handed over a tag the queue does not have, or one whose request
was still out):
serve answered nothing more, the volume is not failed, and the device
waits for the next server, as after a kill;
8 the kernel's driver refused an answer of serve's (a commit): serve
answered nothing more, the volume is not failed, and the device waits
for the next server, which is handed again what was not answered;
9 serve gave the device's start up: the kernel refused a first fetch
of the queue, or the start had no answer within 30 s; the volume is not
failed; a device this serve added is deleted, and one it took over is
left waiting for the next server, as after a kill. A supervisor should
retry the serve once; a second 9 is for a person;
10 refused, another holder has the volume's lease in object storage:
no device was added or taken over, and the refusal does not fail the
volume;
11 a stop waited for the requests the store held for its limit
(--stop-limit-s) and ended without answering them, as after a kill:
the volume is not failed, and the device waits for the next server,
which is handed those requests again;
12 rebase refused: head descends from the volume's base, or is its
pending cut's commit, and there is nothing to rebase;
13 serve refused: a rebase of the volume has begun and not ended (run
rebase again): nothing was written, no device was touched, and the
volume is not failed;
17 rebase --keep-local: the old base cannot be read (collected, or
object storage refuses it): before the keep began nothing was changed,
and while it fetched the record is kept (run it again, or --abort);
18 rebase --keep-local: not enough free space for the volume with
every block present: before the keep began nothing was changed, and
where the disk filled while it fetched the record is kept (make space
and run it again, or --abort);
19 the passphrase does not open this volume, or its header is damaged
(serve, accept-refs, the key commands, and create, clone, delete
--clone, rebase and demote of an encrypted volume): the same words for every cause, and nothing was locked,
served or written.
20 refs refused by refs.mark: see accept-refs; nothing was done
(rebase and demote of an encrypted volume: the bucket's refs are not
newer than the volume's mark, a replayed head; the refusal is recorded
in refs.mark and holds until accept-refs).
After a detach only 0 says that nothing of the volume is left attached
on this node.";

/// The exit statuses. The kernel rig depends on each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// 0: `serve` ended after SIGTERM, or another command did its work.
    Done,
    /// 1: anything not named below.
    Error,
    /// 2: the command line is wrong. Nothing was done.
    Usage,
    /// 3: the volume failed while this instance served it.
    Failed,
    /// 4: refused: the volume failed in this boot.
    RefusedFailed,
    /// 5: refused: another instance holds the volume.
    RefusedHeld,
    /// 6: `detach` deleted the volume's device and a client still holds
    /// it open: the device keeps its number until the client lets go.
    DeletedHeld,
    /// 7: `serve` ended because the kernel's driver broke its rule: it
    /// handed over a tag the queue does not have, or one whose request
    /// was still out, when a tag is handed over again only after its
    /// commit (M1.3ac). The
    /// breach is the driver's: nothing more was answered, the volume is
    /// not failed, and the device waits for the next server, as after
    /// a kill.
    BrokenRule,
    /// 8: `serve` ended because the kernel's driver refused one of its
    /// answers (a commit) (M1.3ac part 3). The refused answer took no
    /// effect, so its request is still unanswered: nothing more was
    /// answered, the volume is not failed, and the device waits for the
    /// next server, which the kernel hands that request again.
    CommitRefused,
    /// 9: `serve` gave the device's start up (M1.3ah): the kernel's
    /// driver refused a first fetch of the queue, and the start waits
    /// for every tag's fetch with no limit, or the start had no answer
    /// within its limit. The volume is not failed. A device this serve
    /// added is deleted; one it took over is left waiting for the next
    /// server, as after a kill. Retry the serve once; a second 9 is for
    /// a person.
    NotStarted,
    /// 10: `serve` refused: another holder has the volume's lease in
    /// object storage (M2.4c), and `--serve-without-upload` was not
    /// given. The store was opened and closed again; no device was added
    /// or taken over, and the refusal does not fail the volume (an
    /// acknowledging start has deleted the failed volume's waiting device
    /// before the open, as every acknowledging start does).
    LeaseHeld,
    /// 11: `serve` was asked to stop, and the store still held requests
    /// when the stop's limit (`--stop-limit-s`) had passed (M3.1b). They
    /// were left unanswered, as after a kill: the volume is not failed,
    /// the status says how many (`stop_left`), and the device waits for
    /// the next server, which the kernel hands them again. The lease in
    /// object storage is kept, as at every end but 0.
    StopForced,
    /// 12: `rebase` refused: head descends from the volume's base, or is
    /// the commit of its pending cut, which the next start advances to
    /// (M3.8 Q8). Uploads are not stopped for want of a descent: there
    /// is nothing to rebase, and nothing was changed.
    NoStop,
    /// 13: `serve` refused: an operator's rebase of the volume has begun
    /// and not ended (M3.8 Q8). The store wrote nothing, no device was
    /// touched, and the volume is not failed: run `rebase` again.
    RebaseBegun,
    /// 17: `rebase --keep-local`: the old base cannot be read (M3.10,
    /// `OLD_BASE`). At its preflight nothing was changed; while the keep
    /// fetched, its record is kept, for a run again or `--abort`.
    OldBase,
    /// 18: `rebase --keep-local`: not enough free space (M3.10,
    /// `NO_SPACE`). At its preflight nothing was changed; at ENOSPC
    /// while the keep ran, its record is kept, for a run again once
    /// space is made, or `--abort`.
    NoSpace,
    /// 19: the passphrase does not open this volume, or its header is
    /// damaged: every failure of steps 3 to 5 of an unlock, with the same
    /// words (M4.5f, `docs/skyzfs-m4-encryption-daemon-plan.md` §1.2, Q7).
    /// Nothing was locked, and nothing asked of object storage but `sb/0`
    /// where the volume has no `sb.copy`.
    DoesNotOpen,
    /// 20: refs refused by `refs.mark` (M4.5f step f7, the review of
    /// #361): `rebase` or `demote` of an encrypted volume found the
    /// bucket's refs not newer than the volume's mark (a replayed head,
    /// §1.11.2 rules 1 to 4), or a refusal recorded already. The refusal
    /// is recorded in `refs.mark` and holds until `accept-refs`; nothing
    /// was done.
    RefusedByMark,
}

impl Exit {
    /// The number.
    pub fn status(self) -> u8 {
        match self {
            Exit::Done => 0,
            Exit::Error => 1,
            Exit::Usage => 2,
            Exit::Failed => 3,
            Exit::RefusedFailed => 4,
            Exit::RefusedHeld => 5,
            Exit::DeletedHeld => 6,
            Exit::BrokenRule => 7,
            Exit::CommitRefused => 8,
            Exit::NotStarted => 9,
            Exit::LeaseHeld => 10,
            Exit::StopForced => 11,
            Exit::NoStop => 12,
            Exit::RebaseBegun => 13,
            Exit::OldBase => 17,
            Exit::NoSpace => 18,
            Exit::DoesNotOpen => 19,
            Exit::RefusedByMark => 20,
        }
    }

    /// As the process's exit code.
    pub fn code(self) -> ExitCode {
        ExitCode::from(self.status())
    }
}

/// A command line that cannot be understood.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UsageError {
    /// No command, or one that does not exist.
    #[error(
        "expected a command: create, serve, detach, rebase, demote, status, cuts, publish, \
         publish-progress, withdraw, look, retire, volume, read or sweep"
    )]
    Command,
    /// An argument that is not an option of the command.
    #[error("{0}: not an option of this command")]
    Unknown(String),
    /// An option that exists only in a build with the test hooks.
    #[error("{0}: only in a build with the feature test-hooks")]
    TestOnly(String),
    /// An option given twice.
    #[error("{0}: given more than once")]
    Twice(String),
    /// An option that may be given more than once given twice with the
    /// same value: the option, the value.
    #[error("{0} {1}: given more than once")]
    TwiceWith(String, String),
    /// An option without its value, or a flag with one.
    #[error("{0}: {1}")]
    Value(String, &'static str),
    /// A required option is missing.
    #[error("{0}: required")]
    Missing(&'static str),
    /// A value of an option that is refused, and why.
    #[error("{0}")]
    Refused(String),
}

/// `create`: make a new, empty volume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Create {
    /// The volume's directory.
    pub dir: PathBuf,
    /// The size in bytes: a multiple of 1 MiB, not zero.
    pub size: u64,
    /// The daemon's run directory: looked at for a failure note, and
    /// not written.
    pub run_dir: PathBuf,
    /// Test hook: a base that is not zeros, from this seed.
    pub base_pattern: Option<u64>,
    /// `--zero-fill`: write the new image with zeros, so that no write
    /// of the in-place store to it allocates.
    pub zero_fill: bool,
    /// `--endpoint --bucket --volume`: the volume's place in object
    /// storage (M2.4c), made there and written in the file `remote`.
    pub remote: Option<Remote>,
    /// Test hook `--cache-of-head`: a `cache` volume (M3.1c) whose base
    /// is the head of the volume at `remote`, which must exist, and
    /// which it uploads to: for the rigs of M3.1c, until `clone` (M3.2)
    /// makes cache volumes from published snapshots.
    pub cache_of_head: bool,
    /// Test hook `--bound BYTES`, with `--cache-of-head` only: the bound
    /// of that `cache` volume, as `clone`'s ([`Cloning::bound`]).
    pub bound: Option<u64>,
    /// Where `zfs_dirty_data_max` is read, where `--bound` is given:
    /// [`crate::bound::DIRTY_DATA_MAX`] (the tests give another file).
    pub dirty_data_max: PathBuf,
    /// How the volume in object storage is encrypted (M4.5f step f5):
    /// the operator's passphrase, the recovery key file and the KDF
    /// lock. Boxed, as `serve`'s key is.
    pub key: Box<CreateKey>,
}

/// How `create --endpoint` makes its volume (M4.5f step f5,
/// `docs/skyzfs-m4-encryption-daemon-plan.md` §1.6): encrypted under the
/// operator's passphrase ([`CreatePassphrase`]), with a recovery key file
/// or none; or plain with `--no-encryption`. With `--endpoint`, one of
/// the two is required: neither is a usage error (exit 2, step f10), so
/// that a volume is never plain by default. Every option here needs
/// `--endpoint`: a local volume has nothing in object storage to
/// encrypt, and its key is the default, neither.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CreateKey {
    /// `--passphrase-file`, `--passphrase-env`, `--passphrase-stdin` or
    /// `--generate-passphrase-file`: the volume is encrypted. `None`:
    /// plain.
    pub passphrase: Option<CreatePassphrase>,
    /// `--no-encryption`: plain, by choice.
    pub no_encryption: bool,
    /// `--recovery-key-file PATH`: where the recovery key file is made
    /// (`O_EXCL`, mode 0400). With encryption, exactly one of it and
    /// `--no-recovery-key` (not with `--cache-of-head`, which makes no
    /// key).
    pub recovery: Option<PathBuf>,
    /// `--no-recovery-key`: no recovery slot and no file.
    pub no_recovery_key: bool,
    /// `--slot N`: the slot that opens the head's superblock, with
    /// `--cache-of-head` and a source only (a new volume's slots are
    /// made at 0 and 1).
    pub slot: Option<skyzfs_crypt::SlotPosition>,
    /// `--kdf-lock-dir DIR` and `--kdf-lock-wait-s N`, with encryption.
    pub lock: skyzfs_keys::LockConfig,
    /// Test hook `--slot-params floor`: every slot made at the floor
    /// (`SlotParams::FLOOR`), so that the rigs do not pay 256 MiB and a
    /// second for each unlock (the plan's Q16).
    pub floor_slots: bool,
    /// Test hook `--kill-at-create STEP`: the step right after which the
    /// command kills itself, as `kill -9` would (the plan's Q16).
    pub kill_at: Option<crate::create::CreateStep>,
}

impl CreateKey {
    /// Whether the volume is to be encrypted.
    pub fn encrypts(&self) -> bool {
        self.passphrase.is_some()
    }

    /// Whether neither choice of encryption is made: a local volume's
    /// key. `create --endpoint` refuses it (exit 2, step f10).
    pub fn neither(&self) -> bool {
        self.passphrase.is_none() && !self.no_encryption
    }
}

/// The operator's passphrase of an encrypted `create`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreatePassphrase {
    /// Read from a source, as `serve` reads one (never the recovery key
    /// file: at `create` that option names the file to make).
    Source(skyzfs_keys::Source),
    /// `--generate-passphrase-file PATH`: 32 random bytes as 52 base32
    /// characters, written to a new file (`O_EXCL`, mode 0400); a file
    /// there already is taken only in that form (a regular file of mode
    /// 0400), as the passphrase of an earlier run of the same create, cut
    /// off after it wrote it, and anything else is refused.
    Generate(PathBuf),
}

/// `clone`: make a clone of a published snapshot, in object storage and
/// as a cache volume in a directory (M3.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cloning {
    /// The volume's directory.
    pub dir: PathBuf,
    /// The daemon's run directory: looked at for a failure note, and
    /// not written.
    pub run_dir: PathBuf,
    /// `--endpoint --bucket --volume`: the clone's place in object
    /// storage, made there and written in the file `remote`.
    pub remote: Remote,
    /// `--from --snapshot`: the snapshot, in the same bucket.
    pub source: crate::clone::Source,
    /// `--manifest-out`: where the snapshot's ZFS manifest is written.
    pub manifest_out: Option<PathBuf>,
    /// Test hook `--kill-at STEP`: the step right after which the
    /// daemon kills itself, as `kill -9` would (`crate::clone::Step`).
    pub kill_at: Option<crate::clone::Step>,
    /// `--bound BYTES`: the `cache` volume's bound (M3.8, step 1), not
    /// checked here: the command reads `zfs_dirty_data_max` and gives
    /// the bound with it to the place ([`crate::clone::Source::bound`]),
    /// which refuses one under the least for the snapshot's size before
    /// anything is pinned or made. `None`: unbounded (Q8).
    pub bound: Option<u64>,
    /// Where `zfs_dirty_data_max` is read, where `--bound` is given:
    /// [`crate::bound::DIRTY_DATA_MAX`] (the tests give another file).
    pub dirty_data_max: PathBuf,
    /// The source's passphrase, `--slot` and the KDF lock (M4.5f step
    /// f7): with one, the source is encrypted, and is
    /// unlocked from its `sb/0`; without, a plain clone.
    pub key: KeyOptions,
}

/// `delete --clone`: delete a clone in object storage
/// ([`crate::clone::delete`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deleting {
    /// `--endpoint --bucket --volume`: the clone.
    pub remote: Remote,
    /// `--from`: the name of its source in the same bucket.
    pub source: String,
    /// `--dir`: the directory of the clone's volume on this node, locked
    /// for the delete and refused while a daemon serves it.
    pub dir: Option<PathBuf>,
    /// Test hook `--kill-at STEP`: the step right after which the
    /// daemon kills itself, as `kill -9` would.
    pub kill_at: Option<crate::clone::delete::DeleteStep>,
    /// The source's passphrase, `--slot` and the KDF lock (M4.5f step
    /// f7): with one, the clone is encrypted, and is
    /// unlocked from `--dir`'s `sb.copy` or from its `sb/0`.
    pub key: KeyOptions,
}

/// `serve`: serve the volume until SIGTERM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Serve {
    /// The volume's directory.
    pub dir: PathBuf,
    /// The daemon's run directory.
    pub run_dir: PathBuf,
    /// Serve a volume whose failure the operator acknowledges.
    pub acknowledge_failure: bool,
    /// `--kernel-has-async-delete`: the operator says that the kernel's
    /// ublk driver has `UBLK_U_CMD_DEL_DEV_ASYNC` whatever its release
    /// ([`skyzfs_ublk::features::ASYNC_DELETE_OPTION`]).
    pub async_delete_asserted: bool,
    /// Queues of a device this instance adds: 1, the only number this
    /// milestone serves ([`MAX_QUEUES`]). A device that is taken over
    /// keeps its own.
    pub queues: u16,
    /// `--depth`: the depth of each queue of a device this instance
    /// adds, where given (1 to [`MAX_DEPTH`]). `None`: serve sizes it
    /// (`crate::depth::depth_for`): [`DEFAULT_DEPTH`], or from
    /// `zfs_vdev_max_active` on a bounded `cache` volume (M3.8, Q4).
    pub depth: Option<u16>,
    /// `--io-threads`: how the store reads and writes (direct I/O on
    /// that many threads).
    pub in_place_io: skyzfs_local::inplace::IoMode,
    /// `--hold-cuts`: the store holds cuts, with their state in the
    /// volume's run directory (M2.2b). Off until the uploader (M2.4)
    /// lets held cuts go.
    pub hold_cuts: bool,
    /// `--intent-region-mib`: the size of a region of the intent map,
    /// in MiB, where it is given (only with `--hold-cuts`; M2.3).
    pub intent_region_mib: Option<u64>,
    /// Whether the intent map's header is synced at each release (M2.4d,
    /// for Q7 of M2.4b): on unless `--no-intent-header-sync` is given,
    /// which is taken only with `--hold-cuts` (the lead's decision after
    /// the bench showed the sync costs nothing that shows).
    pub intent_header_sync: bool,
    /// `--holder`: whose the lease in object storage is, where given
    /// (the host's name and the machine's id otherwise; M2.4c).
    pub holder: Option<String>,
    /// `--lease-ttl-s`: the lease's time in seconds, where given
    /// ([`MIN_LEASE_TTL_S`](crate::upload::MIN_LEASE_TTL_S) to
    /// [`MAX_LEASE_TTL_S`](crate::upload::MAX_LEASE_TTL_S)).
    pub lease_ttl_s: Option<u64>,
    /// `--serve-without-upload`: serve a volume whose lease another
    /// holder has, with no upload.
    pub serve_without_upload: bool,
    /// `--read-ahead-kib`: a `cache` volume's read-ahead around a miss,
    /// in KiB, where given ([`MIN_READ_AHEAD_KIB`] to
    /// [`MAX_READ_AHEAD_KIB`], a whole number of 4 KiB blocks;
    /// [`DEFAULT_READ_AHEAD_KIB`] otherwise). Only for a `cache` volume:
    /// the serve refuses it for another.
    pub read_ahead_kib: Option<u64>,
    /// `--read-ahead-cap-mib`: the cap on a `cache` volume's read-ahead
    /// under way, in MiB, where given ([`MIN_READ_AHEAD_CAP_MIB`] to
    /// [`MAX_READ_AHEAD_CAP_MIB`]; [`DEFAULT_READ_AHEAD_CAP_MIB`]
    /// otherwise; M3.8, step 7). Only for a `cache` volume: the serve
    /// refuses it for another.
    pub read_ahead_cap_mib: Option<u64>,
    /// `--stop-limit-s`: how long a stop waits for the requests the
    /// store holds, in seconds, where given ([`MIN_STOP_LIMIT_S`] to
    /// [`MAX_STOP_LIMIT_S`]; [`DEFAULT_STOP_LIMIT_S`] otherwise).
    pub stop_limit_s: Option<u64>,
    /// The sweeps of the volume's objects by its uploader (M4.4).
    pub sweep: SweepOptions,
    /// `--hydrate[=MIB]`: hydrate a `cache` volume in the background and
    /// promote it once every block is local (M3.7,
    /// `skyzfs_local::inplace`'s `hydrate.rs`), at so many bytes of
    /// blocks a second ([`MIN_HYDRATE_MIB`] to [`MAX_HYDRATE_MIB`] MiB;
    /// [`DEFAULT_HYDRATE_MIB`] bare). `None`: not asked for. Taken on a
    /// `complete` volume, where it does nothing.
    pub hydrate: Option<u64>,
    /// `--metrics-listen IP:PORT` or `--metrics-socket[=PATH]`: the
    /// metrics endpoint (M4.1 part B; `crate::metrics`). `None`: off.
    pub metrics: Option<skyzfs_control::metrics::At>,
    /// Run although the memory cannot be locked. For tests.
    pub allow_unlocked_memory: bool,
    /// Take a volume directory on any file system. For tests.
    pub allow_any_filesystem: bool,
    /// How an encrypted volume's key is unlocked (M4.5f): its passphrase
    /// source, `--slot` and the node's KDF lock. Boxed: the command line
    /// of the test-hooks build is large enough without it.
    pub key: Box<KeyOptions>,
    /// The fault hooks.
    pub hooks: Hooks,
}

/// How an encrypted volume's key is unlocked (M4.5f,
/// `docs/skyzfs-m4-encryption-daemon-plan.md` §1.1, §1.2): at most one
/// passphrase source, never a value on the command line; `--slot N`; and
/// where the node's KDF lock is and how long a start waits for it. Each
/// but the source is taken only with a source.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KeyOptions {
    /// `--passphrase-file PATH`, `--passphrase-env NAME`,
    /// `--passphrase-stdin` or `--recovery-key-file PATH`.
    pub source: Option<skyzfs_keys::Source>,
    /// `--slot N` (0 to 7): the one slot tried.
    pub slot: Option<skyzfs_crypt::SlotPosition>,
    /// `--kdf-lock-dir DIR` (`/run/skyzfs` unless given) and
    /// `--kdf-lock-wait-s N` (1 to 3600, 300 unless given).
    pub lock: skyzfs_keys::LockConfig,
}

/// The fault hooks of `serve`: all off in a default build.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hooks {
    /// The volume fails once this many requests that change it
    /// (writes, write-zeroes, discards) are completed.
    pub fail_log_after: Option<u64>,
    /// One request to hold.
    pub hold: Option<Hold>,
    /// Where to read the boot id from.
    pub boot_id_file: Option<PathBuf>,
    /// Every commit is delayed by so many milliseconds.
    pub commit_delay_ms: Option<u64>,
    /// Where the requests and their answers are written down.
    pub request_log: Option<PathBuf>,
    /// `--request-log-content whole`: every write's bytes go to
    /// `PATH.data` beside the request log, and its `applied` line names
    /// where. `hash` (the default): only each block's hash.
    pub request_log_whole: bool,
    /// The request whose commit is sent with no buffer, for the driver
    /// to refuse: the first of its kind (`crate::refuse`).
    pub refuse: Option<Held>,
    /// The start at which tag 0's first fetch is sent with no buffer,
    /// for the driver to refuse.
    pub refuse_fetch: Option<FetchRefusal>,
    /// Where the uploader's thread kills the daemon (`crate::kill`).
    pub kill_at: Option<KillAt>,
    /// The read the store holds, past a stop.
    pub hold_in_store: Option<HoldInStore>,
    /// Where an eviction kills the daemon (`crate::serve`'s
    /// `kill_at_evict`).
    pub kill_at_evict: Option<KillAtEvict>,
    /// The rules of the holds or of eviction the store breaks on purpose
    /// (`crate::serve`'s `plant`), and the uploader's start check skipped
    /// (`no-start-check`, `crate::serve`'s `plant_uploader`): each
    /// `--plant` given, in the order given, each once, none of
    /// [`REFUSED_PLANTS`]'s pairs. Empty with no `--plant`.
    pub plants: Vec<Plant>,
    /// Where the promotion of a `cache` volume served with `--hydrate`
    /// kills the daemon (M3.7, `crate::serve`'s `kill_at_promote`).
    pub kill_at_promote: Option<skyzfs_local::inplace::PromotePoint>,
    /// `--kill-at-freeze mark` (M4.2): the daemon is killed where the
    /// trigger of a cut that follows a rewind fires, before its whole
    /// mark and the cut's freeze are stored (`crate::serve`'s
    /// `kill_at_freeze`).
    pub kill_at_freeze: bool,
    /// `--kill-at-sweep PREFIX:N` (M4.4).
    pub kill_at_sweep: Option<KillAtSweep>,
    /// `--pause-after-unlock FILE` (M4.5f, the plan's Q16): once the
    /// start's unlock is done (memory locked, the process not dumpable),
    /// the daemon writes its pid to `FILE` and goes on only once `FILE`
    /// is removed (`crate::serve`'s `pause_after_unlock`), so that a rig
    /// may look at it from outside.
    pub pause_after_unlock: Option<PathBuf>,
    /// The rules of the sweep broken on purpose (M4.4 test tooling,
    /// `crate::serve`'s `sweeps_of`): each `--plant sweep-NAME` given,
    /// each once; only with `--sweep`. Empty with none.
    pub sweep_plants: SweepPlants,
}

/// How the uploader sweeps the volume's objects (M4.4,
/// `docs/skyzfs-m4-gc-design.md` §4): `--sweep`, and the cadence's and
/// the stop's figures where given (the defaults of
/// `skyzfs_upload::CadenceConfig` and `skynbd_engine::sweep` otherwise).
/// Off by default (D1 of the review of #313).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SweepOptions {
    /// `--sweep`: the uploader sweeps; without it, nothing.
    pub on: bool,
    /// `--sweep-first-s`: the first sweep this long after the lease is
    /// first held ([`MIN_SWEEP_S`] to [`MAX_SWEEP_S`]; 600 otherwise).
    pub first_s: Option<u64>,
    /// `--sweep-floor-s`: never a sweep sooner than this after the last
    /// began, unless forced ([`MIN_SWEEP_S`] to [`MAX_SWEEP_S`]; 600
    /// otherwise).
    pub floor_s: Option<u64>,
    /// `--sweep-limit-s`: the one limit on a sweep's stop
    /// ([`MIN_SWEEP_S`] to [`MAX_SWEEP_LIMIT_S`]; 60 otherwise).
    pub limit_s: Option<u64>,
}

/// The least `--sweep-first-s`, `--sweep-floor-s` and `--sweep-limit-s`
/// take.
pub const MIN_SWEEP_S: u64 = 1;
/// The most `--sweep-first-s` and `--sweep-floor-s` take: a day.
pub const MAX_SWEEP_S: u64 = 86_400;
/// The most `--sweep-limit-s` takes: an hour.
pub const MAX_SWEEP_LIMIT_S: u64 = 3600;

/// `--kill-at-sweep PREFIX:N` (M4.4): the daemon is killed right after
/// the Nth DELETE of that phase of a sweep is answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KillAtSweep {
    /// The phase: `manifest`, `commit`, `node` or `seg`.
    pub phase: skynbd_engine::sweep::Phase,
    /// The DELETE's count in it, from 1, over the serve.
    pub n: u64,
}

/// `--plant sweep-NAME` (M4.4 test tooling, D1 of
/// `docs/skyzfs-sweep-courses-plan.md`): a rule of the sweep broken on
/// purpose, so that a course of the sweep rig shows its check catches it.
/// Each sets one plant bit of the uploader's sweeps
/// (`skyzfs_upload::gc::GcPlants`, which the root policy, the publishes'
/// own roots, the lease's gate and the uploader read) or of the engine's
/// sweep (`skynbd_engine::sweep::Plants`), and nothing else. Taken only
/// with `--sweep`: without it no sweep runs, and the plant would change
/// nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SweepPlant {
    /// `sweep-parent-not-rooted`: head's parent is no root
    /// (`Plants::PARENT_NOT_ROOTED`).
    ParentNotRooted,
    /// `sweep-pins-not-rooted`: a clone pin row's commit is no root
    /// (`GcPlants::PINS_NOT_ROOTED`).
    PinsNotRooted,
    /// `sweep-reader-not-rooted`: no reader pin row's commits are roots,
    /// expired or not (`GcPlants::READER_NOT_ROOTED`).
    ReaderNotRooted,
    /// `sweep-reader-never-expires`: an expired reader pin row keeps its
    /// commits and is never removed (`GcPlants::READER_NEVER_EXPIRES`).
    ReaderNeverExpires,
    /// `sweep-bottom-up`: the DELETEs go `seg/` first and manifests last
    /// (`Plants::BOTTOM_UP`).
    BottomUp,
    /// `sweep-lost-ignored`: the gate lets a sweep begin and send
    /// DELETEs with the lease lost (`GcPlants::LOST_IGNORED`).
    LostIgnored,
    /// `sweep-unsure-ignored`: the gate counts the lease's time left
    /// while a renewal has failed (`GcPlants::UNSURE_IGNORED`).
    UnsureIgnored,
    /// `sweep-basepin-not-rooted`: no base pin row's commit is a root,
    /// nor the base this daemon's own fetcher reads
    /// (`GcPlants::BASEPIN_NOT_ROOTED`).
    BasepinNotRooted,
    /// `sweep-known-not-rooted`: the publishes' known window is no root
    /// (`GcPlants::KNOWN_NOT_ROOTED`).
    KnownNotRooted,
    /// `sweep-ready-not-rooted`: a `Ready` or `Recheck` publish's commit
    /// is no root (`GcPlants::READY_NOT_ROOTED`).
    ReadyNotRooted,
    /// `sweep-per-round`: a sweep is asked after every retire round,
    /// whatever the cadence (`GcPlants::SWEEP_PER_ROUND`).
    PerRound,
}

/// The `--plant sweep-NAME` given, as a set: each name is taken once, and
/// the order they were given in changes nothing. Two bytes, so that the
/// options of `serve` stay within clippy's bound on [`Command`]'s size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SweepPlants(u16);

impl SweepPlants {
    /// The set with `plant` in it too.
    pub fn with(self, plant: SweepPlant) -> Self {
        Self(self.0 | 1 << plant as u16)
    }

    /// Whether `plant` is in the set.
    pub fn contains(self, plant: SweepPlant) -> bool {
        self.0 & 1 << plant as u16 != 0
    }

    /// Whether no plant is in the set.
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The plants in the set, in [`SweepPlant::ALL`]'s order.
    pub fn iter(self) -> impl Iterator<Item = SweepPlant> {
        SweepPlant::ALL
            .into_iter()
            .filter(move |plant| self.contains(*plant))
    }
}

/// Where a [`SweepPlant`] sets its bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SweepBit {
    /// A bit of the uploader's `skyzfs_upload::gc::GcPlants`
    /// (`Sweeps::plants`).
    Uploader(u32),
    /// A bit of the engine's `skynbd_engine::sweep::Plants`
    /// (`Sweeps::params.plants`).
    Engine(u32),
}

impl SweepPlant {
    /// Every sweep plant, in the order of the usage.
    pub const ALL: [SweepPlant; 11] = [
        SweepPlant::ParentNotRooted,
        SweepPlant::PinsNotRooted,
        SweepPlant::ReaderNotRooted,
        SweepPlant::ReaderNeverExpires,
        SweepPlant::BottomUp,
        SweepPlant::LostIgnored,
        SweepPlant::UnsureIgnored,
        SweepPlant::BasepinNotRooted,
        SweepPlant::KnownNotRooted,
        SweepPlant::ReadyNotRooted,
        SweepPlant::PerRound,
    ];

    /// The plant's name, as `--plant` takes it.
    pub fn name(self) -> &'static str {
        match self {
            SweepPlant::ParentNotRooted => "sweep-parent-not-rooted",
            SweepPlant::PinsNotRooted => "sweep-pins-not-rooted",
            SweepPlant::ReaderNotRooted => "sweep-reader-not-rooted",
            SweepPlant::ReaderNeverExpires => "sweep-reader-never-expires",
            SweepPlant::BottomUp => "sweep-bottom-up",
            SweepPlant::LostIgnored => "sweep-lost-ignored",
            SweepPlant::UnsureIgnored => "sweep-unsure-ignored",
            SweepPlant::BasepinNotRooted => "sweep-basepin-not-rooted",
            SweepPlant::KnownNotRooted => "sweep-known-not-rooted",
            SweepPlant::ReadyNotRooted => "sweep-ready-not-rooted",
            SweepPlant::PerRound => "sweep-per-round",
        }
    }

    /// The plant `--plant NAME` names, if NAME is a sweep's.
    pub fn named(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|plant| plant.name() == text)
    }

    /// The one bit the plant sets.
    pub fn bit(self) -> SweepBit {
        use skynbd_engine::sweep::Plants;
        use skyzfs_upload::gc::GcPlants;
        match self {
            SweepPlant::ParentNotRooted => SweepBit::Engine(Plants::PARENT_NOT_ROOTED),
            SweepPlant::PinsNotRooted => SweepBit::Uploader(GcPlants::PINS_NOT_ROOTED),
            SweepPlant::ReaderNotRooted => SweepBit::Uploader(GcPlants::READER_NOT_ROOTED),
            SweepPlant::ReaderNeverExpires => SweepBit::Uploader(GcPlants::READER_NEVER_EXPIRES),
            SweepPlant::BottomUp => SweepBit::Engine(Plants::BOTTOM_UP),
            SweepPlant::LostIgnored => SweepBit::Uploader(GcPlants::LOST_IGNORED),
            SweepPlant::UnsureIgnored => SweepBit::Uploader(GcPlants::UNSURE_IGNORED),
            SweepPlant::BasepinNotRooted => SweepBit::Uploader(GcPlants::BASEPIN_NOT_ROOTED),
            SweepPlant::KnownNotRooted => SweepBit::Uploader(GcPlants::KNOWN_NOT_ROOTED),
            SweepPlant::ReadyNotRooted => SweepBit::Uploader(GcPlants::READY_NOT_ROOTED),
            SweepPlant::PerRound => SweepBit::Uploader(GcPlants::SWEEP_PER_ROUND),
        }
    }
}

/// `--hold-read-in-store SECONDS:OFFSET`: the first read that covers
/// byte OFFSET is held in the store for SECONDS, whatever a stop asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HoldInStore {
    /// For how long.
    pub seconds: u64,
    /// The byte the read covers.
    pub offset: u64,
}

/// `--kill-at-upload`: the point of an upload at which the uploader's
/// thread kills the daemon, as `kill -9` would (`crate::kill`). N
/// counts from 1, over the serve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KillAt {
    /// `put:N`: once the Nth PUT of a segment has landed.
    Put(u64),
    /// `swap:N`: once the Nth commit of a cut has landed (head and the
    /// cut's row swapped), before the cut is let go.
    Swap(u64),
    /// `manifest:N`: once the Nth publish's framed manifest has landed,
    /// before the transaction that makes its ref.
    Manifest(u64),
    /// `publish:N`: once the Nth publish's transaction has landed, before
    /// the uploader knows it.
    Publish(u64),
    /// `retire:N`: once the Nth retire's transaction has landed, before
    /// the uploader knows it.
    Retire(u64),
    /// `pending:N`: on a `cache` volume, once the Nth record of a cut as
    /// pending is synced, before the commit.
    Pending(u64),
    /// `advance:N`: on a `cache` volume, once the Nth advance of the base
    /// is synced, before the cut is let go.
    Advance(u64),
    /// `carry-put:N`: once the first segment PUT of the cut chosen to
    /// carry the Nth publish accepted has landed (`crate::kill` says
    /// which cut is chosen).
    CarryPut(u64),
    /// `carry-swap:N`: once the commit of the cut chosen to carry the Nth
    /// publish accepted has landed, before the cut is let go.
    CarrySwap(u64),
}

/// `--kill-at-evict`: the point of an eviction of a bounded `cache`
/// volume (M3.8, step 4b) at which the queue's thread kills the daemon,
/// as `kill -9` would (`skyzfs_local::inplace`'s `evict.rs`, "The kill
/// points"). N counts from 1, over the serve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KillAtEvict {
    /// `mark:N`: once the Nth eviction has cleared its chunks' marks in
    /// memory, before the map's pages are written.
    Mark(u64),
    /// `page:N`: once the Nth eviction's write of the map's pages has
    /// come back, before the map's sync.
    Page(u64),
    /// `sync:N`: once the Nth eviction's sync of the map has come back,
    /// before its first punch.
    Sync(u64),
    /// `punch:N`: once the Nth chunk's punch has come back, counted over
    /// every eviction.
    Punch(u64),
}

/// `--plant NAME`: a rule of the holds or of eviction that the store
/// breaks on purpose (M3.8, step 4c), so that a rig can show its check
/// catches it (`skyzfs_local::inplace`'s `plant.rs`). `no-fallback`,
/// `no-evict` and `punch-first` are refused but on a `cache` volume
/// whose file records a bound: they would change nothing elsewhere.
/// `no-start-check` is the uploader's, not the store's: refused but on
/// a `cache` volume, and with `--serve-without-upload`. The option may
/// be given more than once, each name once, to plant more than one;
/// each is refused as it would be alone, and the pairs of
/// [`REFUSED_PLANTS`] are refused together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plant {
    /// `hold-error`: a write that a hold (the bound's, free space's,
    /// ENOSPC's) would take fails instead, with the volume, as an ENOSPC
    /// did before M3.8's step 3.
    HoldError,
    /// `no-fallback`: no write goes past the bound; a write of the
    /// fallback is held by the bound instead.
    NoFallback,
    /// `no-evict`: no pass of eviction starts.
    NoEvict,
    /// `no-wake`: a held write is run again by the free-space timer
    /// only, never by a pass's punch, a release, eviction allowed or the
    /// upload driver's word that no check is to come.
    NoWake,
    /// `punch-first`: an eviction punches its chunks before the map's
    /// pages are written and synced.
    PunchFirst,
    /// `no-start-check`: the uploader's driver makes no start check
    /// (M3.8, `skyzfs_upload::driver`'s module documentation): a `cache`
    /// volume restarted with no cut held keeps eviction not allowed, and
    /// nothing is judged until a cut's check, as before the check came.
    NoStartCheck,
    /// `promote-map-first` (M3.7): the promotion removes the present map
    /// before the volume file says `complete`. With `--hydrate` only.
    PromoteMapFirst,
    /// `hydrate-evicts` (M3.7): eviction runs while the volume hydrates
    /// and after its promotion. With `--hydrate` only, on a `cache`
    /// volume whose file records a bound.
    HydrateEvicts,
    /// `hydrate-overwrites` (M3.7): the fill of a fetch of the walk's
    /// goes over a write made while it was under way. With `--hydrate`
    /// only.
    HydrateOverwrites,
    /// `discard-keeps-on-write` (M4.2): a write or a write-zeroes leaves
    /// its blocks' discard bits, so a cut carries zeros for data written
    /// after a discard.
    DiscardKeepsOnWrite,
    /// `give-no-mask` (M4.2): a heir takes a donor's discard bits whole,
    /// not masked by the blocks it changed.
    GiveNoMask,
    /// `d-not-cleared-at-let-go` (M4.2): a map let go keeps its discard
    /// bits, which the next freeze's open map carries.
    DNotClearedAtLetGo,
    /// `d-by-c-summary` (M4.2): the discard plane's clearing and moving
    /// walk the changed blocks' summary, not the plane's own.
    DByCSummary,
    /// `rewind-keeps-d` (M4.2): a rewind keeps every discard bit.
    RewindKeepsD,
    /// `rewind-not-whole` (M4.2): a rewind clears the discard bits and
    /// abandons nothing, so no cut after it is whole.
    RewindNotWhole,
    /// `no-rewind-start-check` (M4.2): the start does not check whether
    /// the newest cut it takes up follows a rewind.
    NoRewindStartCheck,
    /// `no-import-check` (design §5.2): no import of the pool is judged by
    /// what it reads, so a rewind is known by the groups' numbers alone.
    /// On any volume that holds cuts.
    NoImportCheck,
}

impl Plant {
    /// The plant's name, as `--plant` takes it.
    pub fn name(self) -> &'static str {
        match self {
            Plant::HoldError => "hold-error",
            Plant::NoFallback => "no-fallback",
            Plant::NoEvict => "no-evict",
            Plant::NoWake => "no-wake",
            Plant::PunchFirst => "punch-first",
            Plant::NoStartCheck => "no-start-check",
            Plant::PromoteMapFirst => "promote-map-first",
            Plant::HydrateEvicts => "hydrate-evicts",
            Plant::HydrateOverwrites => "hydrate-overwrites",
            Plant::DiscardKeepsOnWrite => "discard-keeps-on-write",
            Plant::GiveNoMask => "give-no-mask",
            Plant::DNotClearedAtLetGo => "d-not-cleared-at-let-go",
            Plant::DByCSummary => "d-by-c-summary",
            Plant::RewindKeepsD => "rewind-keeps-d",
            Plant::RewindNotWhole => "rewind-not-whole",
            Plant::NoRewindStartCheck => "no-rewind-start-check",
            Plant::NoImportCheck => "no-import-check",
        }
    }

    /// Whether it is one of discard tracking's (M4.2): refused on a
    /// `cache` volume, which notes no discard, and where the store holds
    /// no cuts.
    pub fn discard(self) -> bool {
        matches!(
            self,
            Plant::DiscardKeepsOnWrite
                | Plant::GiveNoMask
                | Plant::DNotClearedAtLetGo
                | Plant::DByCSummary
                | Plant::RewindKeepsD
                | Plant::RewindNotWhole
                | Plant::NoRewindStartCheck
        )
    }

    /// Whether it is one of hydration's (M3.7): taken only with
    /// `--hydrate`.
    pub fn hydration(self) -> bool {
        matches!(
            self,
            Plant::PromoteMapFirst | Plant::HydrateEvicts | Plant::HydrateOverwrites
        )
    }
}

/// The pairs of plants refused together (a usage error, exit 2): with
/// the first planted the second changes nothing, so a rig would read
/// its check's pass as the second plant caught. Every other pair is
/// taken, and each plant of it planted as it would be alone.
pub const REFUSED_PLANTS: [(Plant, Plant, &str); 3] = [
    (
        Plant::HoldError,
        Plant::NoWake,
        "hold-error fails each write a hold would take, so no write is ever held for \
         no-wake to leave to the timer",
    ),
    (
        Plant::NoEvict,
        Plant::PunchFirst,
        "no-evict starts no eviction, so there is none whose punches punch-first could \
         put before the map's pages",
    ),
    (
        Plant::NoEvict,
        Plant::HydrateEvicts,
        "no-evict starts no eviction, so there is none for hydrate-evicts to let run while \
         the volume hydrates",
    ),
];

/// `--refuse-one-fetch`: at which start tag 0's first fetch is sent with
/// no buffer. Whether a serve adds its device or takes it over is known
/// only once the lifecycle has found the device: a serve whose start is
/// the other kind refuses no fetch and says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchRefusal {
    /// At the start of a device this serve added (START_DEV).
    Start,
    /// At a take-over (END_USER_RECOVERY).
    Recovery,
}

impl FetchRefusal {
    /// The option's value.
    pub fn name(self) -> &'static str {
        match self {
            FetchRefusal::Start => "start",
            FetchRefusal::Recovery => "recovery",
        }
    }
}

/// One request to hold for a while.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hold {
    /// For how long.
    pub seconds: u64,
    /// Which request.
    pub what: Held,
}

/// The request a [`Hold`] waits for: the first of its kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// A read that covers this byte.
    Read(u64),
    /// A write that covers this byte.
    Write(u64),
    /// A flush.
    Flush,
}

/// `detach` and `status`: which volume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    /// The volume's directory.
    pub dir: PathBuf,
    /// The daemon's run directory.
    pub run_dir: PathBuf,
}

/// `detach`: which volume, and what the operator says of the kernel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detach {
    /// The volume.
    pub volume: Volume,
    /// `--kernel-has-async-delete`, as for [`Serve`].
    pub async_delete_asserted: bool,
}

/// Who stated that the pool is exported (`rebase --pool-exported`).
pub use skyzfs_local::inplace::rebase::Stated;

/// `rebase`: the way out of a cache volume's stop for want of a
/// descent (M3.8 Q8, [`crate::rebase`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rebasing {
    /// The volume.
    pub volume: Volume,
    /// `--discard-local` or `--keep-local` (M3.10), exactly one.
    pub mode: skyzfs_local::inplace::rebase::Mode,
    /// `--pool-exported` (the operator's) or `--pool-exported=agent`;
    /// with `--abort`, which writes no record, the operator's where not
    /// given.
    pub stated: Stated,
    /// `--onto HEAD`: the head approved, with `--yes`.
    pub onto: Option<[u8; 32]>,
    /// `--yes`: discard or keep; without it, only read and print.
    pub yes: bool,
    /// `--abort` (with `--keep-local` and `--yes` only): the keep begun
    /// rolled back, before its step R3 only.
    pub abort: bool,
    /// Test hook `--kill-at-rebase POINT`: the point of the rebase right
    /// after which the daemon kills itself, as `kill -9` would
    /// ([`crate::rebase::reached`]); only one the rebase asked reaches.
    pub kill_at: Option<skyzfs_local::inplace::rebase::Point>,
    /// Test hook `--plant NAME`, again for more, with `--keep-local`
    /// only: rules of the keep broken on purpose
    /// (`skyzfs_local::inplace::rebase::keep::Plant`).
    pub plants: Vec<skyzfs_local::inplace::rebase::keep::Plant>,
    /// The source's passphrase, `--slot` and the KDF lock (M4.5f step
    /// f7): an encrypted volume is unlocked from its
    /// `sb.copy`, and a plain one takes none.
    pub key: KeyOptions,
}

/// `demote`: a `complete` volume made a `cache` volume with every
/// block present (M3.7, [`crate::demote`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Demoting {
    /// The volume.
    pub volume: Volume,
    /// `--bound BYTES`: the `cache` volume's bound, checked against the
    /// least with `zfs_dirty_data_max` as [`Cloning::bound`] is; `None`:
    /// unbounded.
    pub bound: Option<u64>,
    /// Where `zfs_dirty_data_max` is read, where `--bound` is given:
    /// [`crate::bound::DIRTY_DATA_MAX`] (the tests give another file).
    pub dirty_data_max: PathBuf,
    /// Test hook `--kill-at-demote STEP`: the step of the demotion right
    /// after which the daemon kills itself, as `kill -9` would
    /// ([`crate::demote::reached`]).
    pub kill_at: Option<skyzfs_local::inplace::demote::Step>,
    /// Test hook `--plant NAME`, again for more: rules of the demotion
    /// broken on purpose (`skyzfs_local::inplace::demote::Plant`).
    pub plants: Vec<skyzfs_local::inplace::demote::Plant>,
    /// `--dry-run` (M3.9's preparation): every check, nothing changed
    /// ([`crate::demote`]).
    pub dry_run: bool,
    /// The source's passphrase, `--slot` and the KDF lock (M4.5f step
    /// f7): an encrypted volume is unlocked from its
    /// `sb.copy`, and a plain one takes none.
    pub key: KeyOptions,
}

/// A parsed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `create`.
    Create(Create),
    /// `clone`.
    Clone(Cloning),
    /// `delete --clone`.
    Delete(Deleting),
    /// `serve`.
    Serve(Serve),
    /// `detach`.
    Detach(Detach),
    /// `rebase`.
    Rebase(Rebasing),
    /// `demote`.
    Demote(Demoting),
    /// `status`.
    Status(Volume),
    /// `cuts`, `publish`, `publish-progress`, `withdraw`, `look` or
    /// `retire`.
    Ask(Ask),
    /// `accept-refs` (M4.5f step f4, `crate::accept`).
    AcceptRefs(Accepting),
    /// `key add`, `key remove`, `key change` or `key restore-header`
    /// (M4.5f step f6, `crate::key`).
    Key(Box<KeyCommand>),
    /// `help`, `--help` or `-h`: print [`HELP`].
    Help,
}

/// `accept-refs` (M4.5f step f4, `crate::accept`): accept the bucket's
/// refs of an encrypted volume as its mark's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepting {
    /// The volume.
    pub volume: Volume,
    /// The passphrase's source, the slot and the KDF lock: a source is
    /// always given.
    pub key: KeyOptions,
    /// `--yes`: write (or have the daemon write) the mark.
    pub yes: bool,
}

/// `key add`, `key remove`, `key change` and `key restore-header` (M4.5f
/// step f6, `crate::key`): a slot of an encrypted volume's superblock
/// changed, or the superblock put back, by a process of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyCommand {
    /// `--dir DIR`: node A's directory of the volume, with `remote`
    /// (version 2, its expectation) and `sb.copy`.
    pub dir: PathBuf,
    /// The passphrase's source, `--slot` and the KDF lock. Always a
    /// source: `restore-header` given none takes the recovery key file
    /// of `--from` as its source.
    pub key: KeyOptions,
    /// Which command, and its own options.
    pub action: KeyAction,
}

/// What a `key` command does ([`KeyCommand`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyAction {
    /// `key add`: a new slot at the lowest empty position.
    Add(NewSlot),
    /// `key remove --position N [--yes]`: the slot at N removed; the slot
    /// the source opened only with `--yes`.
    Remove {
        /// `--position N` (0 to 7).
        position: skyzfs_crypt::SlotPosition,
        /// `--yes`.
        yes: bool,
    },
    /// `key change --new-passphrase-file PATH`: the slot the source
    /// opened replaced in place by a slot of the new passphrase.
    Change {
        /// `--new-passphrase-file PATH`.
        passphrase: PathBuf,
    },
    /// `key restore-header --from FILE [--generation N] [--yes]`: `sb/0` put back
    /// from `sb.copy` where the directory has one, else from the recovery
    /// key file `FILE`, at a generation above every one known.
    RestoreHeader {
        /// `--from FILE`: the recovery key file.
        from: PathBuf,
        /// `--generation N`: the highest generation known elsewhere (node
        /// A's status key `sb_generation`).
        generation: Option<u64>,
        /// `--yes`: put the recovery file's header back although `sb/0`
        /// verifies (the slots revert, so a removed passphrase can come
        /// back).
        yes: bool,
    },
}

/// The new slot of `key add`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewSlot {
    /// `--new-passphrase-file PATH`: an operator's passphrase, read as
    /// `--passphrase-file` reads one.
    Passphrase(PathBuf),
    /// `--new-recovery-key-file PATH`: a generated recovery passphrase,
    /// written with its position and the new superblock to a new file at
    /// `PATH`.
    RecoveryKey(PathBuf),
}

/// `cuts`, `publish`, `publish-progress`, `withdraw`, `look` and
/// `retire`: a
/// request to the channel of the daemon that serves a volume ([`crate::control`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    /// The volume whose daemon is asked.
    pub volume: Volume,
    /// The request. A publish's manifest length is 0 here: it is the
    /// length of the file `manifest`, read when the request is sent.
    pub request: crate::control::Request,
    /// `--manifest FILE` of `publish`: the manifest's bytes. None: an
    /// empty manifest.
    pub manifest: Option<PathBuf>,
    /// `--out FILE` of `read`: where the bytes read are written.
    pub out: Option<PathBuf>,
}

impl Command {
    /// The command's name.
    pub fn name(&self) -> &'static str {
        match self {
            Command::Create(_) => "create",
            Command::Clone(_) => "clone",
            Command::Delete(_) => "delete",
            Command::Serve(_) => "serve",
            Command::Detach(_) => "detach",
            Command::Rebase(_) => "rebase",
            Command::Demote(_) => "demote",
            Command::Status(_) => "status",
            Command::AcceptRefs(_) => "accept-refs",
            Command::Key(key) => match key.action {
                KeyAction::Add(_) => "key add",
                KeyAction::Remove { .. } => "key remove",
                KeyAction::Change { .. } => "key change",
                KeyAction::RestoreHeader { .. } => "key restore-header",
            },
            Command::Ask(ask) => match ask.request {
                crate::control::Request::Cuts => "cuts",
                crate::control::Request::Publish(_) => "publish",
                crate::control::Request::Progress(_) => "publish-progress",
                crate::control::Request::Withdraw(_) => "withdraw",
                crate::control::Request::Look(_) => "look",
                crate::control::Request::Retire(_) => "retire",
                crate::control::Request::Read(_) => "read",
                crate::control::Request::Volume => "volume",
                crate::control::Request::Scrub(_) => "scrub",
                crate::control::Request::Sweep(_) => "sweep",
                crate::control::Request::AcceptRefsBegin => "accept-refs-begin",
                crate::control::Request::AcceptRefsAnswer(_) => "accept-refs-answer",
            },
            Command::Help => "help",
        }
    }
}

/// Parse the arguments behind the program's name. The test hooks are
/// taken only in a build with the feature `test-hooks`.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Command, UsageError> {
    parse_with(args, cfg!(feature = "test-hooks"))
}

/// An option of a command: its name, whether it takes a value, whether
/// it is a test hook, and whether it may be given more than once (with
/// a different value each time).
struct Opt {
    name: &'static str,
    value: bool,
    hook: bool,
    /// A flag that may carry a value of its own, given as `NAME=VALUE`
    /// only (`--pool-exported=agent`); bare, its value is empty.
    inline: bool,
    many: bool,
}

const fn opt(name: &'static str, value: bool, hook: bool) -> Opt {
    Opt {
        name,
        value,
        hook,
        inline: false,
        many: false,
    }
}

/// A flag that takes a value only as `NAME=VALUE` ([`Opt::inline`]).
const fn flag_with_value(name: &'static str) -> Opt {
    Opt {
        name,
        value: false,
        hook: false,
        inline: true,
        many: false,
    }
}

/// An option with a value that may be given more than once, each time
/// with another value.
const fn repeated(name: &'static str, hook: bool) -> Opt {
    Opt {
        name,
        value: true,
        hook,
        inline: false,
        many: true,
    }
}

const CREATE: &[Opt] = &[
    opt("--dir", true, false),
    opt("--size", true, false),
    opt("--run-dir", true, false),
    opt("--base-pattern", true, true),
    opt("--zero-fill", false, false),
    opt("--endpoint", true, false),
    opt("--bucket", true, false),
    opt("--volume", true, false),
    opt("--cache-of-head", false, true),
    opt("--bound", true, true),
    opt("--passphrase-file", true, false),
    opt("--passphrase-env", true, false),
    opt("--passphrase-stdin", false, false),
    opt("--generate-passphrase-file", true, false),
    opt("--no-encryption", false, false),
    opt("--recovery-key-file", true, false),
    opt("--no-recovery-key", false, false),
    opt("--slot", true, false),
    opt("--kdf-lock-dir", true, false),
    opt("--kdf-lock-wait-s", true, false),
    opt("--slot-params", true, true),
    opt("--kill-at-create", true, true),
];

const DELETE: &[Opt] = &[
    opt("--clone", false, false),
    opt("--dir", true, false),
    opt("--endpoint", true, false),
    opt("--bucket", true, false),
    opt("--volume", true, false),
    opt("--from", true, false),
    opt("--passphrase-file", true, false),
    opt("--passphrase-env", true, false),
    opt("--passphrase-stdin", false, false),
    opt("--recovery-key-file", true, false),
    opt("--slot", true, false),
    opt("--kdf-lock-dir", true, false),
    opt("--kdf-lock-wait-s", true, false),
    opt("--kill-at", true, true),
];

const CLONE: &[Opt] = &[
    opt("--dir", true, false),
    opt("--run-dir", true, false),
    opt("--endpoint", true, false),
    opt("--bucket", true, false),
    opt("--volume", true, false),
    opt("--from", true, false),
    opt("--snapshot", true, false),
    opt("--manifest-out", true, false),
    opt("--without-manifest", false, false),
    opt("--bound", true, false),
    opt("--passphrase-file", true, false),
    opt("--passphrase-env", true, false),
    opt("--passphrase-stdin", false, false),
    opt("--recovery-key-file", true, false),
    opt("--slot", true, false),
    opt("--kdf-lock-dir", true, false),
    opt("--kdf-lock-wait-s", true, false),
    opt("--kill-at", true, true),
];

const SERVE: &[Opt] = &[
    opt("--dir", true, false),
    opt("--run-dir", true, false),
    opt("--acknowledge-failure", false, false),
    opt(ASYNC_DELETE_OPTION, false, false),
    opt("--queues", true, false),
    opt("--depth", true, false),
    opt("--io-threads", true, false),
    opt("--hold-cuts", false, false),
    opt("--intent-region-mib", true, false),
    opt("--no-intent-header-sync", false, false),
    opt("--holder", true, false),
    opt("--lease-ttl-s", true, false),
    opt("--serve-without-upload", false, false),
    opt("--read-ahead-kib", true, false),
    opt("--read-ahead-cap-mib", true, false),
    opt("--stop-limit-s", true, false),
    opt("--sweep", false, false),
    opt("--sweep-first-s", true, false),
    opt("--sweep-floor-s", true, false),
    opt("--sweep-limit-s", true, false),
    flag_with_value("--hydrate"),
    opt("--metrics-listen", true, false),
    flag_with_value("--metrics-socket"),
    opt("--passphrase-file", true, false),
    opt("--passphrase-env", true, false),
    opt("--passphrase-stdin", false, false),
    opt("--recovery-key-file", true, false),
    opt("--slot", true, false),
    opt("--kdf-lock-dir", true, false),
    opt("--kdf-lock-wait-s", true, false),
    opt("--unsafe-allow-unlocked-memory", false, false),
    opt("--unsafe-allow-any-filesystem", false, false),
    opt("--fail-log-after", true, true),
    opt("--hold-one-request", true, true),
    opt("--boot-id-file", true, true),
    opt("--commit-delay-ms", true, true),
    opt("--request-log", true, true),
    opt("--request-log-content", true, true),
    opt("--refuse-one-commit", true, true),
    opt("--refuse-one-fetch", true, true),
    opt("--kill-at-upload", true, true),
    opt("--hold-read-in-store", true, true),
    opt("--kill-at-evict", true, true),
    opt("--kill-at-promote", true, true),
    opt("--kill-at-freeze", true, true),
    opt("--kill-at-sweep", true, true),
    opt("--pause-after-unlock", true, true),
    repeated("--plant", true),
];

const VOLUME: &[Opt] = &[opt("--dir", true, false), opt("--run-dir", true, false)];

/// The options of `accept-refs` (M4.5f step f4).
const ACCEPT_REFS: &[Opt] = &[
    opt("--dir", true, false),
    opt("--run-dir", true, false),
    opt("--yes", false, false),
    opt("--passphrase-file", true, false),
    opt("--passphrase-env", true, false),
    opt("--passphrase-stdin", false, false),
    opt("--recovery-key-file", true, false),
    opt("--slot", true, false),
    opt("--kdf-lock-dir", true, false),
    opt("--kdf-lock-wait-s", true, false),
];

/// The options every `key` command takes (M4.5f step f6): the directory,
/// the passphrase's source, `--slot` and the KDF lock.
macro_rules! key_options {
    ($($more:expr),* $(,)?) => {
        &[
            opt("--dir", true, false),
            opt("--passphrase-file", true, false),
            opt("--passphrase-env", true, false),
            opt("--passphrase-stdin", false, false),
            opt("--recovery-key-file", true, false),
            opt("--slot", true, false),
            opt("--kdf-lock-dir", true, false),
            opt("--kdf-lock-wait-s", true, false),
            $($more),*
        ]
    };
}

/// The options of `key add`.
const KEY_ADD: &[Opt] = key_options![
    opt("--new-passphrase-file", true, false),
    opt("--new-recovery-key-file", true, false),
];

/// The options of `key remove`.
const KEY_REMOVE: &[Opt] = key_options![opt("--position", true, false), opt("--yes", false, false)];

/// The options of `key change`.
const KEY_CHANGE: &[Opt] = key_options![opt("--new-passphrase-file", true, false)];

/// The options of `key restore-header`.
const KEY_RESTORE: &[Opt] = key_options![
    opt("--from", true, false),
    opt("--generation", true, false),
    opt("--yes", false, false),
];

/// The options of `sweep` (M4.4).
const SWEEP: &[Opt] = &[
    opt("--dir", true, false),
    opt("--run-dir", true, false),
    opt("--force", false, false),
];

const NAMED: &[Opt] = &[
    opt("--dir", true, false),
    opt("--run-dir", true, false),
    opt("--name", true, false),
];

const RETIRE: &[Opt] = &[
    opt("--dir", true, false),
    opt("--run-dir", true, false),
    opt("--name", true, false),
    opt("--commit", true, false),
];

const READ: &[Opt] = &[
    opt("--dir", true, false),
    opt("--run-dir", true, false),
    opt("--offset", true, false),
    opt("--length", true, false),
    opt("--out", true, false),
];

const PUBLISH: &[Opt] = &[
    opt("--dir", true, false),
    opt("--run-dir", true, false),
    opt("--name", true, false),
    opt("--attachment", true, false),
    opt("--state", true, false),
    opt("--after", true, false),
    opt("--group", true, false),
    opt("--manifest", true, false),
    opt("--expiry-s", true, false),
];

const REBASE: &[Opt] = &[
    opt("--dir", true, false),
    opt("--run-dir", true, false),
    opt("--discard-local", false, false),
    opt("--keep-local", false, false),
    flag_with_value("--pool-exported"),
    opt("--onto", true, false),
    opt("--yes", false, false),
    opt("--abort", false, false),
    opt("--passphrase-file", true, false),
    opt("--passphrase-env", true, false),
    opt("--passphrase-stdin", false, false),
    opt("--recovery-key-file", true, false),
    opt("--slot", true, false),
    opt("--kdf-lock-dir", true, false),
    opt("--kdf-lock-wait-s", true, false),
    opt("--kill-at-rebase", true, true),
    repeated("--plant", true),
];

const DEMOTE: &[Opt] = &[
    opt("--dir", true, false),
    opt("--run-dir", true, false),
    opt("--bound", true, false),
    opt("--passphrase-file", true, false),
    opt("--passphrase-env", true, false),
    opt("--passphrase-stdin", false, false),
    opt("--recovery-key-file", true, false),
    opt("--slot", true, false),
    opt("--kdf-lock-dir", true, false),
    opt("--kdf-lock-wait-s", true, false),
    opt("--kill-at-demote", true, true),
    repeated("--plant", true),
    opt("--dry-run", false, false),
];

const DETACH: &[Opt] = &[
    opt("--dir", true, false),
    opt("--run-dir", true, false),
    opt(ASYNC_DELETE_OPTION, false, false),
];

/// The options given, by name. A flag's value is empty.
struct Given(Vec<(&'static str, String)>);

impl Given {
    fn collect(
        known: &[Opt],
        args: impl Iterator<Item = String>,
        hooks: bool,
    ) -> Result<Self, UsageError> {
        let mut given: Vec<(&'static str, String)> = Vec::new();
        let mut args = args;
        while let Some(arg) = args.next() {
            let (name, inline) = match arg.split_once('=') {
                Some((name, value)) => (name, Some(value.to_string())),
                None => (arg.as_str(), None),
            };
            let Some(opt) = known.iter().find(|o| o.name == name) else {
                return Err(UsageError::Unknown(arg));
            };
            if opt.hook && !hooks {
                return Err(UsageError::TestOnly(opt.name.into()));
            }
            if !opt.many && given.iter().any(|(n, _)| *n == opt.name) {
                return Err(UsageError::Twice(opt.name.into()));
            }
            let value = match (opt.value, inline) {
                (false, Some(value)) if opt.inline => {
                    if value.is_empty() {
                        return Err(UsageError::Value(opt.name.into(), "an empty value"));
                    }
                    value
                }
                (true, Some(value)) => value,
                (true, None) => args
                    .next()
                    .ok_or(UsageError::Value(opt.name.into(), "needs a value"))?,
                (false, None) => String::new(),
                (false, Some(_)) => {
                    return Err(UsageError::Value(opt.name.into(), "takes no value"))
                }
            };
            if opt.value && value.is_empty() {
                return Err(UsageError::Value(opt.name.into(), "needs a value"));
            }
            if opt.many && given.iter().any(|(n, v)| *n == opt.name && *v == value) {
                return Err(UsageError::TwiceWith(opt.name.into(), value));
            }
            given.push((opt.name, value));
        }
        Ok(Self(given))
    }

    /// Each value of an option that may be given more than once, in the
    /// order given.
    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.0
            .iter()
            .filter(move |(n, _)| *n == name)
            .map(|(_, value)| value.as_str())
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, value)| value.as_str())
    }

    fn flag(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    fn path(&self, name: &'static str) -> Result<PathBuf, UsageError> {
        self.get(name)
            .map(PathBuf::from)
            .ok_or(UsageError::Missing(name))
    }

    fn number(&self, name: &'static str) -> Result<Option<u64>, UsageError> {
        self.get(name).map(|text| number(name, text)).transpose()
    }
}

/// The sweeps' options of `serve` (M4.4): each figure in its range, and
/// only with `--sweep`.
fn sweep_of(given: &Given) -> Result<SweepOptions, UsageError> {
    let on = given.flag("--sweep");
    let mut sweep = SweepOptions {
        on,
        ..SweepOptions::default()
    };
    for (name, most, slot) in [
        ("--sweep-first-s", MAX_SWEEP_S, &mut sweep.first_s),
        ("--sweep-floor-s", MAX_SWEEP_S, &mut sweep.floor_s),
        ("--sweep-limit-s", MAX_SWEEP_LIMIT_S, &mut sweep.limit_s),
    ] {
        let value = given.number(name)?;
        if value.is_some_and(|s| !(MIN_SWEEP_S..=most).contains(&s)) {
            return Err(UsageError::Value(name.into(), "out of range"));
        }
        if value.is_some() && !on {
            return Err(UsageError::Value(name.into(), "only with --sweep"));
        }
        *slot = value;
    }
    Ok(sweep)
}

/// `--kill-at-sweep PREFIX:N`: PREFIX one of `manifest`, `commit`, `node`
/// and `seg`, N from 1.
fn kill_at_sweep(text: &str) -> Result<KillAtSweep, UsageError> {
    let bad = || UsageError::Value("--kill-at-sweep".into(), "PREFIX:N, N from 1");
    let (prefix, n) = text.split_once(':').ok_or_else(bad)?;
    let phase = skynbd_engine::sweep::Phase::named(prefix).ok_or_else(bad)?;
    let n = n.parse::<u64>().ok().filter(|n| *n >= 1).ok_or_else(bad)?;
    Ok(KillAtSweep { phase, n })
}

/// The key's options ([`KeyOptions`]): at most one source; `--slot`,
/// `--kdf-lock-dir` and `--kdf-lock-wait-s` only with one.
fn key_options(given: &Given) -> Result<KeyOptions, UsageError> {
    key_options_or(given, None)
}

/// [`key_options`], with `default` the source where none is given (so
/// that `--slot` and the lock's options are taken with it).
fn key_options_or(
    given: &Given,
    default: Option<skyzfs_keys::Source>,
) -> Result<KeyOptions, UsageError> {
    use skyzfs_keys::Source;
    let mut sources = Vec::new();
    if let Some(path) = given.get("--passphrase-file") {
        sources.push(("--passphrase-file", Source::File(PathBuf::from(path))));
    }
    if let Some(name) = given.get("--passphrase-env") {
        if name.is_empty() || name.contains('=') {
            return Err(UsageError::Value(
                "--passphrase-env".into(),
                "the name of an environment variable",
            ));
        }
        sources.push(("--passphrase-env", Source::Env(name.into())));
    }
    if given.flag("--passphrase-stdin") {
        sources.push(("--passphrase-stdin", Source::Stdin));
    }
    if let Some(path) = given.get("--recovery-key-file") {
        sources.push(("--recovery-key-file", Source::Recovery(PathBuf::from(path))));
    }
    if let [(one, _), (other, _), ..] = &sources[..] {
        return Err(UsageError::Refused(format!(
            "{one} and {other}: give one passphrase source"
        )));
    }
    let source = sources.pop().map(|(_, source)| source).or(default);
    if source.is_none() {
        for name in ["--slot", "--kdf-lock-dir", "--kdf-lock-wait-s"] {
            if given.get(name).is_some() {
                return Err(UsageError::Value(
                    name.into(),
                    "only with a passphrase source (--passphrase-file, --passphrase-env, \
                     --passphrase-stdin or --recovery-key-file)",
                ));
            }
        }
    }
    let slot = match given.number("--slot")? {
        None => None,
        Some(n) => Some(
            u8::try_from(n)
                .ok()
                .and_then(skyzfs_crypt::SlotPosition::new)
                .ok_or(UsageError::Value("--slot".into(), "0 to 7"))?,
        ),
    };
    let lock = skyzfs_keys::LockConfig::new(
        given.get("--kdf-lock-dir").map(PathBuf::from),
        given.number("--kdf-lock-wait-s")?,
    )
    .map_err(|_| UsageError::Value("--kdf-lock-wait-s".into(), "1 to 3600"))?;
    Ok(KeyOptions { source, slot, lock })
}

/// The words of `create --endpoint` given no choice of encryption (step
/// f10 of `docs/skyzfs-m4-encryption-daemon-plan.md`): a usage error.
pub const NEITHER: &str = "create --endpoint takes one choice of encryption: a passphrase \
                           source (--passphrase-file PATH, --passphrase-env NAME or \
                           --passphrase-stdin), --generate-passphrase-file PATH, or \
                           --no-encryption for a plain volume. Nothing was read or made";

/// The encryption's options of `create` ([`CreateKey`], M4.5f step f5,
/// the plan's §1.6): with `--endpoint` (`placed`) one choice of
/// encryption, at most; with encryption, one of `--recovery-key-file` and
/// `--no-recovery-key` (neither with `--cache-of-head`, which makes no
/// key); `--slot` only with `--cache-of-head` and a source; the lock's
/// options and the test hooks only with encryption. Neither choice is
/// refused ([`NEITHER`], step f10): a usage error, before anything is
/// read.
fn create_key(given: &Given, placed: bool, cache_of_head: bool) -> Result<CreateKey, UsageError> {
    use skyzfs_keys::Source;
    const OPTIONS: [&str; 12] = [
        "--passphrase-file",
        "--passphrase-env",
        "--passphrase-stdin",
        "--generate-passphrase-file",
        "--no-encryption",
        "--recovery-key-file",
        "--no-recovery-key",
        "--slot",
        "--kdf-lock-dir",
        "--kdf-lock-wait-s",
        "--slot-params",
        "--kill-at-create",
    ];
    let given_any = |name: &str| given.get(name).is_some() || given.flag(name);
    if !placed {
        if let Some(name) = OPTIONS.into_iter().find(|name| given_any(name)) {
            return Err(UsageError::Value(
                name.into(),
                "only with --endpoint: a local volume has nothing in object storage to encrypt",
            ));
        }
        return Ok(CreateKey::default());
    }
    let mut choices = Vec::new();
    if let Some(path) = given.get("--passphrase-file") {
        choices.push((
            "--passphrase-file",
            Some(CreatePassphrase::Source(Source::File(PathBuf::from(path)))),
        ));
    }
    if let Some(name) = given.get("--passphrase-env") {
        if name.is_empty() || name.contains('=') {
            return Err(UsageError::Value(
                "--passphrase-env".into(),
                "the name of an environment variable",
            ));
        }
        choices.push((
            "--passphrase-env",
            Some(CreatePassphrase::Source(Source::Env(name.into()))),
        ));
    }
    if given.flag("--passphrase-stdin") {
        choices.push((
            "--passphrase-stdin",
            Some(CreatePassphrase::Source(Source::Stdin)),
        ));
    }
    if let Some(path) = given.get("--generate-passphrase-file") {
        choices.push((
            "--generate-passphrase-file",
            Some(CreatePassphrase::Generate(PathBuf::from(path))),
        ));
    }
    if given.flag("--no-encryption") {
        choices.push(("--no-encryption", None));
    }
    if let [(one, _), (other, _), ..] = &choices[..] {
        return Err(UsageError::Refused(format!(
            "{one} and {other}: give one choice of encryption"
        )));
    }
    let no_encryption = choices.first().is_some_and(|(_, p)| p.is_none());
    let passphrase = choices.pop().and_then(|(_, p)| p);
    let recovery = given.get("--recovery-key-file").map(PathBuf::from);
    let no_recovery_key = given.flag("--no-recovery-key");
    let Some(passphrase) = passphrase else {
        let why = if no_encryption {
            "not with --no-encryption: it makes no key"
        } else {
            "only with a passphrase source or --generate-passphrase-file"
        };
        if let Some(name) = OPTIONS[5..].iter().find(|name| given_any(name)) {
            return Err(UsageError::Value((*name).into(), why));
        }
        if !no_encryption {
            return Err(UsageError::Refused(NEITHER.into()));
        }
        return Ok(CreateKey {
            no_encryption,
            ..CreateKey::default()
        });
    };
    if cache_of_head {
        if matches!(passphrase, CreatePassphrase::Generate(_)) {
            return Err(UsageError::Value(
                "--generate-passphrase-file".into(),
                "not with --cache-of-head: it opens the head's key, and makes none",
            ));
        }
        for name in ["--recovery-key-file", "--no-recovery-key"] {
            if given_any(name) {
                return Err(UsageError::Value(
                    name.into(),
                    "not with --cache-of-head: it opens the head's key, and makes none",
                ));
            }
        }
    } else {
        match (&recovery, no_recovery_key) {
            (Some(_), true) => {
                return Err(UsageError::Refused(
                    "--recovery-key-file and --no-recovery-key: give one".into(),
                ))
            }
            (None, false) => {
                return Err(UsageError::Refused(
                    "an encrypted create takes --recovery-key-file PATH or --no-recovery-key"
                        .into(),
                ))
            }
            _ => {}
        }
        if given_any("--slot") {
            return Err(UsageError::Value(
                "--slot".into(),
                "only with --cache-of-head: a new volume's slots are made at 0 and 1",
            ));
        }
        if let (CreatePassphrase::Generate(path), Some(recovery)) = (&passphrase, &recovery) {
            if path == recovery {
                return Err(UsageError::Refused(
                    "--generate-passphrase-file and --recovery-key-file name the same file".into(),
                ));
            }
        }
    }
    let slot = match given.number("--slot")? {
        None => None,
        Some(n) => Some(
            u8::try_from(n)
                .ok()
                .and_then(skyzfs_crypt::SlotPosition::new)
                .ok_or(UsageError::Value("--slot".into(), "0 to 7"))?,
        ),
    };
    let lock = skyzfs_keys::LockConfig::new(
        given.get("--kdf-lock-dir").map(PathBuf::from),
        given.number("--kdf-lock-wait-s")?,
    )
    .map_err(|_| UsageError::Value("--kdf-lock-wait-s".into(), "1 to 3600"))?;
    let floor_slots = match given.get("--slot-params") {
        None => false,
        Some("floor") => true,
        Some(_) => return Err(UsageError::Value("--slot-params".into(), "floor")),
    };
    let kill_at = match given.get("--kill-at-create") {
        None => None,
        Some(name) => Some(
            crate::create::CreateStep::named(name).ok_or(UsageError::Value(
                "--kill-at-create".into(),
                "recovery, sbcopy, put or reserved",
            ))?,
        ),
    };
    Ok(CreateKey {
        passphrase: Some(passphrase),
        no_encryption: false,
        recovery,
        no_recovery_key,
        slot,
        lock,
        floor_slots,
        kill_at,
    })
}

/// A decimal number: digits only, no sign, no unit.
fn number(name: &'static str, text: &str) -> Result<u64, UsageError> {
    let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    digits
        .then(|| text.parse().ok())
        .flatten()
        .ok_or(UsageError::Value(name.into(), "not a decimal number"))
}

fn hold(text: &str) -> Result<Hold, UsageError> {
    let name = "--hold-one-request";
    let bad = UsageError::Value(
        name.into(),
        "expected SECONDS:read:OFFSET, SECONDS:write:OFFSET or SECONDS:flush",
    );
    let mut parts = text.split(':');
    let seconds = parts.next().ok_or(bad.clone())?;
    let seconds = number(name, seconds).map_err(|_| bad.clone())?;
    let kind = parts.next().ok_or(bad.clone())?;
    let offset = parts.next().map(|o| number(name, o)).transpose();
    let offset = offset.map_err(|_| bad.clone())?;
    if parts.next().is_some() {
        return Err(bad);
    }
    let what = match (kind, offset) {
        ("read", Some(offset)) => Held::Read(offset),
        ("write", Some(offset)) => Held::Write(offset),
        ("flush", None) => Held::Flush,
        _ => return Err(bad),
    };
    Ok(Hold { seconds, what })
}

/// `--hold-read-in-store`: `SECONDS:OFFSET`.
fn hold_in_store(text: &str) -> Result<HoldInStore, UsageError> {
    let name = "--hold-read-in-store";
    let bad = || UsageError::Value(name.into(), "expected SECONDS:OFFSET");
    let (seconds, offset) = text.split_once(':').ok_or_else(bad)?;
    Ok(HoldInStore {
        seconds: number(name, seconds).map_err(|_| bad())?,
        offset: number(name, offset).map_err(|_| bad())?,
    })
}

/// `--refuse-one-commit`: `read:OFFSET`, `write:OFFSET` or `flush`.
fn refuse(text: &str) -> Result<Held, UsageError> {
    let name = "--refuse-one-commit";
    let bad = UsageError::Value(name.into(), "expected read:OFFSET, write:OFFSET or flush");
    let (kind, offset) = match text.split_once(':') {
        Some((kind, offset)) => (kind, Some(number(name, offset).map_err(|_| bad.clone())?)),
        None => (text, None),
    };
    match (kind, offset) {
        ("read", Some(offset)) => Ok(Held::Read(offset)),
        ("write", Some(offset)) => Ok(Held::Write(offset)),
        ("flush", None) => Ok(Held::Flush),
        _ => Err(bad),
    }
}

/// `--refuse-one-fetch`: `start` or `recovery`.
/// `--request-log-content hash|whole`: whether every write's bytes are
/// kept. It needs `--request-log`.
fn request_log_content(given: &Given) -> Result<bool, UsageError> {
    let name = "--request-log-content";
    let whole = match given.get(name) {
        None | Some("hash") => false,
        Some("whole") => true,
        Some(_) => return Err(UsageError::Value(name.into(), "hash or whole")),
    };
    if given.get(name).is_some() && given.get("--request-log").is_none() {
        return Err(UsageError::Value(name.into(), "needs --request-log"));
    }
    Ok(whole)
}

fn refuse_fetch(text: &str) -> Result<FetchRefusal, UsageError> {
    match text {
        "start" => Ok(FetchRefusal::Start),
        "recovery" => Ok(FetchRefusal::Recovery),
        _ => Err(UsageError::Value(
            "--refuse-one-fetch".into(),
            "expected start or recovery",
        )),
    }
}

/// `--kill-at-upload`: `put:N`, `swap:N`, `manifest:N`, `publish:N`,
/// `retire:N`, `carry-put:N`, `carry-swap:N`, `pending:N` or
/// `advance:N`, N from 1.
fn kill_at(text: &str) -> Result<KillAt, UsageError> {
    let name = "--kill-at-upload";
    let bad = || {
        UsageError::Value(
            name.into(),
            "expected put:N, swap:N, manifest:N, publish:N, retire:N, carry-put:N, carry-swap:N, \
             pending:N or advance:N, N from 1",
        )
    };
    let (kind, n) = text.split_once(':').ok_or_else(bad)?;
    let n = number(name, n).ok().filter(|&n| n >= 1).ok_or_else(bad)?;
    match kind {
        "put" => Ok(KillAt::Put(n)),
        "swap" => Ok(KillAt::Swap(n)),
        "manifest" => Ok(KillAt::Manifest(n)),
        "publish" => Ok(KillAt::Publish(n)),
        "retire" => Ok(KillAt::Retire(n)),
        "carry-put" => Ok(KillAt::CarryPut(n)),
        "carry-swap" => Ok(KillAt::CarrySwap(n)),
        "pending" => Ok(KillAt::Pending(n)),
        "advance" => Ok(KillAt::Advance(n)),
        _ => Err(bad()),
    }
}

/// `--kill-at-evict`: `mark:N`, `page:N`, `sync:N` or `punch:N`, N
/// from 1.
fn kill_at_evict(text: &str) -> Result<KillAtEvict, UsageError> {
    let name = "--kill-at-evict";
    let bad = || {
        UsageError::Value(
            name.into(),
            "expected mark:N, page:N, sync:N or punch:N, N from 1",
        )
    };
    let (kind, n) = text.split_once(':').ok_or_else(bad)?;
    let n = number(name, n).ok().filter(|&n| n >= 1).ok_or_else(bad)?;
    match kind {
        "mark" => Ok(KillAtEvict::Mark(n)),
        "page" => Ok(KillAtEvict::Page(n)),
        "sync" => Ok(KillAtEvict::Sync(n)),
        "punch" => Ok(KillAtEvict::Punch(n)),
        _ => Err(bad()),
    }
}

/// `--kill-at-promote`: `new`, `rename`, `sync` or `remove` (M3.7),
/// only with `--hydrate`.
fn kill_at_promote(
    given: &Given,
) -> Result<Option<skyzfs_local::inplace::PromotePoint>, UsageError> {
    let Some(text) = given.get("--kill-at-promote") else {
        return Ok(None);
    };
    let point = skyzfs_local::inplace::PromotePoint::named(text).ok_or(UsageError::Value(
        "--kill-at-promote".into(),
        "expected new, rename, sync or remove",
    ))?;
    if given.get("--hydrate").is_none() {
        return Err(UsageError::Refused(
            "--kill-at-promote without --hydrate: no promotion is begun without it, so the \
             kill point would never be reached"
                .into(),
        ));
    }
    Ok(Some(point))
}

/// `--kill-at-freeze mark` (M4.2): the only point it takes.
fn kill_at_freeze(given: &Given) -> Result<bool, UsageError> {
    match given.get("--kill-at-freeze") {
        None => Ok(false),
        Some("mark") => Ok(true),
        Some(_) => Err(UsageError::Value(
            "--kill-at-freeze".into(),
            "expected mark",
        )),
    }
}

/// `--plant`: `hold-error`, `no-fallback`, `no-evict`, `no-wake`,
/// `no-start-check` or `punch-first`, hydration's, discard
/// tracking's, or `no-import-check`.
fn plant(text: &str) -> Result<Plant, UsageError> {
    match text {
        "hold-error" => Ok(Plant::HoldError),
        "no-fallback" => Ok(Plant::NoFallback),
        "no-evict" => Ok(Plant::NoEvict),
        "no-wake" => Ok(Plant::NoWake),
        "no-start-check" => Ok(Plant::NoStartCheck),
        "punch-first" => Ok(Plant::PunchFirst),
        "promote-map-first" => Ok(Plant::PromoteMapFirst),
        "hydrate-evicts" => Ok(Plant::HydrateEvicts),
        "hydrate-overwrites" => Ok(Plant::HydrateOverwrites),
        "discard-keeps-on-write" => Ok(Plant::DiscardKeepsOnWrite),
        "give-no-mask" => Ok(Plant::GiveNoMask),
        "d-not-cleared-at-let-go" => Ok(Plant::DNotClearedAtLetGo),
        "d-by-c-summary" => Ok(Plant::DByCSummary),
        "rewind-keeps-d" => Ok(Plant::RewindKeepsD),
        "rewind-not-whole" => Ok(Plant::RewindNotWhole),
        "no-rewind-start-check" => Ok(Plant::NoRewindStartCheck),
        "no-import-check" => Ok(Plant::NoImportCheck),
        _ => Err(UsageError::Value(
            "--plant".into(),
            "expected hold-error, no-fallback, no-evict, no-wake, no-start-check, punch-first, \
             promote-map-first, hydrate-evicts, hydrate-overwrites, discard-keeps-on-write, \
             give-no-mask, d-not-cleared-at-let-go, d-by-c-summary, rewind-keeps-d, \
             rewind-not-whole, no-rewind-start-check, no-import-check, or with --sweep a sweep's: \
             sweep-parent-not-rooted, sweep-pins-not-rooted, sweep-reader-not-rooted, \
             sweep-reader-never-expires, sweep-bottom-up, sweep-lost-ignored, \
             sweep-unsure-ignored, sweep-basepin-not-rooted, sweep-known-not-rooted, \
             sweep-ready-not-rooted or sweep-per-round",
        )),
    }
}

/// Each `--plant`, in the order given: each name once (the parse refuses
/// a name given twice), none of [`REFUSED_PLANTS`]'s pairs, in either
/// order, and one of hydration's ([`Plant::hydration`]) only with
/// `--hydrate`.
fn plants(given: &Given) -> Result<Vec<Plant>, UsageError> {
    let plants = given
        .all("--plant")
        .filter(|name| SweepPlant::named(name).is_none())
        .map(plant)
        .collect::<Result<Vec<_>, _>>()?;
    let hydrate = given.get("--hydrate").is_some();
    if let Some(one) = plants.iter().find(|plant| plant.hydration() && !hydrate) {
        return Err(UsageError::Refused(format!(
            "--plant {} without --hydrate: it breaks a rule of hydration, which only \
             --hydrate begins, so it would change nothing",
            one.name()
        )));
    }
    for (one, other, why) in REFUSED_PLANTS {
        if plants.contains(&one) && plants.contains(&other) {
            return Err(UsageError::Refused(format!(
                "--plant {} with --plant {}: refused together: {why}",
                one.name(),
                other.name()
            )));
        }
    }
    Ok(plants)
}

/// Each `--plant sweep-NAME`, each once (the parse refuses a name given
/// twice); refused without `--sweep` (`on`), with which alone a sweep
/// runs, naming the first given.
fn sweep_plants(given: &Given, on: bool) -> Result<SweepPlants, UsageError> {
    let mut plants = given.all("--plant").filter_map(SweepPlant::named);
    let first = plants.next();
    if let Some(one) = first.filter(|_| !on) {
        return Err(UsageError::Refused(format!(
            "--plant {} without --sweep: it breaks a rule of the sweep, which only --sweep \
             turns on, so it would change nothing",
            one.name()
        )));
    }
    Ok(first
        .into_iter()
        .chain(plants)
        .fold(SweepPlants::default(), SweepPlants::with))
}

/// `--hydrate[=MIB]`: bare, [`DEFAULT_HYDRATE_MIB`]; with a value, a
/// whole number of MiB a second, [`MIN_HYDRATE_MIB`] to
/// [`MAX_HYDRATE_MIB`]. In bytes a second; `None` not given.
fn hydrate_of(given: &Given) -> Result<Option<u64>, UsageError> {
    let Some(text) = given.get("--hydrate") else {
        return Ok(None);
    };
    if text.is_empty() {
        return Ok(Some(DEFAULT_HYDRATE_MIB << 20));
    }
    let mib = number("--hydrate", text)?;
    if !(MIN_HYDRATE_MIB..=MAX_HYDRATE_MIB).contains(&mib) {
        return Err(UsageError::Value(
            "--hydrate".into(),
            "MiB a second, 1 to 4096",
        ));
    }
    Ok(Some(mib << 20))
}

/// `--endpoint --bucket --volume`: all three or none.
fn remote(given: &Given) -> Result<Option<Remote>, UsageError> {
    match (
        given.get("--endpoint"),
        given.get("--bucket"),
        given.get("--volume"),
    ) {
        (None, None, None) => Ok(None),
        (Some(endpoint), Some(bucket), Some(name)) => Remote::new(endpoint, bucket, name)
            .map(Some)
            .map_err(|e| UsageError::Refused(e.to_string())),
        _ => Err(UsageError::Refused(
            "--endpoint, --bucket and --volume: all three or none".into(),
        )),
    }
}

/// Whether `holder` can name the lease's holder: 1 to [`MAX_HOLDER`]
/// bytes with no space or control character. Also the rule for the
/// default holder (the host's name and the machine's id) when
/// `--holder` is not given.
pub fn check_holder(holder: &str) -> Result<(), String> {
    if holder.is_empty()
        || holder.len() > MAX_HOLDER
        || holder.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(format!(
            "the holder {holder:?}: 1 to {MAX_HOLDER} bytes with no space or control character"
        ));
    }
    Ok(())
}

fn run_dir(given: &Given) -> PathBuf {
    given
        .get("--run-dir")
        .map_or_else(|| PathBuf::from(DEFAULT_RUN_DIR), PathBuf::from)
}

/// `--name`: a snapshot's name, 1 to 128 of `[A-Za-z0-9._-]`.
fn snapshot_name(given: &Given) -> Result<String, UsageError> {
    let name = given.get("--name").ok_or(UsageError::Missing("--name"))?;
    if !skyzfs_upload::publish::valid_name(name) {
        return Err(UsageError::Value(
            "--name".into(),
            "not 1 to 128 of A-Z, a-z, 0-9, '.', '-' and '_'",
        ));
    }
    Ok(name.to_string())
}

fn volume(given: &Given) -> Result<Volume, UsageError> {
    Ok(Volume {
        dir: given.path("--dir")?,
        run_dir: run_dir(given),
    })
}

/// `key add|remove|change|restore-header` and its options (M4.5f step
/// f6): a passphrase source always (`restore-header`'s the recovery key
/// file of `--from` where none is given).
fn key_command(mut args: impl Iterator<Item = String>, hooks: bool) -> Result<Command, UsageError> {
    const WHICH: &str = "add, remove, change or restore-header";
    let which = args.next().ok_or(UsageError::Missing(
        "key add, remove, change or restore-header",
    ))?;
    let known = match which.as_str() {
        "add" => KEY_ADD,
        "remove" => KEY_REMOVE,
        "change" => KEY_CHANGE,
        "restore-header" => KEY_RESTORE,
        _ => return Err(UsageError::Value(format!("key {which}"), WHICH)),
    };
    let given = Given::collect(known, args, hooks)?;
    let dir = given.path("--dir")?;
    let no_source = || {
        UsageError::Refused(format!(
            "key {which} unlocks the volume in its own process: give its passphrase \
             (--passphrase-file, --passphrase-env, --passphrase-stdin or --recovery-key-file)"
        ))
    };
    let new_passphrase = |name: &'static str| -> Result<PathBuf, UsageError> {
        let path = given.path(name)?;
        if path.as_os_str().is_empty() {
            return Err(UsageError::Value(name.into(), "a path"));
        }
        Ok(path)
    };
    let (key, action) = match which.as_str() {
        "add" => {
            let new = match (
                given.get("--new-passphrase-file"),
                given.get("--new-recovery-key-file"),
            ) {
                (Some(_), None) => NewSlot::Passphrase(new_passphrase("--new-passphrase-file")?),
                (None, Some(_)) => NewSlot::RecoveryKey(new_passphrase("--new-recovery-key-file")?),
                (Some(_), Some(_)) => {
                    return Err(UsageError::Refused(
                        "--new-passphrase-file and --new-recovery-key-file: key add adds one \
                         slot, give one"
                            .into(),
                    ))
                }
                (None, None) => {
                    return Err(UsageError::Missing(
                        "--new-passphrase-file or --new-recovery-key-file",
                    ))
                }
            };
            (key_options(&given)?, KeyAction::Add(new))
        }
        "remove" => {
            let position = given
                .number("--position")?
                .ok_or(UsageError::Missing("--position"))?;
            let position = u8::try_from(position)
                .ok()
                .and_then(skyzfs_crypt::SlotPosition::new)
                .ok_or(UsageError::Value("--position".into(), "0 to 7"))?;
            (
                key_options(&given)?,
                KeyAction::Remove {
                    position,
                    yes: given.flag("--yes"),
                },
            )
        }
        "change" => (
            key_options(&given)?,
            KeyAction::Change {
                passphrase: new_passphrase("--new-passphrase-file")?,
            },
        ),
        _ => {
            let from = given.path("--from")?;
            let generation = given.number("--generation")?;
            if generation == Some(0) {
                return Err(UsageError::Value(
                    "--generation".into(),
                    "a generation, from 1 (node A's status key sb_generation)",
                ));
            }
            let key = key_options_or(&given, Some(skyzfs_keys::Source::Recovery(from.clone())))?;
            (
                key,
                KeyAction::RestoreHeader {
                    from,
                    generation,
                    yes: given.flag("--yes"),
                },
            )
        }
    };
    if key.source.is_none() {
        return Err(no_source());
    }
    Ok(Command::Key(Box::new(KeyCommand { dir, key, action })))
}

fn parse_with(args: impl IntoIterator<Item = String>, hooks: bool) -> Result<Command, UsageError> {
    let mut args = args.into_iter();
    let command = args.next().ok_or(UsageError::Command)?;
    match command.as_str() {
        "help" | "--help" | "-h" => match args.next() {
            None => Ok(Command::Help),
            Some(more) => Err(UsageError::Unknown(more)),
        },
        "create" => {
            let given = Given::collect(CREATE, args, hooks)?;
            let dir = given.path("--dir")?;
            let size = given
                .number("--size")?
                .ok_or(UsageError::Missing("--size"))?;
            if size == 0 || size % MIB != 0 {
                return Err(UsageError::Value(
                    "--size".into(),
                    "not a multiple of 1 MiB above zero",
                ));
            }
            let remote = remote(&given)?;
            let cache_of_head = given.flag("--cache-of-head");
            if cache_of_head && remote.is_none() {
                return Err(UsageError::Refused(
                    "--cache-of-head takes its base from object storage: it needs --endpoint, \
                     --bucket and --volume"
                        .into(),
                ));
            }
            if cache_of_head && (given.flag("--zero-fill") || given.get("--base-pattern").is_some())
            {
                return Err(UsageError::Refused(
                    "--cache-of-head makes a cache volume, whose blocks are its base's: it takes \
                     neither --zero-fill nor --base-pattern"
                        .into(),
                ));
            }
            let bound = given.number("--bound")?;
            if bound.is_some() && !cache_of_head {
                return Err(UsageError::Refused(
                    "--bound is the bound of a cache volume: create takes it with \
                     --cache-of-head only"
                        .into(),
                ));
            }
            let key = create_key(&given, remote.is_some(), cache_of_head)?;
            Ok(Command::Create(Create {
                dir,
                size,
                run_dir: run_dir(&given),
                base_pattern: given.number("--base-pattern")?,
                zero_fill: given.flag("--zero-fill"),
                remote,
                cache_of_head,
                bound,
                dirty_data_max: crate::bound::DIRTY_DATA_MAX.into(),
                key: Box::new(key),
            }))
        }
        "clone" => {
            let given = Given::collect(CLONE, args, hooks)?;
            let dir = given.path("--dir")?;
            // All three are needed: a clone has a place, or it is nothing.
            for name in ["--endpoint", "--bucket", "--volume"] {
                given.get(name).ok_or(UsageError::Missing(name))?;
            }
            let remote = remote(&given)?.ok_or(UsageError::Missing("--endpoint"))?;
            let from = given.get("--from").ok_or(UsageError::Missing("--from"))?;
            crate::remote::check_name(from).map_err(|_| {
                UsageError::Value(
                    "--from".into(),
                    "not 1 to 63 of A-Z, a-z, 0-9, '.', '-' and '_', beginning with a letter \
                     or a digit",
                )
            })?;
            let snapshot = given
                .get("--snapshot")
                .ok_or(UsageError::Missing("--snapshot"))?;
            if !skyzfs_upload::publish::valid_name(snapshot) {
                return Err(UsageError::Value(
                    "--snapshot".into(),
                    "not 1 to 128 of A-Z, a-z, 0-9, '.', '-' and '_'",
                ));
            }
            let manifest_out = given.get("--manifest-out").map(PathBuf::from);
            let kill_at = given
                .get("--kill-at")
                .map(|step| {
                    crate::clone::Step::named(step).ok_or(UsageError::Value(
                        "--kill-at".into(),
                        "not pin, superblock, clone-base, commit, head, manifest, volume \
                         or record",
                    ))
                })
                .transpose()?;
            // The manifest is written only to `--manifest-out`, so without
            // it the step `manifest` is never reached, and the clone would
            // run to its end as if it had been killed there and taken
            // again (S7 of #210's review).
            if kill_at == Some(crate::clone::Step::Manifest) && manifest_out.is_none() {
                return Err(UsageError::Value(
                    "--kill-at".into(),
                    "manifest without --manifest-out, which no clone reaches",
                ));
            }
            Ok(Command::Clone(Cloning {
                dir,
                run_dir: run_dir(&given),
                remote,
                source: crate::clone::Source {
                    name: from.to_owned(),
                    id: crate::remote::volume_id(from),
                    snapshot: snapshot.to_owned(),
                    without_manifest: given.flag("--without-manifest"),
                    bound: None,
                },
                manifest_out,
                kill_at,
                bound: given.number("--bound")?,
                dirty_data_max: crate::bound::DIRTY_DATA_MAX.into(),
                key: key_options(&given)?,
            }))
        }
        "delete" => {
            let given = Given::collect(DELETE, args, hooks)?;
            // The only kind of delete in this version: it is named, so
            // that a later kind is not taken for it.
            if !given.flag("--clone") {
                return Err(UsageError::Missing("--clone"));
            }
            for name in ["--endpoint", "--bucket", "--volume"] {
                given.get(name).ok_or(UsageError::Missing(name))?;
            }
            let remote = remote(&given)?.ok_or(UsageError::Missing("--endpoint"))?;
            let from = given.get("--from").ok_or(UsageError::Missing("--from"))?;
            crate::remote::check_name(from).map_err(|_| {
                UsageError::Value(
                    "--from".into(),
                    "not 1 to 63 of A-Z, a-z, 0-9, '.', '-' and '_', beginning with a letter \
                     or a digit",
                )
            })?;
            let kill_at = given
                .get("--kill-at")
                .map(|step| {
                    crate::clone::delete::DeleteStep::named(step).ok_or(UsageError::Value(
                        "--kill-at".into(),
                        "not lease, head, superblock, clone-base or pins",
                    ))
                })
                .transpose()?;
            Ok(Command::Delete(Deleting {
                remote,
                source: from.to_owned(),
                dir: given.get("--dir").map(PathBuf::from),
                kill_at,
                key: key_options(&given)?,
            }))
        }
        "serve" => {
            let given = Given::collect(SERVE, args, hooks)?;
            let Volume { dir, run_dir } = volume(&given)?;
            let small = |name: &'static str, default: u16, most: u16| {
                let Some(n) = given.number(name)? else {
                    return Ok(default);
                };
                u16::try_from(n)
                    .ok()
                    .filter(|n| (1..=most).contains(n))
                    .ok_or(UsageError::Value(name.into(), "out of range"))
            };
            let threads = small("--io-threads", DEFAULT_IO_THREADS, MAX_IO_THREADS)?;
            let in_place_io = IoMode::with_threads(usize::from(threads))
                .ok_or(UsageError::Value("--io-threads".into(), "out of range"))?;
            let hold_cuts = given.flag("--hold-cuts");
            let intent_region_mib = given.number("--intent-region-mib")?;
            if let Some(mib) = intent_region_mib {
                let name = || "--intent-region-mib".to_owned();
                if !hold_cuts {
                    return Err(UsageError::Value(name(), "only with --hold-cuts"));
                }
                if !mib.is_power_of_two()
                    || !(MIN_INTENT_REGION_MIB..=MAX_INTENT_REGION_MIB).contains(&mib)
                {
                    return Err(UsageError::Value(name(), "out of range"));
                }
            }
            // The header sync is on unless turned off, and turning it off
            // is taken only with `--hold-cuts`, as `--intent-region-mib`
            // is. A volume that uploads holds its cuts without
            // `--hold-cuts`; it is turned off there only with
            // `--hold-cuts` given as well (the conservative reading of
            // "it still needs --hold-cuts").
            let no_header_sync = given.flag("--no-intent-header-sync");
            if no_header_sync && !hold_cuts {
                return Err(UsageError::Value(
                    "--no-intent-header-sync".into(),
                    "only with --hold-cuts",
                ));
            }
            let intent_header_sync = !no_header_sync;
            let holder = given.get("--holder").map(str::to_owned);
            if let Some(holder) = &holder {
                check_holder(holder).map_err(UsageError::Refused)?;
            }
            let lease_ttl_s = given.number("--lease-ttl-s")?;
            let ttls = crate::upload::MIN_LEASE_TTL_S..=crate::upload::MAX_LEASE_TTL_S;
            if lease_ttl_s.is_some_and(|s| !ttls.contains(&s)) {
                return Err(UsageError::Value("--lease-ttl-s".into(), "out of range"));
            }
            let read_ahead_kib = given.number("--read-ahead-kib")?;
            if read_ahead_kib.is_some_and(|kib| {
                !(MIN_READ_AHEAD_KIB..=MAX_READ_AHEAD_KIB).contains(&kib) || kib % 4 != 0
            }) {
                return Err(UsageError::Value("--read-ahead-kib".into(), "out of range"));
            }
            let read_ahead_cap_mib = given.number("--read-ahead-cap-mib")?;
            if read_ahead_cap_mib.is_some_and(|mib| {
                !(MIN_READ_AHEAD_CAP_MIB..=MAX_READ_AHEAD_CAP_MIB).contains(&mib)
            }) {
                return Err(UsageError::Value(
                    "--read-ahead-cap-mib".into(),
                    "out of range",
                ));
            }
            let stop_limit_s = given.number("--stop-limit-s")?;
            if stop_limit_s.is_some_and(|s| !(MIN_STOP_LIMIT_S..=MAX_STOP_LIMIT_S).contains(&s)) {
                return Err(UsageError::Value("--stop-limit-s".into(), "out of range"));
            }
            let hydrate = hydrate_of(&given)?;
            let sweep = sweep_of(&given)?;
            // One endpoint at most; an address that is not a loopback
            // IP literal is a usage error.
            let metrics = skyzfs_control::metrics::at(
                given.get("--metrics-listen"),
                given
                    .get("--metrics-socket")
                    .map(|path| (!path.is_empty()).then_some(path)),
            )
            .map_err(UsageError::Refused)?;
            Ok(Command::Serve(Serve {
                dir,
                run_dir,
                acknowledge_failure: given.flag("--acknowledge-failure"),
                async_delete_asserted: given.flag(ASYNC_DELETE_OPTION),
                queues: small("--queues", 1, MAX_QUEUES)?,
                depth: given
                    .get("--depth")
                    .map(|_| small("--depth", DEFAULT_DEPTH, MAX_DEPTH))
                    .transpose()?,
                in_place_io,
                hold_cuts,
                intent_region_mib,
                intent_header_sync,
                holder,
                lease_ttl_s,
                serve_without_upload: given.flag("--serve-without-upload"),
                read_ahead_kib,
                read_ahead_cap_mib,
                stop_limit_s,
                sweep,
                hydrate,
                metrics,
                allow_unlocked_memory: given.flag("--unsafe-allow-unlocked-memory"),
                allow_any_filesystem: given.flag("--unsafe-allow-any-filesystem"),
                key: Box::new(key_options(&given)?),
                hooks: Hooks {
                    fail_log_after: given.number("--fail-log-after")?,
                    hold: given.get("--hold-one-request").map(hold).transpose()?,
                    boot_id_file: given.get("--boot-id-file").map(PathBuf::from),
                    commit_delay_ms: given.number("--commit-delay-ms")?,
                    request_log: given.get("--request-log").map(PathBuf::from),
                    request_log_whole: request_log_content(&given)?,
                    refuse: given.get("--refuse-one-commit").map(refuse).transpose()?,
                    refuse_fetch: given
                        .get("--refuse-one-fetch")
                        .map(refuse_fetch)
                        .transpose()?,
                    kill_at: given.get("--kill-at-upload").map(kill_at).transpose()?,
                    hold_in_store: given
                        .get("--hold-read-in-store")
                        .map(hold_in_store)
                        .transpose()?,
                    kill_at_evict: given
                        .get("--kill-at-evict")
                        .map(kill_at_evict)
                        .transpose()?,
                    plants: plants(&given)?,
                    kill_at_promote: kill_at_promote(&given)?,
                    kill_at_freeze: kill_at_freeze(&given)?,
                    sweep_plants: sweep_plants(&given, sweep.on)?,
                    kill_at_sweep: match given.get("--kill-at-sweep") {
                        Some(_) if !sweep.on => {
                            return Err(UsageError::Value(
                                "--kill-at-sweep".into(),
                                "only with --sweep",
                            ))
                        }
                        Some(text) => Some(kill_at_sweep(text)?),
                        None => None,
                    },
                    pause_after_unlock: given.get("--pause-after-unlock").map(PathBuf::from),
                },
            }))
        }
        "detach" => {
            let given = Given::collect(DETACH, args, hooks)?;
            Ok(Command::Detach(Detach {
                volume: volume(&given)?,
                async_delete_asserted: given.flag(ASYNC_DELETE_OPTION),
            }))
        }
        "rebase" => {
            let given = Given::collect(REBASE, args, hooks)?;
            use skyzfs_local::inplace::rebase::{keep::Plant as KeepPlant, Mode, Point};
            // The kind is named, exactly one: neither is taken for the
            // other.
            let mode = match (given.flag("--discard-local"), given.flag("--keep-local")) {
                (true, false) => Mode::Discard,
                (false, true) => Mode::Keep,
                (true, true) => {
                    return Err(UsageError::Refused(
                        "--discard-local and --keep-local: one or the other, not both".into(),
                    ))
                }
                (false, false) => {
                    return Err(UsageError::Missing("--discard-local or --keep-local"))
                }
            };
            let abort = given.flag("--abort");
            if abort && mode != Mode::Keep {
                return Err(UsageError::Value(
                    "--abort".into(),
                    "only with --keep-local: a discard has no abort",
                ));
            }
            let stated = match given.get("--pool-exported") {
                // An abort writes no record: it is not asked.
                None if abort => Stated::Operator,
                None => return Err(UsageError::Missing("--pool-exported")),
                Some("") => Stated::Operator,
                Some("agent") => Stated::Agent,
                Some(_) => {
                    return Err(UsageError::Value(
                        "--pool-exported".into(),
                        "bare, or =agent",
                    ))
                }
            };
            let onto = given
                .get("--onto")
                .map(|head| {
                    crate::control::unhex::<32>(head).ok_or(UsageError::Value(
                        "--onto".into(),
                        "not 64 hexadecimal digits",
                    ))
                })
                .transpose()?;
            let yes = given.flag("--yes");
            if abort {
                if !yes {
                    return Err(UsageError::Value(
                        "--abort".into(),
                        "needs --yes: it rolls back the keep begun",
                    ));
                }
                if onto.is_some() {
                    return Err(UsageError::Value(
                        "--onto".into(),
                        "not with --abort: the keep begun is rolled back, onto nothing",
                    ));
                }
            } else if yes && onto.is_none() {
                return Err(UsageError::Value(
                    "--yes".into(),
                    "needs --onto HEAD, the head the dry run printed",
                ));
            }
            let kill_at = given
                .get("--kill-at-rebase")
                .map(|name| {
                    let point = Point::named(name).ok_or(UsageError::Value(
                        "--kill-at-rebase".into(),
                        "not record, begun, token, slots, map, punch, removed, fetch:N, firm, \
                         batch:N, copies, rebased or abort",
                    ))?;
                    if point.occurs_in(mode, abort) {
                        Ok(point)
                    } else {
                        Err(UsageError::Refused(format!(
                            "--kill-at-rebase {name}: {} never reaches it, so it would never \
                             be reached",
                            match (mode, abort) {
                                (_, true) => "an abort (abort, removed)",
                                (Mode::Discard, false) => {
                                    "a discard (record, begun, token, slots, map, punch, \
                                     removed)"
                                }
                                (Mode::Keep, false) => {
                                    "a keep (record, begun, fetch:N, firm, batch:N, copies, \
                                     token, rebased, removed)"
                                }
                            }
                        )))
                    }
                })
                .transpose()?;
            let plants = given
                .all("--plant")
                .map(|name| {
                    KeepPlant::named(name).ok_or(UsageError::Value(
                        "--plant".into(),
                        "expected keep-base-early, keep-evict-early, keep-copies-first, \
                         keep-no-slot-check or keep-no-refusal",
                    ))
                })
                .collect::<Result<Vec<_>, _>>()?;
            if !plants.is_empty() && (mode != Mode::Keep || abort) {
                return Err(UsageError::Refused(
                    "--plant: only for a keep (--keep-local without --abort): it would change \
                     nothing"
                        .into(),
                ));
            }
            Ok(Command::Rebase(Rebasing {
                volume: volume(&given)?,
                mode,
                stated,
                onto,
                yes,
                abort,
                kill_at,
                plants,
                key: key_options(&given)?,
            }))
        }
        "demote" => {
            let given = Given::collect(DEMOTE, args, hooks)?;
            let kill_at = given
                .get("--kill-at-demote")
                .map(|step| {
                    skyzfs_local::inplace::demote::Step::named(step).ok_or(UsageError::Value(
                        "--kill-at-demote".into(),
                        "not token, map, synced, new, rename or sync",
                    ))
                })
                .transpose()?;
            let plants = given
                .all("--plant")
                .map(|name| {
                    skyzfs_local::inplace::demote::Plant::named(name).ok_or(UsageError::Value(
                        "--plant".into(),
                        "expected demote-switch-first, demote-block-absent, \
                         demote-named-taken or demote-unnamed",
                    ))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let dry_run = given.flag("--dry-run");
            if dry_run && kill_at.is_some() {
                return Err(UsageError::Value(
                    "--dry-run".into(),
                    "runs no step, so there is none to kill at (--kill-at-demote)",
                ));
            }
            Ok(Command::Demote(Demoting {
                volume: volume(&given)?,
                bound: given.number("--bound")?,
                dirty_data_max: PathBuf::from(crate::bound::DIRTY_DATA_MAX),
                kill_at,
                plants,
                dry_run,
                key: key_options(&given)?,
            }))
        }
        "status" => Ok(Command::Status(volume(&Given::collect(
            VOLUME, args, hooks,
        )?)?)),
        "accept-refs" => {
            let given = Given::collect(ACCEPT_REFS, args, hooks)?;
            let key = key_options(&given)?;
            if key.source.is_none() {
                return Err(UsageError::Refused(
                    "accept-refs unlocks the volume in its own process: give its passphrase \
                     (--passphrase-file, --passphrase-env, --passphrase-stdin or \
                     --recovery-key-file)"
                        .into(),
                ));
            }
            Ok(Command::AcceptRefs(Accepting {
                volume: volume(&given)?,
                key,
                yes: given.flag("--yes"),
            }))
        }
        "key" => key_command(args, hooks),
        "cuts" => Ok(Command::Ask(Ask {
            volume: volume(&Given::collect(VOLUME, args, hooks)?)?,
            request: crate::control::Request::Cuts,
            manifest: None,
            out: None,
        })),
        "publish-progress" | "withdraw" | "look" => {
            let given = Given::collect(NAMED, args, hooks)?;
            let name = snapshot_name(&given)?;
            Ok(Command::Ask(Ask {
                volume: volume(&given)?,
                request: match command.as_str() {
                    "withdraw" => crate::control::Request::Withdraw(name),
                    "look" => crate::control::Request::Look(name),
                    _ => crate::control::Request::Progress(name),
                },
                manifest: None,
                out: None,
            }))
        }
        "retire" => {
            let given = Given::collect(RETIRE, args, hooks)?;
            let commit = given
                .get("--commit")
                .ok_or(UsageError::Missing("--commit"))?;
            let commit = crate::control::unhex::<32>(commit).ok_or(UsageError::Value(
                "--commit".into(),
                "not 64 hexadecimal digits",
            ))?;
            Ok(Command::Ask(Ask {
                volume: volume(&given)?,
                request: crate::control::Request::Retire(crate::control::Retire {
                    name: snapshot_name(&given)?,
                    commit,
                }),
                manifest: None,
                out: None,
            }))
        }
        "sweep" => {
            let given = Given::collect(SWEEP, args, hooks)?;
            Ok(Command::Ask(Ask {
                volume: volume(&given)?,
                request: crate::control::Request::Sweep(given.flag("--force")),
                manifest: None,
                out: None,
            }))
        }
        "volume" => Ok(Command::Ask(Ask {
            volume: volume(&Given::collect(VOLUME, args, hooks)?)?,
            request: crate::control::Request::Volume,
            manifest: None,
            out: None,
        })),
        "read" => {
            let given = Given::collect(READ, args, hooks)?;
            let offset = given
                .number("--offset")?
                .ok_or(UsageError::Missing("--offset"))?;
            let length = given
                .number("--length")?
                .ok_or(UsageError::Missing("--length"))?;
            let out = given.get("--out").ok_or(UsageError::Missing("--out"))?;
            let range = usize::try_from(length)
                .ok()
                .and_then(|length| crate::control::ReadRange::new(offset, length).ok())
                .ok_or(UsageError::Value(
                    "--offset and --length".into(),
                    "not multiples of 4096, or a length not 4096 to 1048576",
                ))?;
            Ok(Command::Ask(Ask {
                volume: volume(&given)?,
                request: crate::control::Request::Read(range),
                manifest: None,
                out: Some(PathBuf::from(out)),
            }))
        }
        "publish" => {
            let given = Given::collect(PUBLISH, args, hooks)?;
            let id = |name: &'static str| {
                let text = given.get(name).ok_or(UsageError::Missing(name))?;
                crate::control::unhex::<16>(text)
                    .ok_or(UsageError::Value(name.into(), "not 32 hexadecimal digits"))
            };
            let number = |name: &'static str| given.number(name)?.ok_or(UsageError::Missing(name));
            let expiry = given.number("--expiry-s")?;
            let most = skyzfs_upload::publish::EXPIRY_MAX.as_secs();
            if expiry.is_some_and(|s| !(1..=most).contains(&s)) {
                return Err(UsageError::Value("--expiry-s".into(), "out of range"));
            }
            Ok(Command::Ask(Ask {
                volume: volume(&given)?,
                request: crate::control::Request::Publish(crate::control::Publish {
                    name: snapshot_name(&given)?,
                    attachment: id("--attachment")?,
                    state: id("--state")?,
                    after: number("--after")?,
                    group: number("--group")?,
                    manifest: 0,
                    expiry: expiry.map(Duration::from_secs),
                }),
                manifest: given.get("--manifest").map(PathBuf::from),
                out: None,
            }))
        }
        _ => Err(UsageError::Command),
    }
}

#[cfg(test)]
mod tests;
