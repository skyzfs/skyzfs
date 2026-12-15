# M4.1 Metrics: plan

Plan only, for the reviewer's vet before any code (`docs/skyzfs-m4-notes.md`, "M4.1 Metrics" and "How each criterion is shown", 1). Written 2026-12-15 against `main` at cabce476; revised after the vet of 0224facd (comment 7727524357) and the lead's rulings. Points marked **(check at code)** are assumptions to confirm before the first commit.

## What it is for

Criterion 1 needs U, every byte the uploader PUT *for the cuts of a window*, by kind, with the bytes of lost and abandoned attempts charged to the window. Until now U is taken from request sizes by a test-only wrapper (M4.T0). M4.1 counts the same bytes in the daemon, so the soak and many-pools rigs read a metrics endpoint and not the status file, and M4.T0's wrapper is the check on the counters.

## 1. The counters (all bytes)

### Where, and who a PUT belongs to

A metering wrapper, `MeteredStore<S>` (a new type in `skynbd-store`), around the `ObjectStore` the daemon builds in `connect` (`bins/skyzfsd/src/upload.rs`), **beneath** `ObjectRefStore::new`, so the engine's segment, node and commit PUTs, the refs row, the lease and the publishes all pass it (there is no multipart; conditional writes are `put_if`; nothing else in `serve` writes to the store). It overrides **every** trait method and delegates it, `put_if`, `get_versioned` and `list_with_mtime` included (their trait defaults return `Unsupported` or lose the mtime, so a missed one would silently break the refs and the lease).

A time-scoped "ledger around each cut" would charge the wrong PUTs: the lease's renewal runs concurrently with a cut's step (`Uploader::keeping`), and publish steps alternate with the steps of a cut. So **each PUT is attributed by its caller, not by time**: the wrapper hands out *views* sharing one meter:

- the **cut view**, tagged with the open cut's ledger, given to the engine of the cut that PUTs its segments, nodes, commit and refs row;
- the **lease view** (take, renewal, release) given to the `Keeper`;
- the **publish view** (publish transactions and retires, `Driver::step_publish`) given to the publishes.

A PUT through the lease or publish view is **not part of a cut**. It is counted in its own bucket, **not in U** (the lead's ruling: Q1's "every byte the uploader PUT *for those cuts*"), and exposed separately. The commit's own CAS that loses a race with a renewal is the cut's (its cut view): it is a lost race of the cut (below).

A PUT's size is **the bytes offered** (`data.len()` at the call), not bytes sent: a failed PUT's offered bytes are counted.

### The kinds

The wrapper classifies the key by `skynbd_engine::keys` and `skynbd_refs::object_store::refs_key`:

| kind | key | note |
|---|---|---|
| `segment` | `.../seg/<id>` | data segments |
| `node` | `.../node/<hash>` | tree nodes |
| `commit` | `.../commit/<hash>` | the commit object |
| `refs` | `refs_key` (a `put_if`) | the row, replaced at every commit |
| `other` | everything else (`sb/`, `snap/`, `obj/`, `emap/`, `base`, `index/`) | so the kinds sum to the total |

### The outcomes (the driver's own words)

A cut's ledger is charged once, by the **driver's `Step`** when the cut ends, so the byte buckets agree with the counts the status already has:

| bucket | the cut's `Step` | the status count it agrees with |
|---|---|---|
| **committed** | `Uploaded`, `UploadedNotHeld`, `Kept`; and `BaseNotSynced` where it stops the driver **after** the commit landed (`uploaded()`) | `upload_cuts` committed counts |
| **lost_cut** | `Lost` (the copies' bound, a read or a sync that failed; the cut died before its commit), `GaveUp` (a commit given up) and `BaseNotSynced` where it stops the driver **before** the swap (`commit()`, after the segments were PUT) | `upload_cuts_lost`, `upload_given_up` |
| **abandoned** | `Mismatch`'s cuts (the only step that abandons) | `upload_abandoned_at_mismatch` |

**A ledger is per attempt, not per cut**: `GaveUp` ends an attempt and the cut is checked anew (`driver.rs`), so a cut can charge several ledgers; and a ledger must never stay in flight: every way the driver stops (`BaseNotSynced` included, mapped above) closes it, and a test drives each `Step` variant and checks the in-flight bytes are 0 after it. **`abandoned_bytes` is 0 by construction** in the driver as built: a `Mismatch` arises only at a check, before any PUT of the attempt, and an earlier attempt was already charged at `Lost` or `GaveUp`. The field is kept as a **tripwire**: the rigs assert it is 0 and a non-zero value is a bug in the ledger or in the driver's order, not a measurement. No figure tells an abandonment's size: `abandoned_held_bytes` was dropped (below and §7).

**Repeats are tracked per key inside the ledger.** When a key is PUT again in one cut (a retry by the uploader's re-step), the earlier attempts of that key, and every `put_if` that lost its race (a CAS conflict), are **`lost_resent`**, *even when the cut commits*; the last attempt of the key goes to the cut's outcome. So a cut that retried a segment and then committed charges the earlier copy to `lost_resent` and the rest to `committed`. Each PUT byte lands in exactly one bucket.

U (criterion 1) is `committed + lost_resent + lost_cut + abandoned + sdk_extra_cut` over the window; **not_a_cut** is outside U and exposed beside it. `lost` is split in two so the criterion can still be read both ways (the lead's ruling): `lost_resent` is earlier copies and lost races, `lost_cut` is cuts that never commit.

~~`abandoned_held_bytes`~~ **dropped** (see §7): a held cut's copies are never PUT, so the figure is not in U, and nothing the driver can call reports it; offset 1936 is a reserved slot.

### The SDK's retries (the bytes below the boundary)

`S3Store` hands retries to the AWS SDK's standard retry mode, and `connect` sets no retry config, so the default of up to 3 attempts applies: one `put` call can send the body three times, and the wrapper sees one call. The plan **does not change the retry behaviour** (the lead's ruling). It counts the extra attempts **with an SDK interceptor** in `S3Store`'s client (the `read_before_transmit` hook of the operation's interceptor context, which sees each attempt and its body size) **(check at code; a spike test against a local server that fails the first attempt decides it in step 2's first commit)**.

The interceptor sits beneath every view, so it must be told **whose** resend it counts, or lease and publish resends (which rewrite the same `refs_key`) would come back into U. The view's tag is passed through: each view sets its bucket on the `put` it makes through a tagged put on `S3Store` (a per-operation config override the interceptor reads **(check at code)**), and the extra bytes are split: `put_bytes_sdk_extra_cut` (in U) and `put_bytes_sdk_extra_not_a_cut` (outside U, beside the other not-a-cut buckets). **`put_sdk_interceptor`** says what holds: 1 counted and tagged; 2 counted but **untagged**: then all the extra bytes are in `..._extra_cut`, which is an **upper bound** on U's SDK part (it includes lease and publish resends) and exact only where none fell in the window; 0 not counted: U is bytes handed to the store, the SDK's sends may exceed it by up to 3x during an outage window and the soak's outage windows are unmeasured for U. The criterion's harness (no store outage) is unaffected in every case.

### Restarts

Counters are since the daemon's start. A restart resets them, and **bytes PUT between the last scrape and a `kill -9` are never recorded**, so a window that spans a kill cannot be measured from the counters; the rig keeps each window inside one start. Criterion 1's harness does not kill, and the soak's verdict rests on the store's contents, not on U. The start token (16 bytes, `START_LEN`) is a **label**, not a sample value. Persisting counters stays a later package.

### The partition invariant, tested

`put_bytes_total (all kinds) = committed + lost_resent + lost_cut + abandoned + not_a_cut + in_flight`, with in flight the bytes of open ledgers (0 once each ledger is closed), kept as a running sum that each PUT and each lost race adjusts and each close resets, so that a look at the figures (every upload turn posts the status) walks nothing. The wrapper counts the total by kind, offered bytes only; the ledger counts the buckets; the SDK's extra bytes are kept outside this sum. **A cut view's SDK extras are staged in its ledger** and charged to `put_bytes_sdk_extra_cut` at the close, with the attempt's own bytes, so that a window of closed cuts holds no resend of a cut still open; the lease's and the publishes' extras (outside U) are counted at once.

## 2. Status 28 -> 29

Appended after version 28's last key (1816 bytes, `held_max` at 1808); nothing moves. **Version 29, `SKYZST29`, 2016 bytes** (not 2008: `SKYZSTA9` is 2008 bytes and is still read; 2016 is a length no version read now has, checked against every `*_LEN` in `status.rs`, and the test `a_magic_at_another_versions_length_is_an_error` stays as it is), 8 bytes each, little endian, 0 from a daemon before it and on a volume that does not upload (25 fields after 1816):

| offset | key |
|---|---|
| 1816 to 1848 | `put_bytes_segment`, `_node`, `_commit`, `_refs`, `_other`: every offered byte by kind, all callers, all attempts |
| 1856 to 1888 | `committed_bytes_segment`, `_node`, `_commit`, `_refs`, `_other`: the committed cuts' bytes by kind (the per-kind U, without repeats) |
| 1896 | `lost_resent_bytes` |
| 1904 | `lost_cut_bytes` |
| 1912 | `abandoned_bytes` |
| 1920 | `not_a_cut_lease_bytes` |
| 1928 | `not_a_cut_publish_bytes` |
| 1936 | reserved (was `abandoned_held_bytes`, dropped: §7) |
| 1944 | `put_bytes_sdk_extra_cut` (in U) |
| 1952 | `put_bytes_sdk_extra_not_a_cut` (outside U) |
| 1960 | `put_sdk_interceptor` (0 not counted, 1 counted and tagged, 2 counted untagged) |
| 1968 | `last_cut`: the last committed cut's number (0 none yet) |
| 1976 to 2008 | `last_cut_bytes_segment`, `_node`, `_commit`, `_refs`, `_other`: **sampled** (see below) |

The daemon's `status::decode` reads versions 8 to 28 today; **version 29 keeps all of them** (the new keys read 0 from an older file). The agent's `hold.rs` reads 24 to 28 and fails closed on an unknown version, so 29 is added there. No rig keys on 1816 **(check at code)**; the decoders match on magic and length together. Tests: the layout, a round trip, every earlier version read, the magic and length refused otherwise (the existing every-magic-at-every-other-length test unchanged), the printed status.

**Windows are differences of cumulative counters.** Criterion 1's K-cut windows take two looks and subtract the cumulative `committed_bytes_*`, `lost_*`, `abandoned_bytes` and `put_bytes_sdk_extra_cut`, in the same snapshot as `uploaded`, `lost` and `abandoned_at_mismatch`, as the status file's own rule says ("a reader takes the difference of two looks"). `last_cut` and `last_cut_bytes_*` are **sampled** (at the status interval or the scrape) and miss cuts that commit faster than that; they are for a person reading one look, never for a window.

## 3. The Prometheus text endpoint

Text exposition format 0.0.4, `GET /metrics` only, read-only (any other path or method: 404 or 405). Off by default.

- **Daemon:** `skyzfsd serve --metrics-listen IP:PORT` (an **IP literal only**, no name lookup, **loopback only**: anything else is refused, exit 2) or `--metrics-socket PATH` (a Unix socket, mode 0600, in the volume's run directory by default). One listener per daemon; the volume is a label.
- **Agent:** `skyzfs-agent run --metrics-listen ... | --metrics-socket ...`, with the agent's own **numeric** state only: the rounds run, the last round's exit code, publishes under way, whether a scrub pass-through is told **(check at code: take only what the engine already holds)**. Text such as the last failure note is not a value and is not exposed. The agent does not relay the daemon's metrics; a rig scrapes both.
- **Source:** the daemon renders from the **same snapshot struct** the status file is written from. The snapshot's `Arc` is replaced by the status-publishing thread (`Board::publish`), so the endpoint reads no lock the I/O path takes, runs on its own thread, and cannot show what the status does not. No new dependency: a small HTTP/1.0 responder on `std::net` and `std::os::unix::net`, one request at a time, a **2 s read limit and a write limit** (a stalled scraper is dropped), a request over 4 KiB refused.
- **Names:** `skyzfs_<status key>` with the label `volume="<name>"` and no other label except where a table below says. Counters (since start, only rising) are `..._total`; gauges and states keep the key. Text keys (`upload_why`, `upload_last_error`, the reasons) are **not** exposed as values; an enumeration (`upload_state`, `upload_rule`, `upload_checked`, `cache_hold`) is exposed as its number plus `skyzfs_<key>_info{volume=...,value="<said word>"} 1`. A table in `status.rs` says for every key: counter, gauge, enumeration or text, so a new key cannot be added without saying.
- **The start token** is `skyzfs_start_info{volume=...,start="<hex>"} 1`, a label.
- **The new keys:** `skyzfs_put_bytes_total{kind=...}`, `skyzfs_committed_bytes_total{kind=...}`, `skyzfs_lost_bytes_total{reason="resent|cut"}`, `skyzfs_abandoned_bytes_total`, `skyzfs_not_a_cut_bytes_total{source="lease|publish"}`, `skyzfs_put_bytes_sdk_extra_total{bucket="cut|not_a_cut"}`, `skyzfs_put_sdk_interceptor`, and the gauges `skyzfs_last_cut`, `skyzfs_last_cut_bytes{kind=...}`.
- **Existing status keys** appear **unchanged**: same value and unit, the name by the rule above. A test holds every numeric key of a status the daemon wrote to its metric, one by one.

### Wiring the views

The `Keeper` and the engine share one `ObjectRefStore` built in `connect` (`bins/skyzfsd/src/upload.rs`, `maker`), and the engine and the publishes share one `EngineRemote` (`skyzfs-upload/src/remote.rs`: `publish` uses `self.store` and `self.refs`). Views therefore need **one `ObjectRefStore` each, with its wrapper view beneath it**, and `EngineRemote` needs a **second store and refs pair for publishing**; the cut view's store is the engine's. Step 2 does this wiring first, with the partition test, before any counter is exposed.

## 4. Tests first

1. **The wrapper:** each key's kind (a table over `keys.rs` and `refs_key`, a key of no known prefix -> `other`); a failed PUT's offered bytes counted; reads, lists, deletes and `exists` count nothing; **`skynbd-store`'s conformance cases run through the wrapper** (so `put_if`, `get_versioned`, `list_with_mtime` are delegated); the wrapper built in `connect` beneath `ObjectRefStore::new`. Plants: classify by length; skip delegating `put_if`.
2. **Attribution (B1):** a lease renewal and a publish step falling inside a cut's steps are counted in their own buckets, never in the cut's; between cuts they still land in a bucket; the cut view's ledger and the others' are separate. Plant: **ledger by time window** (a renewal inside a cut charged to the cut).
3. **Outcomes (B2):** one cut per `Step` (`Uploaded`, `UploadedNotHeld`, `Kept`, `BaseNotSynced` after the commit -> committed; `Lost`, `GaveUp`, `BaseNotSynced` before the swap -> `lost_cut`; `Mismatch` -> abandoned, with its bytes 0), each with its bytes equal to the status counts it agrees with; a retried segment and a lost `put_if` race inside a cut that commits: the earlier copy and the race in `lost_resent`, the rest committed; the partition holds after each. Each `Step` leaves in-flight at 0. Plants: a bound or read failure charged to abandoned; the earlier copy charged to committed; `BaseNotSynced` left unmapped (the ledger stays in flight).
4. **The counters against an independent count:** the daemon's counters equal the byte sum a test-only recording store sees on a run with a retry, a lost cut, an abandonment, a renewal and a publish (the check M4.T0's wrapper gives the rigs).
5. **The SDK (B3):** the interceptor spike: a local server that fails the first attempt of a PUT; the extra body bytes land in `put_bytes_sdk_extra_cut` for a cut view's PUT and in `..._not_a_cut` for a lease or publish view's, and `put_sdk_interceptor` is 1; if not feasible, the test pins the fallback (the flag 0 and the stated gap). Plants: the extra attempts dropped; the tag not passed (a lease resend counted in U).
6. **Status 29:** as in section 2; versions 8 to 28 decode; the agent reads 24 to 29 and refuses an unknown one.
7. **The endpoint:** the exposition parses (a minimal parser in the test, labels and `# TYPE` lines); every numeric status key present with its value, by the table; `/metrics` only; an IP literal only, non-loopback refused; the socket's mode; a slow reader and a stalled writer cut off with the I/O path not blocked (a scrape held open while requests run); text keys not exposed as values; the start token a label. Plants: a key missing from the table; a text key exposed as a value.
8. **The agent's endpoint**, on its fake clock and fakes.
9. **Kernel rigs, not here:** M4.T0's wrapper next to the counters on a real cut sequence (testing).

## 5. Out of scope

Garbage collection and discard tracking; any change to what is uploaded or to the retry behaviour; persisting counters across a restart; the agent relaying the daemon's metrics; authentication beyond loopback and the socket's mode; tracing.

## 6. Rulings applied

- **Boundary:** the `ObjectStore` boundary, in `connect` beneath `ObjectRefStore` (the vet: it sees every PUT a serve makes), with attribution by caller (B1) and an SDK interceptor below it (B3).
- **Lost** is split in two: `lost_resent` (earlier copies and lost CAS races, including in cuts that commit) and `lost_cut` (`Step::Lost` and `GaveUp`). U charges both.
- **PUTs that belong to no cut** (lease, publishes) are exposed, not in U.
- **Reset at restart** is acceptable; bytes between the last scrape and a `kill -9` are unrecorded and a window must stay inside one start.

## 7. Where the code departed (M4.1 part A)

- **The SDK's tag** is not a per-operation config override: each view has its own `S3Store` client, its interceptor fixed to that view (`S3Store::counting_resends`), three clients per serve. `put_sdk_interceptor` is 1.
- **`abandoned_held_bytes` is dropped** (the lead's ruling on the review of #302): a held cut's copies are never PUT, so they are not in U, and the "check at code" found no size to fill it with (`Local::abandon_all` answers cut numbers only). Offset 1936 is a reserved slot, written 0 and read by nothing; version 29 stays 2016 bytes and no other field moves (2008 is `SKYZSTA9`'s length). Filling such a figure later needs a new call through the queued desk, a package of its own. `abandoned_bytes` stays as the tripwire.
- **Offered bytes are counted before the store is awaited**, and a `put_if` that lost its race is moved to the lost races when it answers, so that a PUT whose future is dropped in flight is counted.
- **The classifier** is `skynbd_engine::keys::kind_of`, handed to `Meter::new`: `skynbd-store` cannot depend on the engine.
- **Outcomes not in §1's table:** `FoundCommitted` is committed; an error at a check stage (a slice the engine refused) is `lost_cut`; every other step at a check closes as abandoned with 0 bytes.
- **The test `a_magic_at_another_versions_length_is_an_error`** gains `(SKYZST29, 2016)` in its array (§2 said unchanged), so that 29 is held against every other length too; nothing else in it changed.
