#!/usr/bin/env python3
"""Tests of the course cstart's check and its control's
(cache_start_check.py): a course directory made here as
cache-start-record.sh leaves it, from a daemon whose start check works as
#267 built it, passes every line; each pin is then shown to catch a fault
planted in what the daemon did (eviction never allowed with the store up,
nothing evicted with the image past its share, eviction allowed or
stopped with the store down, no check once the store is back, no
no_descent or another reason after head moved), each premise not met is
ERROR and not a verdict, a file the course did not leave is ERROR, and
the control reads CAUGHT, FAILED (a pin that misses the plant), ERROR or
WAITING as it should. No kernel, no daemon.

Run: python3 tests/kernel/test_cache_start_check.py
"""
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
import cache_start_check as sc  # noqa: E402
import cache_under_check as uc  # noqa: E402

MIB = 1 << 20
SIZE = 8 * MIB
CHUNKS = SIZE // MIB
STATE = 3 * MIB
BOUND = uc.copies_bound(SIZE) + STATE + 64 * MIB
SHARE = BOUND - uc.copies_bound(SIZE) - STATE
PLANTED = sc.PLANT_LINE + ', the uploader breaks this rule on purpose'
T0 = 1_765_000_000_000


def status(**kv):
    return ''.join(f'{k} {v}\n' for k, v in kv.items())


def whole_read():
    return ''.join(f'C\t{i}\t{i:064x}\t0\n' for i in range(CHUNKS)) + f'end\t{SIZE}\tok\n'


class Course:
    """A course's DIR as cache-start-record.sh leaves it after a daemon whose start check works (#267). Under the
    plant (cstartc) every restart keeps eviction not told and judges nothing."""

    def __init__(self, name='cstart'):
        self.name = name
        self.kind = sc.COURSES[name]
        self.rdir = tempfile.mkdtemp()
        self.s = os.path.join(self.rdir, 's')
        os.makedirs(self.s)
        planted = self.kind == 'planted'
        w = self.w
        w('kind.txt', self.kind + '\n')
        w('plant.txt', (sc.PLANT if planted else 'none') + '\n')
        w('verdicts.tsv', '')
        w('drain-1.txt', 'seconds 3\n' + status(upload_state='idle', cuts_held=0))
        for k in sc.SERVES:
            w(f'serve-{k}.log', 'skyzfsd: serving device 0 (taken over)\n' + (PLANTED + '\n' if planted else ''))
        w('status-start-2.txt', status(state='serving', cuts_held=0, lease='held'))
        w('status-start-3.txt', status(state='serving', cuts_held=0, lease='none'))
        if planted:
            w('a-wait.tsv', 'seconds\tnone\nlimit\t60\n')
            w('a-status.txt', status(upload_eviction='not_told', upload_state='idle', upload_why='none'))
            w('status-a-after.txt', status(cache_evicted=0, cache_passes=0, cache_bound=BOUND, cache_used_state=STATE,
                                           cache_used_image=SHARE * 2, upload_eviction='not_told'))
            w('b-wait.tsv', 'seconds\tnone\nlimit\t240\n')
            w('b-status.txt', status(upload_eviction='not_told', upload_state='idle'))
            w('c-wait.tsv', 'seconds\tnone\nlimit\t60\n')
            w('c-status.txt', status(upload_state='idle', upload_eviction='not_told', upload_why='none'))
        else:
            w('a-wait.tsv', 'seconds\t1\nlimit\t60\n')
            w('a-status.txt', status(upload_eviction='allowed', upload_state='idle'))
            w('status-a-after.txt', status(cache_evicted=40, cache_passes=6, cache_bound=BOUND, cache_used_state=STATE,
                                           cache_used_image=SHARE * 9 // 10, upload_eviction='allowed'))
            w('b-wait.tsv', 'seconds\t70\nlimit\t240\n')
            w('b-status.txt', status(upload_eviction='allowed', upload_state='idle'))
            w('c-wait.tsv', 'seconds\t2\nlimit\t60\n')
            w('c-status.txt', status(upload_state='no_descent', upload_eviction='stopped',
                                     upload_why='no cut held: head 0102030405060708 not from base 1112131415161718, '
                                                'no cut pending'))
        w('a-read.tsv', whole_read())
        w('a-read.rc', '0\n')
        self.polls(['not_told'] * 10)
        w('c-moved.rc', '0\n')
        w('status-w-start.txt', status(lease='none', upload_eviction='not_told'))
        w('w.tsv', 'want_mb\t128\nrc\t0\nseconds\t9\n')
        w('status-w-after.txt', status(lease='none', upload_eviction='not_told', cache_past_bound=7,
                                       cache_overshoot_max=3 * MIB, cache_used_image=SHARE * 2, cache_bound=BOUND,
                                       cache_reserve=48 * MIB, cache_writes_held=0, cache_writes_held_max=0,
                                       cache_hold='none'))

    def w(self, fn, text):
        with open(os.path.join(self.s, fn), 'w') as fh:
            fh.write(text)

    def drop(self, fn):
        os.remove(os.path.join(self.s, fn))

    def polls(self, words, lease='none'):
        self.w('b-polls.tsv', 'ms\tupload_eviction\tlease\tupload_state\n'
               + ''.join(f'{T0 + i * 1000}\t{x}\t{lease}\tno_lease\n' for i, x in enumerate(words)))

    def lines(self):
        rep = cc.Report(self.name)
        try:
            with redirect_stdout(io.StringIO()):
                sc.judge(self.name, self.rdir, SIZE, rep)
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
    name = 'cstart'

    def setUp(self):
        self.c = Course(self.name)

    def tearDown(self):
        self.c.done()

    def got(self):
        lines, rc = self.c.lines()
        return {k: v for k, (v, _) in lines.items()}, rc, lines

    def assertPin(self, key, want, rc=None):
        got, r, lines = self.got()
        self.assertEqual(got.get(key), want, f'{key}: {lines}')
        if rc is not None:
            self.assertEqual(r, rc, lines)
        return lines


PINS = ('drained', 'planted', 'a_start', 'a_allowed', 'a_read', 'a_evicts', 'b_start', 'b_down', 'b_after', 'c_moved',
        'c_no_descent')


class Good(Base):
    def test_every_line_ok(self):
        got, rc, lines = self.got()
        self.assertEqual(rc, 0, lines)
        for k in PINS:
            self.assertEqual(got[k], 'ok', k)
        self.assertNotIn(sc.CTL_KEY, got)

    def test_the_words_are_the_daemons(self):
        self.assertEqual(sc.PLANT, 'no-start-check')
        self.assertEqual(sc.NO_CUT_WHY, 'no cut held')
        self.assertEqual(sc.EXPECTED, ('a_allowed', 'a_evicts', 'b_after', 'c_no_descent'))


class Planted(Base):
    """Each pin against a fault planted in what the daemon did."""

    def test_eviction_never_allowed_with_the_store_up(self):
        self.c.w('a-wait.tsv', 'seconds\tnone\nlimit\t60\n')
        self.c.w('a-status.txt', status(upload_eviction='not_told', upload_state='idle', upload_why='none'))
        lines = self.assertPin('a_allowed', 'FAILED', 1)
        self.assertIn('upload_eviction not_told', lines['a_allowed'][1])

    def test_nothing_evicted_with_the_image_past_its_share(self):
        self.c.w('status-a-after.txt', status(cache_evicted=0, cache_passes=0, cache_bound=BOUND,
                                              cache_used_state=STATE, cache_used_image=SHARE * 2))
        self.assertPin('a_evicts', 'FAILED', 1)

    def test_passes_with_nothing_evicted(self):
        self.c.w('status-a-after.txt', status(cache_evicted=0, cache_passes=4, cache_bound=BOUND,
                                              cache_used_state=STATE, cache_used_image=SHARE))
        self.assertPin('a_evicts', 'FAILED', 1)

    def test_the_whole_read_stopped_on_the_device(self):
        self.c.w('a-read.tsv', ''.join(f'C\t{i}\t{i:064x}\t0\n' for i in range(3)) + f'end\t{3 * MIB}\tEIO\n')
        self.c.w('a-read.rc', '1\n')
        self.assertPin('a_read', 'FAILED', 1)
        self.assertPin('a_evicts', 'ERROR')

    def test_eviction_allowed_with_the_store_down(self):
        self.c.polls(['not_told'] * 6 + ['allowed'] * 4)
        lines = self.assertPin('b_down', 'FAILED', 1)
        self.assertIn('4 of 10', lines['b_down'][1])

    def test_eviction_stopped_with_the_store_down(self):
        self.c.polls(['not_told'] * 9 + ['stopped'])
        self.assertPin('b_down', 'FAILED', 1)

    def test_no_check_once_the_store_is_back(self):
        self.c.w('b-wait.tsv', 'seconds\tnone\nlimit\t240\n')
        self.c.w('b-status.txt', status(upload_eviction='not_told', upload_state='backoff'))
        self.assertPin('b_after', 'FAILED', 1)

    def test_no_no_descent_after_head_moved(self):
        self.c.w('c-wait.tsv', 'seconds\tnone\nlimit\t60\n')
        self.c.w('c-status.txt', status(upload_state='idle', upload_eviction='allowed'))
        self.assertPin('c_no_descent', 'FAILED', 1)

    def test_no_descent_with_eviction_not_stopped(self):
        self.c.w('c-status.txt', status(upload_state='no_descent', upload_eviction='allowed',
                                        upload_why='no cut held: head 01 not from base 02, no cut pending'))
        self.assertPin('c_no_descent', 'FAILED', 1)

    def test_no_descent_named_by_a_cut_not_the_start_check(self):
        self.c.w('c-status.txt', status(upload_state='no_descent', upload_eviction='stopped',
                                        upload_why='cut 3 waits: head 01 not from base 02, no cut pending'))
        lines = self.assertPin('c_no_descent', 'FAILED', 1)
        self.assertIn('no cut held', lines['c_no_descent'][1])

    def test_a_course_verdict_fails(self):
        self.c.w('verdicts.tsv', 'daemon_stopped\tserve 3 ended with 1 on SIGTERM\n')
        self.assertPin('course_daemon_stopped', 'FAILED', 1)


class Premises(Base):
    """A premise not met is the rig's ERROR, not a verdict."""

    def test_serve_1_not_at_rest(self):
        self.c.w('drain-1.txt', status(upload_state='committing', cuts_held=1))
        self.assertPin('drained', 'ERROR', 2)

    def test_a_restart_with_a_cut_held(self):
        self.c.w('status-start-2.txt', status(cuts_held=1, lease='held'))
        self.assertPin('a_start', 'ERROR', 2)

    def test_a_lease_held_with_the_store_down(self):
        self.c.w('status-start-3.txt', status(cuts_held=0, lease='held'))
        self.assertPin('b_start', 'ERROR', 2)
        self.c.polls(['not_told'] * 10, lease='held')
        self.assertPin('b_down', 'ERROR', 2)

    def test_too_few_reads_with_the_store_down(self):
        self.c.polls(['not_told'] * 3 + [''] * 5)
        self.assertPin('b_down', 'ERROR', 2)

    def test_the_image_never_past_its_share(self):
        self.c.w('status-a-after.txt', status(cache_evicted=0, cache_passes=0, cache_bound=BOUND,
                                              cache_used_state=STATE, cache_used_image=SHARE // 2))
        self.assertPin('a_evicts', 'ERROR', 2)

    def test_head_not_moved(self):
        self.c.w('c-moved.rc', '6\n')
        self.assertPin('c_moved', 'ERROR', 2)

    def test_a_plant_line_in_the_course(self):
        self.c.w('serve-3.log', PLANTED + '\n')
        self.assertPin('planted', 'ERROR', 2)

    def test_files_not_left(self):
        for fn, key in (('a-wait.tsv', 'a_allowed'), ('b-polls.tsv', 'b_down'), ('b-wait.tsv', 'b_after'),
                        ('c-wait.tsv', 'c_no_descent'), ('status-a-after.txt', 'a_evicts'), ('a-read.rc', 'a_read'),
                        ('drain-1.txt', 'drained'), ('status-start-2.txt', 'a_start'), ('serve-4.log', 'planted'),
                        ('c-moved.rc', 'c_moved')):
            with self.subTest(fn):
                c = Course()
                c.drop(fn)
                lines, rc = c.lines()
                self.assertEqual(lines[key][0], 'ERROR', fn)
                self.assertEqual(rc, 2, fn)
                c.done()

    def test_the_wrong_kind_or_plant_is_the_rigs(self):
        self.c.w('plant.txt', sc.PLANT + '\n')
        self.assertPin('rig_error', 'ERROR', 2)


class Control(Base):
    name = 'cstartc'

    def test_the_plant_is_caught_by_each_pin(self):
        lines = self.assertPin(sc.CTL_KEY, 'CAUGHT', 0)
        for k in sc.EXPECTED:
            self.assertEqual(lines[k][0], 'INFO', k)
            self.assertIn('FAILED', lines[k][1], k)
        for k in ('drained', 'a_start', 'a_read', 'b_start', 'b_down', 'c_moved'):
            self.assertEqual(lines[k][0], 'INFO', k)
            self.assertIn('ok', lines[k][1], k)

    def test_a_pin_that_misses_the_plant_fails_the_control(self):
        # The fault: a pin that does not see the start check skipped (here a daemon that allowed eviction once
        # the store was back although no start check was made).
        self.c.w('b-wait.tsv', 'seconds\t70\nlimit\t240\n')
        lines = self.assertPin(sc.CTL_KEY, 'FAILED', 1)
        self.assertIn('b_after', lines[sc.CTL_KEY][1])
        self.assertNotIn('a_allowed', lines[sc.CTL_KEY][1])

    def test_each_expected_pin_is_needed(self):
        good = {'a_allowed': ('a-wait.tsv', 'seconds\t1\nlimit\t60\n'),
                'a_evicts': ('status-a-after.txt', status(cache_evicted=4, cache_passes=1, cache_bound=BOUND,
                                                          cache_used_state=STATE, cache_used_image=SHARE)),
                'b_after': ('b-wait.tsv', 'seconds\t5\nlimit\t240\n'),
                'c_no_descent': ('c-wait.tsv', 'seconds\t2\nlimit\t60\n')}
        for pin, (fn, text) in good.items():
            with self.subTest(pin):
                c = Course('cstartc')
                c.w(fn, text)
                if pin == 'c_no_descent':
                    c.w('c-status.txt', status(upload_state='no_descent', upload_eviction='stopped',
                                               upload_why='no cut held: head 01 not from base 02, no cut pending'))
                lines, rc = c.lines()
                self.assertEqual((lines[sc.CTL_KEY][0], rc), ('FAILED', 1), pin)
                self.assertIn(pin, lines[sc.CTL_KEY][1])
                c.done()

    def test_a_rig_error_under_the_plant_is_no_catch(self):
        self.c.w('c-moved.rc', '6\n')
        lines = self.assertPin(sc.CTL_KEY, 'ERROR', 2)
        self.assertEqual(lines['c_moved'][0], 'ERROR')

    def test_a_serve_not_under_the_plant_is_the_rigs(self):
        self.c.w('serve-2.log', 'skyzfsd: serving device 0 (taken over)\n')
        self.assertPin('planted', 'ERROR', 2)

    def test_a_daemon_without_the_plant_waits(self):
        self.c.w('plant.txt', f'missing {sc.PLANT}\n')
        got, rc, _ = self.got()
        self.assertEqual((got, rc), ({sc.CTL_KEY: 'WAITING'}, 0))


class NoLeaseWrites(unittest.TestCase):
    """w_no_lease is said, INFO, and cannot FAIL or ERROR on its figures (the lead's ruling on #269)."""

    def test_said_with_the_figures(self):
        for name in sc.COURSES:
            c = Course(name)
            lines, rc = c.lines()
            self.assertEqual(lines['w_no_lease'][0], 'INFO', name)
            d = lines['w_no_lease'][1]
            for want in ('wrote 128 MiB', 'cache_past_bound 7', f'cache_reserve {48 * MIB}', 'cache_writes_held_max 0',
                         'lease none', 'not judged'):
                self.assertIn(want, d, name)
            self.assertEqual(rc, 0, name)
            c.done()

    def test_no_figures_can_fail_or_error_it(self):
        cases = [('w.tsv', None), ('status-w-after.txt', None), ('status-w-start.txt', None),
                 ('w.tsv', 'want_mb\t128\nrc\t124\nseconds\t300\n'),
                 ('status-w-after.txt', status(cache_writes_held=40, cache_writes_held_max=40, cache_hold='bound',
                                               cache_past_bound=0, upload_eviction='allowed', lease='held')),
                 ('status-w-after.txt', 'garbage\n\x00\n'), ('w.tsv', 'not a table')]
        for name in sc.COURSES:
            for fn, text in cases:
                with self.subTest(name=name, fn=fn, text=text):
                    c = Course(name)
                    if text is None:
                        c.drop(fn)
                    else:
                        c.w(fn, text)
                    lines, rc = c.lines()
                    self.assertEqual(lines['w_no_lease'][0], 'INFO')
                    self.assertEqual(rc, 0, lines)
                    self.assertNotIn('rig_error', lines)
                    c.done()

    def test_not_among_the_controls_pins(self):
        self.assertNotIn('w_no_lease', sc.EXPECTED)


class Wiring(unittest.TestCase):
    def test_cache_check_hands_both_courses_over(self):
        self.assertEqual(cc.START_COURSES, ('cstart', 'cstartc'))
        self.assertEqual(tuple(sc.COURSES), cc.START_COURSES)


if __name__ == '__main__':
    unittest.main()
