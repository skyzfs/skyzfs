#!/usr/bin/env python3
"""Tests of the stall course's judge (m39_course_stall.py), on made-up
runs (no kernel). Each rule has a test that a wrong rule fails: a run
that passes, then one fact changed at a time."""
import io
import json
import os
import sys
import tempfile
import unittest
from contextlib import redirect_stdout

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import m39_course_stall as cs  # noqa: E402
import m39_pilot as mp  # noqa: E402

T0 = 1_765_000_000_000  # ms since the epoch
DOWN = T0 + 120_000
UP = DOWN + 600_000
BACK = UP + 3_000


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, 'w', encoding='utf-8') as f:
        f.write(text)


class Stall(unittest.TestCase):
    def setUp(self):
        self.t = tempfile.TemporaryDirectory()
        self.out = self.t.name

    def tearDown(self):
        self.t.cleanup()

    def run_(self, label='warm-64', depth=64, leg=None, held=(2, 1, 9), zero_from=DOWN + 5000,
             zero_to=BACK + 2000, pgbench_tail=None, polls=True, prog=True):
        """A run that passes, changed by the arguments: held is
        (writes_held_max, past_bound, held_max); tpcb runs at 100 tps
        but from zero_from to zero_to (ms), where it runs at 0."""
        d = os.path.join(self.out, f'stall-{label}')
        kv = {'kind': label.split('-')[0], 'depth': depth, 'bound': 8 << 30, 'depth_status': depth, 'depth_ok': 1,
              'warm': 'settled', 'warm_s': 120, 'warm_rounds': 2, 'pg_start_ms': T0, 'down_ms': DOWN,
              'up_ms': UP, 'back_ms': BACK, 'pgbench_rc': 0, 'serve_rc': 0, 'detach_rc': 0, 'export_rc': 0,
              'pool_health': 'ONLINE', 'pool_state': "pool 'm39' is healthy",
              'pool_errors': 'errors: No known data errors',
              'pool_scan': 'scrub repaired 0B in 00:00:10 with 0 errors on Sun Dec 13 10:00:00 2026'}
        kv.update(leg or {})
        write(os.path.join(d, 'leg.tsv'), ''.join(f'{k}\t{v}\n' for k, v in kv.items() if v is not None))
        if polls:
            wh, pb, hm = held
            rows = [{'ms': T0, 's': {'cache_writes_held_max': '0', 'cache_past_bound': '0', 'held_max': '3',
                                     'cache_reads_waiting': '0'}},
                    {'ms': DOWN + 9000, 's': {'cache_writes_held_max': str(wh), 'cache_past_bound': str(pb),
                                              'held_max': str(hm), 'cache_reads_waiting': '11',
                                              'cache_held_oldest_ms': '700', 'cache_held_longest_ms': '900',
                                              'cache_fetching_bytes_max': '4096'}},
                    {'ms': BACK + 9000, 's': {'cache_writes_held_max': str(wh), 'cache_past_bound': str(pb),
                                              'held_max': str(hm), 'cache_reads_waiting': '0',
                                              'cache_held_oldest_ms': '0', 'cache_held_longest_ms': '900',
                                              'cache_fetching_bytes_max': '4096'}}]
            write(os.path.join(d, 'polls.jsonl'), ''.join(json.dumps(r) + '\n' for r in rows))
        lines = []
        if prog:
            for t in range(T0 + 1000, BACK + 120_001, 1000):
                tps = 0.0 if zero_from < t <= zero_to else 100.0
                lines.append(f'progress: {t / 1000:.3f} s, {tps:.1f} tps, lat 8.000 ms stddev 1.000, 0 failed')
        lines += (pgbench_tail or ['number of failed transactions: 0 (0.000%)',
                                   'tps = 80.0 (without initial connection time)'])
        write(os.path.join(d, 'hold.pgbench'), '\n'.join(lines) + '\n')
        return label

    def verdict(self, label='warm-64'):
        return {r['run']: r for r in cs.runs(self.out)}[label]['verdict']

    def test_a_run_that_holds_every_pin_passes(self):
        self.run_()
        self.assertEqual(self.verdict(), 'PASS')

    def test_no_hold_reached_is_info_after_pass_never_an_error(self):
        self.run_(held=(0, 0, 9))
        self.assertEqual(self.verdict(), 'PASS (INFO: no hold reached)')

    def test_a_hold_of_either_kind_is_reached(self):
        self.run_(label='warm-1', held=(3, 0, 9))
        self.run_(label='warm-2', held=(0, 1, 9))
        self.assertEqual(self.verdict('warm-1'), 'PASS')
        self.assertEqual(self.verdict('warm-2'), 'PASS')

    def test_a_wrong_depth_is_an_error(self):
        self.run_(leg={'depth_status': 256, 'depth_ok': 0})
        self.assertTrue(self.verdict().startswith('ERROR wrong depth'), self.verdict())

    def test_the_rigs_own_error_is_an_error(self):
        self.run_(leg={'rig_error': 'the store did not answer 60 s after its start'})
        self.assertEqual(self.verdict(), 'ERROR the store did not answer 60 s after its start')

    def test_an_outage_under_600_s_is_an_error(self):
        self.run_(leg={'up_ms': DOWN + 300_000})
        self.assertTrue(self.verdict().startswith('ERROR the store was down 300 s'), self.verdict())

    def test_no_status_read_is_an_error(self):
        self.run_(polls=False)
        self.assertIn('ERROR no status read', self.verdict())

    def test_no_progress_is_an_error(self):
        self.run_(prog=False)
        self.assertIn('no pgbench progress', self.verdict())
        self.assertTrue(self.verdict().startswith('ERROR'))

    def test_progress_without_time_stamps_is_no_progress(self):
        self.run_(prog=False, pgbench_tail=['progress: 5.0 s, 100.0 tps, lat 8 ms stddev 1, 0 failed'])
        self.assertIn('no pgbench progress', self.verdict())

    def test_a_pool_not_healthy_fails(self):
        self.run_(leg={'pool_health': 'SUSPENDED'})
        self.assertEqual(self.verdict(), 'FAILED the pool is SUSPENDED')

    def test_tpcb_resuming_in_10_s_passes_and_in_11_fails(self):
        # The end of the first second with a transaction: 10 s, then 11 s.
        self.run_(label='warm-1', zero_to=BACK + 9_000)
        self.run_(label='warm-2', zero_to=BACK + 10_000)
        self.assertEqual(self.verdict('warm-1'), 'PASS')
        self.assertEqual(self.verdict('warm-2'), 'FAILED tpcb resumed 11.0 s after the store, over 10 s')

    def test_resume_is_counted_from_the_store_answering_not_its_start(self):
        # 10 s after back_ms, 13 s after up_ms: within the pin.
        self.run_(zero_to=BACK + 9_000)
        self.assertEqual(cs.runs(self.out)[0]['tpcb resumed after the store'], '10.0 s')
        self.assertEqual(self.verdict(), 'PASS')

    def test_tpcb_never_resuming_fails(self):
        self.run_(zero_to=BACK + 10 ** 9)
        self.assertEqual(self.verdict(), 'FAILED tpcb did not resume after the store came back')

    def test_a_pgbench_failure_fails(self):
        self.run_(label='warm-1', leg={'pgbench_rc': 2})
        self.run_(label='warm-2', pgbench_tail=['number of failed transactions: 3 (0.001%)'])
        self.run_(label='warm-3', leg={'pgbench_overran': 1})
        self.assertEqual(self.verdict('warm-1'), 'FAILED pgbench ended 2')
        self.assertEqual(self.verdict('warm-2'), 'FAILED 3 failed transactions')
        self.assertEqual(self.verdict('warm-3'), 'FAILED pgbench had not ended 600 s after its time')

    def test_held_max_at_the_depth_fails_and_under_it_passes(self):
        self.run_(label='warm-1', depth=64, held=(2, 1, 64))
        self.run_(label='warm-2', depth=64, held=(2, 1, 63))
        self.assertEqual(self.verdict('warm-1'), 'FAILED held_max reached the depth (64 of 64)')
        self.assertEqual(self.verdict('warm-2'), 'PASS')

    def test_a_serve_not_ending_0_fails(self):
        self.run_(leg={'serve_rc': 137})
        self.assertEqual(self.verdict(), 'FAILED serve ended 137 at its SIGTERM')

    def test_an_error_comes_before_a_failure(self):
        self.run_(leg={'depth_ok': 0, 'pool_health': 'SUSPENDED'})
        self.assertTrue(self.verdict().startswith('ERROR'), self.verdict())

    # -- the info run (the least bound, no warm-up): only "no hold
    #    reached" is INFO there (the lead's ruling on #281)

    def test_the_info_run_with_no_hold_reads_pass_with_the_info(self):
        self.run_(label='info', depth=256, held=(0, 0, 9))
        self.assertEqual(self.verdict('info'), 'PASS (INFO: no hold reached)')

    def test_the_info_run_with_a_pool_not_healthy_fails(self):
        self.run_(label='info', depth=256, held=(0, 0, 9), leg={'pool_health': 'DEGRADED'})
        self.assertEqual(self.verdict('info'), 'FAILED the pool is DEGRADED')
        with redirect_stdout(io.StringIO()):
            self.assertEqual(mp.main(['judge', self.out, '--course', 'stall']), 1)

    def test_the_info_run_with_held_max_at_the_depth_fails(self):
        self.run_(label='info', depth=256, held=(0, 0, 256))
        self.assertEqual(self.verdict('info'), 'FAILED held_max reached the depth (256 of 256)')

    def test_the_info_run_with_a_pgbench_failure_fails(self):
        self.run_(label='info', depth=256, held=(0, 0, 9), pgbench_tail=['number of failed transactions: 1 (0.000%)'])
        self.assertEqual(self.verdict('info'), 'FAILED 1 failed transactions')

    def test_the_info_run_with_a_serve_not_ending_0_fails(self):
        self.run_(label='info', depth=256, held=(0, 0, 9), leg={'serve_rc': 11})
        self.assertEqual(self.verdict('info'), 'FAILED serve ended 11 at its SIGTERM')

    def test_the_info_run_with_a_late_resume_fails(self):
        self.run_(label='info', depth=256, held=(0, 0, 9), zero_to=BACK + 10_000)
        self.assertEqual(self.verdict('info'), 'FAILED tpcb resumed 11.0 s after the store, over 10 s')

    def test_the_disk_under_the_guard_at_the_end_is_the_rigs_error(self):
        self.run_(label='warm-1', leg={'free_end': 1 << 30, 'guard_bytes': 6 << 30, 'pool_health': 'SUSPENDED'})
        self.run_(label='warm-2', leg={'free_end': 6 << 30, 'guard_bytes': 6 << 30})
        self.assertEqual(self.verdict('warm-1'), 'ERROR the runner disk had 1.0 GiB free at the leg\'s end, '
                                                 'under the guard of 6 GiB')
        self.assertEqual(self.verdict('warm-2'), 'PASS')

    def test_the_figures(self):
        self.run_()
        r = cs.runs(self.out)[0]
        # 120 s down at 100 tps but from DOWN + 5 s to BACK + 2 s: the
        # window (DOWN, BACK] has 603 seconds, 598 of them at 0.
        self.assertEqual(r['store-down tps'], 'mean 1, min 0, 598/603 s at 0')
        self.assertEqual(r['tpcb resumed after the store'], '3.0 s')
        self.assertEqual(r['reads waiting (max)'], '11')
        self.assertEqual(r['oldest hold ms (seen / longest)'], '700 / 900')
        self.assertEqual((r['held_max'], r['writes_held_max'], r['past_bound']), ('9', '2', '1'))

    def test_judge_exit_codes(self):
        self.run_()
        with redirect_stdout(io.StringIO()) as o:
            self.assertEqual(mp.main(['judge', self.out, '--course', 'stall']), 0)
        self.assertIn('| warm-64 |', o.getvalue())
        self.run_(label='warm-256', depth=256, leg={'depth_ok': 0})
        with redirect_stdout(io.StringIO()):
            self.assertEqual(mp.main(['judge', self.out, '--course', 'stall']), 2)
        self.run_(label='warm-128', depth=128, held=(1, 1, 128))
        with redirect_stdout(io.StringIO()):
            self.assertEqual(mp.main(['judge', self.out, '--course', 'stall']), 1)


if __name__ == '__main__':
    unittest.main()
