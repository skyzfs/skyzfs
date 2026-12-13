#!/usr/bin/env python3
"""The cache rig's course chydl (M3.7, the foreground during hydration;
docs/skyzfs-m3-notes.md, "M3.7: as built (PR 1 ...)", "Below the
foreground", and "What testing's rigs must build for M3.7": "A
foreground-latency course during hydration" and "The held-max figure").

Usage: cache_hydl_check.py NAME DIR LOG BASE DEV_BYTES
       cache_hydl_check.py --load DEV OUT SECONDS HOT_MB MISS_MS CHUNK...
       cache_hydl_check.py --blocks IMAGE OUT CHUNK...

Called by cache_check.py (the cache rig's CUT_CHECK) for chydl. What the
course recorded is in DIR/h (cache-hydl-record.sh says each file); the
course's head and the base's line are cache_hydm_check.py's. A file the
course should have left and did not is ERROR; a status key a pin reads
that is not there is WAITING.

`--load` is the course's load on a device, by O_DIRECT: the hot chunks 1
to HOT_MB read once (the warm read, not measured), then for SECONDS 4 KiB
requests at random blocks of them, seven reads to three writes of random
bytes, and every MISS_MS ms a read of block 0 of the next CHUNK. OUT:
`window T0 T1` (ms since the epoch), `warm MS`, for each kind R and W
`KIND COUNT P50 P99 MAX` (microseconds), for each miss `M CHUNK AT LAT
SHA256` (AT the ms since the epoch it was asked, LAT its microseconds, the
digest of the 4 KiB read), and `end ok` or `end WHY`; exit 1 where a
request failed. `--blocks` writes `CHUNK SHA256` of block 0 of each CHUNK
of IMAGE.

The lines (R = ext4_l_MODE, MODE none, def, high: no --hydrate, the
default rate, HL_RATE_HIGH):
- hooks: WAITING where the help offers no --hydrate, and no other line.
- ext4_base: node B's image of head was read whole; ERROR otherwise.
- R_round: ERROR for each round not begun.
- R_planted: no serve said a plant's line. ERROR otherwise.
- R_load: the load ended by itself (0); FAILED where a request failed (1)
  or the load was not done at its limit (124: a request not answered);
  ERROR otherwise.
- R_idle (none): the serve without --hydrate says cache_hydrate idle in
  every poll and at the end, cache_hydrate_fetched 0. FAILED otherwise.
- R_misses: every miss read the 4 KiB head holds there (ext4-miss-base.tsv);
  FAILED otherwise. With --hydrate, at least one miss was asked while the
  walk went on and had not reached it: the poll before it and the poll
  after it say running (or held, or waiting), and the poll after it has
  fewer blocks local than the miss's block (the walk goes from block 0,
  and every block below its cursor is local): ERROR where none was (the
  case not reached). The misses' latencies are said.
- R_tails (INFO): the load's reads and writes, count, p50, p99, max, and
  the misses' p50 and max.
- R_walk (INFO, def and high): the walk's own rate, the blocks local over
  the polls while it ran, against cache_hydrate_rate; when it was
  promoted.
- R_held (INFO): cache_writes_held_max at the end of the serve.
- held_max: cache_writes_held_max with --hydrate (def, high) is not above
  the figure without it (none), same load, same job: the walk holds no
  write the foreground would not have held (G2). FAILED otherwise. Where
  no round held a write the detail says the reserve was not reached on
  this rig.
- tails (INFO): each round's read and write p50 and p99 against none's.
- course_PIN, rig_error: as cache_hydm_check.py's.

The tails are measurements only: two runners differ by more than most
effects, and the walk's rate here is MinIO's on the runner.

EXPECTED is each line's verdict on a working daemon
(test_cache_hydl_check.py holds a working course to it). No plant of this
build (promote-map-first, hydrate-evicts, hydrate-overwrites) changes what
these pins read: the course has no control, and each pin's fault is
planted in its tests.

Exit 1: a line FAILED. Exit 2: a line ERROR, none FAILED. Exit 0
otherwise.
"""
import hashlib
import mmap
import os
import random
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import cache_check as cc  # noqa: E402
import cache_hyd_check as hc  # noqa: E402
import cache_hydm_check as mc  # noqa: E402

RigError = cc.RigError
Missing = hc.Missing
number = hc.number
CHUNK = hc.CHUNK
BLOCK = hc.BLOCK
BLOCKS = hc.BLOCKS

COURSES = {'chydl': 'latency'}
MODES = ('none', 'def', 'high')
WALKING = ('running', 'held', 'waiting')
# The load's share of reads, and its seed (the same requests each round).
READS = 0.7
SEED = 2712
EXPECTED = {
    'ext4_base': 'ok',
    **{f'ext4_l_{m}_{p}': 'ok' for m in MODES for p in ('planted', 'load', 'misses')},
    **{f'ext4_l_{m}_{p}': 'INFO' for m in MODES for p in ('tails', 'held')},
    'ext4_l_none_idle': 'ok',
    **{f'ext4_l_{m}_walk': 'INFO' for m in ('def', 'high')},
    'held_max': 'ok',
    'tails': 'INFO',
}


# --- The load. ---

def pct(s, q):
    return s[min(len(s) - 1, int(q * len(s)))] if s else 0


def load(dev, out, seconds, hot_mb, miss_ms, misses, direct=True):
    """DEV -> OUT, as the module's documentation says."""
    lines, lat, status = [], {'R': [], 'W': []}, 'ok'
    rng = random.Random(SEED)
    try:
        fd = os.open(dev, os.O_RDWR | (os.O_DIRECT if direct else 0))
    except OSError as e:
        fd, status = None, f'error open: {e}'
    if fd is not None:
        try:
            status = run_load(fd, lines, lat, rng, seconds, hot_mb, miss_ms, misses)
        finally:
            os.close(fd)
    for k in ('R', 'W'):
        s = sorted(lat[k])
        lines.append(f'{k}\t{len(s)}\t{pct(s, 0.5)}\t{pct(s, 0.99)}\t{s[-1] if s else 0}')
    lines.append(f'end\t{status}')
    with open(out, 'w') as fh:
        fh.write(''.join(ln + '\n' for ln in lines))
    return 0 if status == 'ok' else 1


def run_load(fd, lines, lat, rng, seconds, hot_mb, miss_ms, misses):
    """The warm read, then the requests and the misses -> `ok` or why not."""
    buf = mmap.mmap(-1, CHUNK)
    view = memoryview(buf)
    wbuf = mmap.mmap(-1, BLOCK)
    try:
        t = time.monotonic()
        for c in range(1, hot_mb + 1):
            os.preadv(fd, [view], c * CHUNK)
        lines.append(f'warm\t{int((time.monotonic() - t) * 1000)}')
        hot = hot_mb * BLOCKS
        t0, w0 = time.monotonic(), int(time.time() * 1000)
        nxt, mi = t0 + miss_ms / 1000, 0
        while time.monotonic() - t0 < seconds:
            if mi < len(misses) and time.monotonic() >= nxt:
                c = misses[mi]
                mi += 1
                nxt += miss_ms / 1000
                at = int(time.time() * 1000)
                s = time.perf_counter()
                got = os.preadv(fd, [view[:BLOCK]], c * CHUNK)
                e = time.perf_counter()
                if got != BLOCK:
                    return f'error miss {c}: {got} bytes of {BLOCK}'
                lines.append(f'M\t{c}\t{at}\t{int((e - s) * 1e6)}\t{hashlib.sha256(buf[:BLOCK]).hexdigest()}')
                continue
            b = BLOCKS + rng.randrange(hot)
            if rng.random() < READS:
                s = time.perf_counter()
                got = os.preadv(fd, [view[:BLOCK]], b * BLOCK)
                kind = 'R'
            else:
                wbuf[:] = rng.randbytes(BLOCK)
                s = time.perf_counter()
                got = os.pwritev(fd, [wbuf], b * BLOCK)
                kind = 'W'
            e = time.perf_counter()
            if got != BLOCK:
                return f'error {kind} at block {b}: {got} bytes of {BLOCK}'
            lat[kind].append(int((e - s) * 1e6))
        lines.insert(0, f'window\t{w0}\t{int(time.time() * 1000)}')
    except OSError as e:
        return f'error {e}'
    return 'ok'


def blocks(image, out, chunks):
    with open(image, 'rb') as fh, open(out, 'w') as o:
        for c in chunks:
            fh.seek(c * CHUNK)
            b = fh.read(BLOCK)
            if len(b) != BLOCK:
                raise SystemExit(f'chunk {c}: {len(b)} bytes')
            o.write(f'{c}\t{hashlib.sha256(b).hexdigest()}\n')
    return 0


# --- What the load left. ---

class Load:
    """R-load.tsv: the window, the kinds' figures, the misses, the end."""

    def __init__(self, text, what):
        self.window, self.kinds, self.misses, self.end, self.warm = None, {}, [], None, None
        for ln in text.splitlines():
            p = ln.split('\t')
            if p[0] == 'window' and len(p) == 3 and p[1].isdigit() and p[2].isdigit():
                self.window = (int(p[1]), int(p[2]))
            elif p[0] == 'warm' and len(p) == 2 and p[1].isdigit():
                self.warm = int(p[1])
            elif p[0] in ('R', 'W') and len(p) == 5 and all(x.isdigit() for x in p[1:]):
                self.kinds[p[0]] = tuple(int(x) for x in p[1:])
            elif p[0] == 'M' and len(p) == 5 and all(x.isdigit() for x in p[1:4]):
                self.misses.append((int(p[1]), int(p[2]), int(p[3]), p[4]))
            elif p[0] == 'end' and len(p) == 2:
                self.end = p[1]
            else:
                raise RigError(f'{what}: a line that is not the load\'s: {ln[:120]!r}')
        if self.end is None:
            raise RigError(f'{what}: no end line (the load did not end)')


def the_load(f, label):
    return Load(f.need(f'{label}-load.tsv'), f'{label}-load.tsv')


def judge_load(f, label):
    rc = mc.rc_of(f, f'{label}-load.rc')
    if rc == '124':
        return 'FAILED', 'the load was not done at its limit: a request on the device was not answered'
    ld = the_load(f, label)
    if rc == '1':
        return 'FAILED', f'a request of the load failed: {ld.end}'
    if rc != '0' or ld.end != 'ok' or ld.window is None:
        raise Missing(f'the load ended {rc} ({ld.end}): {cc.flat(f.text(f"{label}-load.err") or "")[:160]}')
    n = ld.kinds.get('R', (0,))[0] + ld.kinds.get('W', (0,))[0]
    if n == 0:
        raise Missing('the load made no request')
    return 'ok', f'{n} requests and {len(ld.misses)} misses in {(ld.window[1] - ld.window[0]) / 1000:.1f} s'


def miss_base(f):
    out = {}
    for ln in f.need('ext4-miss-base.tsv').splitlines():
        p = ln.split('\t')
        if len(p) != 2 or not p[0].isdigit():
            raise RigError(f'ext4-miss-base.tsv: {ln!r}')
        out[int(p[0])] = p[1]
    return out


def around(rows, at, done):
    """The poll at or before AT and the first at or after DONE (ms)."""
    before = [r for r in rows if number(r.get('ms')) is not None and int(r['ms']) <= at]
    after = [r for r in rows if number(r.get('ms')) is not None and int(r['ms']) >= done]
    return (before[-1] if before else None), (after[0] if after else None)


def judge_misses(f, label, mode):
    ld = the_load(f, label)
    if not ld.misses:
        raise Missing('the load asked no miss')
    base = miss_base(f)
    wrong = [f'{c}' for c, _, _, sha in ld.misses if base.get(c) != sha]
    if wrong:
        return 'FAILED', (f'{len(wrong)} of {len(ld.misses)} misses did not read head\'s bytes (chunks '
                          f'{" ".join(wrong[:12])})')
    lats = sorted(lat for _, _, lat, _ in ld.misses)
    said = f'{len(lats)} misses, each head\'s, p50 {pct(lats, 0.5)} us, max {lats[-1]} us'
    if mode == 'none':
        return 'ok', said
    rows = f.polls(label)
    hc.words_of(rows, f'{label}-polls.tsv')
    during = []
    for c, at, lat, _ in ld.misses:
        b, a = around(rows, at, at + (lat + 999) // 1000)
        if b is None or a is None or b.get('cache_hydrate') not in WALKING or a.get('cache_hydrate') not in WALKING:
            continue
        local = number(a.get('cache_hydrated'))
        if local is not None and local < c * BLOCKS:
            during.append(lat)
    if not during:
        raise Missing(f'no miss was asked while the walk went on ahead of it ({said}): the case was not reached')
    during.sort()
    return 'ok', (f'{said}; {len(during)} asked while the walk went on and before it reached them, each answered, '
                  f'p50 {pct(during, 0.5)} us, max {during[-1]} us')


def judge_tails(f, label):
    ld = the_load(f, label)
    r, w = ld.kinds.get('R', (0, 0, 0, 0)), ld.kinds.get('W', (0, 0, 0, 0))
    lats = sorted(lat for _, _, lat, _ in ld.misses)
    return 'INFO', (f'reads {r[0]}: p50 {r[1]} us, p99 {r[2]} us, max {r[3]} us; writes {w[0]}: p50 {w[1]} us, '
                    f'p99 {w[2]} us, max {w[3]} us; misses {len(lats)}: p50 {pct(lats, 0.5)} us, '
                    f'max {lats[-1] if lats else 0} us; warm read {ld.warm} ms')


def judge_idle(f, label):
    rows = f.polls(label)
    words = hc.words_of(rows, f'{label}-polls.tsv')
    end = f.status(f'{label}-end.txt')
    word = hc.key(end, 'cache_hydrate', f'{label}-end.txt')
    fetched = hc.nkey(end, 'cache_hydrate_fetched', f'{label}-end.txt')
    odd = sorted({w for w in words + [word] if w != 'idle'})
    if odd or fetched:
        return 'FAILED', (f'a serve without --hydrate said cache_hydrate {" ".join(odd) or "idle"}, '
                          f'cache_hydrate_fetched {fetched}')
    return 'ok', f'cache_hydrate idle in {len(rows)} polls and at the end, nothing fetched by a walk'


def judge_walk(f, label):
    rows = f.polls(label)
    hc.words_of(rows, f'{label}-polls.tsv')
    end = f.status(f'{label}-end.txt')
    rate = hc.nkey(end, 'cache_hydrate_rate', f'{label}-end.txt')
    run = [r for r in rows if r.get('cache_hydrate') in WALKING and number(r.get('cache_hydrated')) is not None]
    prom = [r for r in rows if r.get('cache_hydrate') == 'promoted']
    said = [f'cache_hydrate_rate {rate / (1 << 20):.0f} MiB/s']
    if len(run) >= 2:
        ms = int(run[-1]['ms']) - int(run[0]['ms'])
        got = (int(run[-1]['cache_hydrated']) - int(run[0]['cache_hydrated'])) * BLOCK
        if ms > 0:
            said.append(f'the walk made {got / (1 << 20) * 1000 / ms:.1f} MiB/s over {ms / 1000:.1f} s of polls '
                        'that said it ran')
    else:
        said.append(f'{len(run)} polls said it ran: no rate of its own')
    if prom:
        said.append(f'promoted {(int(prom[0]["ms"]) - int(rows[0]["ms"])) / 1000:.1f} s after the first poll')
    else:
        said.append(f'not promoted in {len(rows)} polls')
    return 'INFO', '; '.join(said)


def held_of(f, label):
    st = f.status(f'{label}-end.txt')
    return hc.nkey(st, 'cache_writes_held_max', f'{label}-end.txt')


def judge_held_max(f):
    held = {m: held_of(f, f'ext4-l-{m}') for m in MODES}
    said = ', '.join(f'{m} {held[m]}' for m in MODES)
    over = [m for m in ('def', 'high') if held[m] > held['none']]
    if over:
        return 'FAILED', f'cache_writes_held_max with --hydrate above the figure without it ({said})'
    if not any(held.values()):
        return 'ok', (f'cache_writes_held_max {said}: no write was held in any round, the reserve was not reached on '
                      'this rig')
    return 'ok', f'cache_writes_held_max {said}: not higher with --hydrate'


def judge_tails_all(f):
    figs = {}
    for m in MODES:
        try:
            figs[m] = the_load(f, f'ext4-l-{m}').kinds
        except (Missing, RigError):
            continue
    if 'none' not in figs:
        return 'INFO', 'no load without --hydrate to compare with'
    out = []
    for m in ('def', 'high'):
        if m not in figs:
            continue
        for k, what in (('R', 'reads'), ('W', 'writes')):
            a, b = figs['none'].get(k), figs[m].get(k)
            if a and b and a[1] and a[2]:
                out.append(f'{m} {what} p50 {b[1] / a[1]:.2f}x, p99 {b[2] / a[2]:.2f}x')
    return 'INFO', ('against none: ' + '; '.join(out)) if out else 'no figures to compare'


def round_l(f, mode):
    label = f'ext4-l-{mode}'
    r = hc.Round(label)
    r.put('planted', lambda: hc.judge_planted(f, [f'{label}-s.log'], None))
    r.put('load', lambda: judge_load(f, label))
    if mode == 'none':
        r.put('idle', lambda: judge_idle(f, label))
    r.put('misses', lambda: judge_misses(f, label, mode))
    r.put('tails', lambda: judge_tails(f, label))
    if mode != 'none':
        r.put('walk', lambda: judge_walk(f, label))
    r.put('held', lambda: ('INFO', f'cache_writes_held_max {held_of(f, label)}'))
    return r


def judge(name, rdir, size, rep):
    f = hc.Facts(rdir)
    if not mc.course_head(f, COURSES[name], rep):
        return
    base = mc.phase_base(f, 'ext4', size, rep, {})
    ready = True
    for m in MODES:
        label = f'ext4-l-{m}'
        if not mc.round_ready(f, label, base, rep):
            ready = False
            continue
        mc.put_round(rep, round_l(f, m))
    if ready:
        r = hc.Round('x')
        r.put('held_max', lambda: judge_held_max(f))
        r.put('tails', lambda: judge_tails_all(f))
        for k, v, d in r.lines:
            rep.put(k, v, d)
    mc.finish(f, rep)


def main(argv=None):
    argv = sys.argv if argv is None else argv
    if len(argv) >= 8 and argv[1] == '--load' and all(a.isdigit() for a in argv[4:]):
        return load(argv[2], argv[3], int(argv[4]), int(argv[5]), int(argv[6]), [int(a) for a in argv[7:]])
    if len(argv) >= 4 and argv[1] == '--blocks' and all(a.isdigit() for a in argv[4:]):
        return blocks(argv[2], argv[3], [int(a) for a in argv[4:]])
    return mc.main_of(COURSES, judge, __doc__, argv)


if __name__ == '__main__':
    sys.exit(main())
