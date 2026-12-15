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
        for p in ('2 seed', '3 tpcb', '7 mount',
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

    # -- the helpers the courses' judges share

    def healthy(self, **kw):
        leg = {'pool_health': 'ONLINE', 'pool_state': "pool 'm39' is healthy",
               'pool_errors': 'errors: No known data errors',
               'pool_scan': 'scrub repaired 0B in 00:01:02 with 0 errors on Sun Dec 13 10:00:00 2026'}
        leg.update(kw)
        return leg

    def test_a_healthy_pool_has_no_problem(self):
        self.assertIsNone(mp.pool_problem(self.healthy()))
        self.assertIsNone(mp.pool_problem(self.healthy(pool_scan='none requested')))

    def test_a_pool_not_online_is_a_problem(self):
        self.assertIn('SUSPENDED', mp.pool_problem(self.healthy(pool_health='SUSPENDED')))
        self.assertIn('not read', mp.pool_problem(self.healthy(pool_health='')))

    def test_a_pool_status_x_not_healthy_is_a_problem(self):
        self.assertIn('zpool status -x', mp.pool_problem(self.healthy(pool_state="pool: m39 state: ONLINE status: One or more devices has experienced an error")))

    def test_data_errors_are_a_problem(self):
        self.assertIn('2 data errors', mp.pool_problem(self.healthy(pool_errors='errors: 2 data errors, use -v')))
        self.assertIsNotNone(mp.pool_problem(self.healthy(pool_errors='')))

    def test_a_scrub_that_repaired_or_erred_is_a_problem(self):
        self.assertIn('scrub', mp.pool_problem(self.healthy(
            pool_scan='scrub repaired 128K in 00:01:02 with 0 errors on Sun Dec 13 10:00:00 2026')))
        self.assertIn('scrub', mp.pool_problem(self.healthy(
            pool_scan='scrub repaired 0B in 00:01:02 with 3 errors on Sun Dec 13 10:00:00 2026')))
        self.assertIn('scrub', mp.pool_problem(self.healthy(pool_scan='scrub in progress since Sun Dec 13')))

    def test_an_outage_under_600_s_is_the_rigs_error(self):
        self.assertIsNone(mp.outage_short({'down_ms': '0', 'up_ms': '600000'}))
        self.assertIn('599 s', mp.outage_short({'down_ms': '0', 'up_ms': '599000'}))
        self.assertIn('not recorded', mp.outage_short({'down_ms': '0'}))

    def test_the_disk_guard(self):
        self.assertIsNone(mp.disk_short({'free_end': str(6 << 30), 'guard_bytes': str(6 << 30)}))
        self.assertIn('5.0 GiB free', mp.disk_short({'free_end': str(5 << 30), 'guard_bytes': str(6 << 30)}))
        self.assertIsNone(mp.disk_short({'guard_bytes': str(6 << 30)}))

    def test_verdict_words_error_before_failed_before_pass(self):
        self.assertEqual(mp.verdict_words(['e'], ['f']), 'ERROR e')
        self.assertEqual(mp.verdict_words([], ['f', 'g']), 'FAILED f; g')
        self.assertEqual(mp.verdict_words([], [], 'PASS x'), 'PASS x')

    def test_judge_code(self):
        self.assertEqual(mp.judge_code(['PASS', 'INFO (x)'], []), 0)
        self.assertEqual(mp.judge_code(['PASS', 'ERROR x'], []), 2)
        self.assertEqual(mp.judge_code(['FAILED x', 'ERROR y'], []), 1)
        self.assertEqual(mp.judge_code(['PASS'], ['stall-warm-64\tserve']), 2)
        self.assertEqual(mp.judge_code([], []), 2)

    def test_the_courses_are_found_by_their_files(self):
        mods = mp.course_modules()
        for name in ('stall', 'wonly'):
            self.assertIn(name, mods)
            self.assertEqual(mods[name].COURSE, name)
            self.assertEqual(mods[name].COLS[0], 'run')
            self.assertEqual(mods[name].COLS[-1], 'verdict')

    def test_a_courses_phase_errors_are_its_own_and_the_seeds(self):
        write(os.path.join(self.out, 'phase-errors.tsv'),
              'seed-m39\tx\nstall-warm-64\ty\nwonly-64\tz\nstallx\tw\nhydmax\tv\n')
        self.assertEqual(mp.phase_errors(self.out, 'stall'), ['seed-m39\tx', 'stall-warm-64\ty'])

    def test_judge_with_no_run_is_an_error(self):
        with redirect_stdout(io.StringIO()) as o:
            self.assertEqual(mp.main(['judge', self.out, '--course', 'wonly']), 2)
        self.assertIn('No run of the course', o.getvalue())
        with redirect_stdout(io.StringIO()):
            self.assertEqual(mp.main(['judge', self.out, '--course', 'nosuch']), 64)

    def test_parse_status(self):
        self.assertEqual(mp.parse_status('upload_state idle (no cut)\ndepth 64\nNot a key\n'),
                         {'upload_state': 'idle (no cut)', 'depth': '64'})


if __name__ == '__main__':
    unittest.main()
