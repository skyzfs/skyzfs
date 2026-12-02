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
is an N row. Both kinds upload their cuts (TB_SKZ_UPLOAD=1): a row that
does not, or whose window was not a window of one daemon that uploads
(bracket.not_uploading: the same daemon at its two ends, the lease held
under one epoch at both, or else a seed that committed inside the window
under the lease it took there), or a seed row (bracket.seed_row: the
window began with the volume's seed), is not one of the rows the rule
speaks of, and the runner has NO VERDICT, naming it (review of #190, B1
and G4).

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
  (d) the rows of the job are not all of one machine (boot id and host);
  (e) the rows differ in more than the agent: in their clients, measured
      seconds or TB_MEM_LIMIT (bracket.SETTINGS), their daemon's build,
      serve arguments, memory limit (TB_SKYZFSD_MEM), create arguments
      or seed (TB_SKZ_UPLOAD_FROM_LOAD); or an A row's agent kept other
      than 2 names (the lead's ruling, KEEP); or
      a row took the benchmark's own snapshots (TB_SNAP_MODES), was a
      seed row, had its daemon traced or recorded (slowed_by), or came
      after a failed row of its sequence (earlier_failed: rows after a
      failure are not used); or a row does not upload (above). The lead
      added (e) on #190's review (Q1, and Q2 for the second look's G4).
  The plan's count is part of the premise: at least 4 N rows and 4 A
  rows, each with a p99.9 and a window. A row that failed has none, and
  no runner is judged on part of its rows.
- Over several runners: the criterion is shown when it HOLDS on at
  least two machines and on every runner; it FAILS where it fails on any
  runner (a finding with the figures, not a reason to run again);
  otherwise NO VERDICT. A runner is its machine, not its directory: a
  job whose machine is counted already (the same artifact given twice,
  or two jobs of one machine) adds no runner to those that hold, and
  says so; one that fails there still fails (review of #190, B2). A
  third runner is run only at the lead's word.

Exit status: 0 whatever the verdict, as the benchmark records and does
not judge its own job; 2 when a JOB_DIR holds no row to judge.
"""
import glob
import json
import math
import os
import statistics
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import bracket  # noqa: E402

NOISE_MAX = 0.25
KEEP = 2       # the A rows' --keep, the lead's ruling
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
    # bool is an int, and json reads NaN and Infinity (review of #190, N1).
    return v if isinstance(v, (int, float)) and not isinstance(v, bool) and math.isfinite(v) else None


def name(r):
    return f"row {r.get('_seq')} ({r.get('label', r.get('topology'))})"


EVERY_S = 60   # the criterion's minute


def floor_published(r):
    """The publishes an A row's window must hold: the criterion's
    minutes in it, less one. Not from the row's own tick (review of
    #190, G2): a slower tick would lower the floor."""
    return max(1, int(r.get('duration_s', 0)) // EVERY_S - 1)


def not_every_minute(r):
    """Why an A row is not "a snapshot every minute", or None."""
    a = r.get('agent', {})
    w = r.get('window')
    if not w:
        # judge_job says so for every row, A or N
        return None
    why = []
    if a.get('every_s') != EVERY_S:
        tick = f"{a['every_s']} s" if 'every_s' in a else 'not said'
        why.append(f"its agent's tick was {tick}, not {EVERY_S} s")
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


# What the rows of one runner share (premise (e)): bracket's settings,
# and the daemon's build and serve arguments. `info.serve_args` is the
# job's TB_SKZ_SERVE_ARGS; the row's `serve_args` adds its own volume.
SAME = [(text, (lambda k: lambda r: r.get(k))(k)) for k, text in bracket.SETTINGS] + [
    ("daemon's build", lambda r: (r.get('skyzfsd') or {}).get('build')),
    ("daemon's serve arguments", lambda r: ((r.get('skyzfsd') or {}).get('info') or {}).get('serve_args')),
    ("daemon's memory limit", lambda r: ((r.get('skyzfsd') or {}).get('info') or {}).get('mem_max')),
    ("daemon's create arguments", lambda r: ((r.get('skyzfsd') or {}).get('info') or {}).get('create_args')),
    ("seed (TB_SKZ_UPLOAD_FROM_LOAD)", lambda r: ((r.get('skyzfsd') or {}).get('info') or {}).get('upload_from_load')),
]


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
    # (e) every row uploads, over a window of one daemon that uploads
    for r in rows:
        if not (r.get('skyzfsd') or {}).get('upload'):
            j['why'].append(f'(e) {name(r)} does not upload (TB_SKZ_UPLOAD)')
        else:
            why = bracket.not_uploading(r)
            if why:
                j['why'].append(f'(e) {name(r)} was not a window of one daemon that uploads: {why}')
            why = bracket.seed_row(r)
            if why:
                j['why'].append(f'(e) {name(r)} is a seed row: {why}')
        mode = (r.get('snap') or {}).get('mode', 'none')
        if mode != 'none':
            j['why'].append(f"(e) {name(r)} took the benchmark's own snapshots (mode {mode})")
    # (e) the rows differ in the agent alone
    for what, value in SAME:
        seen = {}
        for r in rows:
            seen.setdefault(value(r), []).append(str(r.get('_seq')))
        if len(seen) > 1:
            j['why'].append(f'(e) the rows differ in their {what}: '
                            + '; '.join(f"{v!r} (rows {', '.join(ks)})" for v, ks in seen.items()))
    for r in as_:
        keep = r.get('agent', {}).get('keep')
        if keep != KEEP or isinstance(keep, bool):
            j['why'].append(f"(e) {name(r)}'s agent kept {keep!r} names, not {KEEP} (the lead's ruling)")
    for r in rows:
        if r.get('slowed_by'):
            j['why'].append(f"(e) {name(r)}'s daemon was traced or recorded ({', '.join(map(str, r['slowed_by']))})")
        if r.get('earlier_failed'):
            j['why'].append(f"(e) {name(r)} came after failed rows of its sequence "
                            f"({', '.join(map(str, r['earlier_failed']))})")
    # (d) one machine
    machines = {r.get('machine') for r in rows}
    if len(machines) != 1 or None in machines:
        j['why'].append(f"(d) the rows are not all of one machine: {sorted(str(m) for m in machines)}")
    else:
        j['machine'] = next(iter(machines))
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
    """The criterion over several runners' verdicts -> (SHOWN, FAILS or
    NO VERDICT, the reasons). A runner is its machine (judge_job's
    'machine'): a job of a machine counted already has NO VERDICT."""
    why, seen = [], {}
    vs = []
    for i, j in enumerate(jobs, 1):
        title = j.get('title', f'job {i}')
        m = j.get('machine')
        if m is not None and m in seen:
            why.append(f'{title} is of the machine of {seen[m]} ({m}): one runner counted twice')
            # It adds no runner to those that hold; a failure on it is
            # still a failure on that runner.
            vs.append('FAILS' if j['verdict'] == 'FAILS' else 'NO VERDICT')
            continue
        if m is not None:
            seen[m] = title
        vs.append(j['verdict'])
    if 'FAILS' in vs:
        return 'FAILS', why
    if len(seen) >= 2 and all(v == 'HOLDS' for v in vs):
        return 'SHOWN', why
    return 'NO VERDICT', why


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
        j['title'] = d
        jobs.append(j)
        print('\n'.join(render_job(j, title=f"Runner of {d} (machine {j.get('machine', 'not one')})")))
    verdict, why = judge_jobs(jobs)
    print(f'\n**Over {len(jobs)} job{"s" if len(jobs) != 1 else ""}: {verdict}** '
          '(shown when it holds on every runner and on at least two machines; fails where it fails on any)'
          + ('' if not why else ': ' + ' '.join(f'{w}.' for w in why)))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
