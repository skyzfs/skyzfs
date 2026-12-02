#!/usr/bin/env python3
"""The judge of N1 (M3): does every GET from MinIO behind
`minio.sh delay MS` take at least MS, and nothing else on the runner?

    python3 -I tests/bench/store_delay_check.py --delay-ms 10 --count 20 \\
        --before before.txt --half half.txt --delayed delayed.txt \\
        --after after.txt [--summary summary.md]

Each file is `minio.sh probe` output: one line per transfer, `KIND
connect pretransfer starttransfer total bytes code connects` (times in
seconds), COUNT transfers of each kind. A transfer's wait is
starttransfer - pretransfer: from the request about to go to the first
byte of the answer. The phases are MinIO with no delay, with MS // 2
(the control's), with MS, and with no delay again.

Lines (one per line on stdout, then the summary's table):
- pin_every_get_waits (delayed): every GET of MinIO, on a new connection
  and on a kept one, small and large, waited at least MS.
- pin_delay_not_doubled (delayed): the kept connection's median wait,
  without the GET that opened it, is under 1.5 x MS: the delay is
  applied once and not twice or more. A new connection is not held to
  it: docker's port proxy opens its own connection to MinIO, which pays
  the delay too (about 2 x MS), and so does the kept series' first GET.
- pin_host_not_delayed (delayed): the host's server, not MinIO, waited
  under MS/2 at the median: the delay is MinIO's alone.
- pin_removed (after): MinIO's median wait is under MS/2 once the delay
  is taken off.
- ctl_half_delay (half): the first pin's rule applied to MinIO at MS // 2
  must fail (CAUGHT): it shows that the rule measures the delay's size
  and not only that there is one. Its words count the GETs under MS of
  each kind: on a new connection MS // 2 is paid twice, about MS, so it
  is the kept connection that is under MS.
- premise_*: what the run needs to say anything; any that does not
  hold is the rig's own error (exit 2): every transfer answered 200
  with its size, COUNT transfers of each kind in each phase, each kept
  series opened exactly one connection, MinIO with no delay faster than
  MS/2 at the median, and the half phase delayed: its kept connection's
  median (without the GET that opened it) at least MS // 2, so the
  control ran against a delay and not against none. The store being
  fast with no delay also shows that the first pin's rule rejects a
  store with no delay: under MS/2 at the median, some GET waited under
  MS. COUNT must be at least 3, so that a kept series has GETs besides
  the one that opened it.
- obs_*: medians and the most of each kind in each phase, and the large
  GET's MiB/s; measurements, not judged.

Exit 0: every pin holds and the control is caught. Exit 1: a pin fails
or the control is SAME. Exit 2: a premise does not hold, or an argument
or a file cannot be used.
"""
import argparse
import math
import statistics
import sys

KINDS = ('small', 'small-reuse', 'large', 'host')
STORE = ('small', 'small-reuse', 'large')
SIZES = {'small': 4096, 'small-reuse': 4096, 'large': 4 << 20, 'host': 4096}
PHASES = ('before', 'half', 'delayed', 'after')


def parse(text):
    """`minio.sh probe` output -> {kind: [transfer]}; a line that is not
    one is a ValueError."""
    out = {k: [] for k in KINDS}
    for n, line in enumerate(text.splitlines(), 1):
        if not line.strip():
            continue
        f = line.split()
        if len(f) != 8 or f[0] not in out:
            raise ValueError(f'line {n} is not a probe line: {line!r}')
        try:
            c, p, s, t = (float(x) for x in f[1:5])
            size, code, conns = int(f[5]), int(f[6]), int(f[7])
        except ValueError:
            raise ValueError(f'line {n} has a field that is not a number: {line!r}') from None
        if not all(math.isfinite(x) and x >= 0 for x in (c, p, s, t)):
            raise ValueError(f'line {n} has a time that is not a finite count of seconds: {line!r}')
        out[f[0]].append({'connect': c, 'pretransfer': p, 'start': s, 'total': t, 'bytes': size,
                          'code': code, 'connects': conns, 'wait_ms': (s - p) * 1000})
    return out


def premises(phases, n):
    """-> [(name, ok, words)] for what the run needs."""
    bad_code, short = [], []
    for ph, kinds in phases.items():
        for k, ts in kinds.items():
            for i, t in enumerate(ts):
                if t['code'] != 200:
                    bad_code.append(f'{ph} {k} #{i + 1} answered {t["code"]}')
                elif t['bytes'] != SIZES[k]:
                    short.append(f'{ph} {k} #{i + 1} had {t["bytes"]} bytes, not {SIZES[k]}')
    count = [f'{ph} {k}: {len(ts)}' for ph, kinds in phases.items() for k, ts in kinds.items() if len(ts) != n]
    reuse = [f'{ph}: {sum(t["connects"] for t in kinds["small-reuse"])} connects'
             for ph, kinds in phases.items() if sum(t['connects'] for t in kinds['small-reuse']) != 1]
    return [('premise_answers', not bad_code and not short, '; '.join((bad_code + short)[:4]) or 'all 200, whole'),
            ('premise_counts', not count, '; '.join(count) or f'{n} of each kind in each phase'),
            ('premise_reuse', not reuse, '; '.join(reuse) or 'one connect for each kept series')]


def every_get_waits(kinds, ms):
    """-> (ok, words): every GET of MinIO waited at least MS."""
    short = [(k, i, t['wait_ms']) for k in STORE for i, t in enumerate(kinds[k]) if t['wait_ms'] < ms]
    least = min((t['wait_ms'] for k in STORE for t in kinds[k]), default=None)
    if least is None:
        return False, 'no GET of MinIO'
    if short:
        k, i, w = min(short, key=lambda x: x[2])
        return False, f'{len(short)} GET(s) waited under {ms} ms, the least {k} #{i + 1} at {w:.2f} ms'
    return True, f'the least of {sum(len(kinds[k]) for k in STORE)} waited {least:.2f} ms'


def median(kinds, which):
    ws = [t['wait_ms'] for k in which for t in kinds[k]]
    return statistics.median(ws) if ws else None


def kept_median(kinds):
    """The kept series' median wait without the GET that opened the
    connection (it pays the connect: about 2 x the delay)."""
    ws = [t['wait_ms'] for t in kinds['small-reuse'] if t['connects'] == 0]
    return statistics.median(ws) if ws else None


def judge(phases, ms, n):
    """phases {'before', 'half', 'delayed', 'after'} -> (rows, exit code);
    a row is (name, value, words)."""
    rows = [(name, 'HOLDS' if ok else 'DOES NOT HOLD', words) for name, ok, words in premises(phases, n)]
    base = median(phases['before'], STORE)
    slow = base is None or base >= ms / 2
    rows.append(('premise_store_fast', 'DOES NOT HOLD' if slow else 'HOLDS',
                 'no GET of MinIO' if base is None else f'median {base:.2f} ms with no delay, against {ms / 2:g}'))
    half = kept_median(phases['half'])
    rows.append(('premise_half_delayed', 'HOLDS' if half is not None and half >= ms // 2 else 'DOES NOT HOLD',
                 'no kept GET' if half is None else
                 f'kept connection median {half:.2f} ms at {ms // 2} ms, against {ms // 2}'))
    ok, words = every_get_waits(phases['delayed'], ms)
    rows.append(('pin_every_get_waits', 'PASS' if ok else 'FAIL', words))
    kept = kept_median(phases['delayed'])
    rows.append(('pin_delay_not_doubled', 'PASS' if kept is not None and kept < 1.5 * ms else 'FAIL',
                 'no kept GET' if kept is None else f'kept connection median {kept:.2f} ms, against {1.5 * ms:g}'))
    host = median(phases['delayed'], ('host',))
    rows.append(('pin_host_not_delayed', 'PASS' if host is not None and host < ms / 2 else 'FAIL',
                 'no transfer' if host is None else f'median {host:.2f} ms, against {ms / 2:g}'))
    after = median(phases['after'], STORE)
    rows.append(('pin_removed', 'PASS' if after is not None and after < ms / 2 else 'FAIL',
                 'no GET of MinIO' if after is None else f'median {after:.2f} ms, against {ms / 2:g}'))
    ctl, words = every_get_waits(phases['half'], ms)
    under = ', '.join(f'{k} {sum(t["wait_ms"] < ms for t in phases["half"][k])}' for k in STORE)
    rows.append(('ctl_half_delay', 'SAME' if ctl else 'CAUGHT', f'at {ms // 2} ms: {words} (under {ms} ms: {under})'))
    for ph in PHASES:
        for k in KINDS:
            ws = [t['wait_ms'] for t in phases[ph][k]]
            if ws:
                rows.append((f'obs_{ph}_{k}', f'{statistics.median(ws):.2f}',
                             f'median ms of {len(ws)}, most {max(ws):.2f}'))
        large = [t for t in phases[ph]['large'] if t['total'] > t['pretransfer']]
        if large:
            rate = statistics.median(t['bytes'] / (t['total'] - t['pretransfer']) / (1 << 20) for t in large)
            rows.append((f'obs_{ph}_large_mib_s', f'{rate:.1f}', 'median MiB/s from request to last byte'))
    if any(v == 'DOES NOT HOLD' for _, v, _ in rows):
        return rows, 2
    if any(v in ('FAIL', 'SAME') for _, v, _ in rows):
        return rows, 1
    return rows, 0


def table(rows, ms, code):
    head = {0: 'every GET of MinIO waited the delay once, and nothing else did',
            1: 'a pin fails or the control is SAME: a verdict against the delay',
            2: "a premise does not hold: the rig's own error"}[code]
    out = [f'### MinIO at {ms} ms (N1)', '', f'**Exit {code}**: {head}.', '', '| line | value | |', '|---|---|---|']
    out += [f'| `{n}` | {v} | {w} |' for n, v, w in rows]
    return '\n'.join(out) + '\n'


def refuse(summary, ms, why):
    """The rig's own error before any judging: stderr, the summary, 2."""
    print(f'store_delay_check: {why}', file=sys.stderr)
    if summary:
        with open(summary, 'a', encoding='utf-8') as f:
            f.write(f'### MinIO at {ms} ms (N1)\n\n**Exit 2**: nothing judged: {why}.\n')
    return 2


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('--delay-ms', type=int, required=True)
    ap.add_argument('--count', type=int, required=True, help='N given to minio.sh probe, at least 3')
    for ph in PHASES:
        ap.add_argument(f'--{ph}', required=True)
    ap.add_argument('--summary', default='')
    a = ap.parse_args(argv)
    if a.delay_ms < 2:
        return refuse(a.summary, a.delay_ms, 'the delay must be at least 2 ms (the control runs at half of it)')
    if a.count < 3:
        return refuse(a.summary, a.delay_ms, 'the count must be at least 3 (a kept series needs GETs besides the one that opens it)')
    try:
        phases = {}
        for ph in PHASES:
            with open(getattr(a, ph), encoding='utf-8') as f:
                phases[ph] = parse(f.read())
    except (OSError, ValueError) as e:
        return refuse(a.summary, a.delay_ms, str(e))
    rows, code = judge(phases, a.delay_ms, a.count)
    for n, v, w in rows:
        print(f'{n} {v}  ({w})')
    text = table(rows, a.delay_ms, code)
    if a.summary:
        with open(a.summary, 'a', encoding='utf-8') as f:
            f.write(text)
    print(f'exit {code}')
    return code


if __name__ == '__main__':
    sys.exit(main())
