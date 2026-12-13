#!/usr/bin/env python3
"""Tests of the course chydl's check (cache_hydl_check.py): a course
directory made here as cache-hydl-record.sh leaves it, from a daemon whose
walk stays below the foreground as #271 built it, reads as EXPECTED says;
each pin is then shown to catch a fault planted in what the daemon did (a
load request that fails or is not answered, a serve without --hydrate
that walks, a miss that reads wrong, held writes higher with the walk);
a case not reached (no miss asked while the walk ran ahead of it) is
ERROR, a status key missing is WAITING, a file missing is ERROR, and the
tails are INFO whatever they are. The load and the block digests are run
on files made here. No kernel, no daemon.

Run: python3 tests/kernel/test_cache_hydl_check.py
"""
import hashlib
import io
import os
import shutil
import sys
import tempfile
import unittest
from contextlib import redirect_stdout

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import cache_check as cc  # noqa: E402
import cache_hydl_check as lc  # noqa: E402

MIB = 1 << 20
SIZE = 64 * MIB
CHUNKS = SIZE // MIB
BLOCKS = SIZE // 4096
HEAD = 'ab' * 32
MISSES = list(range(CHUNKS - 2, CHUNKS - 8, -1))
T0 = 1_000_000
KEYS = ('cache_hydrate cache_hydrated cache_hydrate_total cache_hydrate_fetched cache_hydrate_filled '
        'cache_present_blocks cache_filled cache_evicted cache_passes upload_eviction cache_used_image').split()


def status(**kv):
    return ''.join(f'{k} {v}\n' for k, v in kv.items())


def msha(c):
    return hashlib.sha256(f'miss {c}'.encode()).hexdigest()


def read_tsv():
    return ''.join(f'C\t{i}\t{i:064x}\t0\n' for i in range(CHUNKS)) + f'end\t{SIZE}\tok\n'


def poll_rows(rows, start=T0, step=500):
    return 'ms\t' + '\t'.join(KEYS) + '\n' + ''.join(
        '\t'.join([str(start + i * step)] + [str(r.get(k, '')) for k in KEYS]) + '\n' for i, r in enumerate(rows))


def load_tsv(misses, r=(9000, 80, 400, 2000), w=(3800, 120, 900, 3000)):
    out = f'warm\t300\nwindow\t{T0}\t{T0 + 12000}\n'
    out += ''.join(f'M\t{c}\t{at}\t{lat}\t{sha}\n' for c, at, lat, sha in misses)
    return out + f'R\t{r[0]}\t{r[1]}\t{r[2]}\t{r[3]}\nW\t{w[0]}\t{w[1]}\t{w[2]}\t{w[3]}\nend\tok\n'


def misses_at(step=1000, lat=3000):
    return [(c, T0 + 200 + k * step, lat, msha(c)) for k, c in enumerate(MISSES)]


class Course:
    """chydl's DIR as cache-hydl-record.sh leaves it after a working daemon."""

    def __init__(self):
        self.rdir = tempfile.mkdtemp()
        self.h = os.path.join(self.rdir, 'h')
        os.makedirs(self.h)
        w = self.w
        w('kind.txt', 'latency\n')
        w('hooks.txt', 'ok\n')
        w('size.txt', f'{SIZE}\n')
        w('verdicts.tsv', '')
        w('ext4-row.txt', f'head\t{HEAD}\t3\nrow\t0a0b\t7\t42\n')
        w('ext4-base.tsv', read_tsv())
        w('ext4-base.rc', '0\n')
        w('ext4-miss-base.tsv', ''.join(f'{c}\t{msha(c)}\n' for c in MISSES))
        for m in lc.MODES:
            self.round(m)
        w('rounds.tsv', ''.join(f'ext4-l-{m}\t-\n' for m in lc.MODES))

    def w(self, fn, text):
        with open(os.path.join(self.h, fn), 'w') as fh:
            fh.write(text)

    def drop(self, fn):
        os.remove(os.path.join(self.h, fn))

    def round(self, m):
        L, w = f'ext4-l-{m}', self.w
        w(f'{L}-s.log', 'skyzfsd: serving device 0 (added)\n')
        w(f'{L}-load.tsv', load_tsv(misses_at()))
        w(f'{L}-load.rc', '0\n')
        if m == 'none':
            rows = [dict(cache_hydrate='idle', cache_hydrated=8448 + 256 * k) for k in range(26)]
            w(f'{L}-end.txt', status(cache_hydrate='idle', cache_hydrate_fetched=0, cache_hydrate_rate=0,
                                     cache_writes_held_max=0))
        else:
            # The walk: 1024 blocks a poll, a second apart (4 MiB/s), promoted at the end.
            rows = [dict(cache_hydrate='running', cache_hydrated=8448 + 1024 * k) for k in range(8)]
            rows.append(dict(cache_hydrate='promoted', cache_hydrated=BLOCKS))
            rate = 32 << 20 if m == 'def' else 512 << 20
            w(f'{L}-end.txt', status(cache_hydrate='promoted', cache_hydrate_fetched=BLOCKS - 8448,
                                     cache_hydrate_rate=rate, cache_writes_held_max=0))
        w(f'{L}-polls.tsv', poll_rows(rows, step=1000))

    def lines(self):
        rep = cc.Report('chydl')
        try:
            with redirect_stdout(io.StringIO()):
                lc.judge('chydl', self.rdir, SIZE, rep)
        except cc.RigError as e:
            return {'rig_error': ('ERROR', str(e))}, 2
        out = {}
        for ln in rep.lines:
            k, v, d = ln.split('\t', 2)
            out[k] = (v, d)
        return out, rep.rc

    def done(self):
        shutil.rmtree(self.rdir)


class Base(unittest.TestCase):
    def setUp(self):
        self.c = Course()

    def tearDown(self):
        self.c.done()

    def got(self):
        lines, rc = self.c.lines()
        return {k: v for k, (v, _) in lines.items()}, rc, lines

    def assertPin(self, key, want, rc=None):
        got, r, lines = self.got()
        self.assertIn(key, got, lines)
        self.assertEqual(got[key], want, lines[key])
        if rc is not None:
            self.assertEqual(r, rc, lines)
        return lines[key][1]


class Working(Base):
    def test_a_working_daemon_reads_as_expected(self):
        got, rc, lines = self.got()
        self.assertEqual(got, lc.EXPECTED, lines)
        self.assertEqual(rc, 0, lines)

    def test_the_figures_are_said(self):
        _, _, lines = self.got()
        self.assertIn('reads 9000: p50 80 us, p99 400 us', lines['ext4_l_def_tails'][1])
        self.assertIn('the walk made 4.0 MiB/s over 7.0 s', lines['ext4_l_def_walk'][1])
        self.assertIn('cache_hydrate_rate 32 MiB/s', lines['ext4_l_def_walk'][1])
        self.assertIn('the reserve was not reached', lines['held_max'][1])
        self.assertIn('def reads p50 1.00x', lines['tails'][1])
        self.assertIn('asked while the walk went on', lines['ext4_l_high_misses'][1])


class Pins(Base):
    def test_a_load_not_answered_fails(self):
        self.c.w('ext4-l-def-load.rc', '124\n')
        self.assertIn('not answered', self.assertPin('ext4_l_def_load', 'FAILED', 1))

    def test_a_load_request_that_failed_fails(self):
        self.c.w('ext4-l-high-load.tsv', load_tsv(misses_at()).replace('end\tok', 'end\terror [Errno 5] EIO'))
        self.c.w('ext4-l-high-load.rc', '1\n')
        self.assertPin('ext4_l_high_load', 'FAILED', 1)

    def test_a_load_that_ended_otherwise_is_the_rigs(self):
        self.c.w('ext4-l-none-load.rc', '2\n')
        self.assertPin('ext4_l_none_load', 'ERROR', 2)

    def test_a_load_with_no_end_line_is_the_rigs(self):
        self.c.w('ext4-l-none-load.tsv', 'warm\t3\n')
        self.assertPin('ext4_l_none_load', 'ERROR', 2)

    def test_a_serve_without_hydrate_that_walks_fails(self):
        rows = [dict(cache_hydrate='idle'), dict(cache_hydrate='running')]
        self.c.w('ext4-l-none-polls.tsv', poll_rows(rows))
        self.assertIn('running', self.assertPin('ext4_l_none_idle', 'FAILED', 1))

    def test_a_serve_without_hydrate_that_fetched_fails(self):
        self.c.w('ext4-l-none-end.txt', status(cache_hydrate='idle', cache_hydrate_fetched=64,
                                               cache_writes_held_max=0))
        self.assertPin('ext4_l_none_idle', 'FAILED', 1)

    def test_a_miss_that_reads_wrong_fails(self):
        ms = misses_at()
        ms[2] = (ms[2][0], ms[2][1], ms[2][2], 'f' * 64)
        self.c.w('ext4-l-def-load.tsv', load_tsv(ms))
        self.assertPin('ext4_l_def_misses', 'FAILED', 1)

    def test_a_miss_that_reads_wrong_without_the_walk_fails(self):
        ms = misses_at()
        ms[0] = (ms[0][0], ms[0][1], ms[0][2], 'f' * 64)
        self.c.w('ext4-l-none-load.tsv', load_tsv(ms))
        self.assertPin('ext4_l_none_misses', 'FAILED', 1)

    def test_no_miss_while_the_walk_ran_is_not_reached(self):
        # Every miss asked after the promotion.
        self.c.w('ext4-l-high-load.tsv', load_tsv([(c, T0 + 20000 + k, 500, msha(c)) for k, c in enumerate(MISSES)]))
        self.assertPin('ext4_l_high_misses', 'ERROR', 2)

    def test_no_miss_ahead_of_the_walk_is_not_reached(self):
        # The walk had made every block local before each miss was answered.
        rows = [dict(cache_hydrate='running', cache_hydrated=BLOCKS - 1) for _ in range(8)]
        rows.append(dict(cache_hydrate='promoted', cache_hydrated=BLOCKS))
        self.c.w('ext4-l-def-polls.tsv', poll_rows(rows, step=1000))
        self.assertPin('ext4_l_def_misses', 'ERROR', 2)

    def test_more_held_with_the_walk_fails(self):
        self.c.w('ext4-l-high-end.txt', status(cache_hydrate='promoted', cache_hydrate_fetched=1,
                                               cache_hydrate_rate=1, cache_writes_held_max=2))
        self.assertPin('held_max', 'FAILED', 1)

    def test_held_as_without_the_walk_passes(self):
        for m in lc.MODES:
            self.c.w(f'ext4-l-{m}-end.txt', status(cache_hydrate='idle' if m == 'none' else 'promoted',
                                                   cache_hydrate_fetched=0, cache_hydrate_rate=1,
                                                   cache_writes_held_max=3))
        d = self.assertPin('held_max', 'ok', 0)
        self.assertIn('not higher', d)

    def test_no_held_key_waits(self):
        self.c.w('ext4-l-def-end.txt', status(cache_hydrate='promoted', cache_hydrate_rate=1))
        self.assertPin('held_max', 'WAITING')

    def test_tails_are_info_whatever_they_are(self):
        self.c.w('ext4-l-def-load.tsv', load_tsv(misses_at(), r=(10, 90000, 900000, 990000)))
        got, rc, lines = self.got()
        self.assertEqual(got['ext4_l_def_tails'], 'INFO')
        self.assertEqual(got['tails'], 'INFO')
        self.assertEqual(rc, 0, lines)

    def test_no_hydrate_key_waits(self):
        self.c.w('ext4-l-def-polls.tsv', poll_rows([dict(cache_hydrated=1)]))
        self.assertPin('ext4_l_def_misses', 'WAITING')

    def test_a_round_not_begun_is_an_error_and_no_cross_line(self):
        self.c.w('rounds.tsv', 'ext4-l-none\t-\next4-l-def\t-\n')
        got, rc, lines = self.got()
        self.assertEqual(got['ext4_l_high_round'], 'ERROR')
        self.assertNotIn('held_max', got)
        self.assertEqual(rc, 2)

    def test_no_miss_base_is_an_error(self):
        self.c.drop('ext4-miss-base.tsv')
        self.assertPin('ext4_l_none_misses', 'ERROR', 2)

    def test_no_hydrate_in_the_help_waits(self):
        self.c.w('hooks.txt', 'missing --hydrate\n')
        self.assertEqual(self.got()[0], {'hooks': 'WAITING'})


class Tools(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.mkdtemp()

    def tearDown(self):
        shutil.rmtree(self.d)

    def test_the_load_on_a_file(self):
        img = os.path.join(self.d, 'img')
        with open(img, 'wb') as fh:
            for c in range(CHUNKS):
                fh.write(bytes([c]) * MIB)
        out = os.path.join(self.d, 'load.tsv')
        rc = lc.load(img, out, 1, 4, 100, MISSES, direct=False)
        with open(out) as fh:
            ld = lc.Load(fh.read(), 'load.tsv')
        self.assertEqual(rc, 0)
        self.assertEqual(ld.end, 'ok')
        self.assertGreater(ld.kinds['R'][0] + ld.kinds['W'][0], 10)
        self.assertGreaterEqual(len(ld.misses), 5)
        c, _, _, sha = ld.misses[0]
        self.assertEqual((c, sha), (MISSES[0], hashlib.sha256(bytes([MISSES[0]]) * 4096).hexdigest()))
        # The writes are in the hot chunks alone: the rest is as it was.
        with open(img, 'rb') as fh:
            data = fh.read()
        for c in [0] + list(range(5, CHUNKS)):
            self.assertEqual(data[c * MIB:(c + 1) * MIB], bytes([c]) * MIB, c)
        out2 = os.path.join(self.d, 'b.tsv')
        lc.blocks(img, out2, MISSES[:2])
        with open(out2) as fh:
            self.assertEqual(fh.read().splitlines()[0], f'{MISSES[0]}\t{sha}')

    def test_a_load_on_no_device_ends_1(self):
        out = os.path.join(self.d, 'load.tsv')
        self.assertEqual(lc.load(os.path.join(self.d, 'none'), out, 1, 1, 100, [], direct=False), 1)
        with open(out) as fh:
            self.assertIn('end\terror', fh.read())


if __name__ == '__main__':
    unittest.main()
