#!/usr/bin/env python3
"""Tests of m39_pilot.py's figures, on a made-up OUT (no kernel)."""
import io
import json
import os
import sys
import tempfile
import unittest
from contextlib import redirect_stdout

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import m39_pilot as mp  # noqa: E402

GIB = 1 << 30


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, 'w', encoding='utf-8') as f:
        f.write(text)


def polls(path, rows):
    write(path, ''.join(json.dumps(r) + '\n' for r in rows))


def tsv(path, kv):
    write(path, ''.join(f'{k}\t{v}\n' for k, v in kv.items()))


class Figures(unittest.TestCase):
    def setUp(self):
        self.t = tempfile.TemporaryDirectory()
        self.out = self.t.name

    def tearDown(self):
        self.t.cleanup()

    def rows(self):
        with redirect_stdout(io.StringIO()):
            mp.main(['figures', self.out])
        with open(os.path.join(self.out, 'figures.tsv'), encoding='utf-8') as f:
            return [ln.rstrip('\n').split('\t') for ln in f]

    def find(self, rows, prefix):
        got = [r for r in rows if r[0].startswith(prefix)]
        self.assertTrue(got, f'no row {prefix!r} in {[r[0] for r in rows]}')
        return got[0]

    def test_an_empty_out_reads_not_reached_and_never_a_number(self):
        rows = self.rows()
        self.assertEqual(self.find(rows, '1 machine')[1], 'ERROR')
        for p in ('2 seed', '3 tpcb', '7 mount', '6 hold at depth 256', '6 hold at depth 64',
                  '4 hydration hyd32', '4 hydration hydmax'):
            self.assertEqual(self.find(rows, p)[1], 'NOT REACHED', p)

    def test_the_machine(self):
        write(os.path.join(self.out, 'facts.txt'),
              'nproc 4\nMemTotal: 17179869184\ndf / 77309411328 32212254720 root\n'
              'zfs_param zfs_dirty_data_max 1717986918\nzfs_param zfs_vdev_max_active 1000\n')
        rows = self.rows()
        self.assertEqual(self.find(rows, '1 vCPU')[1], '4')
        self.assertEqual(self.find(rows, '1 RAM')[1], '16.00')
        self.assertEqual(self.find(rows, '1 free on /')[1], '30.0')
        self.assertEqual(self.find(rows, '1 zfs_dirty_data_max')[1], '1638')

    def test_the_seed_rate_is_data_over_wall_time(self):
        d = os.path.join(self.out, 'm39-seed')
        tsv(os.path.join(d, 'leg.tsv'), {'mode': 'separate', 'scale': 100, 'size_bytes': 64 * GIB,
                                         'serve_ms': 1000, 'done_ms': 11000})
        polls(os.path.join(d, 'polls.jsonl'), [
            {'ms': 1000, 's': {'upload_state': 'idle', 'uploaded': '0', 'upload_blocks': '0'}},
            {'ms': 2000, 's': {'upload_state': 'reading', 'uploaded': '0', 'upload_blocks': '0'}},
            {'ms': 7000, 's': {'upload_state': 'idle', 'uploaded': '1', 'upload_blocks': str(256 * 100),
                               'upload_rule': 'whole'}},
        ])
        rows = self.rows()
        self.assertEqual(self.find(rows, '2 seed data uploaded')[1], '100')
        self.assertEqual(self.find(rows, '2 seed upload speed (wall)')[1], '10.0')
        self.assertEqual(self.find(rows, '2 seed upload speed (uploader busy)')[1], '20.0')

    def test_tpcb_write_rate_from_the_device(self):
        d = os.path.join(self.out, 'm39-tpcb')
        write(os.path.join(d, 'tpcb.pgbench'), 'progress: 10.0 s, 900.0 tps, lat 8 ms stddev 1\n'
              'tps = 1000.5 (without initial connection time)\n')
        tsv(os.path.join(d, 'dev.tsv'), {'dev': '/dev/ublkb0', 't0_ms': 0, 't1_ms': 10000, 'wsect0': 0,
                                         'wsect1': 2048 * 500, 'rsect0': 0, 'rsect1': 0})
        rows = self.rows()
        self.assertEqual(self.find(rows, '3 tpcb tps')[1], '1000')
        self.assertEqual(self.find(rows, '3 tpcb write rate')[1], '50.0')

    def hold(self, depth, held, past):
        d = os.path.join(self.out, f'hold-{depth}')
        tsv(os.path.join(d, 'leg.tsv'), {'depth': depth, 'pg_start_ms': 0, 'down_ms': 10000, 'up_ms': 20000,
                                         'pgbench_rc': 0})
        polls(os.path.join(d, 'polls.jsonl'), [
            {'ms': 0, 's': {'cache_writes_held_max': '0', 'cache_past_bound': '0', 'held_max': '3',
                            'depth': str(depth), 'cache_held_oldest_ms': '0'}},
            {'ms': 1, 's': {'cache_writes_held_max': str(held), 'cache_past_bound': str(past), 'held_max': '9',
                            'depth': str(depth), 'cache_held_oldest_ms': '700', 'cache_held_longest_ms': '900',
                            'cache_fetching_bytes_max': '4096'}},
            {'ms': 2, 's': {'cache_writes_held_max': str(held), 'cache_past_bound': str(past), 'held_max': '9',
                            'depth': str(depth), 'cache_held_oldest_ms': '0', 'cache_held_longest_ms': '900',
                            'cache_fetching_bytes_max': '4096'}},
        ])
        write(os.path.join(d, 'hold.pgbench'), 'progress: 5.0 s, 100.0 tps\nprogress: 15.0 s, 0.0 tps\n'
              'progress: 20.0 s, 50.0 tps\nprogress: 25.0 s, 90.0 tps\ntps = 60.0 (without initial connection time)\n')

    def test_both_zero_is_hold_not_reached_never_a_pass(self):
        self.hold(256, 0, 0)
        self.hold(64, 2, 1)
        rows = self.rows()
        self.assertIn('hold not reached', self.find(rows, '6 depth 256: hold')[0])
        self.assertIn('hold reached', self.find(rows, '6 depth 64: hold')[0])
        self.assertEqual(self.find(rows, '6 depth 64: hold')[1], 'held_max 9 of depth 64')
        self.assertEqual(self.find(rows, '6 depth 64: oldest hold')[1], '700 / 900')
        self.assertIn('min 0, mean 25, 1 of 2 intervals at 0 tps', self.find(rows, '6 depth 64: tpcb')[3])

    def test_mount_time_and_steps(self):
        d = os.path.join(self.out, 'm10a')
        tsv(os.path.join(d, 'leg.tsv'), {'rc': 0, 'wall_ns': 12_500_000_000, 'delay_ms': 10, 'size_gib': 64})
        write(os.path.join(d, 'restore.out'), 'step clone 0 4000000000\nstep import 4000000000 9000000000\n'
              'step mount 9000000000 10000000000\nfact mounted 2 by_canmount 2 explicit 0\n')
        write(os.path.join(d, 'status-after.txt'), 'cache_fetches 12\ncache_filled 300\n')
        tsv(os.path.join(self.out, 'm0a', 'leg.tsv'), {'rc': 1, 'err': 'refused'})
        rows = self.rows()
        r = self.find(rows, '7 mount m10a')
        self.assertEqual(r[1], '12.50')
        self.assertIn('import 5.00', r[3])
        self.assertIn('cache_fetches 12', r[3])
        self.assertEqual(self.find(rows, '7 mount m0a')[1], 'ERROR')

    def test_hydration_rate_and_du(self):
        d = os.path.join(self.out, 'hydmax')
        tsv(os.path.join(d, 'leg.tsv'), {'rc': 0, 'delay_ms': 10, 'size_gib': 16, 'end': 'promoted',
                                         'waited_s': 30})
        polls(os.path.join(d, 'polls.jsonl'), [
            {'ms': 0, 's': {'cache_hydrate': 'running', 'cache_hydrated': '0', 'cache_hydrate_fetched': '0',
                            'cache_hydrate_total': str(4 * GIB // 4096)}},
            {'ms': 10000, 's': {'cache_hydrate': 'promoted', 'cache_hydrated': str(4 * GIB // 4096),
                                'cache_hydrate_fetched': str(GIB // 4096),
                                'cache_hydrate_total': str(4 * GIB // 4096)}},
        ])
        tsv(os.path.join(d, 'du.tsv'), {'du_bytes': GIB // 2, 'apparent_bytes': 4 * GIB, 'pool_alloc_bytes': GIB // 4})
        rows = self.rows()
        self.assertEqual(self.find(rows, '4 hydration walk hydmax')[1], '409.6')
        r = self.find(rows, '5 du of the image after hydmax')
        self.assertEqual(r[1], '0.50')
        self.assertIn('sparse (0.12 of the size)', r[3])

    def test_du_kind(self):
        self.assertTrue(mp.du_kind(64 * GIB, 64 * GIB, None, True).startswith('physically written'))
        self.assertTrue(mp.du_kind(GIB, 64 * GIB, 8 * GIB, False).startswith('sparse'))
        self.assertTrue(mp.du_kind(8 * GIB, 64 * GIB, 8 * GIB, False).startswith('physically written'))
        self.assertEqual(mp.du_kind(None, 1, 1, True), 'n/a')

    def test_ahead_dropped_absent_reads_no(self):
        write(os.path.join(self.out, 'ahead-dropped.txt'),
              'status.rs none (2000 lines; 366:pub const VERSION: u32 = 28;)\n'
              'crates/skyzfs-local/src/inplace/cache.rs:465:    pub ahead_dropped: u64,\n')
        r = self.find(self.rows(), '8 ahead_dropped')
        self.assertEqual(r[1], 'no')
        self.assertIn('cache.rs:465', r[3])

    def test_ahead_dropped_in_a_status_reads_yes(self):
        write(os.path.join(self.out, 'ahead-dropped.txt'), 'status.rs none\n')
        polls(os.path.join(self.out, 'x', 'polls.jsonl'), [{'ms': 0, 's': {'ahead_dropped': '3'}}])
        self.assertEqual(self.find(self.rows(), '8 ahead_dropped')[1], 'yes')

    def test_parse_status(self):
        self.assertEqual(mp.parse_status('upload_state idle (no cut)\ndepth 64\nNot a key\n'),
                         {'upload_state': 'idle (no cut)', 'depth': '64'})


if __name__ == '__main__':
    unittest.main()
