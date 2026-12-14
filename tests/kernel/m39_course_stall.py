#!/usr/bin/env python3
"""The judge of M3.9's exit course "stall" (tests/kernel/m39-course-stall.sh):
tpcb on a cache volume of the source's head with the store stopped.

Read by m39_pilot.py (`judge OUT --course stall`, `figures OUT`). One run
a directory OUT/stall-LABEL: leg.tsv, polls.jsonl (a status a second),
hold.pgbench (progress every second, time-stamped).

The rules, in order (each has its test in test_m39_course_stall.py):
- ERROR (the rig's own, not a verdict): a serve at another depth than
  asked (depth_ok not 1); the rig's own error (rig_error); the store down
  under 600 s; no status read; no pgbench output or no progress line;
  the runner disk under the guard at the leg's end (free_end under
  guard_bytes: M39_GUARD_GB free under WORK).
- FAILED (against the daemon): the pool not ONLINE and healthy; tpcb not
  resumed within 10 s of the store's return (the end of the first
  progress second with a transaction after back_ms, less back_ms); a
  pgbench failure (its exit status, failed transactions, or a pgbench
  that had not ended 600 s after its time); held_max at or above the
  depth (every tag taken: the pin held_max < depth); serve not ending 0
  at its SIGTERM.
- PASS otherwise. No hold reached (cache_writes_held_max and
  cache_past_bound both 0) is INFO, said after PASS, never an ERROR.
- The run `info` (the least bound, no warm-up) is judged by the same
  rules (the lead's ruling on #281): only "no hold reached" is INFO
  there, as in every run; an unhealthy pool, held_max at the depth, a
  pgbench failure, a serve not ending 0 and a late resume are FAILED.
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import m39_pilot as mp  # noqa: E402

COURSE = 'stall'
TITLE = 'tpcb with the store stopped (stall), one row a run'
COLS = ('run', 'bound', 'depth asked / status', 'warm-up', 'store-down tps', 'tpcb resumed after the store',
        'held_max', 'writes_held_max', 'past_bound', 'fetching_bytes_max', 'reads waiting (max)',
        'oldest hold ms (seen / longest)', 'pool', 'pgbench', 'verdict')
RESUME_MS = 10_000


def progress_ms(pg):
    """(end of the second in ms since the epoch, tps) of each progress
    line of a time-stamped run; [] where the times are not time stamps."""
    if not pg:
        return []
    return [(int(t * 1000), tps) for t, tps in pg['progress'] if t > 1e9]


def resumed_ms(prog, back):
    """ms from back to the end of the first progress second after it
    with a transaction; None where none came."""
    if back is None:
        return None
    for t, tps in prog:
        if t > back and tps > 0:
            return t - back
    return None


def pgbench_problem(leg, pg):
    if leg.get('pgbench_overran') == '1':
        return 'pgbench had not ended 600 s after its time'
    if leg.get('pgbench_rc') != '0':
        return f"pgbench ended {leg.get('pgbench_rc', 'n/a')}"
    if pg and pg['failed']:
        return f"{pg['failed']} failed transactions"
    return None


def facts(leg, polls, pg):
    """The figures the rules read, from one run's files."""
    prog = progress_ms(pg)
    down, back = mp.num(leg.get('down_ms')), mp.num(leg.get('back_ms'))
    window = [tps for t, tps in prog if down is not None and back is not None and down < t <= back]
    return {
        'kind': leg.get('kind'),
        'depth': mp.num(leg.get('depth')),
        'depth_ok': leg.get('depth_ok'),
        'rig_error': leg.get('rig_error'),
        'outage': mp.outage_short(leg),
        'disk': mp.disk_short(leg),
        'wh': mp.last_num(polls, 'cache_writes_held_max'),
        'pb': mp.last_num(polls, 'cache_past_bound'),
        'hm': mp.last_num(polls, 'held_max'),
        'pg': pg is not None,
        'prog': bool(prog),
        'window': window,
        'resumed': resumed_ms(prog, back),
        'back': back,
        'pool': mp.pool_problem(leg),
        'pgbench': pgbench_problem(leg, pg),
        'serve_rc': leg.get('serve_rc'),
    }


def rules(f):
    """(errors, failures) of a run's facts."""
    errors, failures = [], []
    if f['depth_ok'] != '1':
        errors.append('wrong depth')
    if f['rig_error']:
        errors.append(f['rig_error'])
    if f['outage']:
        errors.append(f['outage'])
    if f['disk']:
        errors.append(f['disk'])
    if f['wh'] is None or f['pb'] is None or f['hm'] is None:
        errors.append('no status read')
    if not f['pg'] or not f['prog']:
        errors.append('no pgbench progress')
    if f['pool']:
        failures.append(f['pool'])
    if f['back'] is not None and f['prog']:
        if f['resumed'] is None:
            failures.append('tpcb did not resume after the store came back')
        elif f['resumed'] > RESUME_MS:
            failures.append(f"tpcb resumed {f['resumed'] / 1000:.1f} s after the store, over 10 s")
    if f['pgbench']:
        failures.append(f['pgbench'])
    if f['hm'] is not None and f['depth'] is not None and f['hm'] >= f['depth']:
        failures.append(f"held_max reached the depth ({f['hm']} of {f['depth']})")
    if f['serve_rc'] != '0':
        failures.append(f"serve ended {f['serve_rc'] or 'n/a'} at its SIGTERM")
    return errors, failures


def verdict(f):
    errors, failures = rules(f)
    passed = 'PASS'
    if f['wh'] == 0 and f['pb'] == 0:
        passed = 'PASS (INFO: no hold reached)'
    return mp.verdict_words(errors, failures, passed)


def runs(out):
    found = []
    names = sorted(x for x in os.listdir(out) if x.startswith('stall-')) if os.path.isdir(out) else []
    for name in names:
        d = os.path.join(out, name)
        leg = mp.read_tsv(os.path.join(d, 'leg.tsv'))
        if not leg:
            continue
        polls = mp.read_polls(os.path.join(d, 'polls.jsonl'))
        pg = mp.pgbench(os.path.join(d, 'hold.pgbench'))
        f = facts(leg, polls, pg)
        w = f['window']
        tps = (f"mean {sum(w) / len(w):.0f}, min {min(w):.0f}, {sum(1 for x in w if x == 0)}/{len(w)} s at 0"
               if w else 'n/a')
        warm = leg.get('warm', 'n/a')
        if leg.get('warm_s'):
            warm += f" in {leg['warm_s']} s ({leg.get('warm_rounds')} rounds)"
        bound = mp.num(leg.get('bound'))
        found.append({
            'run': name[len('stall-'):],
            'bound': f'{bound} ({bound / mp.GIB:.2f} GiB)' if bound else 'n/a',
            'depth asked / status': f"{leg.get('depth')} / {leg.get('depth_status', 'n/a')}",
            'warm-up': warm,
            'store-down tps': tps,
            'tpcb resumed after the store': f"{f['resumed'] / 1000:.1f} s" if f['resumed'] is not None else 'never',
            'held_max': mp.fmt(f['hm']),
            'writes_held_max': mp.fmt(f['wh']),
            'past_bound': mp.fmt(f['pb']),
            'fetching_bytes_max': mp.fmt(mp.last_num(polls, 'cache_fetching_bytes_max')),
            'reads waiting (max)': mp.fmt(mp.max_num(polls, 'cache_reads_waiting')),
            'oldest hold ms (seen / longest)': f"{mp.fmt(mp.max_num(polls, 'cache_held_oldest_ms'))} / "
                                               f"{mp.fmt(mp.last_num(polls, 'cache_held_longest_ms'))}",
            'pool': f"{leg.get('pool_health', 'n/a')}; {leg.get('pool_state', 'n/a')}",
            'pgbench': f"rc {leg.get('pgbench_rc', '?')}, failed {mp.fmt(pg['failed']) if pg else 'n/a'}, "
                       f"{mp.fmt(pg['tps'], 0) if pg else 'n/a'} tps overall",
            'verdict': verdict(f),
            'notes': f"serve {leg.get('serve_rc', '?')}, detach {leg.get('detach_rc', '?')}, export "
                     f"{leg.get('export_rc', '?')}; scrub before the run {leg.get('scrub_ms', '?')} ms; "
                     f"{len(pg['errors']) if pg else 'n/a'} pgbench error lines",
        })
    return found
