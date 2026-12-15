# M4.1 Metrics: plan

Plan only, for the reviewer's vet before any code (`docs/skyzfs-m4-notes.md`, "M4.1 Metrics" and "How each criterion is shown", 1). Written 2026-12-15 against `main` at cabce476. Points marked **(check at code)** are assumptions to confirm before the first commit.

## What it is for

Criterion 1 needs U, every byte the uploader PUT for a window of cuts, by kind, with the bytes of lost and abandoned attempts charged to the window. Until now U is taken from request sizes by a test-only wrapper (M4.T0). M4.1 counts the same bytes in the daemon, so the soak and many-pools rigs read a metrics endpoint and not the status file, and M4.T0's wrapper is the check on the counters.

## 1. The counters (all bytes)

Counted at the one place every object leaves the daemon: a metering wrapper around `skynbd_store::ObjectStore` (`MeteredStore<S>`, a new type in `skynbd-store`, which delegates every call). It sees each `put` and `put_if` call with its data length, **per attempt**: a PUT that is retried is counted each time it is sent. It classifies the key by the layout in `skynbd_engine::keys` and `skynbd_refs::object_store::refs_key`:

| kind | key | note |
|---|---|---|
| `segment` | `.../seg/<id>` | the data segments |
| `node` | `.../node/<hash>` | tree nodes |
| `commit` | `.../commit/<hash>` | the commit object |
| `refs` | the refs row (`put_if` of `refs_key`) | replaced at every commit |
| `other` | everything else (`sb/`, `snap/`, `obj/`, `emap/`, `base`, `index/`) | so the kinds sum to the total |

The uploader marks a **cut ledger** around each cut: the bytes PUT by kind since the cut began. At the cut's end the ledger is charged to exactly one of three outcomes, so every PUT byte lands in one bucket:

- **committed**: the cut's commit landed (the swap won);
- **lost**: the attempt did not end in a commit: the cut died before its commit (`upload_cuts_lost`), a PUT failed and the cut was given up, or a PUT was sent again (the resent attempt's earlier copy is lost bytes);
- **abandoned**: the cut was abandoned by the driver after PUTs had begun (mismatch, the copies' bound, a read or sync that failed).

Also `abandoned_held_bytes`: the bytes of the abandoned cuts' content that were never sent (what the cut held), so a rig can tell a cut that cost nothing on the wire from one that cost its whole upload. The partition invariant, tested: `put_bytes_total = committed + lost + abandoned + in_flight`, where in flight is the open ledger.

Counters are since the daemon's start, like the status's other counters; a restart resets them and the rig takes deltas from the metrics' `skyzfs_start_id` (the start token as a number) so it never differences across a restart. They are **not persisted**.

## 2. Status 28 -> 29

Appended after version 28's last key (1816 bytes, `held_max` at 1808); nothing moves. **Version 29, `SKYZST29`, 1928 bytes**, 8 bytes each, little endian, 0 from a daemon before it and on a volume that does not upload:

| offset | key |
|---|---|
| 1816, 1824, 1832, 1840, 1848 | `put_bytes_segment`, `put_bytes_node`, `put_bytes_commit`, `put_bytes_refs`, `put_bytes_other` (all attempts) |
| 1856 | `put_bytes_committed` (the sum over committed cuts) |
| 1864 | `put_bytes_lost` |
| 1872 | `put_bytes_abandoned` |
| 1880 | `abandoned_held_bytes` |
| 1888, 1896, 1904, 1912 | `last_cut_bytes_segment`, `_node`, `_commit`, `_refs`: the last committed cut's bytes by kind (the per-cut figure the criterion's windows sum) |
| 1920 | `last_cut`: its number (0 none yet) |

Versions 24 to 28 still read (the new keys as 0), as 28 read 24 to 27; the agent's `hold.rs` reads 24 to 29; the printed status gains the keys after `held_max`; a version-29 reader of a version-28 file reads the same bytes it did. The pre-M4.1 `status/tests.rs` pattern: the layout, a round trip, each earlier version read, the magic and length refused otherwise. **(check at code)** that nothing else keys on the length 1816.

## 3. The Prometheus text endpoint

Text exposition format 0.0.4, `GET /metrics` only, read-only (any other path or method: 404 or 405). Off by default.

- **Daemon:** `skyzfsd serve --metrics-listen ADDR` (loopback only: a non-loopback address is refused, exit 2) or `--metrics-socket PATH` (Unix socket, mode 0600 in the volume's run directory by default). One listener per daemon; the volume is a label.
- **Agent:** `skyzfs-agent run --metrics-listen ADDR | --metrics-socket PATH`, the agent's own counters: the rounds run and the last round's exit, publishes under way, whether a scrub pass-through is told, the agent's last failure note **(check at code: take only what the engine already holds)**. The agent does not relay the daemon's metrics; a rig scrapes both.
- **Source:** the daemon renders from the **same snapshot struct** the status file is written from, taken from an `Arc` the queue's thread replaces at each status write, so the endpoint reads no lock the I/O path takes, runs on its own thread, and cannot show what the status does not. No new dependency: a small HTTP/1.0 responder on `std::net` / `std::os::unix::net`, bounded (one request at a time, 2 s read limit, a request over 4 KiB refused).
- **Names:** `skyzfs_<status key>` with the label `volume="<name>"`. Counters (since start, only rising) are `..._total`; gauges and states keep the key. Text keys (`upload_why`, `upload_last_error`, the reasons) are **not** exposed as values; an enumeration (`upload_state`, `upload_rule`, `upload_checked`, `cache_hold`) is exposed as its number plus `skyzfs_<key>_info{...,value="<said word>"} 1`. A table in `status.rs` says for every key: counter, gauge, enumeration or text, so a new key cannot be added without saying.
- **The new keys** are `skyzfs_put_bytes_total{kind="segment|node|commit|refs|other"}`, `skyzfs_put_bytes_outcome_total{outcome="committed|lost|abandoned"}`, `skyzfs_abandoned_held_bytes_total`, `skyzfs_last_cut_bytes{kind=...}`, `skyzfs_last_cut`.
- **Existing status keys** appear **unchanged**: same value, same unit, name mapped by the rule above, so the rigs that parse the status file and those that scrape agree key for key. A test holds every numeric key of a status the daemon wrote to its metric, one by one.

## 4. Tests first

1. The metering wrapper: each key's kind (a table over `keys.rs` and `refs_key`, including a key of no known prefix -> `other`); a failed PUT and a retried PUT each counted per attempt; reads, lists and deletes counted as nothing. Plant: classify by length; count only the first attempt.
2. The ledger and the partition: a committed cut, a cut lost before its commit, an abandoned cut (each of its causes), a retried PUT; `total = committed + lost + abandoned + in_flight` after each; `last_cut_*` equals the committed cut's ledger. Plant: a lost cut charged as committed; an abandoned cut's bytes dropped.
3. The counters against an independent count: the daemon's counters equal the byte sum a test-only recording store sees, on a run with a retry, a lost cut and an abandonment (the check M4.T0's wrapper gives the rigs).
4. Status 29: layout, round trip, versions 24 to 28 read, other magics and lengths refused; the printed status.
5. The endpoint: the exposition parses (a minimal parser in the test, labels and `# TYPE` lines); every numeric status key present with its value; `/metrics` only; loopback-only refusal; the socket's mode; a slow or oversized request is cut off and the I/O path is not blocked (a test holds a scrape open while requests run). Plant: a key missing from the table; a text key exposed as a value.
6. The agent's endpoint, on its fake clock and fakes.
7. Kernel rigs, not here: M4.T0's wrapper next to the counters on a real cut sequence (testing).

## 5. Out of scope

Garbage collection and discard tracking; any change to what is uploaded; persisting counters across a restart; the agent relaying the daemon's metrics; authentication beyond loopback and the socket's mode; tracing.

## 6. For the lead

- Counting at the `ObjectStore` boundary means PUTs by any code path are seen, the refs row included, without touching the engine. The cost is that the uploader must tell the wrapper which cut a PUT belongs to (a ledger passed by handle). The alternative, counting in the engine's commit path, misses the refs row and the retries, so the plan does not take it.
- "Lost" includes a resent PUT's earlier copy. If criterion 1 should charge only cuts that never commit, say so and `lost` splits in two.
- Counters reset at a restart; the rig differences by `start_id`. If soak needs totals across restarts, that is a persisted file and a later package.
