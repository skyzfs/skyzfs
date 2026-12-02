#!/usr/bin/env python3
"""Tests of tests/bench/agent_noise.py, the judge of M2.T4's last line.

    python3 -I tests/bench/test_agent_noise.py
"""
import contextlib
import io
import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import agent_noise  # noqa: E402

N_HOLD = [10.0, 12.0, 11.0, 12.5]   # median 11.5, noise 2.5 (22%)


def row(seq, a, p999, machine='boot host', agents=None, published=10, failed=0, bound=0, rounds=10,
        dur=600, window=True, topology='zfs-skyzfsd', workload='tpcb'):
    r = {'topology': topology, 'workload': workload, 'duration_s': dur, 'machine': machine,
         'label': f"zfs-skyzfsd [{'A' if a else 'N'}{seq}]", '_seq': seq, 'tps': 4000.0,
         'latency': {'p999_ms': p999, 'p99_ms': 5.0, 'p50_ms': 2.0, 'max_ms': 90.0, 'min_tps_1s': 3000}}
    if window:
        r['window'] = {'start': 100.0, 'end': 100.0 + dur, 'agents': agents or ([1, 1] if a else [0, 0])}
    if a:
        r['agent'] = {'asked': True, 'keep': 2, 'every_s': 60, 'rounds': rounds, 'rounds_failed': failed,
                      'rounds_bound': bound, 'published': published, 'retired': 9, 'took_ms_max': 900}
    return r


def job(ns=N_HOLD, as_=(11.5, 12.0, 12.5, 11.0), **kw):
    """N A A N N A A N, as the plan's sequence; kw applies to every row."""
    order = ['N', 'A', 'A', 'N', 'N', 'A', 'A', 'N']
    ni, ai, rows = iter(ns), iter(as_), []
    for k, kind in enumerate(order, 1):
        v = next(ni if kind == 'N' else ai, None)
        if v is not None:
            rows.append(row(k, kind == 'A', v, **kw))
    for extra in (as_[4:] if len(as_) > 4 else []):
        rows.append(row(len(rows) + 1, True, extra, **kw))
    return rows


class Rule(unittest.TestCase):
    def test_holds_within_the_noise(self):
        j = agent_noise.judge_job(job())
        self.assertEqual(j['verdict'], 'HOLDS', j['why'])
        self.assertEqual(j['noise'], 2.5)
        self.assertEqual(j['median_n'], 11.5)
        self.assertEqual(j['median_a'], 11.75)
        self.assertAlmostEqual(j['delta'], 0.25)

    def test_fails_slower_beyond_the_noise(self):
        j = agent_noise.judge_job(job(as_=(20.0, 21.0, 22.0, 23.0)))
        self.assertEqual(j['verdict'], 'FAILS')
        self.assertEqual(j['a_above_max_n'], 4)

    def test_fails_faster_beyond_the_noise_two_sided(self):
        j = agent_noise.judge_job(job(as_=(5.0, 5.0, 5.0, 5.0)))
        self.assertEqual(j['verdict'], 'FAILS')
        self.assertEqual(j['a_below_min_n'], 4)
        self.assertLess(j['delta'], 0)

    def test_the_bound_is_inclusive(self):
        ns = (10.0, 10.0, 10.0, 12.5)            # noise 2.5, median 10: (a) exactly at 25%
        j = agent_noise.judge_job(job(ns=ns, as_=(12.5, 12.5, 12.5, 12.5)))
        self.assertEqual(j['verdict'], 'HOLDS', j['why'])
        j = agent_noise.judge_job(job(ns=ns, as_=(12.51, 12.51, 12.51, 12.51)))
        self.assertEqual(j['verdict'], 'FAILS', j['why'])
        j = agent_noise.judge_job(job(ns=ns, as_=(7.5, 7.5, 7.5, 7.5)))
        self.assertEqual(j['verdict'], 'HOLDS', j['why'])

    def test_the_median_of_four_is_the_mean_of_the_middle_two(self):
        j = agent_noise.judge_job(job(as_=(1.0, 11.0, 12.0, 100.0)))
        self.assertEqual(j['median_a'], 11.5)
        self.assertEqual(j['verdict'], 'HOLDS', j['why'])

    def test_more_rows_than_four(self):
        j = agent_noise.judge_job(job(as_=(11.5, 12.0, 12.5, 11.0, 30.0)))
        self.assertEqual(len(j['a']), 5)
        self.assertEqual(j['median_a'], 12.0)
        self.assertEqual(j['verdict'], 'HOLDS', j['why'])


class NoVerdict(unittest.TestCase):
    def nv(self, rows, part):
        j = agent_noise.judge_job(rows)
        self.assertEqual(j['verdict'], 'NO VERDICT')
        self.assertTrue(any(part in w for w in j['why']), j['why'])
        return j

    def test_a_too_noisy(self):
        self.nv(job(ns=(10.0, 10.0, 10.0, 12.51)), '(a)')

    def test_b_too_few_publishes(self):
        rows = job()
        rows[1]['agent']['published'] = 8
        self.nv(rows, 'fewer than 9')
        rows[1]['agent']['published'] = 9
        self.assertEqual(agent_noise.judge_job(rows)['verdict'], 'HOLDS')

    def test_b_the_floor_follows_the_window(self):
        self.assertEqual(agent_noise.floor_published(row(1, True, 1.0, dur=600)), 9)
        self.assertEqual(agent_noise.floor_published(row(1, True, 1.0, dur=120)), 1)
        self.assertEqual(agent_noise.floor_published(row(1, True, 1.0, dur=30)), 1)

    def test_b_a_round_failed(self):
        rows = job()
        rows[2]['agent']['rounds_failed'] = 1
        self.nv(rows, 'rounds failed')

    def test_b_a_round_at_the_bound(self):
        rows = job()
        rows[5]['agent']['rounds_bound'] = 2
        self.nv(rows, 'at their bound')

    def test_b_no_agent_at_an_end(self):
        rows = job()
        rows[6]['window']['agents'] = [1, 0]
        self.nv(rows, "agents running at its window's two ends: 1, 0")

    def test_b_no_line_read(self):
        rows = job()
        del rows[1]['agent']['rounds']
        self.nv(rows, 'no line of the agent was read')

    def test_c_an_agent_beside_a_row_without(self):
        rows = job()
        rows[0]['window']['agents'] = [0, 1]
        self.nv(rows, '(c)')

    def test_d_two_machines(self):
        rows = job()
        rows[7]['machine'] = 'other host'
        self.nv(rows, '(d)')

    def test_d_a_machine_not_said(self):
        rows = job()
        del rows[3]['machine']
        self.nv(rows, '(d)')

    def test_d_no_row_says_its_machine(self):
        rows = job()
        for r in rows:
            del r['machine']
        self.nv(rows, '(d)')

    def test_the_plans_count(self):
        self.nv(job(ns=N_HOLD[:3]), 'has 3 and 4')
        self.nv(job(as_=(11.5, 12.0, 12.5)), 'has 4 and 3')

    def test_no_p999(self):
        rows = job()
        rows[4]['latency'] = {}
        self.nv(rows, 'has no p99.9')

    def test_no_window(self):
        rows = job()
        del rows[1]['window']
        j = self.nv(rows, 'has no window marks')
        self.assertEqual(sum('window marks' in w for w in j['why']), 1, j['why'])

    def test_every_reason_is_said(self):
        rows = job(ns=(10.0, 10.0, 10.0, 20.0))
        rows[1]['agent']['rounds_failed'] = 1
        rows[0]['window']['agents'] = [1, 1]
        j = self.nv(rows, '(a)')
        self.assertTrue(any('(b)' in w for w in j['why']))
        self.assertTrue(any('(c)' in w for w in j['why']))


class Rows(unittest.TestCase):
    def test_only_the_daemons_tpcb_rows(self):
        rows = job() + [row(9, False, 99.0, topology='zfs-slog'), row(10, False, 99.0, workload='select'),
                        row(11, True, 99.0, workload='select', machine='elsewhere')]
        j = agent_noise.judge_job(rows)
        self.assertEqual(j['verdict'], 'HOLDS', j['why'])
        self.assertEqual(len(j['rows']), 8)


    def test_a_row_is_A_only_if_the_agent_was_asked(self):
        rows = job()
        rows[0]['agent'] = {'asked': False}
        j = agent_noise.judge_job(rows)
        self.assertEqual((len(j['n']), len(j['a'])), (4, 4))
        self.assertEqual(j['verdict'], 'HOLDS', j['why'])


class Jobs(unittest.TestCase):
    def test_over_runners(self):
        v = lambda *xs: agent_noise.judge_jobs([{'verdict': x} for x in xs])
        self.assertEqual(v('HOLDS', 'HOLDS'), 'SHOWN')
        self.assertEqual(v('HOLDS', 'HOLDS', 'HOLDS'), 'SHOWN')
        self.assertEqual(v('HOLDS'), 'NO VERDICT')
        self.assertEqual(v('HOLDS', 'NO VERDICT'), 'NO VERDICT')
        self.assertEqual(v('HOLDS', 'FAILS'), 'FAILS')
        self.assertEqual(v('NO VERDICT', 'FAILS'), 'FAILS')
        self.assertEqual(v(), 'NO VERDICT')


class Main(unittest.TestCase):
    def write(self, d, rows):
        for r in rows:
            seq = r.pop('_seq')
            os.makedirs(os.path.join(d, str(seq)), exist_ok=True)
            with open(os.path.join(d, str(seq), f"{r['workload']}-{r['topology']}.json"), 'w') as f:
                json.dump(r, f)

    def run_main(self, *dirs):
        out = io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
            rc = agent_noise.main(['agent_noise.py', *dirs])
        return rc, out.getvalue()

    def test_two_runners_shown(self):
        with tempfile.TemporaryDirectory() as a, tempfile.TemporaryDirectory() as b:
            self.write(a, job())
            self.write(b, job(machine='boot2 host2'))
            with open(os.path.join(a, 'not-a-row.json'), 'w') as f:
                f.write('[1, 2]')
            rc, out = self.run_main(a, b)
        self.assertEqual(rc, 0)
        self.assertEqual(out.count('**HOLDS**'), 2, out)
        self.assertIn('Over 2 runners: SHOWN', out)
        self.assertIn('delta +0.25 ms', out)
        self.assertIn('noise 2.50 ms (22% of the median', out)

    def test_rows_in_sequence_order(self):
        with tempfile.TemporaryDirectory() as a:
            self.write(a, job(as_=(11.5, 12.0, 12.5, 11.0, 11.0, 12.0, 11.5)))
            rows = agent_noise.load(a)
        # 10 and 11 after 9, not after 1
        self.assertEqual([r['_seq'] for r in rows], list(range(1, 12)))

    def test_a_failure_on_one_runner(self):
        with tempfile.TemporaryDirectory() as a, tempfile.TemporaryDirectory() as b:
            self.write(a, job())
            self.write(b, job(as_=(20.0, 21.0, 22.0, 23.0)))
            rc, out = self.run_main(a, b)
        self.assertEqual(rc, 0)
        self.assertIn('**FAILS**', out)
        self.assertIn('Over 2 runners: FAILS', out)

    def test_no_row(self):
        with tempfile.TemporaryDirectory() as a:
            rc, _ = self.run_main(a)
        self.assertEqual(rc, 2)
        self.assertEqual(self.run_main()[0], 64)

    def test_render_says_why(self):
        rows = job()
        rows[1]['agent']['published'] = 3
        text = '\n'.join(agent_noise.render_job(agent_noise.judge_job(rows)))
        self.assertIn('**NO VERDICT**: (b) row 2', text)
        self.assertIn('3 publishes landed in its window, fewer than 9', text)
        self.assertIn('| 2 | zfs-skyzfsd [A2] | A | 11.50 |', text)
        self.assertIn('| 1 | zfs-skyzfsd [N1] | N | 10.00 |', text)


if __name__ == '__main__':
    unittest.main()
