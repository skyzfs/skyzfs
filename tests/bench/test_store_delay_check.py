#!/usr/bin/env python3
"""Tests of tests/bench/store_delay_check.py, N1's judge.

    python3 -I tests/bench/test_store_delay_check.py
"""
import contextlib
import io
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import store_delay_check as sdc  # noqa: E402

N = 4
SIZE = {'small': 4096, 'small-reuse': 4096, 'large': 4 << 20, 'host': 4096}
STORE = ('small', 'small-reuse', 'large')


def probe(wait_ms, host_ms=0.2, n=N, code=200, reuse_connects=None, size=None):
    """`minio.sh probe` text where every MinIO transfer waits WAIT_MS
    (a number, or {kind: [ms per transfer]}) and the host's HOST_MS."""
    lines = []
    for k in ('small', 'small-reuse', 'large', 'host'):
        for i in range(n):
            w = host_ms if k == 'host' else (wait_ms[k][i] if isinstance(wait_ms, dict) else wait_ms)
            conns = (1 if i == 0 else 0) if k == 'small-reuse' else 1
            if k == 'small-reuse' and reuse_connects is not None:
                conns = reuse_connects
            c, p = 0.0001, 0.0003
            s = p + w / 1000
            t = s + (0.004 if k == 'large' else 0.0001)
            lines.append(f'{k} {c:.6f} {p:.6f} {s:.6f} {t:.6f} {size or SIZE[k]} {code} {conns}')
    return '\n'.join(lines) + '\n'


def waits(ms, **one):
    """{kind: [ms] * N} with MS everywhere, and KIND=(index, ms) for one
    transfer of a kind."""
    w = {k: [ms] * N for k in STORE}
    for k, (i, v) in one.items():
        w[k.replace('_', '-')][i] = v
    return w


# A half phase as the runners show it at 5 ms: a new connection pays the
# delay twice (docker's proxy), a kept one once.
HALF = {'small': [10.5] * N, 'small-reuse': [5.5] * N, 'large': [10.8] * N}


def run(before, delayed, after, half=None, ms=10, n=N):
    phases = {'before': sdc.parse(before), 'half': sdc.parse(probe(HALF) if half is None else half),
              'delayed': sdc.parse(delayed), 'after': sdc.parse(after)}
    rows, code = sdc.judge(phases, ms, n)
    return {name: value for name, value, _ in rows}, code, rows


class Judge(unittest.TestCase):
    def test_a_delayed_store_passes(self):
        v, code, _ = run(probe(0.8), probe(10.4), probe(0.9))
        self.assertEqual(code, 0)
        self.assertEqual((v['pin_every_get_waits'], v['pin_delay_not_doubled'], v['pin_host_not_delayed'],
                          v['pin_removed'], v['ctl_half_delay']), ('PASS', 'PASS', 'PASS', 'PASS', 'CAUGHT'))
        self.assertEqual(v['obs_delayed_small'], '10.40')
        self.assertIn('obs_delayed_large_mib_s', v)
        self.assertIn('obs_half_small-reuse', v)

    def test_as_the_runners_show_it_passes(self):
        # New connections and large GETs at about twice the delay, the
        # kept series at once the delay, its first GET opening it.
        d = {'small': [20.5] * N, 'small-reuse': [20.4] + [10.5] * (N - 1), 'large': [20.8] * N}
        v, code, _ = run(probe(0.5), probe(d), probe(0.5))
        self.assertEqual((code, v['pin_delay_not_doubled']), (0, 'PASS'))

    def test_one_get_under_the_delay_fails_whichever_kind(self):
        for kind in STORE:
            with self.subTest(kind=kind):
                v, code, rows = run(probe(0.8), probe(waits(10.4, **{kind.replace('-', '_'): (2, 9.7)})),
                                    probe(0.9))
                self.assertEqual((code, v['pin_every_get_waits']), (1, 'FAIL'))
                self.assertIn(f'{kind} #3 at 9.70 ms', dict((n, x) for n, _, x in rows)['pin_every_get_waits'])

    def test_exactly_the_delay_is_enough(self):
        self.assertEqual(run(probe(0.8), probe(10.0), probe(0.9))[0]['pin_every_get_waits'], 'PASS')

    def test_a_delay_applied_twice_fails(self):
        v, code, _ = run(probe(0.8), probe(20.4), probe(0.9))
        self.assertEqual((code, v['pin_every_get_waits'], v['pin_delay_not_doubled']), (1, 'PASS', 'FAIL'))
        self.assertEqual(run(probe(0.8), probe(14.9), probe(0.9))[0]['pin_delay_not_doubled'], 'PASS')
        self.assertEqual(run(probe(0.8), probe(15.0), probe(0.9))[0]['pin_delay_not_doubled'], 'FAIL')

    def test_the_host_is_held_under_half_the_delay(self):
        for host, want in ((4.9, 'PASS'), (5.0, 'FAIL'), (7.0, 'FAIL'), (10.2, 'FAIL')):
            with self.subTest(host=host):
                v, code, _ = run(probe(0.8), probe(10.4, host_ms=host), probe(0.9))
                self.assertEqual((v['pin_host_not_delayed'], code), (want, 0 if want == 'PASS' else 1))

    def test_a_delay_left_on_fails_even_halved(self):
        for after, want in ((4.9, 'PASS'), (7.0, 'FAIL'), (10.3, 'FAIL')):
            with self.subTest(after=after):
                self.assertEqual(run(probe(0.8), probe(10.4), probe(after))[0]['pin_removed'], want)

    def test_the_control_is_caught_by_the_kept_series_alone(self):
        # At half the delay the new connections and large GETs already
        # wait the whole delay (twice the half): only the kept series is
        # under it. A rule that skipped it would read SAME.
        v, code, rows = run(probe(0.8), probe(10.4), probe(0.9))
        self.assertEqual(v['ctl_half_delay'], 'CAUGHT')
        self.assertIn('(under 10 ms: small 0, small-reuse 4, large 0)',
                      dict((n, x) for n, _, x in rows)['ctl_half_delay'])

    def test_the_connecting_get_is_not_in_the_ceiling(self):
        # The kept series' first GET opens the connection and pays the
        # delay twice; the ceiling reads the others.
        d = waits(10.4)
        d['small-reuse'] = [25.0, 14.5, 14.5, 25.0]
        v, code, rows = run(probe(0.8), probe(d), probe(0.9))
        self.assertEqual((v['pin_delay_not_doubled'], code), ('PASS', 0))
        self.assertIn('median 14.50 ms', dict((n, x) for n, _, x in rows)['pin_delay_not_doubled'])

    def test_a_half_phase_with_no_delay_is_the_rigs_error(self):
        for kept, want in ((0.8, 'DOES NOT HOLD'), (4.9, 'DOES NOT HOLD'), (5.0, 'HOLDS')):
            with self.subTest(kept=kept):
                half = {'small': [10.5] * N, 'small-reuse': [10.5] + [kept] * (N - 1), 'large': [10.8] * N}
                v, code, _ = run(probe(0.8), probe(10.4), probe(0.9), half=probe(half))
                self.assertEqual((v['premise_half_delayed'], code), (want, 2 if want != 'HOLDS' else 0))
        v, code, _ = run(probe(0.8), probe(10.4), probe(0.9), half=probe(0.8))
        self.assertEqual((v['premise_half_delayed'], code), ('DOES NOT HOLD', 2))

    def test_a_control_not_caught_is_exit_1(self):
        v, code, _ = run(probe(0.8), probe(10.4), probe(0.9), half=probe(10.1))
        self.assertEqual((v['ctl_half_delay'], code), ('SAME', 1))

    def test_a_store_slow_by_itself_is_the_rigs_error(self):
        for before in (5.0, 7.0, 12.0):
            with self.subTest(before=before):
                v, code, _ = run(probe(before), probe(22.0), probe(0.9))
                self.assertEqual((code, v['premise_store_fast']), (2, 'DOES NOT HOLD'))
        self.assertEqual(run(probe(4.9), probe(10.4), probe(0.9))[0]['premise_store_fast'], 'HOLDS')

    def test_premises(self):
        self.assertEqual(run(probe(0.8), probe(10.4, code=503), probe(0.9))[1], 2)
        self.assertEqual(run(probe(0.8), probe(10.4, size=100), probe(0.9))[1], 2)
        self.assertEqual(run(probe(0.8), probe(10.4, n=3), probe(0.9))[1], 2)
        self.assertEqual(run(probe(0.8), probe(10.4), probe(0.9), half=probe(5.5, n=3))[1], 2)
        for connects in (0, 1):
            with self.subTest(connects=connects):
                # 0: no connection at all; 1 on every GET: N connections.
                v, code, _ = run(probe(0.8), probe(10.4, reuse_connects=connects), probe(0.9))
                self.assertEqual((code, v['premise_reuse']), (2, 'DOES NOT HOLD'))
        for phase in ('before', 'half', 'after'):
            with self.subTest(phase=phase):
                texts = {'before': probe(0.8), 'half': probe(HALF), 'delayed': probe(10.4), 'after': probe(0.9)}
                w = {'before': 0.8, 'half': HALF, 'after': 0.9}[phase]
                texts[phase] = probe(w, reuse_connects=1)
                v, code, _ = run(texts['before'], texts['delayed'], texts['after'], half=texts['half'])
                self.assertEqual((code, v['premise_reuse']), (2, 'DOES NOT HOLD'))

    def test_parse_refuses_what_is_not_a_probe_line(self):
        for bad in ('small 1 2 3 4 5 200\n', 'tiny 0 0 0 0 4096 200 1\n', 'small a 0 0 0 4096 200 1\n',
                    'small nan 0 0 0 4096 200 1\n', 'small 0 0 inf 0 4096 200 1\n', 'small 0 -1 0 0 4096 200 1\n'):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                sdc.parse(bad)


class Main(unittest.TestCase):
    def files(self, d):
        paths = {}
        for ph, w in (('before', 0.8), ('half', HALF), ('delayed', 10.4), ('after', 0.9)):
            paths[ph] = os.path.join(d, ph)
            with open(paths[ph], 'w') as f:
                f.write(probe(w))
        return paths

    def test_files_and_summary(self):
        with tempfile.TemporaryDirectory() as d:
            paths = self.files(d)
            summ = os.path.join(d, 'summary.md')
            args = ['--delay-ms', '10', '--count', str(N), '--summary', summ] + \
                [x for ph in sdc.PHASES for x in (f'--{ph}', paths[ph])]
            with contextlib.redirect_stdout(io.StringIO()) as out:
                self.assertEqual(sdc.main(args), 0)
            self.assertIn('pin_every_get_waits PASS', out.getvalue())
            self.assertIn('ctl_half_delay CAUGHT', out.getvalue())
            with open(summ) as f:
                self.assertIn('**Exit 0**', f.read())
            with open(paths['after'], 'a') as f:
                f.write('garbage\n')
            with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(sdc.main(args), 2)

    def test_arguments_that_cannot_be_used(self):
        with tempfile.TemporaryDirectory() as d:
            paths = self.files(d)
            files = [x for ph in sdc.PHASES for x in (f'--{ph}', paths[ph])]
            summ = os.path.join(d, 'summary.md')
            for bad, why in ((['--delay-ms', '1', '--count', str(N)], 'at least 2 ms'),
                             (['--delay-ms', '10', '--count', '2'], 'count must be at least 3')):
                with self.subTest(bad=bad), contextlib.redirect_stderr(io.StringIO()) as err:
                    self.assertEqual(sdc.main(bad + files + ['--summary', summ]), 2)
                self.assertIn(why, err.getvalue())
                with open(summ) as f:
                    text = f.read()
                self.assertIn('**Exit 2**: nothing judged: ', text)
                self.assertIn(why, text)
                os.remove(summ)

    def test_a_file_that_cannot_be_read_is_in_the_summary(self):
        with tempfile.TemporaryDirectory() as d:
            paths = self.files(d)
            paths['half'] = os.path.join(d, 'missing')
            summ = os.path.join(d, 'summary.md')
            args = ['--delay-ms', '10', '--count', str(N), '--summary', summ] + \
                [x for ph in sdc.PHASES for x in (f'--{ph}', paths[ph])]
            with contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(sdc.main(args), 2)
            with open(summ) as f:
                self.assertIn('**Exit 2**: nothing judged', f.read())


if __name__ == '__main__':
    unittest.main()
