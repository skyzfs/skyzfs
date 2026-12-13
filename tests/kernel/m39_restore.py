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
legs than planned ran at a size, else PASS. The 0 ms legs, the blocks
fetched and the import's time are INFO.

chhalf, half the hydrated tpcb throughput within 5 min at a 10 ms origin.
The reference is the mean tps of two brackets of tpcb on the source
served complete at 0 ms, one before and one after the cold legs. The
cold leg `hyd` restores at 10 ms with --hydrate and runs tpcb with a
progress line a second; t=0 is the restore's start. It passes where some
30 s rolling mean of its tps, the window ending at or before t=300 s, is
at least half the reference. A progress line's tps covers the time since
the line before (pgbench's own rule); time that no line covers counts 0
transactions. The course is
  FAILED     where the cold leg's restore ended non-zero, the restored
             file could not be read, pgbench failed (rc, failed
             transactions or an error line), or no window reached half;
  ERROR      where a bracket did not measure, postgres did not start on
             the restored pool, the disk guard ended the leg, or the
             progress did not reach t=300 s before half was reached;
  NO VERDICT where the brackets differ by more than 10% of their mean;
  PASS       otherwise.
An application error on the cold leg is FAILED whatever the brackets.
The leg `nohyd` (no --hydrate) is INFO.

The judge exits 1 where a course is FAILED, else 2 where one is ERROR,
else 0 (PASS or NO VERDICT).
"""
import argparse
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
            'word': word, 'why': why,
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


def bracket(out, label):
    """(tps, why): a bracket's tps, or None and why not."""
    d = os.path.join(out, 'chhalf', f'ref-{label}')
    leg = mp.read_tsv(os.path.join(d, 'leg.tsv'))
    if not leg:
        return None, f'bracket {label} did not run'
    pg = mp.pgbench(os.path.join(d, 'tpcb.pgbench'))
    if leg.get('pgbench_rc') != '0':
        return None, (f"bracket {label}: pgbench ended "
                      f"{leg.get('pgbench_rc', 'n/a')}")
    if pg is None or pg['tps'] is None:
        return None, f'bracket {label}: no tps'
    if pg['failed'] or pg['errors']:
        return None, (f"bracket {label}: {pg['failed']} failed, "
                      f"{len(pg['errors'])} error lines")
    return pg['tps'], ''


def cold_leg(out, label):
    """What the cold leg LABEL measured, and its word against ref."""
    d = os.path.join(out, 'chhalf', label)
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
    return r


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
    hit = [t for t, m in r['roll'] if m >= goal]
    if hit:
        return 'PASS', (f'a 30 s mean reached {goal:.0f} tps at '
                        f't={hit[0]:.0f} s')
    if r['last_t'] is None or r['last_t'] < BY_S:
        return 'ERROR', (f"the progress ended at t="
                         f"{mp.fmt(r['last_t'], 0)} s, before {BY_S:.0f} s")
    best = max((m for _t, m in r['roll']), default=0.0)
    return 'FAILED', (f'no 30 s mean reached {goal:.0f} tps by '
                      f't={BY_S:.0f} s (best {best:.0f})')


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
    if hw == 'FAILED' and not hwhy.startswith('no 30 s mean'):
        return 'FAILED', [f'hyd: {hwhy}'] + why, fig
    if ref is None or ref <= 0:
        return 'ERROR', why or ['no reference tps'], fig
    if hw == 'ERROR':
        return 'ERROR', [f'hyd: {hwhy}'], fig
    if spread is None or spread > BRACKET_SPREAD:
        return 'NO VERDICT', [
            f'the brackets differ by {mp.fmt((spread or 0) * 100)}% of '
            f'their mean (over {BRACKET_SPREAD * 100:.0f}%); hyd would '
            f'read {hw}: {hwhy}'], fig
    return hw, [f'hyd: {hwhy}'], fig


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
            f"{mp.fmt(best, 0)} | {mp.fmt(r['walk'], 1)} | "
            f"{r['hydrate_last'] or 'n/a'} at "
            f"{mp.fmt(r['promoted_t'], 0)} s | "
            f"{mp.fmt(r['tps_after_promotion'], 0)} | {why} |")


def chhalf_md(verdict, why, fig):
    plan = fig.get('plan', {})
    md = [f'### chhalf: half the hydrated tpcb within {BY_S:.0f} s at '
          f"{plan.get('delay_ms', '?')} ms: **{verdict}**", '',
          f"Volume {plan.get('size_gib', '?')} GiB "
          f"(asked {plan.get('asked_gib', '?')}: {plan.get('why', '')}); "
          f"--hydrate={plan.get('rate', '?')}.", '',
          f"Reference (the source served complete, 0 ms): bracket a "
          f"{mp.fmt(fig.get('a'), 0)} tps, bracket b "
          f"{mp.fmt(fig.get('b'), 0)} tps, mean {mp.fmt(fig.get('ref'), 0)}"
          f", spread {mp.fmt((fig.get('spread') or 0) * 100)}% "
          f"(over {BRACKET_SPREAD * 100:.0f}%: no verdict); half "
          f"{mp.fmt(fig['ref'] * HALF if fig.get('ref') else None, 0)}.",
          '', '| leg | word | 30 s mean at t=300 s | best 30 s mean by '
          't=300 s | walk MiB/s | hydrate (last) at promotion t | tps '
          'after promotion | why |', '|---|---|---|---|---|---|---|---|']
    if 'hyd' in fig:
        md.append(cold_md(fig['hyd'], fig['hyd_word'], fig['hyd_why']))
        md.append(cold_md(fig['nohyd'],
                          f"INFO ({fig['nohyd_word'] or 'n/a'})",
                          fig['nohyd_why']))
    md += [f'- {w}' for w in why]
    md += ['', 't=0 is the restore\'s start; time that no progress '
           'line covers counts 0 transactions. The walk\'s rate is '
           'cache_hydrated\'s growth over the walk\'s looks.', '']
    return md


def judge(a):
    out = a.out
    cv, cwhy, crows = crst_judge(out)
    hv, hwhy, hfig = chhalf_judge(out)
    md = ['## M3.9 restore courses', '']
    md += crst_md(cv, cwhy, crows)
    md += chhalf_md(hv, hwhy, hfig)
    errs = [e for e in mp.read_lines(
        os.path.join(out, 'phase-errors.tsv')) or [] if e.strip()]
    if errs:
        md += ['Steps of the rig that failed:', '']
        md += [f'- `{e}`' for e in errs]
    text = '\n'.join(md) + '\n'
    with open(os.path.join(out, 'verdicts.tsv'), 'w',
              encoding='utf-8') as f:
        f.write(f'crst\t{cv}\nchhalf\t{hv}\n')
    if a.summary:
        with open(a.summary, 'a', encoding='utf-8') as f:
            f.write(text)
    sys.stdout.write(text)
    return exit_code([cv, hv])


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
