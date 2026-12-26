#!/usr/bin/env python3
"""What restore-scale.sh needs in Python: the poll of one restore, the
file maker, the reading of a start's trace, and the summaries.

    restore_scale.py leg --dir D --work WORK ... -- AGENT restore ...
    restore_scale.py mkfiles --count N ROOT...
    restore_scale.py present STRACE
    restore_scale.py summary OUT [--summary FILE]
    restore_scale.py compare DIR [--summary FILE]

`leg` runs one restore, polls it from outside, reads a file of the
restored dataset, and writes D/leg.json and D/restore.out, .err. Times
are seconds from the restore's start (CLOCK_MONOTONIC, which the agent's
`step NAME START END` lines use too). The polls come every 20 ms, so a
time taken from one is late by up to that and the look itself.

The split of a restore (split()):
  clone      the agent's step `resolve`: `skyzfsd clone`, the manifest
  start      `skyzfsd serve` of the clone, from the step `clone`'s start
             to the `ready` line as polled
  labels     from there to the step's end (the labels read)
  rewrite    the GUID rewrite
  import     `zpool import`
  premises   from the import's end to the step `log`: the agent's reads of
             the pool before it changes it (its datasets, every snapshot,
             the holds), which no step line covers
  between    the steps log to rollback, each also on its own
  mount      the step `mount`: at its end every dataset is mounted
  read       from the agent's end to the first bytes of the file
  other      what no step covers
A sample is taken after each step, and one, `end`, after the read: what it
adds to the step before it is the read's.
The time to the first read is the end of `read`, as m39-restore.sh takes
it; the time to the mount of all datasets is the end of the step `mount`; the
first mount seen is a poll's (every 100 ms), of any of the datasets.

`summary` judges no time. It ends 1 where a restore ended non-zero, its
file was not read, or a dataset was not mounted (a verdict on the
restore), 2 where a step of the rig failed or a planned restore is
missing, else 0. Whatever limit was met is a line of the table `Limits`.
`compare` puts the cells of a run (the artifacts, one directory each)
into one table an image, beside its cell `base`. Each cell ran on a runner of its
own, so a ratio of times between cells carries the difference between
two machines; the counts of blocks and fetches do not.
"""
import argparse
import json
import multiprocessing
import os
import re
import signal
import subprocess
import sys
import time

POLL_S = 0.02
STEPS = ('resolve', 'clone', 'rewrite', 'import', 'log', 'holds', 'members', 'aside', 'destroys', 'renames',
         'properties', 'rollback', 'mount')
BETWEEN = STEPS[4:12]
COUNTS = ('cache_fetches', 'cache_filled', 'cache_present_blocks')
SPLIT = ('clone', 'start', 'labels', 'rewrite', 'import', 'premises', 'between', 'mount', 'read', 'other')
CELLS = ('base', 'v1t', 'v4t', 'd1000', 's1000', 'f2m', 'frag')
# The time limits met, by the words that say so.
LIMITS = (
    ('the rig\'s limit for one restore', r'the rig stopped the restore after'),
    ('the agent\'s limit for the serve\'s start (120 s)', r'gave no device within'),
    ('a time limit of the agent for a command', r'timed ?out|TimedOut|within its time limit|past its limit|did not end'),
    ('the manifest\'s size (1 MiB)', r'at most 1048576|manifest.*(too large|at most)'),
    ('free space', r'No space left|ENOSPC|os error 28'),
    ('memory', r'Cannot allocate memory|ENOMEM|os error 12|out of memory'),
)


# ------------------------------------------------------------------ readers

def lines(path):
    try:
        with open(path, encoding='utf-8', errors='replace') as f:
            return f.read().splitlines()
    except OSError:
        return []


def tsv(path):
    """The first two columns of a table, the last line of a key taken."""
    out = {}
    for ln in lines(path):
        w = ln.split('\t')
        if len(w) >= 2:
            out[w[0]] = w[1]
    return out


def rows(path):
    return [ln.split('\t') for ln in lines(path) if ln.strip()]


def num(v):
    try:
        return int(v)
    except (TypeError, ValueError):
        return None


def median(vals):
    v = sorted(x for x in vals if x is not None)
    if not v:
        return None
    n = len(v)
    return v[n // 2] if n % 2 else (v[n // 2 - 1] + v[n // 2]) / 2


def step_line(ln):
    """(NAME, START, END) of a step line, else None."""
    w = ln.split()
    if len(w) == 4 and w[0] == 'step' and w[2].isdigit() and w[3].isdigit():
        return w[1], int(w[2]), int(w[3])
    return None


def parse_status(text):
    out = {}
    for ln in text.splitlines():
        k, _, v = ln.partition(' ')
        if re.fullmatch(r'[a-z][a-z0-9_]*', k):
            out.setdefault(k, v.strip())
    return out


def mem_of(text):
    """VmHWM and VmLck of a /proc/PID/status, in bytes."""
    out = {}
    for ln in text.splitlines():
        m = re.fullmatch(r'(VmHWM|VmLck):\s+(\d+) kB', ln.strip())
        if m:
            out[m.group(1)] = int(m.group(2)) * 1024
    return out


def store_bytes(text):
    """The bytes the store sent: eth0's transmitted bytes of a
    /proc/PID/net/dev."""
    for ln in text.splitlines():
        name, _, rest = ln.partition(':')
        if name.strip() == 'eth0':
            w = rest.split()
            return int(w[8]) if len(w) > 8 else None
    return None


def slurp(path):
    try:
        with open(path, encoding='utf-8', errors='replace') as f:
            return f.read()
    except OSError:
        return ''


# --------------------------------------------------------------------- leg

class Poll:
    """What is seen of a restore from outside, in seconds from t0."""

    def __init__(self, a, t0):
        self.a = a
        self.t0 = t0
        self.out_at = 0
        self.seen = {}
        self.steps = {}
        self.samples = []
        self.clone_mem = {}
        self.serve_pid = None
        self.serve_mem = {}
        self.serve_read_at_ready = None
        self.next_mounts = 0.0
        self.last = {}
        self.next_last = 0.0
        self.store0 = self.store()

    def now(self):
        return (time.monotonic_ns() - self.t0) / 1e9

    def store(self):
        return store_bytes(slurp(f'/proc/{self.a.store_pid}/net/dev')) if self.a.store_pid else None

    def mark(self, name):
        self.seen.setdefault(name, round(self.now(), 4))

    def status(self):
        try:
            p = subprocess.run([self.a.skyzfsd, 'status', '--dir', os.path.join(self.a.work, 'vol'), '--run-dir',
                                self.a.run_dir], capture_output=True, text=True, timeout=20, check=False)
        except (OSError, subprocess.SubprocessError):
            return {}
        return parse_status(p.stdout) if p.returncode == 0 else {}

    def sample(self, at):
        s = self.status() if 'ready' in self.seen else {}
        b = self.store()
        self.samples.append({'at': at, 't': round(self.now(), 4),
                             'store_bytes': b - self.store0 if None not in (b, self.store0) else None,
                             **{k: num(s.get(k)) for k in COUNTS}})
        return s

    def look(self, pid):
        w = self.a.work
        with open(os.path.join(self.a.dir, 'restore.out'), 'rb') as f:
            f.seek(self.out_at)
            new = f.read()
        whole = new[:new.rfind(b'\n') + 1]
        self.out_at += len(whole)
        # Before the steps: a step's sample asks the status once ready.
        if self.serve_pid is None:
            if os.path.exists(os.path.join(w, 'serve.out')):
                self.mark('serve_begun')
            self.serve_pid = num(slurp(os.path.join(w, 'serve.pid')).strip())
        if self.serve_pid is not None:
            self.serve_mem.update(mem_of(slurp(f'/proc/{self.serve_pid}/status')))
            if 'ready' not in self.seen and re.search(r'^ready .*\n', slurp(os.path.join(w, 'serve.out')), re.M):
                self.mark('ready')
                m = re.search(r'^read_bytes: (\d+)$', slurp(f'/proc/{self.serve_pid}/io'), re.M)
                self.serve_read_at_ready = int(m.group(1)) if m else None
                self.sample('ready')
        else:
            for child in slurp(f'/proc/{pid}/task/{pid}/children').split():
                if '\0clone\0' in slurp(f'/proc/{child}/cmdline'):
                    self.clone_mem.update(mem_of(slurp(f'/proc/{child}/status')))
        for ln in whole.decode('utf-8', 'replace').splitlines():
            st = step_line(ln)
            if st:
                self.steps[st[0]] = [round((x - self.t0) / 1e9, 4) for x in st[1:]]
                self.sample(st[0])
        # How far a restore had come that is stopped inside a step.
        if 'ready' in self.seen and self.now() >= self.next_last:
            self.next_last = self.now() + 5
            st = self.status()
            if st:
                self.last = {'t': round(self.now(), 4), **{k: num(st.get(k)) for k in COUNTS}}
        if 'rollback' in self.steps and self.now() >= self.next_mounts:
            self.next_mounts = self.now() + 0.1
            if self.mounted():
                self.mark('first_mount')

    def mounted(self):
        """The pool's datasets mounted now."""
        n = set()
        for ln in slurp('/proc/self/mounts').splitlines():
            src = ln.split(' ', 1)[0]
            if src == self.a.pool or src.startswith(self.a.pool + '/'):
                n.add(src)
        return len(n)


def leg(a):
    r = {'delay_ms': a.delay, 'rep': a.rep, 'datasets': a.datasets}
    with open(os.path.join(a.dir, 'restore.out'), 'wb') as out, open(os.path.join(a.dir, 'restore.err'), 'wb') as err:
        t0 = time.monotonic_ns()
        p = Poll(a, t0)
        child = subprocess.Popen(a.command, stdin=subprocess.DEVNULL, stdout=out, stderr=err)
        why = ''
        while child.poll() is None:
            p.look(child.pid)
            if p.now() > a.limit:
                why = (f'the rig stopped the restore after {a.limit} s, its last step done '
                       f'{list(p.steps)[-1] if p.steps else "none"}')
                child.send_signal(signal.SIGKILL)
                child.wait()
                break
            time.sleep(POLL_S)
        r['agent_s'] = round(p.now(), 4)
        r['rc'] = child.returncode
        r['read_ok'] = False
        # The last steps' samples come before the read, so that none counts
        # what the read fetched; what they take is not in the time.
        p.look(child.pid)
        if child.returncode == 0:
            begin = time.monotonic_ns()
            try:
                got = subprocess.run(['head', '-c', '64', a.read], capture_output=True, timeout=600, check=False)
                r['read_ok'] = got.returncode == 0 and bool(got.stdout)
            except subprocess.SubprocessError as e:
                why = f'the read of the file: {e}'
            r['read_s'] = round(r['agent_s'] + (time.monotonic_ns() - begin) / 1e9, 4)
    st = p.sample('end')
    r['mounted'] = p.mounted()
    r['err'] = why or (' '.join(slurp(os.path.join(a.dir, 'restore.err')).split())[-900:] if r['rc'] else '')
    r.update(steps=p.steps, seen=p.seen, samples=p.samples, last=p.last, clone_mem=p.clone_mem, serve_mem=p.serve_mem,
             serve_read_bytes_at_ready=p.serve_read_at_ready)
    files = {}
    for name in ('vol/present.map', 'vol/intent.map', 'vol/home.img', 'manifest'):
        try:
            s = os.stat(os.path.join(a.work, name))
            files[os.path.basename(name)] = {'bytes': s.st_size, 'allocated': s.st_blocks * 512}
        except OSError:
            pass
    r['files'] = files
    with open(os.path.join(a.dir, 'status-after.txt'), 'w', encoding='utf-8') as f:
        f.writelines(f'{k} {v}\n' for k, v in st.items())
    with open(os.path.join(a.dir, 'leg.json'), 'w', encoding='utf-8') as f:
        json.dump(r, f, indent=1)
        f.write('\n')
    return 0


# ----------------------------------------------------------------- mkfiles

FILES_A_DIR = 1000


def make_some(job):
    root, first, count = job
    d = ''
    for i in range(first, first + count):
        if i % FILES_A_DIR == 0 or not d:
            d = os.path.join(root, f'm{i // FILES_A_DIR:05d}')
            os.makedirs(d, exist_ok=True)
        fd = os.open(os.path.join(d, f'f{i:08d}'), os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o644)
        os.write(fd, b'%063d\n' % i)
        os.close(fd)
    return count


def mkfiles(roots, count, workers=4):
    """COUNT files of 64 bytes, FILES_A_DIR a directory, spread over ROOTS."""
    jobs, i = [], 0
    while i < count:
        n = min(FILES_A_DIR, count - i)
        jobs.append((roots[(i // FILES_A_DIR) % len(roots)], i, n))
        i += n
    with multiprocessing.Pool(workers) as pool:
        return sum(pool.imap_unordered(make_some, jobs, chunksize=4))


# ----------------------------------------------------------------- present

CALL = re.compile(r'^(\d+)\s+(\d+\.\d+) (\w+)\((.*)$')
RESUMED = re.compile(r'^(\d+)\s+(\d+\.\d+) <\.\.\. (\w+) resumed>(.*)$')
RESULT = re.compile(r'= (-?\d+|0x[0-9a-f]+)[^<]*(?:<(\d+\.\d+)>)?\s*$')


def present_load(trace):
    """The load of present.map in the lines of `strace -f -y -ttt -T`:
    the bytes and seconds of its reads; `check_s`, the seconds from the
    last read's end to that thread giving a mapping of the buffer's size
    back (every page's checksum checked and the map built); `load_s`, from
    the first call on the file to there; and the bytes written to it."""
    begun = {}
    calls = []
    for ln in trace:
        m = CALL.match(ln)
        if m:
            pid, t, name, rest = m.group(1), float(m.group(2)), m.group(3), m.group(4)
            if rest.rstrip().endswith('<unfinished ...>'):
                begun[pid] = (t, name, rest)
                continue
        else:
            m = RESUMED.match(ln)
            if not m or m.group(1) not in begun:
                continue
            pid = m.group(1)
            t, name, rest = begun.pop(pid)
            rest += m.group(4)
        res = RESULT.search(rest)
        if res:
            calls.append((pid, t, name, rest, int(res.group(1), 0), float(res.group(2) or 0)))
    calls.sort(key=lambda c: c[1])
    r = {'read_bytes': 0, 'read_s': 0.0, 'reads': 0, 'check_s': None, 'load_s': None, 'written_bytes': 0}
    first = last = None
    for pid, t, name, rest, res, took in calls:
        if last and pid == last[0] and name == 'munmap':
            size = re.match(r'0x[0-9a-f]+, (\d+)\)', rest)
            if size and int(size.group(1)) >= r['read_bytes']:
                r['check_s'] = t - last[1]
                r['load_s'] = t + took - first
                last = None
        if '/present.map>' not in re.split(r'[,)]', rest, maxsplit=1)[0]:
            continue
        first = t if first is None else first
        if name == 'pread64' and res > 0:
            r['read_bytes'] += res
            r['read_s'] += took
            r['reads'] += 1
            last = (pid, t + took)
        elif name == 'pwrite64' and res > 0:
            r['written_bytes'] += res
    return r


# ----------------------------------------------------------------- summary

def split(g):
    """The parts of a restore that ended and was read, in seconds."""
    s, seen = g.get('steps', {}), g.get('seen', {})
    if any(n not in s for n in STEPS) or 'ready' not in seen or g.get('read_s') is None:
        return None

    def dur(n):
        return s[n][1] - s[n][0]
    # A poll is late, and never before the step it lies in.
    ready = min(max(seen['ready'], s['clone'][0]), s['clone'][1])
    r = {'clone': dur('resolve'), 'start': ready - s['clone'][0], 'labels': s['clone'][1] - ready,
         'rewrite': dur('rewrite'), 'import': dur('import'), 'premises': s['log'][0] - s['import'][1], 'between': sum(dur(n) for n in BETWEEN),
         'mount': dur('mount'), 'read': g['read_s'] - g['agent_s']}
    r['other'] = g['read_s'] - sum(r.values())
    return r


def limit_of(words):
    for name, pat in LIMITS:
        if re.search(pat, words, re.I):
            return name
    return None


def how_far(g):
    """Where a restore that failed had come, in words."""
    if not g.get('agent_s'):
        return ''
    steps = list(g.get('steps') or {})
    last = g.get('last') or {}
    text = f"ended after {g['agent_s']:.1f} s, the last step done " + (
        f"`{steps[-1]}` at {g['steps'][steps[-1]][1]:.1f} s" if steps else 'none')
    if last.get('cache_fetches') is not None:
        text += f", {last['cache_fetches']} fetches at {last['t']:.1f} s"
    return text + ': '


def word_of(g):
    """(word, why) of a leg: MEASURED, or FAILED, or ERROR."""
    if not g or 'rc' not in g:
        return 'ERROR', 'no leg.json'
    if g['rc'] != 0:
        return 'FAILED', how_far(g) + f"the restore ended {g['rc']}: {g.get('err', '')}"
    if not g.get('read_ok'):
        return 'FAILED', f"restored, but the file was not read {g.get('err', '')}".strip()
    if g.get('mounted', 0) < g['datasets'] - 1:
        return 'FAILED', f"{g.get('mounted')} datasets mounted of {g['datasets'] - 1}"
    if split(g) is None:
        return 'ERROR', 'a step or the ready line was not seen'
    return 'MEASURED', ''


def load_cell(out):
    c = {'out': out, 'plan': tsv(os.path.join(out, 'plan.tsv')), 'source': tsv(os.path.join(out, 'source', 'pool.tsv')),
         'phases': tsv(os.path.join(out, 'phases.tsv')), 'errors': rows(os.path.join(out, 'phase-errors.tsv')),
         'limits': rows(os.path.join(out, 'limits.tsv')), 'files': tsv(os.path.join(out, 'present', 'files.tsv')),
         'load': tsv(os.path.join(out, 'present', 'load.tsv')),
         'mem': {k: mem_of(slurp(os.path.join(out, 'present', f'{k}.mem'))) for k in ('plain', 'traced')},
         'source_mem': mem_of(slurp(os.path.join(out, 'serve-src.mem'))), 'legs': []}
    c['name'] = c['plan'].get('cell', os.path.basename(os.path.normpath(out)))
    for rep in range(1, (num(c['plan'].get('reps')) or 0) + 1):
        for delay in c['plan'].get('delays', '').split():
            label = f'l{delay}{chr(96 + rep)}'
            try:
                g = json.loads(slurp(os.path.join(out, 'legs', label, 'leg.json')))
            except ValueError:
                g = {}
            word, why = word_of(g)
            if not g and not os.path.isdir(os.path.join(out, 'legs', label)):
                word, why = 'NOT RUN', 'no restore was started'
            c['legs'].append({'label': label, 'delay': int(delay), 'word': word, 'why': why, 'g': g,
                              'split': split(g) if word == 'MEASURED' else None})
    return c


def end_sample(g, key):
    return g['samples'][-1].get(key) if g.get('samples') else None


def figures(c, delay):
    """The medians over the measured restores of a cell at a delay, or
    None; with the least and the most first read."""
    legs = [x for x in c['legs'] if x['delay'] == delay and x['word'] == 'MEASURED']
    if not legs:
        return None
    gs = [x['g'] for x in legs]
    first = [g['read_s'] for g in gs]
    r = {'n': len(legs), 'first_read': median(first), 'min': min(first), 'max': max(first),
         'mounted': median([g['steps']['mount'][1] for g in gs]),
         'first_mount': median([g['seen'].get('first_mount') for g in gs]),
         'fetches': median([end_sample(g, 'cache_fetches') for g in gs]),
         'filled': median([end_sample(g, 'cache_filled') for g in gs]),
         'store_bytes': median([end_sample(g, 'store_bytes') for g in gs]),
         'hwm': max((g['serve_mem'].get('VmHWM', 0) for g in gs), default=None),
         'lck': max((g['serve_mem'].get('VmLck', 0) for g in gs), default=None),
         'clone_hwm': max((g['clone_mem'].get('VmHWM', 0) for g in gs), default=None)}
    for k in SPLIT:
        r[k] = median([x['split'][k] for x in legs])
    for k in BETWEEN:
        r['step_' + k] = median([g['steps'][k][1] - g['steps'][k][0] for g in gs])
    return r


def limits_met(c):
    """[(where, limit, words)]: every limit and failure of a cell."""
    out = [(w[0], 'the rig\'s: ' + w[0], w[1] if len(w) > 1 else '') for w in c['limits']]
    for w in c['errors']:
        words = w[1] if len(w) > 1 else ''
        out.append((f'step {w[0]}', limit_of(words) or 'no known limit: a failure', words))
    for x in c['legs']:
        if x['word'] in ('FAILED', 'ERROR'):
            out.append((x['label'], limit_of(x['why']) or 'no known limit: a failure', x['why']))
        elif x['word'] == 'NOT RUN':
            out.append((x['label'], 'not run', x['why']))
    return out


def exit_of(c):
    words = [x['word'] for x in c['legs']]
    if 'FAILED' in words:
        return 1
    if c['errors'] or not words or 'ERROR' in words or 'NOT RUN' in words:
        return 2
    return 0


def secs(v):
    return '-' if v is None else f'{v:.2f}'


def count(v):
    return '-' if v is None else f'{v:.0f}'


def mib(v):
    return '-' if v is None else f'{v / (1 << 20):.1f}'


def table(head, body):
    return ['| ' + ' | '.join(head) + ' |', '|' + '---|' * len(head)] + ['| ' + ' | '.join(b) + ' |' for b in body] + ['']


def cell_text(words):
    return ' '.join(str(words).split()).replace('|', '\\|')[:500]


VMLCK = 'VmLck is locked address space (locked as it is touched), so it is more than what is resident (VmHWM).'


def limits_table(cells):
    body = [[c['name'], w, cell_text(name), cell_text(words)] for c in cells for w, name, words in limits_met(c)]
    if not body:
        return ['No limit was met and nothing failed.', '']
    return table(('cell', 'where', 'limit', 'words'), body)


def present_table(cells):
    body = []
    for c in cells:
        p, ld = c['files'], c['load']
        if not p:
            continue
        body.append([c['name'], c['plan'].get('size_gib', '-'), mib(num(p.get('present.map.bytes'))),
                     mib(num(p.get('present.map.allocated'))), mib(num(p.get('intent.map.bytes'))),
                     mib(num(ld.get('read_bytes'))), ld.get('read_s', '-'), ld.get('check_s', '-'), ld.get('load_s', '-'),
                     mib(num(ld.get('written_bytes'))), secs((num(p['plain_ms']) or 0) / 1000) if 'plain_ms' in p else '-',
                     mib(c['mem']['plain'].get('VmHWM')), mib(c['mem']['plain'].get('VmLck'))])
    return ['present.map\'s load: a kept clone served again on a cold page cache (one start each; the read and the '
            'check from a start under strace, the start and the memory from one without). ' + VMLCK, ''] + table(
        ('cell', 'GiB', 'map MiB', 'on disk MiB', 'intent.map MiB', 'read MiB', 'read s', 'check s', 'load s', 'written MiB',
         'start s', 'VmHWM MiB', 'VmLck MiB'), body)


def leg_table(c):
    body = []
    for x in c['legs']:
        g, s = x['g'], x['split']
        if s is None:
            body.append([x['label'], str(x['delay']), x['word']] + ['-'] * (len(SPLIT) + 6))
            continue
        body.append([x['label'], str(x['delay']), secs(g['read_s']), secs(g['steps']['mount'][1])]
                    + [secs(s[k]) for k in SPLIT]
                    + [count(end_sample(g, 'cache_fetches')), count(end_sample(g, 'cache_filled')),
                       mib(end_sample(g, 'store_bytes')), mib(g['serve_mem'].get('VmHWM')),
                       mib(g['serve_mem'].get('VmLck'))])
    return table(('restore', 'delay ms', 'first read s', 'all mounted s') + SPLIT
                 + ('fetches', 'blocks', 'store MiB', 'VmHWM MiB', 'VmLck MiB'), body)


def step_table(c):
    """What each step fetched, of the first measured restore at a delay."""
    out = []
    for delay in sorted({x['delay'] for x in c['legs']}):
        x = next((y for y in c['legs'] if y['delay'] == delay and y['word'] == 'MEASURED'), None)
        if not x:
            continue
        body, prev = [], {}
        for s in x['g']['samples']:
            row = [s['at'], secs(s['t'])]
            for k, show in (('cache_fetches', count), ('cache_filled', count), ('store_bytes', mib)):
                v = s.get(k)
                row.append('-' if v is None else show(v - (prev.get(k) or 0)))
                prev[k] = v if v is not None else prev.get(k)
            body.append(row)
        out += [f"{x['label']}, what came since the line before (the status is written at most every 100 ms, so a "
                'fetch at a step\'s end can fall to the next):', '']
        out += table(('up to', 'seen at s', 'fetches', 'blocks', 'store MiB'), body)
    return out


def summary(out):
    c = load_cell(out)
    p, src = c['plan'], c['source']
    text = [f"### Restore scale, cell {c['name']}", '',
            f"{p.get('size_gib')} GiB, {src.get('filesystems', '?')} file systems, {src.get('snapshots', '?')} snapshots, "
            f"{p.get('files')} small files; allocated {mib(num(src.get('allocated')))} MiB, capacity "
            f"{src.get('capacity', '?')}%, fragmentation {src.get('fragmentation', '?')}%; the source's daemon peak "
            f"{mib(c['source_mem'].get('VmHWM'))} MiB", '']
    text += leg_table(c) + step_table(c) + present_table([c]) + ['Limits', ''] + limits_table([c])
    text += ['The pool\'s making, s: ' + ', '.join(f'{k} {int(v) / 1000:.1f}' for k, v in c['phases'].items()), '']
    return exit_of(c), '\n'.join(text)


def compare(top):
    images = {}
    for d, _dirs, names in sorted(os.walk(top)):
        if 'plan.tsv' in names:
            c = load_cell(d)
            images.setdefault(c['plan'].get('image', 'an image not named'), []).append(c)
    return '\n'.join(compare_image(image, found) for image, found in sorted(images.items())) or 'No cell was found.'


def compare_image(image, found):
    """The cells of one image side by side."""
    found.sort(key=lambda c: (CELLS.index(c['name']) if c['name'] in CELLS else len(CELLS), c['name']))
    base = next((c for c in found if c['name'] == 'base'), None)
    text = [f'### Restore scale, all cells on {image}', '',
            'Medians of the measured restores (n). Each cell is a runner of its own: a ratio of times to `base` carries '
            'the difference between two machines, the counts do not.', '']
    delays = sorted({x['delay'] for c in found for x in c['legs']})
    for delay in delays:
        b = figures(base, delay) if base else None
        body, more = [], []
        for c in found:
            v = figures(c, delay)
            if v is None:
                body.append([c['name'], '0', 'none measured (Limits)'] + ['-'] * (len(SPLIT) + 9))
                continue
            ratio = f"{v['first_read'] / b['first_read']:.2f}" if b else '-'
            body.append([c['name'], str(v['n']), f"{secs(v['first_read'])} ({secs(v['min'])} to {secs(v['max'])})", ratio,
                         secs(v['first_mount']), secs(v['mounted'])] + [secs(v[k]) for k in SPLIT]
                        + [count(v['fetches']), count(v['filled']), mib(v['store_bytes']), mib(v['hwm']), mib(v['lck']),
                           mib(v['clone_hwm'])])
            more.append([c['name']] + [secs(v['step_' + k]) for k in BETWEEN])
        text += [f'At {delay} ms:', '']
        text += table(('cell', 'n', 'first read s (range)', '/ base', 'first mount s', 'all mounted s') + SPLIT
                      + ('fetches', 'blocks', 'store MiB', 'VmHWM MiB', 'VmLck MiB', 'clone peak MiB'), body)
        text += ['The steps of `between`, s:', ''] + table(('cell',) + BETWEEN, more)
    text += present_table(found) + ['Limits', ''] + limits_table(found)
    missing = [n for n in CELLS if n not in [c['name'] for c in found]]
    if missing:
        text += ['Not in this run: ' + ', '.join(missing), '']
    return '\n'.join(text)


def show(text, path):
    print(text)
    if path:
        with open(path, 'a', encoding='utf-8') as fh:
            fh.write(text + '\n')


def main(argv=None):
    p = argparse.ArgumentParser()
    sub = p.add_subparsers(dest='cmd', required=True)
    q = sub.add_parser('leg')
    for o in ('--dir', '--work', '--run-dir', '--skyzfsd', '--pool', '--read'):
        q.add_argument(o, required=True)
    for o in ('--delay', '--rep', '--limit', '--datasets'):
        q.add_argument(o, type=int, required=True)
    q.add_argument('--store-pid', type=int, default=0)
    q.add_argument('command', nargs='+')
    q = sub.add_parser('mkfiles')
    q.add_argument('--count', type=int, required=True)
    q.add_argument('roots', nargs='+')
    q = sub.add_parser('present')
    q.add_argument('trace')
    for name in ('summary', 'compare'):
        q = sub.add_parser(name)
        q.add_argument('out')
        q.add_argument('--summary')
    a = p.parse_args(argv)
    if a.cmd == 'leg':
        return leg(a)
    if a.cmd == 'mkfiles':
        print(f'made {mkfiles(a.roots, a.count)}')
        return 0
    if a.cmd == 'present':
        with open(a.trace, encoding='utf-8', errors='replace') as fh:
            for k, v in present_load(fh).items():
                print(f'{k}\t{v:.4f}' if isinstance(v, float) else f'{k}\t{v}')
        return 0
    if a.cmd == 'compare':
        show(compare(a.out), a.summary)
        return 0
    rc, text = summary(a.out)
    show(text, a.summary)
    return rc


if __name__ == '__main__':
    sys.exit(main())
