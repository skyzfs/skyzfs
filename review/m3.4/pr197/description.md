## Work package

Two pieces of M3's test support (design §9 M3, §5.1), agreed with the lead as one pull request:

- **N1**: MinIO at a distance. M3's restore and cache courses need object storage with a delay. The benchmark's `origin_delay_ms` is dm-delay on a model's origin image and does not slow the daemon's object reads.
- **The held-request course**: what a pool does when one request on its device is held for ten minutes or more. Under M3's `cache` policy, a read that misses the local store waits for object storage. The question is whether anything below or around the daemon (ublk, ZFS's deadman, the application) gives up on such a request. The answer decides whether the daemon needs more than waiting (M3.1b).

Commits: `9666ce1..b47095b`, two commits: N1, then the held-request course.

## What was done

**N1** (`tests/bench/minio.sh`, `tests/bench/store_delay_check.py`, `.github/workflows/skyzfs-store-delay.yml`)
- `minio.sh delay MS` puts netem on MinIO's own interface, inside the container's network namespace (`nsenter -n` into its process). Everything MinIO answers waits MS: new connections and kept ones, GETs and PUTs. Nothing else on the runner waits, neither postgres, nor the daemon's device, nor a server on the host. `delay 0` takes it off, and both directions check `tc qdisc show` afterwards. A kernel with no netem is exit 64.
- **Why netem and not a proxy.** Nothing sits in the data path, so the daemon's S3 client and MinIO are unchanged, and nothing new parses HTTP. A store at a distance delays every answer, PUTs and connection set-up included, and netem does the same. What it does not do: jitter (the delay is fixed), and a per-request delay independent of TCP. A fresh connection through docker's port proxy pays the delay on the proxy's own connect as well.
- `minio.sh probe BUCKET N` times N GETs of each of four kinds:
  - 4 KiB on new connections;
  - 4 KiB on one kept connection;
  - 4 MiB;
  - 4 KiB from a server on the host, not through MinIO.
- `store_delay_check.py` judges three phases: no delay, MS, and none again.
  - Pins: every GET of MinIO waited at least MS (`pin_every_get_waits`); the host's server did not (`pin_host_not_delayed`); the delay came off (`pin_removed`).
  - Control: the same rule fails on MinIO with no delay (`ctl_no_delay`, CAUGHT).
  - Premises, each the rig's own error when it does not hold (exit 2): every transfer answered 200 in full; N of each kind; the kept connection was kept; the store with no delay is under MS/2 at the median.
- The workflow runs on a pull request touching these files (26.04 and 26.04-arm) and by dispatch (`images`, `delay_ms`, `gets`).

**The held-request course** (`tests/obs/held-pool-obs.sh`, `.github/workflows/skyzfs-held-pool.yml`, dispatch only)
- The pool is on a volume served by `skyzfsd` built with its test hooks, with a local log device (a loop device), `failmode=wait`, and a writer in its own dataset (1 MiB files, each fsynced).
- `read`: a 16 MiB file is synced and the pool exported. zdb finds the file's first L0 block. The volume is served again with `--hold-one-request 660:read:<that byte>`, the pool imported (a cold cache) and the file read through the dataset.
- `write`: the same, with the write of the label-0 uberblock slot of the group 12 after the export held. That group's sync waits for it, which is where `zfs_deadman_synctime_ms` (600 s) applies. Holding a flush instead would fire inside the import. Under `cache` only misses, and a full store, wait for object storage.
- Recorded, one line each in the summary:
  - the parameters in force: `zfs_deadman_*`, `zfs_txg_timeout`, `zfs_dirty_data_max`, the device's `io_timeout`, the hung-task timeout;
  - when the daemon's status shows the request held and released;
  - the application's exit, time and data;
  - the writer's count, failures and longest wait;
  - the pool's state before and after, with a timeline every 15 s (state, held, event count, group, writes);
  - `zpool events -v` (cut at 20000 lines and 60 s) with its classes counted;
  - a scrub after;
  - the course's kernel log: I/O errors, timeouts, aborts, blocked tasks, ublk lines, deadman/zio lines.
- It judges nothing and is green unless it could not set up, like `skyzfs-failed-volume.yml`.
- It lives in `tests/obs` and not `tests/kernel`, so a change to it does not start the kernel rigs, none of which runs it. It sources `tests/kernel/klog.sh` and `tests/lib`.

## How it was verified

- `python3 -I tests/bench/test_store_delay_check.py` gives 10 tests OK. Two planted faults each fail a test: the rule's bound lowered by 1 ms, and the host's bound raised to 2×MS.
- `shellcheck -x` is clean on both new scripts. The zdb (`-ddddd`, `-u`) and `zpool events -v` parsing was run on sample outputs.
- On runners at b47095b, the store delay job at 10 ms with 20 GETs of each kind: pull request [https://github.com/skyzfs/skyzfs/actions/runs/46980263965](https://github.com/skyzfs/skyzfs/actions/runs/46980263965) (26.04 and 26.04-arm) and push [https://github.com/skyzfs/skyzfs/actions/runs/46980223218](https://github.com/skyzfs/skyzfs/actions/runs/46980223218) (26.04). That is three jobs on three machines, each a single run, and every one exit 0: every premise holds, the three pins pass and `ctl_no_delay` is CAUGHT. Kernel 7.0.0-1020-azure on all three.

  Medians of 20 waits, ms (from the request about to go to the first byte):

  | job | phase | MinIO, new connection | MinIO, kept connection | MinIO, 4 MiB | host server | 4 MiB, MiB/s |
  |---|---|---|---|---|---|---|
  | 26.04 (PR) | no delay | 0.48 | 0.42 | 0.70 | 0.30 | 1797 |
  | 26.04 (PR) | 10 ms | 20.45 | 10.46 | 20.77 | 0.21 | 39.5 |
  | 26.04 (PR) | removed | 0.42 | 0.36 | 0.69 | 0.23 | 1797 |
  | 26.04-arm (PR) | no delay | 0.84 | 0.59 | 1.26 | 0.57 | 1041 |
  | 26.04-arm (PR) | 10 ms | 20.72 | 10.78 | 21.05 | 0.54 | 39.4 |
  | 26.04-arm (PR) | removed | 0.82 | 0.59 | 1.22 | 0.55 | 1050 |
  | 26.04 (push) | no delay | 0.60 | 0.47 | 0.86 | 0.28 | 1397 |
  | 26.04 (push) | 10 ms | 20.45 | 10.57 | 20.83 | 0.27 | 39.4 |
  | 26.04 (push) | removed | 0.62 | 0.48 | 0.89 | 0.27 | 1363 |

  - The least of 60 MinIO GETs under the delay waited 10.42, 10.70 and 10.50 ms; the most for the host's server was 0.37, 0.67 and 0.44 ms.
  - **A GET on a new connection waits two delays, about 20.5 ms.** Docker's port proxy accepts curl at once and opens its own connection to MinIO, which pays the delay, and then the answer pays it again. On a kept connection the median is one delay. The most there, about 20.4 ms, matches the series' first GET, which opens the connection.
  - **The delay acts as a round trip, not a per-request wait.** A 4 MiB GET takes about 100 ms from request to last byte at 10 ms (39 MiB/s), against 2–3 ms without it, because TCP's slow start pays the delay more than once. A store 10 ms away does the same, so M3's restore figures will show it. A per-request delay with full bandwidth would need a proxy.
- Held-request course: the push of its workflow runs it once on Ubuntu 26.04, which registers the workflow. It is then dispatched on 24.04 and 26.04-arm. Figures follow here when the runs end.
- The bare-device counterpart: the daemon rig's check e alone, with the request held 660 s on three images and no pool ([run](https://github.com/skyzfs/skyzfs/actions/runs/46957873773), `zfs-topology` at bea3d29, one run per image). The read took 660 s at the reader and exited 0. The kernel log had no lines: no I/O error, timeout or abort, and no hung-task report with a 120 s timeout and warnings unlimited. The 5 s control was caught, and all eight of check e's pins passed on each image (24.04: kernel 7.0.0-1018-aws; 26.04 and 26.04-arm: 7.0.0-1020-azure).

## Not done, and open questions

- N1 is not yet wired into the benchmark or a rig: the daemon does not read from object storage until M3's cache work. The restore rig (N2) and the cache rig use `minio.sh delay`.
- The held-request course holds one request at a time. A real outage holds every miss; the cache rig (criterion e) is where that is tested.


---
_Generated by [Claude Code](https://claude.ai/code)_
