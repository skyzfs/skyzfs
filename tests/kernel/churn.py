#!/usr/bin/env python3
"""The efficiency harness's workload (M4.T0b; docs/skyzfs-m4-t0-plan.md §2).

    churn.py run ROOT TSV --seed S [--mode fill|churn] [--target F] [--band LO HI] [--rate MIB]
                          [--fsync-every N] [--stop FILE] [--max-seconds N] [--max-bytes N]
    churn.py snapshots DATASET LOG --every S --keep N --stop FILE

`run`: files of log-uniform sizes from 4 KiB to 8 MiB in 64 directories
under ROOT, deterministic from the seed. In `fill` mode only new files,
until the file system's fill reaches --target. In `churn` mode the
operations are drawn as 50% partial overwrites (a random 4 KiB to 1 MiB
range of an existing file), 30% new files and 20% deletes, steered so
that the fill stays in --band: at or over HI a new file becomes a delete,
at or under LO a delete becomes a new file. One operation in
--fsync-every (10) ends with an fsync of its file. --rate limits the
bytes written in MiB/s (0: none). The data is incompressible (slices of
a random buffer made from the seed). The fill is the file system's own,
from statvfs: (blocks - free) / blocks.

It stops at the first of: the file FILE exists, --max-seconds, the bytes
written reaching --max-bytes, or (fill mode) the target. A line a
second, and one at the end, goes to TSV (tab-separated, cumulative):
`t_s written deleted files fill ops overwrites news deletes fsyncs enospc`,
and the last line is `end` with the same columns. A write that meets
ENOSPC deletes a file instead and is counted. Exit 0, or 2 on an error
the run cannot go on from.

`snapshots`: `zfs snapshot DATASET@effN` every S seconds, and `zfs
destroy` of the oldest beyond N kept, until FILE exists. One line per
command to LOG: `t_s snapshot|destroy NAME rc ms`. A command that fails
is logged and the next tick goes on; the end line is `end taken N
destroyed M failed F`.
"""
import argparse
import errno
import math
import os
import random
import subprocess
import sys
import time

MIN_SIZE = 4 << 10
MAX_SIZE = 8 << 20
OVER_MIN = 4 << 10
OVER_MAX = 1 << 20
DIRS = 64
BUF = 32 << 20
MIX = (('overwrite', 50), ('new', 30), ('delete', 20))


def log_uniform(rng, lo, hi, align=4096):
    v = math.exp(rng.uniform(math.log(lo), math.log(hi)))
    return max(lo, min(hi, int(v) // align * align))


def statvfs_fill(root):
    s = os.statvfs(root)
    return (s.f_blocks - s.f_bfree) / s.f_blocks if s.f_blocks else 0.0


class Churn:
    """The generator. fill(), clock() and sleep() are injectable for the tests."""

    def __init__(self, root, seed, fill=None, clock=time.monotonic, sleep=time.sleep, max_size=MAX_SIZE,
                 over_max=OVER_MAX, buf=BUF):
        self.root = root
        self.rng = random.Random(seed)
        self.data = random.Random(seed ^ 0x5eed).randbytes(buf)
        self.fill = fill or (lambda: statvfs_fill(root))
        self.clock = clock
        self.sleep = sleep
        self.max_size = max_size
        self.over_max = min(over_max, max_size)
        self.files = []                # [path, size]
        self.next_id = 0
        self.c = {'written': 0, 'deleted': 0, 'ops': 0, 'overwrites': 0, 'news': 0, 'deletes': 0, 'fsyncs': 0,
                  'enospc': 0}
        self.trace = []                # (op, path, offset, length) for the tests
        for d in range(DIRS):
            os.makedirs(os.path.join(root, f'd{d:02d}'), exist_ok=True)

    def chunk(self, n):
        off = self.rng.randrange(0, len(self.data) - min(n, len(self.data)) + 1)
        return memoryview(self.data)[off:off + n] if n <= len(self.data) else None

    def write_at(self, path, offset, n, sync, create=False):
        flags = os.O_WRONLY | (os.O_CREAT | os.O_TRUNC if create else 0)
        fd = os.open(path, flags, 0o644)
        try:
            os.lseek(fd, offset, os.SEEK_SET)
            left = n
            while left:
                k = min(left, len(self.data))
                os.write(fd, self.chunk(k))
                left -= k
            if sync:
                os.fsync(fd)
                self.c['fsyncs'] += 1
        finally:
            os.close(fd)
        self.c['written'] += n

    def op_new(self, sync):
        size = log_uniform(self.rng, MIN_SIZE, self.max_size)
        path = os.path.join(self.root, f'd{self.next_id % DIRS:02d}', f'f{self.next_id}')
        self.next_id += 1
        self.trace.append(('new', path, 0, size))
        self.files.append([path, size])
        self.c['news'] += 1
        self.write_at(path, 0, size, sync, create=True)

    def op_overwrite(self, sync):
        f = self.files[self.rng.randrange(len(self.files))]
        n = min(log_uniform(self.rng, OVER_MIN, self.over_max), f[1])
        off = self.rng.randrange(0, (f[1] - n) // 4096 + 1) * 4096
        self.trace.append(('overwrite', f[0], off, n))
        self.c['overwrites'] += 1
        self.write_at(f[0], off, n, sync)

    def op_delete(self):
        i = self.rng.randrange(len(self.files))
        path, size = self.files[i]
        self.files[i] = self.files[-1]
        self.files.pop()
        self.trace.append(('delete', path, 0, size))
        os.unlink(path)
        self.c['deletes'] += 1
        self.c['deleted'] += size

    def draw(self, mode, band, fill):
        if mode == 'fill':
            return 'new'
        x = self.rng.randrange(100)
        op = 'overwrite' if x < 50 else ('new' if x < 80 else 'delete')
        if op == 'new' and fill >= band[1]:
            op = 'delete'
        elif op == 'delete' and fill <= band[0]:
            op = 'new'
        if op != 'new' and not self.files:
            op = 'new'
        return op

    def step(self, mode, band, fsync_every):
        fill = self.fill()
        op = self.draw(mode, band, fill)
        self.c['ops'] += 1
        sync = fsync_every > 0 and self.c['ops'] % fsync_every == 0
        try:
            if op == 'new':
                self.op_new(sync)
            elif op == 'overwrite':
                self.op_overwrite(sync)
            else:
                self.op_delete()
        except OSError as e:
            if e.errno != errno.ENOSPC or not self.files:
                raise
            self.c['enospc'] += 1
            self.op_delete()
        return op

    def line(self, t0, tag=None):
        c = self.c
        cols = [tag or f'{self.clock() - t0:.1f}', c['written'], c['deleted'], len(self.files),
                f'{self.fill():.4f}', c['ops'], c['overwrites'], c['news'], c['deletes'], c['fsyncs'], c['enospc']]
        return '\t'.join(str(x) for x in cols)

    def run(self, out, mode='churn', target=0.70, band=(0.65, 0.75), rate_mib=0, fsync_every=10, stop=None,
            max_seconds=0, max_bytes=0):
        t0 = self.clock()
        last = t0
        rate = rate_mib * (1 << 20)
        while True:
            now = self.clock()
            if stop and os.path.exists(stop):
                break
            if max_seconds and now - t0 >= max_seconds:
                break
            if max_bytes and self.c['written'] >= max_bytes:
                break
            if mode == 'fill' and self.fill() >= target:
                break
            if rate:
                ahead = self.c['written'] / rate - (now - t0)
                if ahead > 0:
                    self.sleep(min(ahead, 0.5))
                    continue
            self.step(mode, band, fsync_every)
            if self.clock() - last >= 1:
                last = self.clock()
                out.write(self.line(t0) + '\n')
                out.flush()
        out.write(self.line(t0, 'end') + '\n')
        out.flush()


def snapshots(dataset, log, every, keep, stop, run=None, clock=time.monotonic, sleep=time.sleep, ticks=None):
    """The snapshotter. run(cmd) -> rc is injectable for the tests; ticks bounds the loop for them."""
    run = run or (lambda cmd: subprocess.run(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                             timeout=120).returncode)
    t0 = clock()
    kept, n = [], 0
    taken = destroyed = failed = 0
    while not os.path.exists(stop) and (ticks is None or n < ticks):
        tick = clock()
        name = f'{dataset}@eff{n}'
        n += 1
        b = clock()
        rc = run(['zfs', 'snapshot', name])
        log.write(f'{tick - t0:.1f}\tsnapshot\t{name}\t{rc}\t{(clock() - b) * 1000:.0f}\n')
        if rc == 0:
            kept.append(name)
            taken += 1
        else:
            failed += 1
        while len(kept) > keep:
            old = kept.pop(0)
            b = clock()
            rc = run(['zfs', 'destroy', old])
            log.write(f'{clock() - t0:.1f}\tdestroy\t{old}\t{rc}\t{(clock() - b) * 1000:.0f}\n')
            if rc == 0:
                destroyed += 1
            else:
                failed += 1
        log.flush()
        wait = every - (clock() - tick)
        if wait > 0:
            sleep(wait)
    log.write(f'end\ttaken\t{taken}\tdestroyed\t{destroyed}\tfailed\t{failed}\n')
    log.flush()
    return taken, destroyed, failed


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    sub = ap.add_subparsers(dest='cmd', required=True)
    r = sub.add_parser('run')
    r.add_argument('root')
    r.add_argument('tsv')
    r.add_argument('--seed', type=int, required=True)
    r.add_argument('--mode', choices=('fill', 'churn'), default='churn')
    r.add_argument('--target', type=float, default=0.70)
    r.add_argument('--band', type=float, nargs=2, default=(0.65, 0.75))
    r.add_argument('--rate', type=float, default=0)
    r.add_argument('--fsync-every', type=int, default=10)
    r.add_argument('--stop')
    r.add_argument('--max-seconds', type=float, default=0)
    r.add_argument('--max-bytes', type=int, default=0)
    s = sub.add_parser('snapshots')
    s.add_argument('dataset')
    s.add_argument('log')
    s.add_argument('--every', type=float, required=True)
    s.add_argument('--keep', type=int, required=True)
    s.add_argument('--stop', required=True)
    try:
        a = ap.parse_args(argv)
    except SystemExit:
        return 2
    if a.cmd == 'snapshots':
        with open(a.log, 'a') as log:
            snapshots(a.dataset, log, a.every, a.keep, a.stop)
        return 0
    if not a.band[0] < a.band[1]:
        print('churn.py: --band LO HI with LO < HI', file=sys.stderr)
        return 2
    try:
        with open(a.tsv, 'a') as out:
            Churn(a.root, a.seed).run(out, a.mode, a.target, tuple(a.band), a.rate, a.fsync_every, a.stop,
                                      a.max_seconds, a.max_bytes)
    except OSError as e:
        print(f'churn.py: {e}', file=sys.stderr)
        return 2
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
