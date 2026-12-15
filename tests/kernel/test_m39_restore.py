#!/usr/bin/env python3
"""Tests of m39_restore.py's judge, on a made-up OUT (no kernel).

Each rule of the judge has a test that a planted wrong rule fails: the
pin's 30 s and its origin delay, the time taken to the file's read and
not the agent's return, every repetition and not a median, a missing
leg, a 0 ms leg kept INFO, the rig's errors kept apart from the
daemon's, half the mean of the brackets, the 10% spread, t=0 at the
restore's start, the window ending by 300 s, uncovered time counted 0,
an application error FAILED whatever the brackets, and the exit codes.
"""
import gzip
import io
import json
import os
import sys
import tempfile
import unittest
from contextlib import redirect_stdout

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import m39_restore as mr  # noqa: E402


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, 'w', encoding='utf-8') as f:
        f.write(text)


def tsv(path, kv):
    write(path, ''.join(f'{k}\t{v}\n' for k, v in kv.items()))


def pgbench_text(lines, tps=None, failed=0, extra=''):
    """A pgbench output: progress lines (epoch t, tps) and a summary."""
    body = ''.join(f'progress: {t:.3f} s, {v:.1f} tps, lat 2.0 ms '
                   f'stddev 1.0, 0 failed\n' for t, v in lines)
    body += extra
    if tps is not None:
        body += (f'number of failed transactions: {failed} (0.000%)\n'
                 f'tps = {tps:.6f} (without initial connection time)\n')
    return body


T0 = 1_800_000_000.0


class Base(unittest.TestCase):
    def setUp(self):
        self.t = tempfile.TemporaryDirectory()
        self.out = self.t.name

    def tearDown(self):
        self.t.cleanup()

    def judge(self):
        with redirect_stdout(io.StringIO()) as s:
            rc = mr.main(['judge', self.out])
        with open(os.path.join(self.out, 'verdicts.tsv'),
                  encoding='utf-8') as f:
            v = dict(ln.split('\t') for ln in f.read().splitlines())
        return rc, v, s.getvalue()


class Crst(Base):
    def plan(self, sizes='4 16 64', reps=5, delays='10 0'):
        tsv(os.path.join(self.out, 'crst', 'plan.tsv'),
            {'sizes': sizes, 'reps': reps, 'delays': delays})

    def leg(self, size, rep, delay, mount_s=5.0, rc='0', read_ok='1',
            wall_s=None, filled=3000):
        name = f'c{size}{"abcdefghi"[rep - 1]}{delay}'
        d = os.path.join(self.out, 'crst', name)
        kv = {'size_gib': size, 'rep': rep, 'rc': rc,
              'wall_ns': int((wall_s or mount_s) * 1e9),
              'mount_ns': int(mount_s * 1e9), 'read_ok': read_ok,
              'delay_ms': delay, 'err': 'e'}
        tsv(os.path.join(d, 'leg.tsv'), kv)
        write(os.path.join(d, 'status-after.txt'),
              f'cache_filled {filled}\ncache_fetches 40\n')
        write(os.path.join(d, 'restore.out'),
              'step rewrite 1000000000 2500000000\n'
              'step import 2500000000 2600000000\n')

    def full(self, **over):
        self.plan()
        for size in (4, 16, 64):
            for rep in range(1, 6):
                for delay in ('10', '0'):
                    self.leg(size, rep, delay, **over)

    def crst(self):
        return mr.crst_judge(self.out)

    def test_all_within_30s_passes(self):
        self.full()
        v, why, rows = self.crst()
        self.assertEqual(v, 'PASS', why)
        self.assertEqual(len(rows), 3)

    def test_one_repetition_over_30s_fails(self):
        # Planted wrong rule: judging the median, or the pin at 31 s.
        self.full()
        self.leg(64, 3, '10', mount_s=30.5)
        v, why, rows = self.crst()
        self.assertEqual(v, 'FAILED')
        self.assertTrue(any('c64c10' in w for w in why))
        r64 = [r for r in rows if r['size'] == 64][0]
        self.assertAlmostEqual(r64['10']['max'], 30.5)
        self.assertAlmostEqual(r64['10']['median'], 5.0)

    def test_exactly_30s_passes(self):
        self.full()
        self.leg(4, 1, '10', mount_s=30.0)
        self.assertEqual(self.crst()[0], 'PASS')

    def test_time_is_to_the_read_not_the_agents_return(self):
        # Planted: wall_ns (the agent's return) in place of mount_ns.
        self.full()
        self.leg(16, 2, '10', mount_s=30.2, wall_s=29.0)
        self.assertEqual(self.crst()[0], 'FAILED')

    def test_a_wrong_0ms_restore_fails(self):
        # INFO covers the time only. Planted: a 0 ms leg's failed restore
        # or unread file left INFO.
        for kw in ({'rc': '1'}, {'read_ok': '0'}):
            self.full()
            self.leg(16, 2, '0', **kw)
            v, why, _rows = self.crst()
            self.assertEqual(v, 'FAILED', kw)
            self.assertTrue(any('c16b0' in w for w in why), why)

    def test_a_rig_fault_at_0ms_is_not_failed(self):
        self.full()
        self.leg(16, 2, '0', rc='delay')
        self.assertEqual(self.crst()[0], 'PASS')

    def test_a_slow_0ms_leg_is_info(self):
        # Planted: the pin applied at 0 ms too.
        self.full()
        self.leg(64, 1, '0', mount_s=45.0)
        v, _why, rows = self.crst()
        self.assertEqual(v, 'PASS')
        r64 = [r for r in rows if r['size'] == 64][0]
        self.assertAlmostEqual(r64['0']['max'], 45.0)

    def test_the_pin_is_at_10ms(self):
        # Planted: the pin at 0 ms. A slow 10 ms leg must fail although
        # every 0 ms leg is fast.
        self.full()
        self.leg(4, 5, '10', mount_s=31.0)
        self.assertEqual(self.crst()[0], 'FAILED')

    def test_a_failed_restore_fails(self):
        self.full()
        self.leg(4, 1, '10', rc='1')
        self.assertEqual(self.crst()[0], 'FAILED')

    def test_an_unread_file_fails(self):
        self.full()
        self.leg(4, 1, '10', read_ok='0')
        self.assertEqual(self.crst()[0], 'FAILED')

    def test_a_rig_fault_is_error_not_failed(self):
        self.full()
        self.leg(16, 1, '10', rc='delay')
        self.assertEqual(self.crst()[0], 'ERROR')

    def test_a_missing_repetition_is_error(self):
        # Planted: judging only the legs that ran.
        self.full()
        os.remove(os.path.join(self.out, 'crst', 'c16e10', 'leg.tsv'))
        v, why, _rows = self.crst()
        self.assertEqual(v, 'ERROR')
        self.assertTrue(any('4 of 5' in w for w in why), why)

    def test_failed_beats_error(self):
        self.full()
        self.leg(16, 1, '10', rc='delay')
        self.leg(64, 1, '10', mount_s=40.0)
        self.assertEqual(self.crst()[0], 'FAILED')

    def test_no_plan_is_error(self):
        self.assertEqual(self.crst()[0], 'ERROR')

    def test_no_10ms_in_the_plan_is_error(self):
        self.plan(delays='0')
        for rep in range(1, 6):
            for size in (4, 16, 64):
                self.leg(size, rep, '0')
        self.assertEqual(self.crst()[0], 'ERROR')

    def test_blocks_fetched_and_import(self):
        self.full(filled=2880)
        _v, _why, rows = self.crst()
        f = rows[0]['10']
        self.assertEqual(f['filled'], 2880)
        self.assertAlmostEqual(f['import'], 0.1)
        self.assertAlmostEqual(f['rewrite'], 1.5)


class Window(unittest.TestCase):
    def test_uniform(self):
        ivs = mr.intervals([(T0 + i, 100.0) for i in range(1, 61)], T0)
        self.assertAlmostEqual(mr.window_mean(ivs, T0 + 60), 100.0)

    def test_uncovered_time_counts_zero(self):
        # Planted: the mean over the lines present only.
        ivs = mr.intervals([(T0 + i, 100.0) for i in range(1, 16)], T0)
        self.assertAlmostEqual(mr.window_mean(ivs, T0 + 30), 50.0)

    def test_a_late_line_covers_its_gap(self):
        # pgbench's tps of a late line is over the time since the last.
        ivs = mr.intervals([(T0 + 1, 100.0), (T0 + 31, 100.0)], T0)
        self.assertAlmostEqual(mr.window_mean(ivs, T0 + 31), 100.0)

    def test_a_share_of_an_interval(self):
        ivs = mr.intervals([(T0 + 10, 60.0)], T0)
        # 600 transactions over (T0, T0+10]; the window (T0+5, T0+35]
        # holds half of them.
        self.assertAlmostEqual(mr.window_mean(ivs, T0 + 35), 10.0)


class HH(Base):
    """The fixtures of chhalf and chsweep (no tests of its own)."""
    course = 'chhalf'

    def plan(self):
        tsv(os.path.join(self.out, self.course, 'plan.tsv'),
            {'size_gib': 64, 'asked_gib': 64, 'why': 'fits', 'rate': 128,
             'delay_ms': 10})

    def ref(self, label, tps, rc='0', failed=0):
        d = os.path.join(self.out, self.course, f'ref-{label}')
        tsv(os.path.join(d, 'leg.tsv'), {'pgbench_rc': rc})
        write(os.path.join(d, 'tpcb.pgbench'),
              pgbench_text([], tps=tps, failed=failed))

    def cold(self, label, lines, begin=10.0, rc='0', read_ok='1',
             pg_start='ok', pgbench_rc='0', guard='0', failed=0,
             promote_at=None, extra='', held_at=(), tx=None):
        d = os.path.join(self.out, self.course, label)
        tsv(os.path.join(d, 'leg.tsv'), {
            'rc': rc, 'read_ok': read_ok, 't0_ms': int(T0 * 1000),
            'pg_start': pg_start, 'pgbench_begin_ms':
            int((T0 + begin) * 1000), 'pgbench_rc': pgbench_rc,
            'guard': guard, 'err': 'e'})
        write(os.path.join(d, 'tpcb.pgbench'),
              pgbench_text([(T0 + t, v) for t, v in lines], tps=1.0,
                           failed=failed, extra=extra))
        rows = []
        for i in range(0, 400, 10):
            w = ('promoted' if promote_at is not None and i >= promote_at
                 else 'held' if i in held_at else 'running')
            rows.append({'ms': int((T0 + i) * 1000),
                         's': {'cache_hydrate': w,
                               'cache_hydrated': str(i * 65536),
                               'cache_hydrate_total': '16777216',
                               'cache_hydrate_fetched': str(i * 32768),
                               'cache_reads_waiting': str(i % 7),
                               'cache_reads_waited': str(100 + i * 2)}})
        write(os.path.join(d, 'polls.jsonl'),
              ''.join(json.dumps(r) + '\n' for r in rows))
        if tx is not None:
            with gzip.open(os.path.join(d, 'txlog.gz'), 'wt') as f:
                f.write(tx)

    @staticmethod
    def steady(start, tps, end=430):
        return [(float(t), tps) for t in range(start, end + 1)]

    def good(self, a=1000.0, b=1000.0):
        self.plan()
        self.ref('a', a)
        self.ref('b', b)
        self.cold('nohyd', self.steady(11, 100.0))

    def hh(self):
        return mr.chhalf_judge(self.out)


class Chhalf(HH):
    def test_half_reached_passes(self):
        self.good()
        self.cold('hyd', self.steady(11, 600.0), promote_at=260)
        v, why, fig = self.hh()
        self.assertEqual(v, 'PASS', why)
        self.assertAlmostEqual(fig['ref'], 1000.0)
        self.assertAlmostEqual(fig['hyd']['promoted_t'], 260.0)
        self.assertAlmostEqual(fig['hyd']['walk'], 256.0, places=0)

    def test_the_walk_rate_ends_at_the_promotion(self):
        # Planted: the looks after the promotion counted (the rate
        # diluted). The fixture grows cache_hydrated 256 MiB/s up to the
        # promotion at t=200 and stays there after.
        self.good()
        self.cold('hyd', self.steady(11, 600.0), promote_at=200)
        d = os.path.join(self.out, 'chhalf', 'hyd', 'polls.jsonl')
        with open(d, encoding='utf-8') as f:
            rows = [json.loads(ln) for ln in f]
        for r in rows:
            if r['s']['cache_hydrate'] == 'promoted':
                r['s']['cache_hydrated'] = str(200 * 65536)
        write(d, ''.join(json.dumps(r) + '\n' for r in rows))
        fig = self.hh()[2]
        self.assertAlmostEqual(fig['hyd']['walk'], 256.0, places=0)

    def test_below_half_fails(self):
        # Planted: a third, not a half.
        self.good()
        self.cold('hyd', self.steady(11, 450.0))
        v, why, _fig = self.hh()
        self.assertEqual(v, 'FAILED', why)

    def test_half_of_the_mean_of_the_brackets(self):
        # The leg is held against half the mean (975 / 2 = 488). Planted:
        # the lower bracket (475) or the higher (500) as the reference.
        self.good(a=1000.0, b=950.0)
        self.cold('hyd', self.steady(11, 480.0))
        v, why, fig = self.hh()
        self.assertAlmostEqual(fig['ref'], 975.0)
        self.assertEqual(v, 'NO VERDICT', why)
        self.assertIn('reached 488 tps', why[0])
        self.good(a=1000.0, b=1080.0)
        self.cold('hyd', self.steady(11, 545.0))
        v, why, fig = self.hh()
        self.assertEqual(v, 'PASS', why)
        self.assertIn('reached 520 tps', why[0])

    def test_reached_only_after_300s_fails(self):
        # Planted: the window may end after 300 s.
        self.good()
        self.cold('hyd', [(float(t), 100.0) for t in range(11, 290)]
                  + [(float(t), 900.0) for t in range(290, 431)])
        v, why, _fig = self.hh()
        self.assertEqual(v, 'FAILED', why)
        self.assertTrue(why[0].startswith('hyd: no 30 s mean'), why)

    def test_the_half_time_counts_from_the_restore(self):
        # pgbench begins at t=285 at 1100 tps: half (500) is reached in
        # the window ending at t=299 from the restore's start (14 s from
        # pgbench's). Planted: t taken from pgbench's start.
        self.good()
        self.cold('hyd', self.steady(286, 1100.0, end=700), begin=285.0)
        v, why, _fig = self.hh()
        self.assertEqual(v, 'PASS', why)
        self.assertIn('at t=299 s', why[0])

    def test_fallen_back_with_brackets_apart_is_no_verdict(self):
        # A throughput FAILED is not an application error. Planted: the
        # fall-back at t=300 s read as one (FAILED whatever the brackets).
        # Mean 1250, half 625: the fall-back to 600 FAILs against it, but
        # 600 is between half the lower (500) and the higher (750).
        self.good(a=1000.0, b=1500.0)
        self.cold('hyd', [(float(t), 800.0) for t in range(11, 200)]
                  + [(float(t), 600.0) for t in range(200, 431)])
        self.assertEqual(self.hh()[0], 'NO VERDICT')

    def test_t0_is_the_restore_not_pgbench(self):
        # pgbench begins at t=285; from its own start the window would
        # hold 30 s of 1000 tps by its t=300; from the restore's start
        # only 15 s by t=300: a mean of 500... make it 980 tps: 490 <
        # 500. Planted: t=0 at pgbench's start would pass.
        self.good()
        self.cold('hyd', self.steady(286, 980.0, end=700), begin=285.0)
        v, why, _fig = self.hh()
        self.assertEqual(v, 'FAILED', why)

    def test_progress_ended_before_300s_unreached_is_error(self):
        # The lines stop at t=19 (pgbench gone): nothing covers the
        # rest, no window by 300 s holds half, and the leg was not
        # measured to 300 s. Planted: read as a pass or a FAILED.
        self.good()
        self.cold('hyd', [(float(t), 600.0) for t in range(11, 20)])
        v, why, _fig = self.hh()
        self.assertEqual(v, 'ERROR', why)

    def test_the_bracket_rule(self):
        # The lead's rule: PASS at or over half the higher bracket,
        # FAILED under half the lower, NO VERDICT between, whatever the
        # spread. Planted: the 10% spread rule, a strict 'over', the
        # halves swapped.
        for tps, word in ((650.0, 'PASS'), (649.0, 'NO VERDICT'),
                          (500.0, 'NO VERDICT'), (499.0, 'FAILED'),
                          (700.0, 'PASS')):
            self.good(a=1000.0, b=1300.0)
            self.cold('hyd', self.steady(11, tps))
            v, why, _fig = self.hh()
            self.assertEqual(v, word, (tps, why))

    def test_pass_needs_the_half_rule_too(self):
        # Lines at half seconds: 400 tps up to t=299.5, then one line at
        # 300.5 of 30000 tps. No window ending by t=300 s at a line
        # reaches half (500), yet the window ending at exactly 300 s
        # holds half of the big line: 893, over half the higher bracket.
        # The rule asks for both. Planted: the mean at t=300 s alone.
        self.good()
        self.cold('hyd', [(t + 0.5, 400.0) for t in range(11, 300)]
                  + [(300.5, 30000.0)]
                  + [(t + 0.5, 400.0) for t in range(301, 430)])
        v, why, fig = self.hh()
        self.assertGreater(fig['at300'], 650.0)
        self.assertEqual(v, 'NO VERDICT', why)

    def test_the_bracket_rule_either_order(self):
        # The higher bracket may be the second. Planted: a taken as the
        # higher.
        self.good(a=1300.0, b=1000.0)
        self.cold('hyd', self.steady(11, 600.0))
        self.assertEqual(self.hh()[0], 'NO VERDICT')
        self.good(a=1000.0, b=1300.0)
        self.cold('hyd', self.steady(11, 600.0))
        self.assertEqual(self.hh()[0], 'NO VERDICT')

    def test_an_error_stays_error_with_brackets_apart(self):
        # Planted: the bracket rule looked at before the leg's ERROR.
        for kw in ({'pg_start': 'failed'}, {'guard': '1'}):
            self.good(a=1000.0, b=1500.0)
            self.cold('hyd', self.steady(11, 100.0), **kw)
            self.assertEqual(self.hh()[0], 'ERROR', kw)
        self.good(a=1000.0, b=1500.0)
        self.cold('hyd', self.steady(11, 900.0, end=120))
        self.assertEqual(self.hh()[0], 'ERROR')

    def test_an_unread_file_fails(self):
        # cold_word's read_ok rule. Planted: the rule removed.
        self.good()
        self.cold('hyd', self.steady(11, 600.0), read_ok='0')
        v, why, _fig = self.hh()
        self.assertEqual(v, 'FAILED', why)
        self.assertIn('not read', why[0])

    def test_brackets_within_10_percent_judge(self):
        self.good(a=1000.0, b=1090.0)
        self.cold('hyd', self.steady(11, 600.0))
        self.assertEqual(self.hh()[0], 'PASS')

    def test_a_missing_bracket_is_error(self):
        self.plan()
        self.ref('a', 1000.0)
        self.cold('hyd', self.steady(11, 600.0))
        self.assertEqual(self.hh()[0], 'ERROR')

    def test_a_bracket_of_0_tps_is_error(self):
        # rc 0 and 0 tps: half the lower bracket would be 0 and FAILED out
        # of reach. Planted: such a bracket taken as a reference.
        self.good()
        self.ref('b', 0.0)
        self.cold('hyd', self.steady(11, 0.0))
        v, why, _fig = self.hh()
        self.assertEqual(v, 'ERROR', why)
        self.assertIn('0 tps measured', why[0])

    def test_a_bracket_with_failed_transactions_is_error(self):
        self.good()
        self.ref('b', 1000.0, failed=3)
        self.cold('hyd', self.steady(11, 600.0))
        self.assertEqual(self.hh()[0], 'ERROR')

    def test_application_error_fails_whatever_the_brackets(self):
        # Planted: an application error read as no verdict.
        self.good(a=1000.0, b=2000.0)
        self.cold('hyd', self.steady(11, 600.0), pgbench_rc='2')
        self.assertEqual(self.hh()[0], 'FAILED')
        self.good(a=1000.0, b=2000.0)
        self.cold('hyd', self.steady(11, 600.0), failed=4)
        self.assertEqual(self.hh()[0], 'FAILED')
        self.cold('hyd', self.steady(11, 600.0),
                  extra='pgbench: error: client 3 aborted\n')
        self.assertEqual(self.hh()[0], 'FAILED')

    def test_a_failed_restore_fails(self):
        self.good()
        self.cold('hyd', [], rc='1')
        self.assertEqual(self.hh()[0], 'FAILED')

    def test_rig_faults_are_error(self):
        for kw in ({'rc': 'delay'}, {'pg_start': 'failed'},
                   {'guard': '1'}):
            self.good()
            self.cold('hyd', self.steady(11, 600.0), **kw)
            self.assertEqual(self.hh()[0], 'ERROR', kw)

    def test_progress_ended_early_is_error_even_if_half_was_reached(self):
        # The mean at t=300 s is part of the rule: a leg not measured to
        # 300 s cannot pass. Planted: a pass once half was reached.
        self.good()
        self.cold('hyd', self.steady(11, 600.0, end=120))
        self.assertEqual(self.hh()[0], 'ERROR')

    def test_fallen_back_under_half_at_300s_fails(self):
        # Half reached early, then under half in the window ending at
        # t=300 s. Planted: no rule on the mean at t=300 s.
        self.good()
        self.cold('hyd', [(float(t), 800.0) for t in range(11, 200)]
                  + [(float(t), 400.0) for t in range(200, 431)])
        v, why, _fig = self.hh()
        self.assertEqual(v, 'FAILED', why)
        self.assertIn('at t=300 s is 400', why[0])

    def test_at_300s_exactly_half_passes(self):
        # Planted: a strict 'over half'.
        self.good()
        self.cold('hyd', [(float(t), 800.0) for t in range(11, 200)]
                  + [(float(t), 500.0) for t in range(200, 431)])
        self.assertEqual(self.hh()[0], 'PASS')

    def test_judged_at_128_only(self):
        # Planted: the rate not looked at (a run at 256 or 32 judged).
        for rate in (256, 32):
            self.good()
            tsv(os.path.join(self.out, 'chhalf', 'plan.tsv'),
                {'size_gib': 64, 'rate': rate, 'delay_ms': 10})
            self.cold('hyd', self.steady(11, 100.0))
            v, why, _fig = self.hh()
            self.assertEqual(v, 'INFO', why)
            self.assertIn('would read FAILED', why[0])

    def test_an_application_error_at_another_rate_still_fails(self):
        # Planted: INFO taken before the application error.
        self.good()
        tsv(os.path.join(self.out, 'chhalf', 'plan.tsv'),
            {'size_gib': 64, 'rate': 256, 'delay_ms': 10})
        self.cold('hyd', self.steady(11, 600.0), failed=2)
        self.assertEqual(self.hh()[0], 'FAILED')

    def test_nohyds_throughput_is_info(self):
        # Planted: the leg without --hydrate judged on its throughput.
        self.good()
        self.cold('nohyd', self.steady(11, 10.0))
        self.cold('hyd', self.steady(11, 600.0))
        self.assertEqual(self.hh()[0], 'PASS')

    def test_nohyds_correctness_is_judged(self):
        # INFO covers throughput only. Planted: nohyd's application
        # error, failed restore or unread file left INFO.
        for kw in ({'pgbench_rc': '1'}, {'rc': '1'}, {'read_ok': '0'},
                   {'failed': 3}):
            self.good()
            self.cold('nohyd', self.steady(11, 600.0), **kw)
            self.cold('hyd', self.steady(11, 600.0))
            v, why, _fig = self.hh()
            self.assertEqual(v, 'FAILED', kw)
            self.assertTrue(why[0].startswith('nohyd:'), why)

    def test_no_plan_is_error(self):
        self.assertEqual(self.hh()[0], 'ERROR')


def txline(t, lat_ms, client=0, n=1):
    """A pgbench -l line of a transaction ending at T0 + t."""
    e = T0 + t
    return (f'{client} {n} {int(lat_ms * 1000)} 0 {int(e)} '
            f'{int(round((e - int(e)) * 1e6))}\n')


class Latency(unittest.TestCase):
    def test_pct_nearest_rank(self):
        # Planted: the median, or an index off by one.
        self.assertEqual(mr.pct(list(range(1, 101)), 99), 99)
        self.assertEqual(mr.pct(list(range(1, 1001)), 99), 990)
        self.assertEqual(mr.pct([5], 99), 5)
        self.assertIsNone(mr.pct([], 99))

    def test_read_txlog(self):
        with tempfile.TemporaryDirectory() as t:
            p = os.path.join(t, 'txlog.gz')
            with gzip.open(p, 'wt') as f:
                f.write(txline(10.5, 2.5) + '3 9 failed 0 1800000010 0\n'
                        + 'garbage\n' + txline(20.25, 40.0, n=2))
            tx = mr.read_txlog(p)
            # Planted: the latency read in ms, or the time without its us.
            self.assertEqual(len(tx), 2)
            self.assertAlmostEqual(tx[0][0], T0 + 10.5, places=3)
            self.assertAlmostEqual(tx[0][1], 2.5)
            self.assertAlmostEqual(tx[1][1], 40.0)
            self.assertIsNone(mr.read_txlog(os.path.join(t, 'none.gz')))

    def test_split_at_the_promotion(self):
        # Planted: the cut at pgbench's start, or the after part taken
        # from the walk's.
        tx = [(T0 + t, 50.0) for t in range(10, 100)] + \
             [(T0 + t, 2.0) for t in range(100, 200)]
        r = mr.lat_split(tx, T0 + 10, T0 + 100, T0 + 200)
        self.assertEqual(r['walk'], (90, 50.0, 50.0))
        self.assertEqual(r['after'], (100, 2.0, 2.0))

    def test_no_promotion_is_all_walk(self):
        tx = [(T0 + t, float(t)) for t in range(1, 101)]
        r = mr.lat_split(tx, T0, None, T0 + 200)
        self.assertEqual(r['walk'], (100, 50.0, 99.0))
        self.assertEqual(r['after'][0], 0)


class Sweep(HH):
    course = 'chsweep'

    def sweep(self):
        return mr.sweep_judge(self.out)

    def three(self):
        self.plan()
        self.ref('a', 1000.0)
        self.ref('b', 1000.0)
        self.cold('sw64', self.steady(11, 900.0), promote_at=None)
        self.cold('sw128', self.steady(11, 700.0), promote_at=350)
        self.cold('sw256', [(float(t), 300.0) for t in range(11, 340)]
                  + [(float(t), 900.0) for t in range(340, 431)],
                  promote_at=270, held_at=(100, 110),
                  tx=''.join(txline(t, 30.0, n=t) for t in range(11, 270))
                  + ''.join(txline(t, 3.0, n=t) for t in range(270, 430)))

    def test_ordered_by_rate(self):
        # Planted: the names sorted as text (128, 256, 64).
        self.three()
        _w, _why, fig = self.sweep()
        self.assertEqual([r['rate'] for r in fig['legs']], [64, 128, 256])

    def test_half_time_past_300_is_reported(self):
        # Planted: the half-time looked for only by t=300 s.
        self.three()
        legs = {r['rate']: r for r in self.sweep()[2]['legs']}
        self.assertAlmostEqual(legs[64]['half_t'], 30.0)
        self.assertAlmostEqual(legs[256]['half_t'], 349.0)
        self.assertAlmostEqual(legs[256]['at300'], 300.0)
        self.assertEqual(legs[256]['word'], 'FAILED')

    def test_the_walks_yield_and_latency(self):
        # Planted: the looks after the promotion counted.
        self.three()
        r = {r['rate']: r for r in self.sweep()[2]['legs']}[256]
        self.assertEqual(r['yield']['held'], 2)
        self.assertEqual(r['yield']['looks'], 28)
        self.assertEqual(r['yield']['waited'], 540)
        self.assertEqual(r['lat']['walk'][2], 30.0)
        self.assertEqual(r['lat']['after'][2], 3.0)
        self.assertAlmostEqual(r['walk'], 256.0, places=0)

    def test_brackets_of_its_own(self):
        # Planted: chhalf's brackets read for the sweep.
        self.three()
        tsv(os.path.join(self.out, 'chhalf', 'ref-a', 'leg.tsv'),
            {'pgbench_rc': '0'})
        write(os.path.join(self.out, 'chhalf', 'ref-a', 'tpcb.pgbench'),
              pgbench_text([], tps=5.0))
        self.assertAlmostEqual(self.sweep()[2]['ref'], 1000.0)

    def test_the_sweep_is_info_and_ends_0(self):
        # Planted: a sweep leg's FAILED taken into the exit code, or the
        # courses not asked for judged (crst, chhalf: ERROR).
        self.three()
        write(os.path.join(self.out, 'courses.txt'), 'chsweep\n')
        rc, v, text = self.judge()
        self.assertEqual(rc, 0, text)
        self.assertEqual(v, {'crst': 'NOT RUN', 'chhalf': 'NOT RUN',
                             'chsweep': 'INFO'})
        self.assertIn('| 256 | 349 |', text)
        # The heading names what is judged. Planted: "no verdict".
        self.assertIn('(throughput INFO, correctness judged): **INFO**',
                      text)
        self.assertNotIn('no verdict', text)
        # The walk's own fetches (128 MiB/s in the fixture) apart from
        # the blocks made local (256). Planted: one shown for the other.
        self.assertIn('| 270 | 128.0 | 256.0 |', text)

    def test_a_sweep_leg_that_fell_back_reads_failed_in_its_note(self):
        # The leg's own word (INFO, in its note) holds the mean at t=300 s
        # too. Planted: cold_word without the rule on the mean at 300 s.
        self.three()
        self.cold('sw128', [(float(t), 800.0) for t in range(11, 200)]
                  + [(float(t), 400.0) for t in range(200, 431)])
        legs = {r['rate']: r for r in self.sweep()[2]['legs']}
        self.assertEqual(legs[128]['word'], 'FAILED')
        self.assertIn('at t=300 s is 400', legs[128]['why'])
        self.assertEqual(self.sweep()[0], 'INFO')

    def test_a_sweep_legs_application_error_fails(self):
        # INFO covers throughput only. Planted: the sweep always INFO.
        self.three()
        self.cold('sw128', self.steady(11, 700.0), pgbench_rc='2')
        write(os.path.join(self.out, 'courses.txt'), 'chsweep\n')
        rc, v, _text = self.judge()
        self.assertEqual((rc, v['chsweep']), (1, 'FAILED'))
        self.cold('sw128', self.steady(11, 700.0), read_ok='0')
        rc, v, _text = self.judge()
        self.assertEqual((rc, v['chsweep']), (1, 'FAILED'))

    def test_no_plan_is_error(self):
        write(os.path.join(self.out, 'courses.txt'), 'chsweep\n')
        rc, v, _text = self.judge()
        self.assertEqual((rc, v['chsweep']), (2, 'ERROR'))


class Wording(unittest.TestCase):
    """The rig's own words for chsweep: INFO for its throughput only, a
    failed restore, file read or pgbench FAILED (m39_restore.py's
    sweep_judge). Planted: "INFO, no verdict" in the workflow's or the
    script's header."""

    def test_chsweep_is_said_as_judged(self):
        here = os.path.dirname(os.path.abspath(__file__))
        for path in (os.path.join(here, 'm39-restore.sh'),
                     os.path.join(here, '..', '..', '.github', 'workflows',
                                  'skyzfs-m39-restore.yml')):
            with self.subTest(os.path.basename(path)):
                with open(path, encoding='utf-8') as fh:
                    text = ' '.join(ln.lstrip('# ').strip() for ln in fh)
                self.assertNotIn('no verdict): chhalf', text)
                self.assertNotIn('chsweep (INFO, no verdict)', text)
                self.assertIn('INFO for its throughput', text)
                self.assertIn('pgbench failed is FAILED', text)


class Exit(Base):
    def test_codes(self):
        self.assertEqual(mr.exit_code(['PASS', 'FAILED', 'ERROR']), 1)
        self.assertEqual(mr.exit_code(['PASS', 'ERROR']), 2)
        self.assertEqual(mr.exit_code(['PASS', 'NO VERDICT']), 0)
        self.assertEqual(mr.exit_code(['PASS', 'PASS']), 0)

    def test_an_empty_out(self):
        rc, v, text = self.judge()
        self.assertEqual(rc, 2)
        self.assertEqual(v, {'crst': 'ERROR', 'chhalf': 'ERROR',
                             'chsweep': 'NOT RUN'})
        self.assertIn('crst', text)


if __name__ == '__main__':
    unittest.main()
