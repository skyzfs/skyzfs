#!/usr/bin/env python3
"""M2.T4's last line: a snapshot every minute against none, by p99.9.

    python3 -I tests/bench/agent_noise.py JOB_DIR [JOB_DIR ...]

Design §9 gives M2 the exit criterion "a snapshot every minute changes
p99.9 by no more than run-to-run noise". This script judges it on the
benchmark's rows (`topology-bench.sh`). One JOB_DIR is the output of
one job, one runner: the rows of its sequence, each a JSON file in it
at any depth. The summary of a job also prints the judge of its own
rows (`summarize` imports this module).

The rows judged are the job's `zfs-skyzfsd` rows of the workload
`tpcb`. A row with the agent (TB_SKZ_AGENT=1: `skyzfs-agent run` beside
the daemon, a snapshot published every 60 s) is an A row; one without it
is an N row. Both kinds upload their cuts (TB_SKZ_UPLOAD=1).

The rule, fixed by the lead before the round ran (2026-12-02), for one
runner r:

- p999 is a row's p99.9 of the latency of every transaction of its
  window (pgbench's log, all clients).
- noise_r = max(p999 of the N rows) - min(p999 of the N rows): the
  spread of the repeats of the row without the agent.
- delta_r = median(p999 of the A rows) - median(p999 of the N rows); the
  median of an even count is the mean of the middle two.
- The line HOLDS on r if |delta_r| <= noise_r, and FAILS otherwise. It
  is two-sided, as the criterion is worded: A rows faster beyond the
  noise fail too, and are a finding.
- NO VERDICT on r, saying why, if:
  (a) noise_r > 25% of median(N): a runner too noisy to say anything;
  (b) an A row is not "a snapshot every minute": fewer publishes landed
      in its window than its ticks less one (9 in a 600 s window), a
      round of the window failed or found the syncs at their bound, or
      an agent was not running at both ends of its window;
  (c) an N row had an agent running at an end of its window;
  (d) the rows of the job are not all of one machine (boot id and host).
  The plan's count is part of the premise: at least 4 N rows and 4 A
  rows, each with a p99.9 and a window.
- Over several runners: the criterion is shown when it HOLDS on at
  least two and on every one; it FAILS where it fails on any runner (a
  finding with the figures, not a reason to run again); otherwise NO
  VERDICT. A third runner is run only at the lead's word.

Exit status: 0 whatever the verdict, as the benchmark records and does
not judge its own job; 2 when a JOB_DIR holds no row to judge.
"""
import glob
import json
import os
import statistics
import sys

NOISE_MAX = 0.25
ROWS_MIN = 4
TOPOLOGY = 'zfs-skyzfsd'
WORKLOAD = 'tpcb'


def load(job_dir):
    """Every row of a job's output, in the order of its sequence."""
    rows = []
    for p in sorted(glob.glob(os.path.join(job_dir, '**', '*.json'), recursive=True)):
        try:
            with open(p) as f:
                r = json.load(f)
        except (OSError, ValueError):
            continue
        if not isinstance(r, dict) or 'topology' not in r:
            continue
        d = os.path.basename(os.path.dirname(p))
        r['_seq'] = int(d) if d.isdigit() else None
        rows.append(r)
    rows.sort(key=lambda r: (r['_seq'] is None, r['_seq'] or 0))
    return rows


def judged(rows):
    return [r for r in rows if r.get('topology') == TOPOLOGY and r.get('workload') == WORKLOAD]


def is_a(r):
    return bool(r.get('agent', {}).get('asked'))


def p999(r):
    v = r.get('latency', {}).get('p999_ms')
    return v if isinstance(v, (int, float)) else None


def name(r):
    return f"row {r.get('_seq')} ({r.get('label', r.get('topology'))})"


def floor_published(r):
    """The publishes an A row's window must hold: its ticks, less one."""
    every = r.get('agent', {}).get('every_s') or 60
    return max(1, int(r.get('duration_s', 0)) // int(every) - 1)


def not_every_minute(r):
    """Why an A row is not "a snapshot every minute", or None."""
    a = r.get('agent', {})
    w = r.get('window')
    if not w:
        # judge_job says so for every row, A or N
        return None
    why = []
    if 'rounds' not in a:
        why.append('no line of the agent was read')
    else:
        if a.get('published', 0) < floor_published(r):
            why.append(f"{a.get('published', 0)} publishes landed in its window, fewer than {floor_published(r)}")
        if a.get('rounds_failed', 0):
            why.append(f"{a['rounds_failed']} rounds failed in its window")
        if a.get('rounds_bound', 0):
            why.append(f"{a['rounds_bound']} rounds found the syncs at their bound")
    ends = w.get('agents', [0, 0])
    if any(n < 1 for n in ends):
        why.append(f"agents running at its window's two ends: {ends[0]}, {ends[1]}")
    return f"{name(r)}: " + '; '.join(why) if why else None


def judge_job(rows):
    """The verdict on one runner's rows: a dict, its 'verdict' HOLDS,
    FAILS or NO VERDICT, and 'why' the reasons for NO VERDICT."""
    rows = judged(rows)
    ns = [r for r in rows if not is_a(r)]
    as_ = [r for r in rows if is_a(r)]
    j = {'rows': rows, 'n': ns, 'a': as_, 'why': [], 'verdict': 'NO VERDICT'}
    if len(ns) < ROWS_MIN or len(as_) < ROWS_MIN:
        j['why'].append(f'the plan needs at least {ROWS_MIN} rows without the agent and {ROWS_MIN} with it; '
                        f'the job has {len(ns)} and {len(as_)}')
    for r in rows:
        if p999(r) is None:
            j['why'].append(f'{name(r)} has no p99.9')
        if 'window' not in r:
            j['why'].append(f'{name(r)} has no window marks')
    # (d) one machine
    machines = {r.get('machine') for r in rows}
    if len(machines) != 1 or None in machines:
        j['why'].append(f"(d) the rows are not all of one machine: {sorted(str(m) for m in machines)}")
    # (c) no agent beside an N row
    for r in ns:
        ends = r.get('window', {}).get('agents')
        if ends and any(n > 0 for n in ends):
            j['why'].append(f"(c) {name(r)} had agents running at its window's two ends: {ends[0]}, {ends[1]}")
    # (b) every A row a snapshot every minute
    for r in as_:
        why = not_every_minute(r)
        if why:
            j['why'].append(f'(b) {why}')
    nv = [p999(r) for r in ns if p999(r) is not None]
    av = [p999(r) for r in as_ if p999(r) is not None]
    if nv and av:
        j['median_n'] = statistics.median(nv)
        j['median_a'] = statistics.median(av)
        j['noise'] = max(nv) - min(nv)
        j['delta'] = j['median_a'] - j['median_n']
        j['a_above_max_n'] = sum(1 for v in av if v > max(nv))
        j['a_below_min_n'] = sum(1 for v in av if v < min(nv))
        # (a) a runner too noisy
        if j['noise'] > NOISE_MAX * j['median_n']:
            j['why'].append(f"(a) the noise, {j['noise']:.2f} ms, is above {NOISE_MAX:.0%} of the median "
                            f"without the agent, {j['median_n']:.2f} ms")
    if not j['why']:
        j['verdict'] = 'HOLDS' if abs(j['delta']) <= j['noise'] else 'FAILS'
    return j


def judge_jobs(jobs):
    """The criterion over several runners' verdicts."""
    vs = [j['verdict'] for j in jobs]
    if 'FAILS' in vs:
        return 'FAILS'
    if len(vs) >= 2 and all(v == 'HOLDS' for v in vs):
        return 'SHOWN'
    return 'NO VERDICT'


def fmt(v, f='.2f'):
    return 'n/a' if v is None else format(v, f)


def render_job(j, title='A snapshot every minute against none (M2.T4, design §9)'):
    """The judge of one runner, as markdown lines."""
    out = [f'\n### {title}\n',
           'The rows of `zfs-skyzfsd` and `tpcb`: A has `skyzfs-agent run` beside the daemon (a snapshot every 60 s, '
           '`--keep` as given: with 2 each round from the fourth retires a name, so the window carries the retire '
           'and the `zfs destroy`, which the agent\'s default keep of 60 would hide for an hour); N has no agent. '
           'Both upload. Latencies in ms over every transaction of the window; `published`, `rounds` and `retired` '
           'are the agent\'s lines stamped inside the window. The rule (tests/bench/agent_noise.py, fixed before '
           'the round): noise = max - min of N\'s p99.9; delta = median of A\'s - median of N\'s; HOLDS if '
           '|delta| <= noise.\n',
           '| row | label | kind | p99.9 | p99 | p50 | max | tps | slowest 1 s tps | agents at the ends | published | '
           'rounds (failed, bound) | retired | longest round ms |',
           '|---|---|---|---|---|---|---|---|---|---|---|---|---|---|']
    for r in j['rows']:
        lat = r.get('latency', {})
        a = r.get('agent', {})
        ends = r.get('window', {}).get('agents')
        ag = ('-', '-', '-', '-') if not is_a(r) else (
            a.get('published', 'n/a'), f"{a.get('rounds', 'n/a')} ({a.get('rounds_failed', 'n/a')}, "
                                        f"{a.get('rounds_bound', 'n/a')})",
            a.get('retired', 'n/a'), fmt(a.get('took_ms_max'), '.0f'))
        out.append(f"| {r.get('_seq')} | {r.get('label', r.get('topology'))} | {'A' if is_a(r) else 'N'} | "
                   f"{fmt(p999(r))} | {fmt(lat.get('p99_ms'))} | {fmt(lat.get('p50_ms'))} | {fmt(lat.get('max_ms'), '.0f')} | "
                   f"{fmt(r.get('tps'), '.0f')} | {fmt(lat.get('min_tps_1s'), '.0f')} | "
                   f"{'n/a' if not ends else f'{ends[0]}, {ends[1]}'} | {ag[0]} | {ag[1]} | {ag[2]} | {ag[3]} |")
    if 'noise' in j:
        out.append(f"\nN: {len(j['n'])} rows, median p99.9 {j['median_n']:.2f} ms, noise {j['noise']:.2f} ms "
                   f"({j['noise'] / j['median_n']:.0%} of the median; above {NOISE_MAX:.0%} is no verdict). "
                   f"A: {len(j['a'])} rows, median p99.9 {j['median_a']:.2f} ms. delta {j['delta']:+.2f} ms. "
                   f"A rows above the highest N: {j['a_above_max_n']}; below the lowest: {j['a_below_min_n']}.")
    out.append(f"\n**{j['verdict']}**" + ('' if not j['why'] else ': ' + ' '.join(f'{w}.' for w in j['why'])))
    return out


def main(argv):
    if len(argv) < 2:
        print(__doc__.split('\n\n')[1], file=sys.stderr)
        return 64
    jobs = []
    for d in argv[1:]:
        rows = load(d)
        if not judged(rows):
            print(f'{d}: no {TOPOLOGY} row of {WORKLOAD}', file=sys.stderr)
            return 2
        j = judge_job(rows)
        jobs.append(j)
        print('\n'.join(render_job(j, title=f'Runner of {d}')))
    print(f'\n**Over {len(jobs)} runner{"s" if len(jobs) != 1 else ""}: {judge_jobs(jobs)}** '
          '(shown when it holds on every runner and on at least two; fails where it fails on any).')
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
