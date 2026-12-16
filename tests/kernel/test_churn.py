#!/usr/bin/env python3
"""Tests of churn.py, the efficiency harness's workload (plan §2, step 4): seeded repeatability, the
operation mix, the fill band, the rate limit, the stops, and the snapshotter."""
import io
import os
import shutil
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import churn  # noqa: E402


class Clock:
    def __init__(self):
        self.t = 0.0

    def __call__(self):
        return self.t

    def sleep(self, s):
        self.t += s


def small(root, seed, fill=None, clock=None):
    clock = clock or Clock()
    return churn.Churn(root, seed, fill=fill or (lambda: 0.70), clock=clock, sleep=clock.sleep,
                       max_size=64 << 10, over_max=16 << 10, buf=1 << 20), clock


class Base(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.mkdtemp(prefix='churn-')

    def tearDown(self):
        shutil.rmtree(self.d)

    def root(self, name):
        p = os.path.join(self.d, name)
        os.makedirs(p)
        return p


class TestChurn(Base):
    def test_one_seed_gives_one_sequence(self):
        def trace(name, seed):
            c, _ = small(self.root(name), seed)
            for _ in range(300):
                c.step('churn', (0.65, 0.75), 10)
            return [(op, os.path.relpath(p, c.root), o, n) for op, p, o, n in c.trace]
        a, b, other = trace('a', 7), trace('b', 7), trace('c', 8)
        self.assertEqual(a, b)
        self.assertNotEqual(a, other)

    def test_the_mix_in_the_band_is_50_30_20(self):
        c, _ = small(self.root('m'), 1)
        for _ in range(3000):
            c.step('churn', (0.65, 0.75), 10)
        ops = [t[0] for t in c.trace]
        n = len(ops)
        self.assertAlmostEqual(ops.count('overwrite') / n, 0.50, delta=0.04)
        self.assertAlmostEqual(ops.count('new') / n, 0.30, delta=0.04)
        self.assertAlmostEqual(ops.count('delete') / n, 0.20, delta=0.04)

    def test_over_the_band_no_new_file_and_under_it_no_delete(self):
        hi, _ = small(self.root('hi'), 2, fill=lambda: 0.80)
        for _ in range(20):
            hi.op_new(False)
        hi.trace.clear()
        for _ in range(300):
            if not hi.files:
                break
            hi.step('churn', (0.65, 0.75), 10)
        self.assertNotIn('new', [t[0] for t in hi.trace if hi.files])
        lo, _ = small(self.root('lo'), 2, fill=lambda: 0.60)
        for _ in range(300):
            lo.step('churn', (0.65, 0.75), 10)
        self.assertNotIn('delete', [t[0] for t in lo.trace])

    def test_fill_mode_writes_new_files_until_the_target(self):
        level = {'f': 0.0}
        c, _ = small(self.root('f'), 3, fill=lambda: level['f'])
        orig = c.op_new

        def grow(sync):
            orig(sync)
            level['f'] += 0.05
        c.op_new = grow
        out = io.StringIO()
        c.run(out, mode='fill', target=0.70)
        self.assertEqual({t[0] for t in c.trace}, {'new'})
        self.assertEqual(len(c.trace), 14)
        self.assertTrue(out.getvalue().splitlines()[-1].startswith('end\t'))

    def test_the_rate_limit_holds_the_bytes_written_per_second(self):
        clock = Clock()
        c, _ = small(self.root('r'), 4, clock=clock)
        orig = c.write_at

        def timed(*a, **k):
            orig(*a, **k)
            clock.t += 0.001                    # each write takes a millisecond
        c.write_at = timed
        out = io.StringIO()
        c.run(out, rate_mib=1, max_seconds=30)
        self.assertLessEqual(c.c['written'], (30 + 1) * (1 << 20))
        self.assertGreaterEqual(c.c['written'], 25 * (1 << 20))
        lines = out.getvalue().splitlines()
        self.assertGreaterEqual(len(lines), 25)

    def test_without_a_rate_and_with_max_bytes(self):
        c, _ = small(self.root('b'), 5)
        c.run(io.StringIO(), max_bytes=2 << 20)
        self.assertGreaterEqual(c.c['written'], 2 << 20)
        self.assertLess(c.c['written'], (2 << 20) + (64 << 10))

    def test_the_stop_file(self):
        stop = os.path.join(self.d, 'stop')
        open(stop, 'w').close()
        c, _ = small(self.root('s'), 6)
        out = io.StringIO()
        c.run(out, stop=stop)
        self.assertEqual(c.c['ops'], 0)
        self.assertEqual(out.getvalue().split('\t')[0], 'end')

    def test_one_op_in_ten_fsyncs_and_files_are_on_disk(self):
        c, _ = small(self.root('y'), 7)
        for _ in range(100):
            c.step('churn', (0.65, 0.75), 10)
        self.assertEqual(c.c['fsyncs'], sum(1 for i in range(1, 101) if i % 10 == 0
                                            and c.trace[i - 1][0] != 'delete'))
        for p, size in c.files:
            self.assertEqual(os.path.getsize(p), size)
        sizes = [n for op, _, _, n in c.trace if op == 'new']
        self.assertTrue(all(4096 <= n <= 64 << 10 and n % 4096 == 0 for n in sizes))

    def test_the_data_is_incompressible(self):
        import zlib
        c, _ = small(self.root('z'), 8)
        blob = bytes(c.data[:1 << 20])
        self.assertGreater(len(zlib.compress(blob)), 0.99 * len(blob))

    def test_enospc_deletes_instead(self):
        c, _ = small(self.root('e'), 9)
        for _ in range(5):
            c.op_new(False)

        def full(*a, **k):
            raise OSError(28, 'No space left on device')
        c.write_at = full
        c.step('fill', (0.65, 0.75), 10)
        self.assertEqual((c.c['enospc'], c.c['deletes']), (1, 1))

    def test_usage_errors(self):
        self.assertEqual(churn.main(['run']), 2)
        self.assertEqual(churn.main(['run', self.d, os.path.join(self.d, 't'), '--seed', '1', '--band', '0.8',
                                     '0.7']), 2)


class TestSnapshots(Base):
    def test_takes_every_tick_and_keeps_n(self):
        cmds = []
        clock = Clock()
        log = io.StringIO()
        taken, destroyed, failed = churn.snapshots('p/fs', log, 2, 3, os.path.join(self.d, 'never'),
                                                   run=lambda c: cmds.append(c) or 0, clock=clock,
                                                   sleep=clock.sleep, ticks=10)
        self.assertEqual((taken, destroyed, failed), (10, 7, 0))
        snaps = [c[2] for c in cmds if c[1] == 'snapshot']
        gone = [c[2] for c in cmds if c[1] == 'destroy']
        self.assertEqual(snaps, [f'p/fs@eff{i}' for i in range(10)])
        self.assertEqual(gone, [f'p/fs@eff{i}' for i in range(7)])
        self.assertAlmostEqual(clock.t, 20.0)
        self.assertTrue(log.getvalue().splitlines()[-1].startswith('end\ttaken\t10'))

    def test_a_failed_snapshot_is_logged_and_not_kept(self):
        clock = Clock()
        rcs = iter([0, 1, 0, 0, 0, 0])
        cmds = []

        def run(c):
            cmds.append(c)
            return next(rcs) if c[1] == 'snapshot' else 0
        taken, destroyed, failed = churn.snapshots('p/fs', io.StringIO(), 1, 1, os.path.join(self.d, 'never'),
                                                   run=run, clock=clock, sleep=clock.sleep, ticks=3)
        self.assertEqual((taken, destroyed, failed), (2, 1, 1))
        self.assertEqual([c[2] for c in cmds if c[1] == 'destroy'], ['p/fs@eff0'])


if __name__ == '__main__':
    unittest.main()
