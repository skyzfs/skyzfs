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


def probe(wait_ms, host_ms=0.2, n=N, code=200, reuse_connects=None, size=None):
    """`minio.sh probe` text where every MinIO transfer waits WAIT_MS
    (a number, or {kind: [ms per transfer]}) and the host's HOST_MS."""
    lines = []
    for k in sdc.KINDS:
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


def run(before, delayed, after, ms=10, n=N):
    phases = {'before': sdc.parse(before), 'delayed': sdc.parse(delayed), 'after': sdc.parse(after)}
    rows, code = sdc.judge(phases, ms, n)
    return {name: value for name, value, _ in rows}, code, rows


class Judge(unittest.TestCase):
    def test_a_delayed_store_passes(self):
        v, code, _ = run(probe(0.8), probe(10.4), probe(0.9))
        self.assertEqual(code, 0)
        self.assertEqual((v['pin_every_get_waits'], v['pin_host_not_delayed'], v['pin_removed'], v['ctl_no_delay']),
                         ('PASS', 'PASS', 'PASS', 'CAUGHT'))
        self.assertEqual(v['obs_delayed_small'], '10.40')
        self.assertIn('obs_delayed_large_mib_s', v)

    def test_one_get_under_the_delay_fails(self):
        w = {k: [10.4] * N for k in sdc.STORE}
        w['small-reuse'][2] = 9.7
        v, code, rows = run(probe(0.8), probe(w), probe(0.9))
        self.assertEqual((code, v['pin_every_get_waits']), (1, 'FAIL'))
        words = dict((n, x) for n, _, x in rows)['pin_every_get_waits']
        self.assertIn('small-reuse #3 at 9.70 ms', words)

    def test_exactly_the_delay_is_enough(self):
        self.assertEqual(run(probe(0.8), probe(10.0), probe(0.9))[0]['pin_every_get_waits'], 'PASS')

    def test_a_delay_on_the_host_fails(self):
        v, code, _ = run(probe(0.8), probe(10.4, host_ms=10.2), probe(0.9))
        self.assertEqual((code, v['pin_host_not_delayed']), (1, 'FAIL'))

    def test_a_delay_left_on_fails(self):
        v, code, _ = run(probe(0.8), probe(10.4), probe(10.3))
        self.assertEqual((code, v['pin_removed']), (1, 'FAIL'))

    def test_a_store_slow_by_itself_is_the_rigs_error(self):
        # With no delay the store waits 12 ms: the control is SAME and
        # the premise does not hold; the premise decides, exit 2.
        v, code, _ = run(probe(12.0), probe(22.0), probe(12.0))
        self.assertEqual((code, v['premise_store_fast'], v['ctl_no_delay']), (2, 'DOES NOT HOLD', 'SAME'))

    def test_the_control_alone_cannot_pass_a_slow_store(self):
        # A control that is SAME (every GET waited the delay with none
        # set) always comes with premise_store_fast not holding: the run
        # is the rig's error, never a pass.
        v, code, _ = run(probe(10.0), probe(10.4), probe(0.9))
        self.assertEqual((v['ctl_no_delay'], v['premise_store_fast'], code), ('SAME', 'DOES NOT HOLD', 2))

    def test_premises(self):
        self.assertEqual(run(probe(0.8), probe(10.4, code=503), probe(0.9))[1], 2)
        self.assertEqual(run(probe(0.8), probe(10.4, size=100), probe(0.9))[1], 2)
        self.assertEqual(run(probe(0.8), probe(10.4, n=3), probe(0.9))[1], 2)
        v, code, _ = run(probe(0.8), probe(10.4, reuse_connects=1), probe(0.9))
        self.assertEqual((code, v['premise_reuse']), (2, 'DOES NOT HOLD'))

    def test_parse_refuses_what_is_not_a_probe_line(self):
        for bad in ('small 1 2 3 4 5 200\n', 'tiny 0 0 0 0 4096 200 1\n', 'small a 0 0 0 4096 200 1\n'):
            with self.assertRaises(ValueError):
                sdc.parse(bad)


class Main(unittest.TestCase):
    def test_files_and_summary(self):
        with tempfile.TemporaryDirectory() as d:
            paths = {}
            for ph, ms in (('before', 0.8), ('delayed', 10.4), ('after', 0.9)):
                paths[ph] = os.path.join(d, ph)
                with open(paths[ph], 'w') as f:
                    f.write(probe(ms))
            summ = os.path.join(d, 'summary.md')
            args = ['--delay-ms', '10', '--count', str(N), '--summary', summ] + \
                [x for ph in ('before', 'delayed', 'after') for x in (f'--{ph}', paths[ph])]
            with contextlib.redirect_stdout(io.StringIO()) as out:
                self.assertEqual(sdc.main(args), 0)
            self.assertIn('pin_every_get_waits PASS', out.getvalue())
            with open(summ) as f:
                self.assertIn('**Exit 0**', f.read())
            with open(paths['after'], 'a') as f:
                f.write('garbage\n')
            with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(sdc.main(args), 2)


if __name__ == '__main__':
    unittest.main()
