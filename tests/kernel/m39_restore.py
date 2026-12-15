#!/usr/bin/env python3
"""M3.9's restore courses: the judge of what m39-restore.sh left in OUT.

    python3 -I tests/kernel/m39_restore.py judge OUT [--summary FILE]

crst, the mount time of the product restore path (design §9, M3: "a
restored volume mounts in under 30 s whatever its size"). A leg is one
`skyzfs-agent restore` on a cold cache and a read of a file of the
restored dataset; its time runs from the restore's start to that read's
end. The pin: every repetition at every size at the 10 ms origin within
30 s. A leg at 10 ms is
  ERROR   where the rig could not set it up (rc `setup` or `delay`),
  FAILED  where the restore ended non-zero, the file could not be read,
          or the time passed 30 s,
  PASS    otherwise.
The course is FAILED where a leg is, else ERROR where a leg is or fewer
legs than planned ran at a size, else PASS. The 0 ms legs' times, the
blocks fetched and the import's time are INFO; INFO covers the time only:
a 0 ms leg whose restore ended non-zero or whose file was not read makes
the course FAILED too.

chhalf, half the hydrated tpcb throughput within 5 min at a 10 ms origin.
The reference is the mean tps of two brackets of tpcb on the source
served complete at 0 ms, one before and one after the cold legs. The
cold leg `hyd` restores at 10 ms with --hydrate=128 (the lead's ruling:
the criterion is judged at 128 MiB/s) and runs tpcb with a progress line
a second; t=0 is the restore's start. It passes where some 30 s rolling
mean of its tps, the window ending at or before t=300 s, is at least half
the reference, and the 30 s mean ending at t=300 s is too (it has not
fallen back). A progress line's tps covers the time since the line
before (pgbench's own rule); time that no line covers counts 0
transactions. The course is
  FAILED     where a cold leg's restore (hyd's or nohyd's) ended
             non-zero, its restored file could not be read, or its
             pgbench failed (rc, failed transactions or an error line),
             whatever the brackets; or where hyd's 30 s mean at t=300 s
             is under half the LOWER bracket;
  ERROR      where a bracket did not measure, postgres did not start on
             the restored pool, the disk guard ended the leg, or the
             progress did not reach t=300 s;
  INFO       where the leg ran at another rate than 128 (an application
             error is still FAILED);
  PASS       where hyd passes against the brackets' mean (half reached by
             t=300 s and the mean at t=300 s at least half) and its mean
             at t=300 s is at least half the HIGHER bracket;
  NO VERDICT otherwise (between the halves of the two brackets).
The bracket rule is the lead's: it replaced the 10% spread, which is
reported. The leg `nohyd` (no --hydrate) is INFO for its throughput.
--hydrate=256 is INFO (chsweep): on a slow arm64 runner its walk took
the local disk the foreground needed and half was reached only at
t=369 s (run 49162345555).

chsweep is INFO for its throughput; a leg whose restore ended non-zero,
whose file was not read, or whose pgbench failed makes it FAILED.

The judge exits 1 where a course is FAILED, else 2 where one is ERROR,
else 0 (PASS or NO VERDICT).
"""
import argparse
import gzip
import math
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import m39_pilot as mp  # noqa: E402

PIN_MOUNT_S = 30.0
PIN_DELAY_MS = '10'
HALF = 0.5
BY_S = 300.0
WINDOW_S = 30.0
BRACKET_SPREAD = 0.10
# The rate chhalf is judged at (MiB/s, the lead's ruling).
JUDGED_RATE = '128'
# The reasons of a cold leg's FAILED that are about throughput (not an
# application error).
THROUGHPUT = ('no 30 s mean', 'the 30 s mean at t=300')


def median(vals):
    v = sorted(vals)
    if not v:
        return None
    n = len(v)
    return v[n // 2] if n % 2 else (v[n // 2 - 1] + v[n // 2]) / 2


def worst(words):
    """FAILED over ERROR over NO VERDICT over PASS."""
    for w in ('FAILED', 'ERROR', 'NO VERDICT'):
        if w in words:
            return w
    return 'PASS'


# ----------------------------------------------------------------- crst

def crst_leg_word(leg):
    """The word of one leg and why."""
    rc = leg.get('rc')
    if rc is None:
        return 'ERROR', 'the leg left no rc'
    if rc in ('setup', 'delay'):
        return 'ERROR', f"the rig: {leg.get('err', rc)}"
    if rc != '0':
        return 'FAILED', f"the restore ended {rc}: {leg.get('err', '')}"
    if leg.get('read_ok') != '1':
        return 'FAILED', 'restored, but a file of the dataset was not read'
    ns = mp.num(leg.get('mount_ns'))
    if ns is None:
        return 'ERROR', 'no mount_ns'
    if ns / 1e9 > PIN_MOUNT_S:
        return 'FAILED', f'{ns / 1e9:.2f} s, over {PIN_MOUNT_S:.0f} s'
    return 'PASS', f'{ns / 1e9:.2f} s'


def crst_broken(leg):
    """Why the leg's restore is wrong (a correctness failure, judged at
    every delay), or None: the restore ended non-zero, or the restored
    dataset's file was not read. A leg the rig could not set up is not
    one."""
    rc = leg.get('rc')
    if rc is None or rc in ('setup', 'delay'):
        return None
    if rc != '0':
        return f"the restore ended {rc}: {leg.get('err', '')}"
    if leg.get('read_ok') != '1':
        return 'restored, but a file of the dataset was not read'
    return None


def crst_legs(out):
    """One dict a leg of crst/."""
    d = os.path.join(out, 'crst')
    legs = []
    names = sorted(os.listdir(d)) if os.path.isdir(d) else []
    for name in names:
        p = os.path.join(d, name)
        if not os.path.isdir(p):
            continue
        leg = mp.read_tsv(os.path.join(p, 'leg.tsv'))
        if not leg:
            continue
        st = mp.parse_status('\n'.join(
            mp.read_lines(os.path.join(p, 'status-after.txt')) or []))
        steps = mp.restore_steps(
            mp.read_lines(os.path.join(p, 'restore.out')))
        word, why = crst_leg_word(leg)
        imp = steps.get('import')
        rew = steps.get('rewrite')
        legs.append({
            'name': name,
            'size': mp.num(leg.get('size_gib')),
            'delay': leg.get('delay_ms'),
            'rep': mp.num(leg.get('rep')),
            'mount_s': mp.num(leg.get('mount_ns')) / 1e9
            if mp.num(leg.get('mount_ns')) is not None else None,
            'filled': mp.num(st.get('cache_filled')),
            'fetches': mp.num(st.get('cache_fetches')),
            'import_s': (imp[1] - imp[0]) / 1e9 if imp else None,
            'rewrite_s': (rew[1] - rew[0]) / 1e9 if rew else None,
            'word': word, 'why': why, 'broken': crst_broken(leg),
            'measured': leg.get('rc') == '0' and leg.get('read_ok') == '1'
            and mp.num(leg.get('mount_ns')) is not None,
        })
    return legs


def crst_judge(out):
    """(verdict, reasons, per-size rows)."""
    plan = mp.read_tsv(os.path.join(out, 'crst', 'plan.tsv'))
    if not plan:
        return 'ERROR', ['no crst/plan.tsv: the course did not run'], []
    sizes = [int(x) for x in plan.get('sizes', '').split()
             if x.isdigit()]
    reps = mp.num(plan.get('reps')) or 0
    delays = plan.get('delays', '').split()
    legs = crst_legs(out)
    words, why, rows = [], [], []
    for size in sizes:
        row = {'size': size}
        for delay in delays:
            mine = [g for g in legs
                    if g['size'] == size and g['delay'] == delay]
            times = [g['mount_s'] for g in mine if g['measured']]
            row[delay] = {
                'n': len(mine),
                'ok': len(times),
                'max': max(times) if times else None,
                'median': median(times),
                'filled': median([g['filled'] for g in mine
                                  if g['filled'] is not None]),
                'filled_max': max([g['filled'] for g in mine
                                   if g['filled'] is not None],
                                  default=None),
                'fetches': median([g['fetches'] for g in mine
                                   if g['fetches'] is not None]),
                'import': median([g['import_s'] for g in mine
                                  if g['import_s'] is not None]),
                'rewrite': median([g['rewrite_s'] for g in mine
                                   if g['rewrite_s'] is not None]),
            }
            if delay != PIN_DELAY_MS:
                # INFO covers the time only: a wrong restore is FAILED.
                for g in mine:
                    if g['broken']:
                        words.append('FAILED')
                        why.append(f"{g['name']}: FAILED {g['broken']}")
                continue
            for g in mine:
                words.append(g['word'])
                if g['word'] != 'PASS':
                    why.append(f"{g['name']}: {g['word']} {g['why']}")
            if len(mine) < reps:
                words.append('ERROR')
                why.append(f'{size} GiB at {delay} ms: {len(mine)} of '
                           f'{reps} legs ran')
            row['word'] = worst([g['word'] for g in mine]
                                + (['ERROR'] if len(mine) < reps else []))
        rows.append(row)
    if PIN_DELAY_MS not in delays:
        words.append('ERROR')
        why.append(f'no leg at {PIN_DELAY_MS} ms was planned')
    if not sizes:
        words.append('ERROR')
        why.append('no size was planned')
    return worst(words), why, rows


# --------------------------------------------------------------- chhalf

def intervals(progress, begin_s=None):
    """(start, end, transactions) a progress line: the line's tps over
    the time since the line before (the first from begin_s, else one
    second)."""
    out = []
    prev = begin_s
    for t, tps in progress:
        a = prev if prev is not None and prev < t else t - 1.0
        out.append((a, t, tps * (t - a)))
        prev = t
    return out


def window_mean(ivs, end, width=WINDOW_S):
    """The mean tps over (end - width, end]: each interval counted for
    its share inside; time with no interval counts 0."""
    lo = end - width
    tx = 0.0
    for a, b, n in ivs:
        if b <= lo or a >= end or b <= a:
            continue
        tx += n * (min(b, end) - max(a, lo)) / (b - a)
    return tx / width


def rolling(ivs, t0, by=BY_S, width=WINDOW_S):
    """[(t, mean)]: the window's mean at each interval's end t (seconds
    from t0) with width <= t <= by."""
    res = []
    for _a, b, _n in ivs:
        t = b - t0
        if width <= t <= by:
            res.append((t, window_mean(ivs, b, width)))
    return res


def bracket(out, label, course='chhalf'):
    """(tps, why): a bracket's tps, or None and why not."""
    d = os.path.join(out, course, f'ref-{label}')
    leg = mp.read_tsv(os.path.join(d, 'leg.tsv'))
    if not leg:
        return None, f'bracket {label} did not run'
    pg = mp.pgbench(os.path.join(d, 'tpcb.pgbench'))
    if leg.get('pgbench_rc') != '0':
        return None, (f"bracket {label}: pgbench ended "
                      f"{leg.get('pgbench_rc', 'n/a')}")
    if pg is None or pg['tps'] is None:
        return None, f'bracket {label}: no tps'
    if pg['tps'] <= 0:
        # Half of 0 would leave FAILED out of reach: the rig's fault.
        return None, f"bracket {label}: {pg['tps']:g} tps measured"
    if pg['failed'] or pg['errors']:
        return None, (f"bracket {label}: {pg['failed']} failed, "
                      f"{len(pg['errors'])} error lines")
    return pg['tps'], ''


def cold_leg(out, label, course='chhalf'):
    """What the cold leg LABEL measured, and its word against ref."""
    d = os.path.join(out, course, label)
    leg = mp.read_tsv(os.path.join(d, 'leg.tsv'))
    r = {'label': label, 'ran': bool(leg), 'leg': leg}
    if not leg:
        return r
    polls = mp.read_polls(os.path.join(d, 'polls.jsonl'))
    pg = mp.pgbench(os.path.join(d, 'tpcb.pgbench'))
    t0 = mp.num(leg.get('t0_ms'))
    r['pg'] = pg
    r['t0'] = t0 / 1000 if t0 is not None else None
    begin = mp.num(leg.get('pgbench_begin_ms'))
    ivs = intervals(pg['progress'] if pg else [],
                    begin / 1000 if begin is not None else None)
    r['ivs'] = ivs
    r['roll'] = rolling(ivs, r['t0']) if r['t0'] is not None else []
    r['last_t'] = (ivs[-1][1] - r['t0']) if ivs and r['t0'] else None
    prom = None
    upto = polls
    for i, p in enumerate(polls):
        if p.get('s', {}).get('cache_hydrate', '').startswith('promoted'):
            prom = p['ms'] / 1000
            upto = polls[:i + 1]
            break
    # The walk's rate to its first look as promoted: the looks after it
    # would dilute it.
    r['walk'], r['walk_fetched'] = mp.hydrate_rate(upto)
    r['promoted_t'] = prom - r['t0'] if prom and r['t0'] else None
    after = [n / (b - a) for a, b, n in ivs
             if prom is not None and a >= prom and b > a]
    r['tps_after_promotion'] = sum(after) / len(after) if after else None
    r['hydrate_last'] = None
    for p in reversed(polls):
        w = p.get('s', {}).get('cache_hydrate')
        if w:
            r['hydrate_last'] = w
            break
    r['hydrated'] = mp.last_num(polls, 'cache_hydrated')
    r['total'] = mp.last_num(polls, 'cache_hydrate_total')
    r['filled'] = mp.last_num(polls, 'cache_filled')
    r['all_roll'] = (rolling(ivs, r['t0'], by=float('inf'))
                     if r['t0'] is not None else [])
    end = mp.num(leg.get('pgbench_end_ms'))
    r['yield'] = walk_yield(upto if prom is not None else polls)
    r['lat'] = lat_split(read_txlog(os.path.join(d, 'txlog.gz')),
                         begin / 1000 if begin is not None else None,
                         prom, end / 1000 if end is not None else None)
    return r


def read_txlog(path):
    """[(end_s, latency_ms)] of pgbench -l's lines (client, transaction,
    latency us, script, epoch s, us; a failed transaction's latency is
    the word `failed`, and is left out)."""
    out = []
    try:
        with gzip.open(path, 'rt', encoding='utf-8', errors='replace') as f:
            for ln in f:
                w = ln.split()
                if len(w) < 6 or not all(x.isdigit() for x in w[2:6]):
                    continue
                out.append((int(w[4]) + int(w[5]) / 1e6, int(w[2]) / 1000))
    except (OSError, EOFError):
        return None
    return out


def pct(vals, q):
    """The q-th percentile by nearest rank, or None."""
    v = sorted(vals)
    if not v:
        return None
    k = max(0, math.ceil(q / 100 * len(v)) - 1)
    return v[k]


def lat_split(tx, begin, prom, end):
    """The transactions' latency while the walk ran (from pgbench's
    start to the promotion, or to the end where none) and after the
    promotion: {'walk': (n, p50, p99), 'after': (n, p50, p99)}."""
    if tx is None:
        return None
    lo = begin if begin is not None else float('-inf')
    hi = end if end is not None else float('inf')
    cut = prom if prom is not None else hi
    walk = [ms for t, ms in tx if lo <= t < cut]
    after = [ms for t, ms in tx if prom is not None and cut <= t <= hi]
    return {k: (len(v), pct(v, 50), pct(v, 99))
            for k, v in (('walk', walk), ('after', after))}


def walk_yield(polls):
    """While the walk ran: the looks that said `held` of all, the most
    reads waiting for a fetch seen, and the reads that waited
    (cache_reads_waited's growth)."""
    run = [p.get('s', {}) for p in polls
           if p.get('s', {}).get('cache_hydrate')]
    held = sum(1 for s in run if s.get('cache_hydrate', '').startswith(
        'held'))
    waiting = [mp.num(s.get('cache_reads_waiting')) for s in run]
    waiting = [w for w in waiting if w is not None]
    waited = [mp.num(s.get('cache_reads_waited')) for s in run]
    waited = [w for w in waited if w is not None]
    return {'looks': len(run), 'held': held,
            'waiting_max': max(waiting) if waiting else None,
            'waited': waited[-1] - waited[0] if len(waited) > 1 else None}


def half_time(roll, goal):
    """The first t whose 30 s mean is at least goal, or None."""
    for t, m in roll:
        if m >= goal:
            return t
    return None


def cold_word(r, ref):
    """(word, why) of a cold leg against the reference tps (None where
    the reference is not known: the throughput is then not judged)."""
    leg = r.get('leg') or {}
    if not r['ran']:
        return 'ERROR', 'the leg did not run'
    rc = leg.get('rc')
    if rc in ('setup', 'delay') or rc is None:
        return 'ERROR', f"the rig: {leg.get('err', rc)}"
    if rc != '0':
        return 'FAILED', f"the restore ended {rc}: {leg.get('err', '')}"
    if leg.get('read_ok') != '1':
        return 'FAILED', 'restored, but a file of the dataset was not read'
    if leg.get('pg_start') != 'ok':
        return 'ERROR', 'postgres did not start on the restored pool'
    pg = r.get('pg')
    if leg.get('guard') == '1':
        return 'ERROR', 'the disk guard ended the leg'
    if pg is None:
        return 'ERROR', 'no pgbench output'
    if leg.get('pgbench_rc') != '0' or pg['failed'] or pg['errors']:
        return 'FAILED', (f"application error: pgbench rc "
                          f"{leg.get('pgbench_rc')}, {pg['failed']} failed, "
                          f"{len(pg['errors'])} error lines")
    if ref is None:
        return None, 'no reference'
    goal = HALF * ref
    if r['last_t'] is None or r['last_t'] < BY_S:
        return 'ERROR', (f"the progress ended at t="
                         f"{mp.fmt(r['last_t'], 0)} s, before {BY_S:.0f} s")
    hit = [t for t, m in r['roll'] if m >= goal]
    if not hit:
        best = max((m for _t, m in r['roll']), default=0.0)
        return 'FAILED', (f'no 30 s mean reached {goal:.0f} tps by '
                          f't={BY_S:.0f} s (best {best:.0f})')
    at300 = window_mean(r['ivs'], r['t0'] + BY_S)
    if at300 < goal:
        return 'FAILED', (f'the 30 s mean at t={BY_S:.0f} s is {at300:.0f}'
                          f', under {goal:.0f} (half reached at '
                          f't={hit[0]:.0f} s)')
    return 'PASS', (f'a 30 s mean reached {goal:.0f} tps at '
                    f't={hit[0]:.0f} s; {at300:.0f} at t={BY_S:.0f} s')


def app_failed(word, why):
    """A cold leg's FAILED that is about correctness (the restore, the
    file, pgbench's application error), not throughput: judged on every
    leg, INFO ones included."""
    return word == 'FAILED' and not why.startswith(THROUGHPUT)


def chhalf_judge(out):
    """(verdict, reasons, figures)."""
    plan = mp.read_tsv(os.path.join(out, 'chhalf', 'plan.tsv'))
    if not plan:
        return 'ERROR', ['no chhalf/plan.tsv: the course did not run'], {}
    a, wa = bracket(out, 'a')
    b, wb = bracket(out, 'b')
    fig = {'plan': plan, 'a': a, 'b': b}
    why = [w for w in (wa, wb) if w]
    ref = spread = None
    if a is not None and b is not None:
        ref = (a + b) / 2
        spread = abs(a - b) / ref if ref > 0 else None
    fig['ref'], fig['spread'] = ref, spread
    hyd = cold_leg(out, 'hyd')
    nohyd = cold_leg(out, 'nohyd')
    fig['hyd'], fig['nohyd'] = hyd, nohyd
    hw, hwhy = cold_word(hyd, ref if ref and ref > 0 else None)
    nw, nwhy = cold_word(nohyd, ref if ref and ref > 0 else None)
    fig['hyd_word'], fig['hyd_why'] = hw, hwhy
    fig['nohyd_word'], fig['nohyd_why'] = nw, nwhy
    if app_failed(hw, hwhy):
        return 'FAILED', [f'hyd: {hwhy}'] + why, fig
    if app_failed(nw, nwhy):
        return 'FAILED', [f'nohyd: {nwhy}'] + why, fig
    if plan.get('rate') != JUDGED_RATE:
        return 'INFO', [f"hyd ran at --hydrate={plan.get('rate')}: chhalf "
                        f'is judged at {JUDGED_RATE} only; it would read '
                        f'{hw}: {hwhy}'] + why, fig
    if ref is None or ref <= 0:
        return 'ERROR', why or ['no reference tps'], fig
    if hw == 'ERROR':
        return 'ERROR', [f'hyd: {hwhy}'], fig
    return bracket_verdict(hw, hwhy, hyd, a, b, fig)


def bracket_verdict(hw, hwhy, hyd, a, b, fig):
    """The lead's bracket rule: PASS where the leg passed against the
    mean of the brackets and its 30 s mean at t=300 s is at least half
    the higher bracket; FAILED where that mean is under half the lower;
    NO VERDICT between."""
    hi, lo = max(a, b), min(a, b)
    at300 = window_mean(hyd['ivs'], hyd['t0'] + BY_S)
    fig['at300'], fig['half_hi'], fig['half_lo'] = at300, HALF * hi, HALF * lo
    said = (f'hyd: {hwhy}; the 30 s mean at t={BY_S:.0f} s is '
            f'{at300:.0f}, half of the higher bracket {HALF * hi:.0f}, of '
            f'the lower {HALF * lo:.0f}')
    if hw == 'PASS' and at300 >= HALF * hi:
        return 'PASS', [said], fig
    if at300 < HALF * lo:
        return 'FAILED', [said], fig
    return 'NO VERDICT', [said + ': between the two'], fig


def sweep_judge(out):
    """chsweep: INFO only. (word, reasons, figures); the word is INFO,
    or ERROR where the course left no plan."""
    plan = mp.read_tsv(os.path.join(out, 'chsweep', 'plan.tsv'))
    if not plan:
        return 'ERROR', ['no chsweep/plan.tsv: the course did not run'], {}
    a, wa = bracket(out, 'a', 'chsweep')
    b, wb = bracket(out, 'b', 'chsweep')
    ref = (a + b) / 2 if a is not None and b is not None else None
    spread = abs(a - b) / ref if ref else None
    d = os.path.join(out, 'chsweep')
    names = sorted((x for x in os.listdir(d)
                    if x.startswith('sw') and x[2:].isdigit()),
                   key=lambda x: int(x[2:]))
    legs = []
    for name in names:
        r = cold_leg(out, name, 'chsweep')
        r['rate'] = int(name[2:])
        word, why = cold_word(r, ref)
        r['word'] = word
        r['why'] = why
        r['half_t'] = half_time(r.get('all_roll', []), HALF * ref) \
            if ref else None
        r['at300'] = (window_mean(r['ivs'], r['t0'] + BY_S)
                      if r.get('ivs') and r.get('t0') is not None else None)
        legs.append(r)
    fig = {'plan': plan, 'a': a, 'b': b, 'ref': ref, 'spread': spread,
           'legs': legs}
    why = [w for w in (wa, wb) if w]
    # INFO covers the throughput only: a wrong restore or an application
    # error on any leg is FAILED.
    bad = [f"sw{r['rate']}: {r['why']}" for r in legs
           if app_failed(r['word'], r['why'])]
    if bad:
        return 'FAILED', bad + why, fig
    return 'INFO', why, fig


def lat_cell(lat, k):
    if not lat or not lat.get(k) or not lat[k][0]:
        return 'n/a'
    n, p50, p99 = lat[k]
    return f'{mp.fmt(p50, 1)} / {mp.fmt(p99, 1)} ({n})'


def sweep_md(word, why, fig):
    plan = fig.get('plan', {})
    md = [f'### chsweep: the walk\'s rate (throughput INFO, correctness '
          f'judged): **{word}**', '']
    if not fig:
        return md + [f'- {w}' for w in why] + ['']
    apart = (' (over 10%: the brackets disagree)'
             if (fig['spread'] or 0) > BRACKET_SPREAD else '')
    md += [f"Volume {plan.get('size_gib', '?')} GiB ({plan.get('why', '')})"
           f"; {plan.get('delay_ms', '?')} ms origin. Reference: bracket a "
           f"{mp.fmt(fig['a'], 0)}, b {mp.fmt(fig['b'], 0)}, mean "
           f"{mp.fmt(fig['ref'], 0)} tps, spread "
           f"{mp.fmt((fig['spread'] or 0) * 100)}%{apart}"
           f"; half {mp.fmt(fig['ref'] * HALF if fig['ref'] else None, 0)}.",
           '', '| --hydrate | half reached at t (s) | 30 s mean at t=300 s '
           '| promoted at t (s) | walk fetched MiB/s | made local MiB/s | '
           'tx latency ms p50 / p99 (n) '
           'while walking | after promotion | looks held / all | reads '
           'waiting max | reads waited while walking | note |',
           '|---|---|---|---|---|---|---|---|---|---|---|---|']
    for r in fig['legs']:
        y = r.get('yield') or {}
        md.append(
            f"| {r['rate']} | {mp.fmt(r.get('half_t'), 0)} | "
            f"{mp.fmt(r.get('at300'), 0)} | {mp.fmt(r.get('promoted_t'), 0)}"
            f" | {mp.fmt(r.get('walk_fetched'), 1)} | "
            f"{mp.fmt(r.get('walk'), 1)} | "
            f"{lat_cell(r.get('lat'), 'walk')} | "
            f"{lat_cell(r.get('lat'), 'after')} | "
            f"{mp.fmt(y.get('held'))} / {mp.fmt(y.get('looks'))} | "
            f"{mp.fmt(y.get('waiting_max'))} | {mp.fmt(y.get('waited'))} | "
            f"{r['word'] or ''} {r['why']} |")
    md += [f'- {w}' for w in why]
    md += ['', 'Half: the first 30 s rolling mean, t from the restore\'s '
           'start, at least half the brackets\' mean, at any t. Latency: '
           'a sample of the transactions (pgbench -l), by end time. The '
           'status (version 28) has no fetch-wait time and no read '
           'latency: held looks, reads waiting and reads waited are its '
           'only counters of the walk yielding. Walk fetched: '
           'cache_hydrate_fetched\'s growth (the walk\'s own fetches) up '
           'to the promotion; made local: cache_hydrated\'s, which counts '
           'the foreground\'s fills too.', '']
    return md


# -------------------------------------------------------------- summary

def crst_md(verdict, why, rows):
    md = [f'### crst: mount within {PIN_MOUNT_S:.0f} s at '
          f'{PIN_DELAY_MS} ms, every repetition: **{verdict}**', '',
          '| size GiB | delay ms | legs | max s | median s | word | '
          'blocks fetched (median / max) | fetches | import s | '
          'rewrite s |', '|---|---|---|---|---|---|---|---|---|---|']
    for row in rows:
        for delay, f in row.items():
            if delay in ('size', 'word'):
                continue
            word = row.get('word', '') if delay == PIN_DELAY_MS else 'INFO'
            md.append(
                f"| {row['size']} | {delay} | {f['ok']} of {f['n']} | "
                f"{mp.fmt(f['max'], 2)} | {mp.fmt(f['median'], 2)} | "
                f"{word} | {mp.fmt(f['filled'], 0)} / "
                f"{mp.fmt(f['filled_max'])} | {mp.fmt(f['fetches'], 0)} | "
                f"{mp.fmt(f['import'], 2)} | {mp.fmt(f['rewrite'], 2)} |")
    md += [f'- {w}' for w in why]
    md += ['', 'Time: from `skyzfs-agent restore`\'s start to the end of '
           'a read of PG_VERSION in the restored dataset, cold cache. '
           'Blocks fetched: the clone\'s cache_filled (4 KiB blocks) '
           'after the restore; import s: the agent\'s step `import`.', '']
    return md


def cold_md(r, word, why):
    if not r['ran']:
        return f"| {r['label']} | did not run | | | | | | |"
    at300 = None
    if r['ivs'] and r['t0'] is not None:
        at300 = window_mean(r['ivs'], r['t0'] + BY_S)
    best = max((m for _t, m in r['roll']), default=None)
    return (f"| {r['label']} | {word or 'n/a'} | {mp.fmt(at300, 0)} | "
            f"{mp.fmt(best, 0)} | {mp.fmt(r['walk_fetched'], 1)} / "
            f"{mp.fmt(r['walk'], 1)} | "
            f"{r['hydrate_last'] or 'n/a'} at "
            f"{mp.fmt(r['promoted_t'], 0)} s | "
            f"{mp.fmt(r['tps_after_promotion'], 0)} | {why} |")


def chhalf_md(verdict, why, fig):
    plan = fig.get('plan', {})
    md = [f'### chhalf: half the hydrated tpcb within {BY_S:.0f} s at '
          f"{plan.get('delay_ms', '?')} ms: **{verdict}**", '',
          f"Volume {plan.get('size_gib', '?')} GiB "
          f"(asked {plan.get('asked_gib', '?')}: {plan.get('why', '')}); "
          f"--hydrate={plan.get('rate', '?')} (judged at {JUDGED_RATE} "
          f"only; 256 is INFO: on a slow arm64 runner its walk took the "
          f"local disk the foreground needed).", '',
          f"Reference (the source served complete, 0 ms): bracket a "
          f"{mp.fmt(fig.get('a'), 0)} tps, bracket b "
          f"{mp.fmt(fig.get('b'), 0)} tps, mean {mp.fmt(fig.get('ref'), 0)}"
          f", spread {mp.fmt((fig.get('spread') or 0) * 100)}%; half of "
          f"the mean "
          f"{mp.fmt(fig['ref'] * HALF if fig.get('ref') else None, 0)}"
          f", of the higher bracket {mp.fmt(fig.get('half_hi'), 0)}, of the "
          f"lower {mp.fmt(fig.get('half_lo'), 0)}.",
          '', '| leg | word | 30 s mean at t=300 s | best 30 s mean by '
          't=300 s | walk fetched / made local MiB/s | hydrate (last) at '
          'promotion t | tps '
          'after promotion | why |', '|---|---|---|---|---|---|---|---|']
    if 'hyd' in fig:
        md.append(cold_md(fig['hyd'], fig['hyd_word'], fig['hyd_why']))
        md.append(cold_md(fig['nohyd'],
                          f"INFO ({fig['nohyd_word'] or 'n/a'})",
                          fig['nohyd_why']))
    md += [f'- {w}' for w in why]
    md += ['', 't=0 is the restore\'s start; time that no progress '
           'line covers counts 0 transactions. Walk fetched: '
           'cache_hydrate_fetched\'s growth (the walk\'s own fetches) up '
           'to the promotion; made local: cache_hydrated\'s, which counts '
           'the foreground\'s fills too.', '']
    return md


def asked(out):
    """The courses the run asked for (courses.txt), or the script's
    default, crst and chhalf, where the file is missing."""
    lines = mp.read_lines(os.path.join(out, 'courses.txt'))
    if lines is None:
        return {'crst', 'chhalf'}
    return set(' '.join(lines).replace(',', ' ').split())


def judge(a):
    out = a.out
    want = asked(out)
    md = ['## M3.9 restore courses', '']
    cv = hv = sv = 'NOT RUN'
    if 'crst' in want:
        cv, cwhy, crows = crst_judge(out)
        md += crst_md(cv, cwhy, crows)
    if 'chhalf' in want:
        hv, hwhy, hfig = chhalf_judge(out)
        md += chhalf_md(hv, hwhy, hfig)
    if 'chsweep' in want:
        sv, swhy, sfig = sweep_judge(out)
        md += sweep_md(sv, swhy, sfig)
    errs = [e for e in mp.read_lines(
        os.path.join(out, 'phase-errors.tsv')) or [] if e.strip()]
    if errs:
        md += ['Steps of the rig that failed:', '']
        md += [f'- `{e}`' for e in errs]
    text = '\n'.join(md) + '\n'
    with open(os.path.join(out, 'verdicts.tsv'), 'w',
              encoding='utf-8') as f:
        f.write(f'crst\t{cv}\nchhalf\t{hv}\nchsweep\t{sv}\n')
    if a.summary:
        with open(a.summary, 'a', encoding='utf-8') as f:
            f.write(text)
    sys.stdout.write(text)
    return exit_code([cv, hv, sv])


def exit_code(words):
    if 'FAILED' in words:
        return 1
    if 'ERROR' in words:
        return 2
    return 0


def main(argv=None):
    p = argparse.ArgumentParser()
    sub = p.add_subparsers(dest='cmd', required=True)
    g = sub.add_parser('judge')
    g.add_argument('out')
    g.add_argument('--summary')
    a = p.parse_args(argv)
    return judge(a)


if __name__ == '__main__':
    sys.exit(main())
