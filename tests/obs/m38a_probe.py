#!/usr/bin/env python3
"""The helpers and the judge of the M3.8a probes (tests/obs/m38a-probes.sh).

Writes held on a pool's only data device, reads let through, for
minutes (docs/skyzfs-m3-notes.md, "Unverified, to pin on a kernel
before M3.8 is built", items 1 to 4, and the half-written group of
"The bound can deadlock"). The script holds the writes; this file runs
the probes' own processes and reads what they and the kernel wrote.
Every time is in seconds since the epoch unless said otherwise.

    m38a_probe.py reader FILE LOG STOPFILE [EVERY_S [BS]]
        Read BS bytes (131072) at a random multiple of BS in FILE, every
        EVERY_S seconds (0.01), until STOPFILE exists. One line a read:
            T0  SECONDS  ERR        ERR is 0, an errno, or "short"

    m38a_probe.py filler FILE LOG STOPFILE [CHUNK [LIMIT [FSYNC_EVERY [PAUSE_S]]]]
        Write CHUNK bytes (1 MiB) at a time at the end of FILE until
        STOPFILE exists or LIMIT bytes (6 GiB) went in; with
        FSYNC_EVERY > 0, fsync after every FSYNC_EVERY-th write; with
        PAUSE_S, sleep that long after each write. A
        write or fsync that fails is a line and the writer goes on half
        a second later. One line a write:
            T0  SECONDS  BYTES  TOTAL  ERR
        Every chunk holds the same bytes, drawn from FILLER_SEED, so
        that `verify` can read them back.

    m38a_probe.py verify FILE [CHUNK]
        Whether every whole CHUNK of FILE holds the filler's pattern:
        "chunks=N bad=M".

    m38a_probe.py age DIR TOTAL ROUNDS [SEED]
        Age a dataset before a hold: in each of ROUNDS rounds, write
        files of 4 KiB to 1 MiB (log-uniform sizes) into DIR until the
        files in it hold TOTAL bytes, then delete a random half of them.
        Prints "files=N bytes=B written=W deleted=D".

    m38a_probe.py reads LOG T0 T1 [GAP_S]
        The reads that ended in [T0, T1]: key<TAB>value lines.

    m38a_probe.py filled LOG T0
        The writes that began at or after T0: when they were first
        delayed (a write of SLOW_S or more) and first blocked (BLOCK_S),
        and the bytes written before each.

    m38a_probe.py pgbench ERR RC T0 H0 H1 T1 [SERVERLOG]
        pgbench's progress lines (stderr, --progress-timestamp) and its
        errors; the server's log cut by the caller.

    m38a_probe.py timeline FILE H0 H1 [GRACE_S]
        The sampler's file ("@@ T NAME" then the raw text): dirty data,
        the dmu_tx throttle, the groups committed during [H0+GRACE, H1],
        the device's requests in flight, the vdevs' states and errors.

    m38a_probe.py groups TRACE H0 H1 OUTTSV [LABEL0_SECTOR]
        The writes ZFS handed the held device (ftrace block_bio_queue),
        cut into groups at each write of label 0's uberblock ring: per
        group its writes, bytes, distinct 4 KiB blocks and distinct
        4 MiB regions. Markers "m38a T EPOCH" in the trace give its
        clock.

    m38a_probe.py cost TRACE TIMELINE ZILS H0 H1 OUTTSV [LABEL0_SECTOR]
        The groups of `groups`, each joined with its txg's row of the
        txgs kstat (from the sampler's file: ndirty, nwritten) and with
        the intent log's blocks written to the normal class (the held
        device) during it, from ZILS, the fast sampler's lines
        "T NAME=VALUE ..." of the zil kstat: what a group wrote beyond
        its dirty data, and how much of that the intent log was. Per
        group in OUTTSV; the group open at the hold, the largest and the
        groups before the hold on stdout.

    m38a_probe.py zilsampler KSTAT OUT STOPFILE [EVERY_S]
        Every EVERY_S seconds (0.1) until STOPFILE exists, the counters
        of KSTAT (/proc/spl/kstat/zfs/zil) as one line "T NAME=VALUE ..."
        appended to OUT: the ZILS of `cost`.

    m38a_probe.py watchreader PROC PID LOG STOPFILE OUTDIR [STALL_S [EVERY_S [MOST]]]
        Watch the reader PID: when its LOG has had no new line for
        STALL_S seconds (2), write what its tasks wait in (state, wait
        channel, kernel stack) and every task in uninterruptible sleep
        to OUTDIR/reader-stall-NN.txt, and a line to
        OUTDIR/reader-watch.tsv; again every EVERY_S seconds (30) of
        the same stall, at most MOST times (30). Until STOPFILE exists
        or PID is gone.

    m38a_probe.py readerwatch TSV H0 H1
        The stalls of the reader that `watchreader` saw in [H0, H1].

    m38a_probe.py cmds FILE H0 H1
        The commands run during a hold (check 4): one line per command.

    m38a_probe.py status FILE
        The vdevs of a `zpool status -p [-s]`: state and error counts.

    m38a_probe.py judge RESULTS PREFIX PIN
        One pin from the keys in RESULTS (key<TAB>value) that begin
        with PREFIX: "PASS: why" or "FAIL: why". A pin with a key
        missing fails and names the key. The pins are in PINS.

    m38a_probe.py control RESULTS PREFIX PIN
        The same pin on a control: "CAUGHT: why" when the pin fails on
        a measurement, "MISSED: why" when it passes or when it fails for
        want of a measurement (a control must be caught by what the
        planted fault did, not by a key that is missing).

    m38a_probe.py stuck PROC OUTFILE [PID...]
        The tasks under PROC (/proc) in uninterruptible sleep (state D),
        threads included, and the PIDs given whatever their state: each
        with its parent, command line, wait channel and kernel stack in
        OUTFILE; key<TAB>value lines on stdout (stuck_d, the count;
        stuck_list, "comm:pid@wchan" of the first STUCK_LIST; stuck_tree,
        "pid:comm:state" of the PIDs given that are still there).
"""
import os
import random
import re
import statistics
import sys
import time

SECTOR = 512
BLOCK = 4096
REGION = 4 << 20
MIB = 1 << 20
# Label 0's uberblock ring: 128 KiB into the device, 128 KiB long
# (vdev_impl.h: VDEV_UBERBLOCK_RING; the ring follows the 8 KiB pad,
# the 8 KiB boot header and the 112 KiB of name-value pairs). A group's
# sync writes its uberblock into each label's ring once.
UB_RING = (128 << 10, 256 << 10)
FILLER_SEED = 38
SLOW_S = 0.01
BLOCK_S = 2.0


def now():
    return time.time()


# ---------------------------------------------------------------- the processes

def reader(path, log, stopfile, every=0.01, bs=131072):
    fd = os.open(path, os.O_RDONLY)
    n = max(1, os.fstat(fd).st_size // bs)
    rnd = random.Random(1)
    with open(log, "w", buffering=1) as out:
        while not os.path.exists(stopfile):
            off = rnd.randrange(n) * bs
            t0 = now()
            try:
                err = 0 if len(os.pread(fd, bs, off)) == bs else "short"
            except OSError as e:
                err = e.errno
            out.write("%.6f\t%.6f\t%s\n" % (t0, now() - t0, err))
            if every:
                time.sleep(every)
    os.close(fd)


def pattern(chunk):
    return random.Random(FILLER_SEED).randbytes(chunk)


def filler(path, log, stopfile, chunk=MIB, limit=6 << 30, fsync_every=0, pause=0.0):
    buf = pattern(chunk)
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_APPEND, 0o644)
    total = 0
    i = 0
    with open(log, "w", buffering=1) as out:
        while total < limit and not os.path.exists(stopfile):
            i += 1
            t0 = now()
            err = 0
            n = 0
            try:
                n = os.write(fd, buf)
                if fsync_every and i % fsync_every == 0:
                    os.fsync(fd)
            except OSError as e:
                err = e.errno
            total += n
            out.write("%.6f\t%.6f\t%d\t%d\t%s\n" % (t0, now() - t0, n, total, err))
            if err:
                time.sleep(0.5)
            elif pause:
                time.sleep(pause)
    os.close(fd)


def verify(path, chunk=MIB):
    want = pattern(chunk)
    chunks = bad = 0
    with open(path, "rb") as f:
        while True:
            b = f.read(chunk)
            if len(b) < chunk:
                break
            chunks += 1
            bad += b != want
    return "chunks=%d bad=%d" % (chunks, bad)


def age(path, total, rounds, seed=FILLER_SEED, lo=4096, hi=MIB):
    """Fill PATH to TOTAL bytes with files of random sizes and delete a
    random half of them, ROUNDS times: the free space left is in holes
    of every size, as on a pool that has been written for a while."""
    rnd = random.Random(seed)
    os.makedirs(path, exist_ok=True)
    live = {}
    written = deleted = 0
    blob = bytes(rnd.getrandbits(8) for _ in range(4096)) * (hi // 4096)
    n = have = 0
    for _ in range(rounds):
        while have < total:
            size = int(lo * (hi / lo) ** rnd.random()) // 512 * 512 or 512
            name = os.path.join(path, "a%08d" % n)
            n += 1
            with open(name, "wb") as f:
                f.write(blob[:size])
            live[name] = size
            written += size
            have += size
        for name in rnd.sample(sorted(live), len(live) // 2):
            os.unlink(name)
            size = live.pop(name)
            deleted += size
            have -= size
    return "files=%d bytes=%d written=%d deleted=%d" % (len(live), have, written, deleted)


# ---------------------------------------------------------------- summaries

def _floats(line, n):
    f = line.rstrip("\n").split("\t")
    if len(f) < n:
        return None
    try:
        return [float(x) for x in f[:2]] + f[2:]
    except ValueError:
        return None


def pct(xs, p):
    if not xs:
        return None
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(round(p / 100.0 * (len(xs) - 1))))]


def fmt(x, unit=1.0, nd=1):
    return "-" if x is None else ("%." + str(nd) + "f") % (x * unit)


def reads(lines, t0, t1, gap_s=10.0):
    """Reads that ended in [t0, t1]: count, errors, latency, longest gap."""
    done = []
    errs = 0
    for line in lines:
        r = _floats(line, 3)
        if r is None:
            continue
        start, secs, err = r[0], r[1], r[2]
        end = start + secs
        if t0 <= end <= t1:
            done.append((end, secs))
            if err != "0":
                errs += 1
    ends = sorted(e for e, _ in done)
    edges = [t0] + ends + [t1]
    gap = max(b - a for a, b in zip(edges, edges[1:])) if t1 > t0 else 0.0
    lats = [s for _, s in done]
    out = [
        ("n", str(len(done))),
        ("errors", str(errs)),
        ("p50_ms", fmt(pct(lats, 50), 1000, 2)),
        ("p99_ms", fmt(pct(lats, 99), 1000, 2)),
        ("max_ms", fmt(max(lats) if lats else None, 1000, 2)),
        ("per_s", fmt(len(done) / (t1 - t0) if t1 > t0 else None)),
        ("gap_s", fmt(gap, 1, 2)),
        ("window_s", fmt(t1 - t0)),
    ]
    return out


def filled(lines, t0):
    """When a writer that began at t0 was first delayed, first blocked."""
    first_slow = first_block = None
    bytes_before_slow = bytes_before_block = None
    total = 0
    errs = 0
    n = 0
    longest = 0.0
    for line in lines:
        r = _floats(line, 5)
        if r is None or r[0] < t0:
            continue
        start, secs = r[0], r[1]
        try:
            nbytes = int(r[2])
        except ValueError:
            continue
        n += 1
        errs += r[4] != "0"
        longest = max(longest, secs)
        if first_slow is None and secs >= SLOW_S:
            first_slow, bytes_before_slow = start, total
        if first_block is None and secs >= BLOCK_S:
            first_block, bytes_before_block = start, total
        total += nbytes
    return [
        ("writes", str(n)),
        ("errors", str(errs)),
        ("bytes", str(total)),
        ("first_delay_s", fmt(None if first_slow is None else first_slow - t0)),
        ("mib_before_delay", fmt(None if bytes_before_slow is None else bytes_before_slow / MIB)),
        ("first_block_s", fmt(None if first_block is None else first_block - t0)),
        ("mib_before_block", fmt(None if bytes_before_block is None else bytes_before_block / MIB)),
        ("longest_write_s", fmt(longest, 1, 2)),
    ]


PROGRESS = re.compile(r"^progress: ([0-9.]+) s, ([0-9.]+) tps")
APP_ERROR = re.compile(r"error|abort|fatal|panic", re.I)
SERVER_ERROR = re.compile(r"\b(ERROR|FATAL|PANIC):")


def pgbench(err_lines, rc, t0, h0, h1, t1, server_lines=()):
    """pgbench's progress around a hold [h0, h1], and its errors."""
    prog = []
    errors = []
    for line in err_lines:
        m = PROGRESS.match(line)
        if m:
            prog.append((float(m.group(1)), float(m.group(2))))
        elif APP_ERROR.search(line):
            errors.append(line.strip())

    def mean(a, b):
        xs = [tps for t, tps in prog if a < t <= b]
        return statistics.mean(xs) if xs else None

    resume = None
    for t, tps in prog:
        if t > h1 and tps > 0:
            # The progress line covers the interval that ends at t.
            resume = max(0.0, t - h1)
            break
    zero = [t for t, tps in prog if h0 < t <= h1 and tps == 0]
    first_zero = (min(zero) - h0) if zero else None
    server = [l.strip() for l in server_lines if SERVER_ERROR.search(l)]
    out = [
        ("rc", str(rc)),
        ("tps_before", fmt(mean(max(t0, h0 - 60), h0))),
        ("tps_hold_first30", fmt(mean(h0, h0 + 30))),
        ("tps_hold", fmt(mean(h0, h1))),
        ("tps_after", fmt(mean(h1 + 30, t1))),
        ("hold_zero_from_s", fmt(first_zero)),
        ("hold_zero_intervals", str(len(zero))),
        ("resume_s", fmt(resume)),
        ("progress_lines", str(len(prog))),
        ("client_errors", str(len(errors))),
        ("server_errors", str(len(server))),
        ("app_errors", str(len(errors) + len(server) + (0 if str(rc) == "0" else 1))),
        ("first_error", (errors + server + ["-"])[0][:200]),
    ]
    return out


def sections(text):
    """The sampler's file: [(t, name, [lines])]."""
    out = []
    cur = None
    for line in text.splitlines():
        if line.startswith("@@ "):
            f = line.split()
            try:
                cur = (float(f[1]), f[2], [])
            except (IndexError, ValueError):
                cur = None
                continue
            out.append(cur)
        elif cur is not None:
            cur[2].append(line)
    return out


def txg_rows(lines):
    """txgs kstat rows: (txg, state, ndirty, nwritten)."""
    out = []
    for line in lines:
        f = line.split()
        if len(f) < 12 or not f[0].isdigit():
            continue
        try:
            out.append((int(f[0]), f[2], int(f[3]), int(f[5])))
        except ValueError:
            continue
    return out


def kstat_named(lines):
    out = {}
    for line in lines:
        f = line.split()
        if len(f) == 3 and f[1].isdigit():
            try:
                out[f[0]] = int(f[2])
            except ValueError:
                pass
    return out


STATUS_ROW = re.compile(r"^\s+(\S+)\s+(ONLINE|DEGRADED|FAULTED|OFFLINE|UNAVAIL|REMOVED|SUSPENDED)"
                        r"\s+(\d+)\s+(\d+)\s+(\d+)(?:\s+(\d+|-))?")


def status(lines):
    """zpool status -p [-s]: pool state and per vdev (name, state, r, w, c, slow)."""
    state = None
    vdevs = []
    in_config = False
    for line in lines:
        s = line.strip()
        if s.startswith("state:"):
            state = s.split(":", 1)[1].strip()
        if s.startswith("NAME") and "STATE" in s:
            in_config = True
            continue
        if s.startswith("errors:"):
            in_config = False
        if in_config:
            m = STATUS_ROW.match(line)
            if m:
                slow = m.group(6)
                vdevs.append((m.group(1), m.group(2), int(m.group(3)), int(m.group(4)),
                              int(m.group(5)), int(slow) if slow and slow != "-" else 0))
    return state, vdevs


def timeline(text, h0, h1, grace=15.0):
    secs = sections(text)
    anon = []  # (t, arcstats anon_size: dirty data not yet written)
    arc_c = []  # (t, arcstats c)
    throttle = []  # (t, arcstats memory_throttle_count)
    largest = None  # (nwritten, txg, ndirty) of a committed group, from the kstat
    tx = []  # (t, dmu_tx dict)
    infl = []  # (t, reads, writes)
    held = []  # (t, reads, writes) that dm-delay holds, from its status
    zil = []  # (t, zil kstat dict)
    dstat = []  # (t, read ios, write ios)
    committed_at = {}
    txg_samples = []  # (t, newest committed txg)
    states = set()
    pool_states = set()
    err_max = 0
    slow_max = 0
    after_states = set()
    after_err = after_slow = 0
    events_max = None
    for t, name, lines in secs:
        if name == "txgs":
            rows = txg_rows(lines)
            for txg, st, nd, nw in rows:
                if st == "C" and (largest is None or nw > largest[0]):
                    largest = (nw, txg, nd)
            done = [txg for txg, st, _nd, _nw in rows if st == "C"]
            if rows:
                txg_samples.append((t, max(done, default=-1)))
            for txg in done:
                committed_at.setdefault(txg, t)
        elif name == "dmu_tx":
            tx.append((t, kstat_named(lines)))
        elif name == "arc":
            k = kstat_named(lines)
            if "anon_size" in k:
                anon.append((t, k["anon_size"]))
            if "c" in k:
                arc_c.append((t, k["c"]))
            if "memory_throttle_count" in k:
                throttle.append((t, k["memory_throttle_count"]))
        elif name == "dm_inflight":
            f = " ".join(lines).split()
            if len(f) >= 2:
                infl.append((t, int(f[0]), int(f[1])))
        elif name == "zil":
            zil.append((t, kstat_named(lines)))
        elif name == "dm_held":
            f = " ".join(lines).split()
            if "delay" in f:
                n = [int(x) for x in f[f.index("delay") + 1:] if x.isdigit()]
                if len(n) >= 2:
                    held.append((t, n[0], n[1]))
        elif name == "dm_stat":
            f = " ".join(lines).split()
            if len(f) >= 5:
                dstat.append((t, int(f[0]), int(f[4])))
        elif name == "status" and h0 <= t <= h1:
            st, vdevs = status(lines)
            if st:
                pool_states.add(st)
            for v in vdevs:
                states.add("%s=%s" % (v[0], v[1]))
                err_max = max(err_max, v[2], v[3], v[4])
                slow_max = max(slow_max, v[5])
        elif name == "status" and t > h1:
            st, vdevs = status(lines)
            if st:
                after_states.add("pool=" + st)
            for v in vdevs:
                after_states.add("%s=%s" % (v[0], v[1]))
                after_err = max(after_err, v[2], v[3], v[4])
                after_slow = max(after_slow, v[5])
        elif name == "events" and h0 <= t <= h1:
            try:
                n = int(lines[0].split()[0])
                events_max = n if events_max is None else max(events_max, n)
            except (IndexError, ValueError):
                pass

    def at(series, t):
        """The last sample at or before t, else the first after."""
        best = None
        for s in series:
            if s[0] <= t:
                best = s
        return best or (series[0] if series else None)

    hold_anon = [d for t, d in anon if h0 <= t <= h1]
    # The groups committed while the writes were held: newer than the
    # newest committed at the last sample by h0 + grace, and read as
    # committed by h1. The grace lets a group whose writes all ended
    # just before the hold commit.
    ref = [x for x in txg_samples if x[0] <= h0 + grace]
    ref_t, base = ref[-1] if ref else (h0 + grace, -1)
    in_hold = sorted(txg for txg, t in committed_at.items() if ref_t < t <= h1 and txg > base)
    c0 = at(arc_c, h0)
    out = [("anon_max_mib", fmt(max(hold_anon) / MIB if hold_anon else None)),
           ("arc_c_at_hold_mib", fmt(c0[1] / MIB if c0 else None)),
           ("largest_group_kstat", "-" if largest is None else "txg %d: %.1f MiB written, %.1f MiB dirty" % (
               largest[1], largest[0] / MIB, largest[2] / MIB))]
    m0 = at(throttle, h0)
    m1 = at(throttle, h1)
    out.append(("arc_memory_throttle", str(m1[1] - m0[1]) if m0 and m1 else "-"))
    tx0 = at(tx, h0)
    tx1 = at(tx, h1)
    for k in ("dmu_tx_dirty_throttle", "dmu_tx_dirty_delay", "dmu_tx_dirty_over_max",
              "dmu_tx_delay", "dmu_tx_memory_reserve", "dmu_tx_memory_reclaim", "dmu_tx_group",
              "dmu_tx_wrlog_delay", "dmu_tx_suspended", "dmu_tx_error", "dmu_tx_quota"):
        if tx0 and tx1 and k in tx0[1] and k in tx1[1]:
            out.append((k.replace("dmu_tx_", "tx_"), str(tx1[1][k] - tx0[1][k])))
        else:
            out.append((k.replace("dmu_tx_", "tx_"), "-"))
    # The dirty data when each throttle first counted, during the hold.
    for k, name in (("dmu_tx_dirty_delay", "dirty_at_first_delay_mib"),
                    ("dmu_tx_dirty_over_max", "dirty_at_over_max_mib"),
                    ("dmu_tx_memory_reserve", "dirty_at_memory_reserve_mib"),
                    # A transaction sent to wait for a group's sync for
                    # want of space (dsl_dir_tempreserve_space: ERESTART).
                    ("dmu_tx_quota", "dirty_at_quota_mib")):
        first = None
        if tx0 and k in tx0[1]:
            base = tx0[1][k]
            for t, d in tx:
                if h0 <= t <= h1 and d.get(k, base) > base:
                    first = t
                    break
        d = at(anon, first) if first is not None else None
        out.append((name, fmt(d[1] / MIB if d else None)))
        out.append((name.replace("_mib", "_s").replace("dirty_at_", "t_"),
                    fmt(None if first is None else first - h0)))
    hi = [s for s in infl if h0 <= s[0] <= h1]
    out.append(("inflight_writes_max", str(max(w for _, _, w in hi)) if hi else "-"))
    out.append(("inflight_reads_max", str(max(r for _, r, _ in hi)) if hi else "-"))
    # dm's own in-flight counter reads 0 for a request its delay target
    # holds; the target's status counts what it holds.
    # Where the intent log's blocks went during the hold: to the log
    # device, or to the held data device when the log device could not
    # take them (normal), and the data written by dmu_sync (indirect).
    z0, z1 = at(zil, h0), at(zil, h1)
    for k in ZIL_KEYS:
        v = "-"
        if z0 and z1 and k in z0[1] and k in z1[1]:
            v = str(z1[1][k] - z0[1][k])
            if k.endswith("_bytes"):
                v = fmt((z1[1][k] - z0[1][k]) / MIB)
        out.append((k.replace("zil_itx_", "zil_").replace("_bytes", "_mib") + "_hold", v))
    hh = [s for s in held if h0 <= s[0] <= h1]
    out.append(("held_writes_max", str(max(w for _, _, w in hh)) if hh else "-"))
    out.append(("held_reads_max", str(max(r for _, r, _ in hh)) if hh else "-"))
    d0 = at(dstat, h0)
    d1 = at(dstat, h1)
    out.append(("dev_reads", str(d1[1] - d0[1]) if d0 and d1 else "-"))
    # Writes that completed while held: from the grace on.
    g0 = at(dstat, h0 + grace)
    out.append(("dev_writes_done", str(d1[2] - g0[2]) if g0 and d1 and g0[0] <= d1[0] else "-"))
    out.append(("txgs_committed", str(len(in_hold))))
    out.append(("txgs_committed_list", ",".join(map(str, in_hold[:10])) or "-"))
    out.append(("vdev_states", " ".join(sorted(states)) or "-"))
    out.append(("pool_states", " ".join(sorted(pool_states)) or "-"))
    out.append(("pool_errors_max", str(err_max)))
    out.append(("slow_ios_max", str(slow_max)))
    out.append(("events_max", "-" if events_max is None else str(events_max)))
    out.append(("after_states", " ".join(sorted(after_states)) or "-"))
    out.append(("after_errors_max", str(after_err)))
    out.append(("after_slow_ios_max", str(after_slow)))
    return out


TRACE = re.compile(r"\s(\d+\.\d+): block_bio_queue: (\d+),(\d+) (\S+) (\d+) \+ (\d+)")
MARK = re.compile(r"\s(\d+\.\d+): tracing_mark_write: m38a (\S+) ([0-9.]+)")
LOST = re.compile(r"\[LOST (\d+) EVENTS\]")


class Group:
    def __init__(self, start):
        self.start = start
        self.end = None
        self.slot = None
        self.writes = 0
        self.bytes = 0
        self.blocks = set()
        self.regions = set()
        # Before h0, and in [h0, h1]: for the group open when the writes
        # were first held.
        self.before_writes = 0
        self.before_blocks = set()
        self.before_regions = set()
        self.held_writes = 0
        self.held_regions = set()

    def add(self, t, sector, nsect, h0, h1):
        self.writes += 1
        self.bytes += nsect * SECTOR
        b = range(sector * SECTOR // BLOCK, (sector + nsect) * SECTOR // BLOCK
                  + bool((sector + nsect) * SECTOR % BLOCK))
        r = range(sector * SECTOR // REGION, ((sector + nsect) * SECTOR - 1) // REGION + 1)
        self.blocks.update(b)
        self.regions.update(r)
        if t < h0:
            self.before_writes += 1
            self.before_blocks.update(b)
            self.before_regions.update(r)
        elif t <= h1:
            self.held_writes += 1
            self.held_regions.update(r)


def groups(lines, h0, h1, label0=0):
    """Cut the trace's writes into groups; (list of Group, lost events, marks, discards, flushes)."""
    off = None
    marks = {}
    lost = 0
    discards = flushes = 0
    gs = []
    cur = None
    ring0 = label0 + UB_RING[0] // SECTOR
    ring1 = label0 + UB_RING[1] // SECTOR
    pending = []
    for line in lines:
        m = MARK.search(line)
        if m:
            mono, what, epoch = float(m.group(1)), m.group(2), float(m.group(3))
            if off is None:
                off = epoch - mono
            marks[what] = epoch
            continue
        m = LOST.search(line)
        if m:
            lost += int(m.group(1))
            continue
        m = TRACE.search(line)
        if not m:
            continue
        rwbs, sector, nsect = m.group(4), int(m.group(5)), int(m.group(6))
        if "D" in rwbs:
            discards += 1
            continue
        if nsect == 0:
            flushes += "F" in rwbs
            continue
        if "W" not in rwbs:
            continue
        pending.append((float(m.group(1)), sector, nsect))
    if off is None:
        return [], lost, marks, discards, flushes
    for mono, sector, nsect in pending:
        t = mono + off
        if cur is None:
            cur = Group(t)
            gs.append(cur)
        cur.add(t, sector, nsect, h0, h1)
        if ring0 <= sector < ring1:
            cur.end = t
            cur.slot = (sector - ring0) * SECTOR // BLOCK
            cur = None
    return gs, lost, marks, discards, flushes


def group_summary(gs, h0, h1, lost, discards, flushes):
    done = [g for g in gs if g.end is not None]
    out = [("n", str(len(done))), ("lost_events", str(lost)),
           ("discards", str(discards)), ("flushes", str(flushes))]

    def desc(g):
        if g is None:
            return "-"
        return "%d writes, %.1f MiB, %d blocks of 4 KiB (%.1f MiB), %d regions of 4 MiB (%d MiB)" % (
            g.writes, g.bytes / MIB, len(g.blocks), len(g.blocks) * BLOCK / MIB,
            len(g.regions), len(g.regions) * 4)

    before = [g for g in done if g.end < h0]
    after = [g for g in done if g.start > h1]
    big_before = max(before, key=lambda g: len(g.regions), default=None)
    big_all = max(done, key=lambda g: len(g.regions), default=None)
    big_blocks = max(done, key=lambda g: len(g.blocks), default=None)
    out.append(("largest_before_hold", desc(big_before)))
    out.append(("largest_before_hold_regions", str(len(big_before.regions)) if big_before else "-"))
    out.append(("largest_before_hold_blocks", str(len(big_before.blocks)) if big_before else "-"))
    regs = [len(g.regions) for g in before]
    out.append(("before_hold_regions_p50", str(pct(regs, 50)) if regs else "-"))
    out.append(("before_hold_regions_p99", str(pct(regs, 99)) if regs else "-"))
    out.append(("largest_by_regions", desc(big_all)))
    out.append(("largest_by_blocks", desc(big_blocks)))
    # The group that was open when the writes were first held: the
    # first that ended after h0 and began before it.
    held = next((g for g in gs if g.start < h0 and (g.end is None or g.end >= h0)), None)
    if held is not None:
        out.append(("open_at_hold", desc(held)))
        out.append(("open_at_hold_before", "%d writes, %d blocks of 4 KiB, %d regions of 4 MiB" % (
            held.before_writes, len(held.before_blocks), len(held.before_regions))))
        out.append(("open_at_hold_held", "%d writes into %d regions of 4 MiB" %
                    (held.held_writes, len(held.held_regions))))
    else:
        out.append(("open_at_hold", "-"))
    queued = sum(g.held_writes for g in gs)
    out.append(("writes_queued_in_hold", str(queued)))
    # The groups in flight at the release: ZFS keeps at most three
    # (syncing, quiesced, open), so the first three to end after it; the
    # last of them goes on taking writes after the release.
    flight = [g for g in done if g.end >= h1][:3]
    for i, g in enumerate(flight):
        out.append(("after_release_%d" % (i + 1), desc(g)))
    if flight:
        regions = set().union(*(g.regions for g in flight))
        blocks = len(set().union(*(g.blocks for g in flight)))
        out.append(("in_flight_union", "%d regions of 4 MiB (%d MiB), %d blocks of 4 KiB (%.1f MiB)" % (
            len(regions), len(regions) * 4, blocks, blocks * BLOCK / MIB)))
    out.append(("after_hold", str(len(after))))
    return out


def group_rows(gs):
    yield "start\tend\tslot\twrites\tmib\tblocks_4k\tregions_4m\tregion_over_exact"
    for g in gs:
        exact = len(g.blocks) * BLOCK
        yield "%.3f\t%s\t%s\t%d\t%.2f\t%d\t%d\t%s" % (
            g.start, "-" if g.end is None else "%.3f" % g.end, "-" if g.slot is None else g.slot,
            g.writes, g.bytes / MIB, len(g.blocks), len(g.regions),
            "%.1f" % (len(g.regions) * REGION / exact) if exact else "-")


# ---------------------------------------------------------------- what a group wrote beyond its dirty data

TXG_SLOTS = (UB_RING[1] - UB_RING[0]) // BLOCK  # uberblocks of 4 KiB (ashift 12) in a ring
JOIN_S = 3.0  # a group's last uberblock write and its txg's end of sync, at most this far apart


def txg_hist(text):
    """The committed rows of every txgs section of the sampler's file, by
    txg: dicts with birth (ns of the raw monotonic clock), ndirty,
    nwritten (bytes, every vdev) and the end of the sync (ns)."""
    out = {}
    for _t, name, lines in sections(text):
        if name != "txgs":
            continue
        for line in lines:
            f = line.split()
            if len(f) < 12 or not f[0].isdigit() or f[2] != "C":
                continue
            try:
                n = [int(x) for x in (f[0], f[1], f[3], f[5], f[8], f[9], f[10], f[11])]
            except ValueError:
                continue
            out[n[0]] = {"txg": n[0], "birth": n[1], "ndirty": n[2], "nwritten": n[3],
                         "end": n[1] + n[4] + n[5] + n[6] + n[7], "stime": n[7]}
    return out


def zil_sampler(kstat, out, stopfile, every=0.1, clock=time.time, sleep=time.sleep):
    """Every EVERY seconds until STOPFILE exists, one line of KSTAT (the
    zil kstat) to OUT: "T NAME=VALUE ..." of its counters."""
    n = 0
    with open(out, "a", buffering=1) as f:
        while not os.path.exists(stopfile):
            text = _read(kstat)
            if text is not None:
                k = kstat_named(text.splitlines())
                f.write("%.6f %s\n" % (clock(), " ".join("%s=%d" % x for x in sorted(k.items()))))
                n += 1
            sleep(every)
    return n


def zil_samples(lines):
    """The fast sampler's lines "T NAME=VALUE ...": [(t, {name: value})] by t."""
    out = []
    for line in lines:
        f = line.split()
        if not f:
            continue
        try:
            t = float(f[0])
        except ValueError:
            continue
        d = {}
        for kv_ in f[1:]:
            k, _, v = kv_.partition("=")
            if v.isdigit():
                d[k] = int(v)
        out.append((t, d))
    out.sort(key=lambda x: x[0])
    return out


def zil_from_timeline(text):
    """The zil kstat of the sampler's own sections (every SAMPLE_S), for
    a run without the fast sampler: the same form as zil_samples."""
    return sorted(((t, kstat_named(lines)) for t, name, lines in sections(text) if name == "zil"),
                  key=lambda x: x[0])


def counter_at(samples, name, t):
    """A counter at t, linear between the two samples around it; None
    outside the samples."""
    xs = [(s, d[name]) for s, d in samples if name in d]
    if not xs or t < xs[0][0] or t > xs[-1][0]:
        return None
    for (a, va), (b, vb) in zip(xs, xs[1:]):
        if a <= t <= b:
            return va if b == a else va + (vb - va) * (t - a) / (b - a)
    return xs[-1][1]


def counter_delta(samples, name, a, b):
    va, vb = counter_at(samples, name, a), counter_at(samples, name, b)
    return None if va is None or vb is None else vb - va


def trace_offset(lines):
    """Epoch minus the trace's clock, from its first marker; None without one."""
    for line in lines:
        m = MARK.search(line)
        if m:
            return float(m.group(3)) - float(m.group(1))
    return None


ZIL_NORMAL = "zil_itx_metaslab_normal_bytes"


def cost(gs, off, rows, zils):
    """Each ended group with its txg's row and the intent log's bytes to
    the normal class while it was written: [(group, row or None, zil or None)].
    A group is its txg when the ring slot is the txg's and its last write
    is within JOIN_S of the txg's end of sync (the kstat's clock is the
    raw monotonic one, the trace's the monotonic one)."""
    out = []
    for g in gs:
        if g.end is None:
            continue
        best = None
        if off is not None:
            for row in rows.values():
                if g.slot is None or row["txg"] % TXG_SLOTS != g.slot:
                    continue
                d = abs(row["end"] / 1e9 + off - g.end)
                if d <= JOIN_S and (best is None or d < best[0]):
                    best = (d, row)
        out.append((g, best[1] if best else None, counter_delta(zils, ZIL_NORMAL, g.start, g.end)))
    return out


def cost_rows(joined):
    yield ("start\tend\tslot\ttxg\ttrace_mib\tndirty_mib\tnwritten_mib\tzil_normal_mib\tresidual_mib"
           "\texact_mib\tregions_mib\tregions_over_ndirty")
    for g, row, z in joined:
        nd = row["ndirty"] if row else None
        res = g.bytes - nd - z if row and z is not None else None
        yield "%.3f\t%.3f\t%s\t%s\t%.2f\t%s\t%s\t%s\t%s\t%.2f\t%d\t%s" % (
            g.start, g.end, "-" if g.slot is None else g.slot, row["txg"] if row else "-",
            g.bytes / MIB, fmt(None if nd is None else nd / MIB, 1, 2),
            fmt(row["nwritten"] / MIB if row else None, 1, 2), fmt(None if z is None else z / MIB, 1, 2),
            fmt(None if res is None else res / MIB, 1, 2), len(g.blocks) * BLOCK / MIB, len(g.regions) * 4,
            fmt(len(g.regions) * REGION / nd if nd else None, 1, 2))


def cost_summary(joined, zils, h0, h1):
    """What the group open at the hold, the largest group by regions and
    the groups before the hold wrote, against their dirty data and the
    intent log."""
    out = [("joined", "%d of %d groups" % (sum(1 for _g, r, _z in joined if r), len(joined)))]
    before = [(g, r, z) for g, r, z in joined if g.end < h0 and r and r["ndirty"] > 0 and z is not None]
    ratios = [g.bytes / r["ndirty"] for g, r, _z in before]
    out.append(("before_trace_over_ndirty_p50", fmt(statistics.median(ratios) if ratios else None, 1, 2)))
    gap = sum(g.bytes - r["ndirty"] for g, r, _z in before)
    zil = sum(z for _g, _r, z in before)
    out.append(("before_gap_mib", fmt(gap / MIB if before else None)))
    out.append(("before_zil_normal_mib", fmt(zil / MIB if before else None)))
    out.append(("before_residual_mib", fmt((gap - zil) / MIB if before else None)))
    hz = counter_delta(zils, ZIL_NORMAL, h0, h1)
    out.append(("zil_normal_hold_mib", fmt(None if hz is None else hz / MIB)))

    def one(prefix, g, r, z):
        nd = r["ndirty"] if r else None
        exact = len(g.blocks) * BLOCK
        reg = len(g.regions) * REGION
        out.append((prefix + "txg", str(r["txg"]) if r else "-"))
        out.append((prefix + "trace_mib", fmt(g.bytes / MIB)))
        out.append((prefix + "ndirty_mib", fmt(None if nd is None else nd / MIB)))
        out.append((prefix + "nwritten_mib", fmt(r["nwritten"] / MIB if r else None)))
        out.append((prefix + "gap_mib", fmt(None if nd is None else (g.bytes - nd) / MIB)))
        out.append((prefix + "zil_normal_mib", fmt(None if z is None else z / MIB)))
        out.append((prefix + "residual_mib", fmt(None if nd is None or z is None else (g.bytes - nd - z) / MIB)))
        out.append((prefix + "exact_mib", fmt(exact / MIB)))
        out.append((prefix + "regions_mib", str(len(g.regions) * 4)))
        out.append((prefix + "regions_over_ndirty", fmt(reg / nd if nd else None, 1, 2)))
        out.append((prefix + "regions_over_exact", fmt(reg / exact if exact else None, 1, 2)))

    stalled = next(((g, r, z) for g, r, z in joined if g.start < h0 <= g.end), None)
    if stalled:
        g, r, z = stalled
        one("stalled_", g, r, z)
        # The intent log's part of it before the hold, while held, after
        # the release.
        for name, a, b in (("before_hold", g.start, h0), ("hold", h0, h1), ("after_release", h1, g.end)):
            d = counter_delta(zils, ZIL_NORMAL, a, b) if b > a else 0
            out.append(("stalled_zil_normal_%s_mib" % name, fmt(None if d is None else d / MIB)))
    else:
        out.append(("stalled_txg", "-"))
    big = max(joined, key=lambda x: len(x[0].regions), default=None)
    if big:
        one("largest_", *big)
    return out


def cmds(lines, h0, h1, settle=120.0):
    """FILE lines: NAME NEEDS_SYNC BEGAN RAN RC OUTCOME GONE. OUTCOME:
    ended (returned within its limit of RAN s), killed (the limit's kill
    ended it: it waited where a signal reaches), stuck (still there
    after the kill: an uninterruptible wait). GONE: when a stuck one was
    no longer there, or "-"."""
    out = []
    must_wait = 0
    status_ok = None
    waited_ok = True
    ended_ok = True
    seen = 0
    for line in lines:
        f = line.rstrip("\n").split("\t")
        if len(f) < 7 or f[0] == "name":
            continue
        name, need, began, ran, rc, outcome, gone = f[:7]
        try:
            began, ran = float(began), float(ran)
        except ValueError:
            continue
        gone = None if gone in ("-", "") else float(gone)
        seen += 1
        rel = began - h0
        returned_in_hold = outcome == "ended" and began + ran <= h1
        if outcome == "ended":
            when = "during the hold" if returned_in_hold else "after the release (+%.1f s)" % (began + ran - h1)
            desc = "rc %s after %.1f s, %s" % (rc, ran, when)
        elif outcome == "killed":
            desc = "killed at its limit of %.0f s (a wait a signal ends)" % ran
        elif gone is not None:
            desc = "stuck at its limit of %.0f s; gone %.1f s after the release" % (ran, gone - h1)
        else:
            desc = "stuck at its limit of %.0f s; still there at the end" % ran
        out.append(("cmd_" + name, "began %.0f s into the hold: %s" % (rel, desc)))
        if name == "status" and began < h1:
            status_ok = returned_in_hold and rc == "0"
        if need == "1" and began < h1:
            must_wait += 1
            if returned_in_hold:
                waited_ok = False
            if outcome == "stuck" and (gone is None or gone > h1 + settle):
                ended_ok = False
    out.append(("cmd_count", str(seen)))
    out.append(("cmd_status_returned", "-" if status_ok is None else ("yes" if status_ok else "no")))
    out.append(("cmd_sync_waited", ("yes" if waited_ok else "no") if must_wait else "-"))
    out.append(("cmd_all_ended", ("yes" if ended_ok else "no") if must_wait else "-"))
    return out


# ---------------------------------------------------------------- a course that does not end

STUCK_LIST = 20
ZIL_KEYS = ("zil_commit_count", "zil_itx_copied_bytes", "zil_itx_needcopy_bytes", "zil_itx_indirect_bytes",
            "zil_itx_metaslab_normal_bytes", "zil_itx_metaslab_slog_bytes")


def proc_stat(text):
    """pid, comm, state and ppid of a /proc/PID/stat line. The command
    name is in parentheses and may hold spaces and parentheses itself,
    so it ends at the last ')'."""
    left, right = text.index("("), text.rindex(")")
    rest = text[right + 2:].split()
    return int(text[:left]), text[left + 1:right], rest[0], int(rest[1])


def _read(path, binary=False):
    try:
        with open(path, "rb") as f:
            data = f.read()
    except OSError:
        return None
    return data if binary else data.decode("utf-8", "replace")


def _tasks(proc):
    """Every task directory under PROC: each thread of a process that has
    a task/ directory, else the process itself."""
    for name in sorted(os.listdir(proc), key=lambda n: (len(n), n)):
        if not name.isdigit():
            continue
        tdir = os.path.join(proc, name, "task")
        try:
            tids = [t for t in os.listdir(tdir) if t.isdigit()]
        except OSError:
            tids = []
        if tids:
            for t in sorted(tids, key=int):
                yield os.path.join(tdir, t)
        else:
            yield os.path.join(proc, name)


def stuck(proc, pids=()):
    """The tasks in state D and the PIDS given, whatever their state, as
    dicts sorted by pid; a task that ended while being read is left out."""
    want = {int(p) for p in pids}
    seen, out = set(), []
    for base in _tasks(proc):
        text = _read(os.path.join(base, "stat"))
        if text is None:
            continue
        try:
            pid, comm, state, ppid = proc_stat(text)
        except (ValueError, IndexError):
            continue
        if pid in seen or (state != "D" and pid not in want):
            continue
        seen.add(pid)
        cmd = _read(os.path.join(base, "cmdline"), binary=True) or b""
        out.append({
            "pid": pid, "comm": comm, "state": state, "ppid": ppid,
            "wchan": (_read(os.path.join(base, "wchan")) or "").strip() or "-",
            "cmdline": cmd.replace(b"\0", b" ").decode("utf-8", "replace").strip() or "[%s]" % comm,
            "stack": _read(os.path.join(base, "stack")),
            "given": pid in want,
        })
    out.sort(key=lambda t: t["pid"])
    return out


def stuck_report(tasks):
    """The text of OUTFILE and the key/value pairs of `stuck`."""
    text = []
    for t in tasks:
        text.append("== pid %d ppid %d state %s comm %s wchan %s%s" % (
            t["pid"], t["ppid"], t["state"], t["comm"], t["wchan"], " (given)" if t["given"] else ""))
        text.append("cmdline: " + t["cmdline"])
        stack = t["stack"]
        text.append("stack:" if stack is not None else "stack: unreadable")
        if stack:
            text.extend(stack.rstrip("\n").split("\n"))
    d = [t for t in tasks if t["state"] == "D"]
    listed = " ".join("%s:%d@%s" % (t["comm"], t["pid"], t["wchan"]) for t in d[:STUCK_LIST])
    if len(d) > STUCK_LIST:
        listed += " and %d more" % (len(d) - STUCK_LIST)
    tree = " ".join("%d:%s:%s" % (t["pid"], t["comm"], t["state"]) for t in tasks if t["given"])
    pairs = [("stuck_d", str(len(d))), ("stuck_list", listed or "-"), ("stuck_tree", tree or "-")]
    return "\n".join(text) + ("\n" if text else ""), pairs


# ---------------------------------------------------------------- a read that does not end

FRAME = re.compile(r"\]\s+([A-Za-z0-9_.]+)\+0x")


def frames(stack, n=6):
    """The first N function names of a kernel stack, innermost first:
    "a<b<c"; "-" for none."""
    names = FRAME.findall(stack or "")
    return "<".join(names[:n]) or "-"


def reader_snapshot(proc, pid, t, since):
    """What the reader's tasks wait in, and every task in uninterruptible
    sleep: (text for the file, "state<TAB>wchan<TAB>frames<TAB>D tasks")."""
    mine = [x for x in stuck(proc, [pid]) if x["pid"] == int(pid)]
    tdir = os.path.join(proc, str(pid), "task")
    try:
        tids = sorted((x for x in os.listdir(tdir) if x.isdigit()), key=int)
    except OSError:
        tids = []
    tasks = []
    for tid in tids:
        text = _read(os.path.join(tdir, tid, "stat"))
        if text is None:
            continue
        try:
            _p, comm, state, _pp = proc_stat(text)
        except (ValueError, IndexError):
            continue
        tasks.append((int(tid), comm, state, (_read(os.path.join(tdir, tid, "wchan")) or "").strip() or "-",
                      _read(os.path.join(tdir, tid, "stack"))))
    if not tasks and mine:
        x = mine[0]
        tasks = [(x["pid"], x["comm"], x["state"], x["wchan"], x["stack"])]
    others = [x for x in stuck(proc) if x["pid"] != int(pid)]
    text = ["== at %.3f, the reader's log %.1f s without a new line" % (t, since)]
    for tid, comm, state, wchan, stack in tasks:
        text.append("== reader task %d (%s) state %s wchan %s" % (tid, comm, state, wchan))
        text.append(stack.rstrip("\n") if stack else "stack: unreadable")
    body, _pairs = stuck_report(others)
    text.append("== every other task in uninterruptible sleep: %d" % len(others))
    text.append(body.rstrip("\n"))
    # The reader's own task (the one that reads) is the first; with
    # threads, the first that is not sleeping in the interpreter.
    lead = next((x for x in tasks if x[2] == "D"), tasks[0] if tasks else None)
    d = " ".join("%s:%d@%s" % (x["comm"], x["pid"], x["wchan"]) for x in others[:8]) or "-"
    if lead is None:
        line = "-\t-\t-\t" + d
    else:
        line = "%s\t%s\t%s\t%s" % (lead[2], lead[3], frames(lead[4]), d)
    return "\n".join(text) + "\n", line


def watch_reader(proc, pid, log, stopfile, outdir, stall_s=2.0, every_s=30.0, most=30, tick=0.5,
                 clock=time.time, sleep=time.sleep):
    """The loop of `watchreader`; the count of snapshots written."""
    os.makedirs(outdir, exist_ok=True)
    dumps = 0
    stall = last = None
    with open(os.path.join(outdir, "reader-watch.tsv"), "a", buffering=1) as out:
        while not os.path.exists(stopfile) and _read(os.path.join(proc, str(pid), "stat")) is not None:
            try:
                mt = os.stat(log).st_mtime
            except OSError:
                mt = None
            t = clock()
            if mt is not None and t - mt >= stall_s and dumps < most and (stall != mt or t - last >= every_s):
                dumps += 1
                text, line = reader_snapshot(proc, pid, t, t - mt)
                with open(os.path.join(outdir, "reader-stall-%02d.txt" % dumps), "w") as f:
                    f.write(text)
                out.write("%.3f\t%.3f\t%.1f\t%s\n" % (t, mt, t - mt, line))
                stall, last = mt, t
            sleep(tick)
    return dumps


def readerwatch(lines, h0, h1):
    """The stalls `watch_reader` saw that began in [h0, h1]: one per log
    time; the first one's wait in words."""
    stalls = {}
    for line in lines:
        f = line.rstrip("\n").split("\t")
        if len(f) < 7:
            continue
        try:
            t, mt, since = float(f[0]), float(f[1]), float(f[2])
        except ValueError:
            continue
        if not h0 <= mt <= h1:
            continue
        s = stalls.setdefault(mt, {"first": (t, f[3], f[4], f[5], f[6]), "since": since, "n": 0})
        s["since"] = max(s["since"], since)
        s["n"] += 1
    out = [("reader_stalls", str(len(stalls)))]
    if stalls:
        mt = min(stalls)
        s = stalls[mt]
        _t, state, wchan, fr, d = s["first"]
        out.append(("reader_stall_first", "began %.1f s into the hold, seen for %.0f s (%d snapshots): "
                    "state %s, wchan %s, stack %s; in D besides: %s" % (
                        mt - h0, s["since"], s["n"], state, wchan, fr, d)))
        longest = max(stalls.values(), key=lambda x: x["since"])
        out.append(("reader_stall_longest_seen_s", fmt(longest["since"])))
    else:
        out.append(("reader_stall_first", "-"))
        out.append(("reader_stall_longest_seen_s", "-"))
    return out


# ---------------------------------------------------------------- the pins

def _num(v):
    try:
        return float(v)
    except (TypeError, ValueError):
        return None


def pin_app(k):
    n = _num(k.get("app_errors"))
    if n is None:
        return False, "no measurement: app_errors"
    return n == 0, "application errors: %s (%s)" % (k["app_errors"], k.get("first_error", "-"))


def pin_pool(k):
    for key in ("pool_errors_max", "pool_errors_after", "pool_state_after"):
        if key not in k:
            return False, "no measurement: " + key
    ok = k["pool_errors_max"] == "0" and k["pool_errors_after"] == "0" and k["pool_state_after"] == "ONLINE"
    return ok, "pool errors during %s, after %s, state after %s" % (
        k["pool_errors_max"], k["pool_errors_after"], k["pool_state_after"])


def pin_resume(k):
    r = _num(k.get("resume_s"))
    if r is None:
        return False, "no measurement: resume_s (%s)" % k.get("resume_s", "missing")
    # pgbench reports progress every 5 s, so the first interval with
    # work in it ends within this many seconds of the release.
    return r <= 60, "work resumed within %.1f s of the release (from the 5 s progress grid)" % r


def pin_reads(k, gap_max=10.0):
    for key in ("reads_n", "reads_errors", "reads_gap_s", "dev_reads"):
        if _num(k.get(key)) is None:
            return False, "no measurement: " + key
    n, e, g, d = (_num(k[x]) for x in ("reads_n", "reads_errors", "reads_gap_s", "dev_reads"))
    ok = n > 0 and e == 0 and g <= gap_max and d > 0
    return ok, "%d reads ended in the hold, %d errors, longest gap %.1f s (at most %.0f), %d reads reached the device" % (
        n, e, g, gap_max, d)


def pin_nostall(k):
    """That the watcher saw no read stall (no read without an end for
    its STALL_S) in the window. Not a pin of the main course, where
    pin2_reads judges the reads themselves; the control of the watcher."""
    n = _num(k.get("reader_stalls"))
    if n is None:
        return False, "no measurement: reader_stalls (%s)" % k.get("reader_stalls", "missing")
    return n == 0, "stalls the watcher saw: %d (%s)" % (n, k.get("reader_stall_first", "-"))


def pin_param(k):
    v = k.get("failmode")
    if v is None:
        return False, "no measurement: failmode"
    ok = v == "wait"
    return ok, "zfs_deadman_failmode reads %r" % v


def pin_nocommit(k):
    n = _num(k.get("txgs_committed"))
    if n is None:
        return False, "no measurement: txgs_committed"
    return n == 0, "groups committed while the writes were held: %d (%s)" % (n, k.get("txgs_committed_list", "-"))


def pin_status(k):
    v = k.get("cmd_status_returned")
    return v == "yes", "zpool status during the hold returned: %s" % v


def pin_waited(k):
    v = k.get("cmd_sync_waited")
    return v == "yes", "every command that needs a group's sync waited for the release: %s" % v


def pin_ended(k):
    v = k.get("cmd_all_ended")
    return v == "yes", "every waiting command ended within 120 s of the release: %s" % v


def pin_limit(k):
    """That a course ended within its limit. It fails only when the limit
    ended the course as it should: status 124, none of the course's
    tasks left (none of the planted one's sleeps uninterruptibly), and
    the evidence written. A course stopped any other way, or a key
    missing, passes, so that the control of the limit cannot be caught
    by a missing measurement."""
    rc, left, ev = k.get("rc"), _num(k.get("left")), _num(k.get("evidence"))
    if rc != "124":
        return True, "the course ended by itself, status %s" % rc
    if left is None or ev is None:
        return True, "cut at its limit, but no measurement: left %s, evidence %s" % (
            k.get("left"), k.get("evidence"))
    if left != 0 or ev <= 0:
        return True, "cut at its limit, but %d of its tasks were left and %d evidence files written" % (left, ev)
    return False, "cut at its limit (status 124), no task of it left, %d evidence files written" % ev


PINS = {
    "app": pin_app, "pool": pin_pool, "resume": pin_resume, "reads": pin_reads,
    "param": pin_param, "nocommit": pin_nocommit, "status": pin_status,
    "waited": pin_waited, "ended": pin_ended, "limit": pin_limit, "nostall": pin_nostall,
}


def load(path, prefix):
    k = {}
    with open(path) as f:
        for line in f:
            key, _, v = line.rstrip("\n").partition("\t")
            if key.startswith(prefix):
                k[key[len(prefix):]] = v
    return k


def judge(path, prefix, pin):
    ok, why = PINS[pin](load(path, prefix))
    return ("PASS: " if ok else "FAIL: ") + why


def control(path, prefix, pin):
    ok, why = PINS[pin](load(path, prefix))
    if not ok and why.startswith("no measurement"):
        return "MISSED: the pin failed for want of a measurement, not on the fault: " + why
    return ("MISSED: " if ok else "CAUGHT: ") + why


def emit(pairs, prefix=""):
    for k, v in pairs:
        print("%s%s\t%s" % (prefix, k, v))


def main(argv):
    if len(argv) < 2:
        print(__doc__, file=sys.stderr)
        return 64
    cmd, a = argv[1], argv[2:]
    if cmd == "reader":
        reader(a[0], a[1], a[2], *(float(x) for x in a[3:4]), *(int(x) for x in a[4:5]))
    elif cmd == "filler":
        filler(a[0], a[1], a[2], *(int(x) for x in a[3:6]), *(float(x) for x in a[6:7]))
    elif cmd == "age":
        print(age(a[0], int(a[1]), int(a[2]), *(int(x) for x in a[3:4])))
    elif cmd == "verify":
        print(verify(a[0], *(int(x) for x in a[1:2])))
    elif cmd == "reads":
        with open(a[0]) as f:
            emit(reads(f, float(a[1]), float(a[2]), *(float(x) for x in a[3:4])), "reads_")
    elif cmd == "filled":
        with open(a[0]) as f:
            emit(filled(f, float(a[1])), "fill_")
    elif cmd == "pgbench":
        server = []
        if len(a) > 6 and os.path.exists(a[6]):
            with open(a[6], errors="replace") as f:
                server = f.readlines()
        with open(a[0], errors="replace") as f:
            emit(pgbench(f, a[1], *(float(x) for x in a[2:6]), server), "pg_")
    elif cmd == "timeline":
        with open(a[0], errors="replace") as f:
            emit(timeline(f.read(), float(a[1]), float(a[2]), *(float(x) for x in a[3:4])))
    elif cmd == "groups":
        h0, h1 = float(a[1]), float(a[2])
        with open(a[0], errors="replace") as f:
            gs, lost, _marks, disc, fl = groups(f, h0, h1, *(int(x) for x in a[4:5]))
        with open(a[3], "w") as f:
            for row in group_rows(gs):
                f.write(row + "\n")
        emit(group_summary(gs, h0, h1, lost, disc, fl), "groups_")
    elif cmd == "cost":
        h0, h1 = float(a[3]), float(a[4])
        with open(a[0], errors="replace") as f:
            off = trace_offset(f)
        with open(a[0], errors="replace") as f:
            gs = groups(f, h0, h1, *(int(x) for x in a[6:7]))[0]
        with open(a[1], errors="replace") as f:
            tl = f.read()
        rows = txg_hist(tl)
        zils = []
        if os.path.exists(a[2]):
            with open(a[2], errors="replace") as f:
                zils = zil_samples(f)
        if not zils:
            zils = zil_from_timeline(tl)
        joined = cost(gs, off, rows, zils)
        with open(a[5], "w") as f:
            for row in cost_rows(joined):
                f.write(row + "\n")
        emit(cost_summary(joined, zils, h0, h1), "cost_")
    elif cmd == "zilsampler":
        print(zil_sampler(a[0], a[1], a[2], *(float(x) for x in a[3:4])))
    elif cmd == "watchreader":
        print(watch_reader(a[0], int(a[1]), a[2], a[3], a[4], *(float(x) for x in a[5:7]),
                           *(int(x) for x in a[7:8])))
    elif cmd == "readerwatch":
        with open(a[0]) as f:
            emit(readerwatch(f, float(a[1]), float(a[2])))
    elif cmd == "cmds":
        with open(a[0]) as f:
            emit(cmds(f, float(a[1]), float(a[2])))
    elif cmd == "status":
        with open(a[0], errors="replace") as f:
            st, vdevs = status(f)
        print("state\t%s" % st)
        print("errors\t%d" % max([max(v[2], v[3], v[4]) for v in vdevs] or [0]))
        print("slow\t%d" % max([v[5] for v in vdevs] or [0]))
        print("vdevs\t%s" % (" ".join("%s=%s" % (v[0], v[1]) for v in vdevs) or "-"))
    elif cmd == "judge":
        print(judge(a[0], a[1], a[2]))
    elif cmd == "control":
        print(control(a[0], a[1], a[2]))
    elif cmd == "stuck":
        text, pairs = stuck_report(stuck(a[0], a[2:]))
        with open(a[1], "w") as f:
            f.write(text)
        emit(pairs)
    else:
        print("unknown command: " + cmd, file=sys.stderr)
        return 64
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
