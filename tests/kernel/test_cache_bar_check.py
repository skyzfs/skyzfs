#!/usr/bin/env python3
"""Tests of the course cbar's check (cache_bar_check.py): a course
directory made here as cache-bar-record.sh leaves it, from a daemon and
an agent that behave as the M3.8 design note's step 6 and #264 say (a
person's scrub refused during a hold, nothing run; told once the hold
has ended and passed through; ended 90 s after the one `yes`; a scrub
not told stored), passes every line and catches the control. Each pin
is then shown to catch a fault planted in what the daemon or the agent
did, a file the course did not leave reads ERROR, a daemon from before
#264 (status v25: no such keys, or a v26 reader printing them as 0 for
a v25 file) reads WAITING and never FAILED, and a status of serve 1
left after the kill is not read as serve 2's. No kernel, no daemon.

Run: python3 tests/kernel/test_cache_bar_check.py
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
import cache_bar_check as bc  # noqa: E402
import cache_check as cc  # noqa: E402

T0 = 1_765_000_000_000
POOL = 'tank'
PID1, PID2 = '111', '222'
KEYS = ('state pid status_version cache_bound cache_used_image cache_hold cache_writes_held cache_held_oldest_ms '
        'cache_past_bound cache_present_blocks cache_slots_used cache_fetches cache_filled cache_reads_waiting '
        'cache_evicted cache_passes cache_scrub cache_passed cache_scrub_expired upload_eviction upload_state').split()
HOLD_MS = T0 + 60_000
RESCUE_MS = T0 + 70_000
A = T0 + 100_000            # the told scrub's start (the tell)
B = A + 300                 # its end (the agent's exit)
SCRUBBED = A + 15_000
EXPIRY_SEEN = A + 93_000    # the first poll that reads the end
READ_MS = A + 130_000
C = A + 160_000             # the untold scrub
C_END = C + 10_000
LAST = A + 240_000
REFUSAL = (f'skyzfs-agent: `zpool scrub` on {POOL} is barred: the volume\'s daemon holds 3 writes (hold bound, the '
           'oldest for 2 s); a `zpool scrub` that waits for the hold takes the pool\'s config lock')
EXPIRY = ('skyzfsd: the scrub\'s pass-through ended: no `scrub running=yes` came for 90 s (the agent says it every '
          '30 s while its scrub runs, so it is gone or no longer says it); a miss is stored again '
          '(cache_scrub_expired 1)')
SCAN_OK = '  scan: scrub repaired 0B in 00:00:15 with 0 errors on Sat Dec 12 10:00:00 2026\n'
SUM = 'ab' * 32


def seed_sums(n=3, bad=None):
    return ''.join(f'{(SUM if i != bad else "cd" * 32)}  f{i}\n' for i in range(n))


class Course:
    """DIR as cache-bar-record.sh leaves it, from a daemon and agent that behave as #264 says."""

    def __init__(self, v26=True, v25_zeros=False):
        self.rdir = tempfile.mkdtemp()
        self.s = os.path.join(self.rdir, 's')
        os.makedirs(self.s)
        self.v26, self.v25_zeros = v26, v25_zeros
        w = self.w
        w('hooks.txt', 'ok\n')
        w('pool.txt', POOL + '\n')
        w('size.txt', f'{512 << 20}\n')
        w('verdicts.tsv', '')
        w('hold.tsv', f'ms\t{HOLD_MS}\nheld\t3\nseconds\t20\n')
        w('writer.log', '')
        w('pool-before.txt', '  scan: none requested\n')
        w('pool-before.rc', '0\n')
        w('refused.tsv', f'rc\t13\nstart_ms\t{HOLD_MS + 1000}\nend_ms\t{HOLD_MS + 1200}\n')
        w('refused.rc', '13\n')
        w('refused.err', REFUSAL + '\n')
        w('refused.out', '')
        w('pool-after.txt', '  scan: none requested\n')
        w('pool-after.rc', '0\n')
        w('work.tsv', f'rescue_ms\t{RESCUE_MS}\nserve2_pid\t{PID2}\nwriter_rc\t0\nwriter_s\t3\n')
        w('lifted.tsv', f'ms\t{RESCUE_MS + 5000}\nseconds\t5\nanswered\t3\npid\t{PID2}\nheld\t0\n')
        w('scrub-told.tsv', f'rc\t0\nstart_ms\t{A}\nend_ms\t{B}\nwait_rc\t0\nscrubbed_ms\t{SCRUBBED}\n')
        w('scrub-told.rc', '0\n')
        w('scrub-told.err', '')
        w('scrub-told-status.txt', f'  pool: {POOL}\n state: ONLINE\n{SCAN_OK}errors: No known data errors\n')
        w('scrub-told-status.rc', '0\n')
        w('seed-want.sha256', seed_sums())
        w('seed-read.sha256', seed_sums())
        w('scrub-untold.tsv', f'rc\t0\nstart_ms\t{C}\nend_ms\t{C + 100}\nwait_rc\t0\nscrubbed_ms\t{C_END}\n')
        w('scrub-untold.rc', '0\n')
        w('scrub-untold.err', '')
        self.serve_log('skyzfsd: serving device 0 (taken over)\n' + EXPIRY + '\n')
        self.status('refused', pid=PID1, writes_held=3)
        self.status('pre-told', scrub=0, passed=0, filled=100)
        self.status('expired', scrub=0, passed=500, filled=100, expired=1)
        self.status('read', scrub=0, passed=500, filled=300, expired=1)
        self.status('pre-untold', scrub=0, passed=500, filled=300, expired=1)
        self.status('untold-after', scrub=0, passed=500, filled=600, expired=1)
        self.status('rest', scrub=0, passed=500, filled=600, expired=1)
        # Serve 1, under the plant, holding writes; a status it left read once after the kill.
        self.rows = [self.row(ms, pid=PID1, writes_held=3 if ms >= HOLD_MS else 0, scrub=0, passed=0, filled=50)
                     for ms in range(T0, RESCUE_MS, 1000)]
        self.rows.append(self.row(RESCUE_MS + 200, pid=PID1, writes_held=3, scrub=None, passed=None, filled=50))
        for ms in range(RESCUE_MS + 1000, LAST, 1000):
            self.rows.append(self.serve2(ms))

    def serve2(self, ms):
        """Serve 2's poll at MS as the daemon would show it."""
        if ms < A + 1000:
            return self.row(ms, scrub=0, passed=0, filled=100, expired=0)
        if ms < EXPIRY_SEEN:
            passed = min(500, (ms - A) // 30)
            return self.row(ms, scrub=1, passed=passed, filled=100, expired=0)
        if ms < READ_MS:
            return self.row(ms, scrub=0, passed=500, filled=100, expired=1)
        if ms < C:
            return self.row(ms, scrub=0, passed=500, filled=300, expired=1)
        if ms < C_END:
            return self.row(ms, scrub=0, passed=500, filled=300 + (ms - C) // 40, expired=1)
        return self.row(ms, scrub=0, passed=500, filled=600, expired=1)

    def row(self, ms, pid=PID2, writes_held=0, scrub=0, passed=0, filled=0, expired=0):
        r = {'ms': ms, 'state': 'serving', 'pid': pid, 'status_version': '26', 'cache_writes_held': writes_held,
             'cache_filled': filled, 'cache_scrub': scrub, 'cache_passed': passed, 'cache_scrub_expired': expired}
        if not self.v26:
            r['status_version'] = '25'
            if not self.v25_zeros:
                for k in ('cache_scrub', 'cache_passed', 'cache_scrub_expired'):
                    r[k] = None
            else:
                r.update(cache_scrub=0, cache_passed=0, cache_scrub_expired=0)
        return r

    def write_text(self, path, text):
        with open(path, 'w') as fh:
            fh.write(text)

    def w(self, fn, text):
        self.write_text(os.path.join(self.s, fn), text)

    def serve_log(self, text):
        self.write_text(os.path.join(self.rdir, 'serve-2.log'), text)

    def rm(self, fn):
        os.remove(os.path.join(self.s, fn))

    def status(self, label, pid=PID2, writes_held=0, scrub=0, passed=0, filled=0, expired=0):
        r = self.row(0, pid, writes_held, scrub, passed, filled, expired)
        self.w(f'status-{label}.txt', ''.join(f'{k} {v}\n' for k, v in r.items() if k != 'ms' and v is not None))

    def edit(self, lo, hi, **kv):
        """Serve 2's polls with LO <= ms < HI given KV (cache_ keys by their short names)."""
        names = {'scrub': 'cache_scrub', 'passed': 'cache_passed', 'filled': 'cache_filled',
                 'expired': 'cache_scrub_expired', 'held': 'cache_writes_held'}
        for r in self.rows:
            if r['pid'] == PID2 and lo <= r['ms'] < hi:
                for k, v in kv.items():
                    r[names.get(k, k)] = v

    def lines(self):
        with open(os.path.join(self.s, 'poll.tsv'), 'w') as fh:
            fh.write('ms\t' + '\t'.join(KEYS) + '\n')
            for r in self.rows:
                fh.write(f'{r["ms"]}\t' + '\t'.join('' if r.get(k) is None else str(r.get(k)) for k in KEYS) + '\n')
        rep = cc.Report('cbar')
        with redirect_stdout(io.StringIO()):
            try:
                bc.judge(self.rdir, rep)
            except cc.RigError as e:
                rep.put('rig_error', 'ERROR', str(e))
        return rep.rc, {ln.split('\t')[0]: tuple(ln.split('\t')[1:]) for ln in rep.lines}

    def close(self):
        shutil.rmtree(self.rdir)


class CourseCase(unittest.TestCase):
    def setUp(self):
        self.c = Course()

    def tearDown(self):
        self.c.close()

    def run_it(self):
        self.rc, self.got = self.c.lines()
        return self.got

    def verdict(self, key):
        self.assertIn(key, self.got, sorted(self.got))
        return self.got[key][0]

    def assertLine(self, key, verdict, rc=None):
        self.run_it()
        self.assertEqual(self.verdict(key), verdict, self.got.get(key))
        if rc is not None:
            self.assertEqual(self.rc, rc, self.got)


PINS = ('hooks', 'hold', 'refused', 'nothing_run', 'lifted', 'scrub_run', 'tell', 'told', 'passed', 'not_stored',
        'expired', 'expiry_said', 'scrub_clean', 'seed_digests')


class Clean(CourseCase):
    def test_every_pin_ok_and_the_control_caught(self):
        self.run_it()
        for pin in PINS:
            self.assertEqual(self.verdict(pin), 'ok', (pin, self.got[pin]))
        self.assertEqual(self.verdict('ctl_untold'), 'CAUGHT', self.got['ctl_untold'])
        self.assertEqual(self.verdict('ctl_told'), 'INFO')
        self.assertTrue(self.got['ctl_told'][1].startswith('FAILED'), self.got['ctl_told'])
        self.assertTrue(self.got['ctl_passed'][1].startswith('FAILED'), self.got['ctl_passed'])
        self.assertEqual(self.rc, 0, self.got)
        self.assertNotIn('rig_error', self.got)

    def test_the_status_may_say_the_end_up_to_20_s_late(self):
        # cache_scrub read 1 until 111 s after the tell (21 s past its 90 s, the poll's 1 s and the lag's 20).
        self.c.edit(EXPIRY_SEEN, B + 90_000 + bc.LAG_MS + bc.SLACK_MS, scrub=1, expired=0)
        self.assertLine('expired', 'ok', 0)

    def test_the_status_may_say_the_start_up_to_20_s_late(self):
        self.c.edit(A, B + bc.LAG_MS, scrub=0, passed=0)
        self.assertLine('told', 'ok', 0)

    def test_a_status_of_serve_1_is_not_serve_2s(self):
        # A row of another pid in the pass-through's window, reading 0: not serve 2's, so not read.
        self.c.rows.append(self.c.row(A + 50_500, pid=PID1, scrub=0, passed=0, filled=50, expired=0))
        self.c.rows.sort(key=lambda r: r['ms'])
        self.assertLine('told', 'ok', 0)


class Waiting(unittest.TestCase):
    """A daemon from before #264: its status has no cache_scrub, or a v26 reader prints the three as 0 for a v25
    file. The pins of the pass-through wait; none FAILED."""

    def check(self, c, tell_line=False):
        try:
            if tell_line:
                c.w('scrub-told.err', 'skyzfs-agent: the daemon was not told that a scrub of tank runs (refused '
                                      'malformed: no scrub): its misses are read through the cache\n')
                # Untold, its misses were stored, and nothing expired.
                c.serve_log('')
            rc, got = c.lines()
            for pin in ('told', 'passed', 'not_stored', 'expired', 'expiry_said', 'ctl_untold'):
                self.assertEqual(got[pin][0], 'WAITING', (pin, got[pin]))
            self.assertEqual(got['tell'][0], 'WAITING' if tell_line else 'ok', got['tell'])
            for pin in ('hold', 'refused', 'nothing_run', 'lifted', 'scrub_run', 'scrub_clean', 'seed_digests'):
                self.assertEqual(got[pin][0], 'ok', (pin, got[pin]))
            self.assertEqual(rc, 0, got)
        finally:
            c.close()

    def test_v25_has_no_such_keys(self):
        self.check(Course(v26=False))

    def test_v25_read_by_a_v26_reader_prints_zeros(self):
        self.check(Course(v26=False, v25_zeros=True))

    def test_a_daemon_that_refuses_scrub_waits_too(self):
        self.check(Course(v26=False), tell_line=True)

    def test_v26_named_with_the_keys_missing_waits(self):
        c = Course()
        try:
            for r in c.rows:
                for k in ('cache_scrub', 'cache_passed', 'cache_scrub_expired'):
                    r[k] = None
            rc, got = c.lines()
            for pin in ('told', 'passed', 'not_stored', 'expired', 'expiry_said', 'ctl_untold'):
                self.assertEqual(got[pin][0], 'WAITING', (pin, got[pin]))
        finally:
            c.close()

    def test_no_poll_of_serve_2_is_the_rigs_not_an_older_daemon(self):
        c = Course()
        try:
            c.rows = [r for r in c.rows if r['pid'] != PID2]
            rc, got = c.lines()
            self.assertEqual(got['rig_error'][0], 'ERROR', got)
            self.assertNotIn('WAITING', {v[0] for v in got.values()})
            self.assertEqual(rc, 2)
        finally:
            c.close()

    def test_hooks_missing_wait_and_nothing_else(self):
        c = Course()
        try:
            for hooks in ('missing --plant no-evict', 'missing skyzfs-agent zpool'):
                c.w('hooks.txt', hooks + '\n')
                rc, got = c.lines()
                self.assertEqual(got['hooks'][0], 'WAITING')
                self.assertEqual(set(got), {'hooks'})
                self.assertEqual(rc, 0)
        finally:
            c.close()


class TheBar(CourseCase):
    def test_planted_a_scrub_run_during_the_hold(self):
        self.c.w('refused.rc', '0\n')
        self.c.w('refused.err', '')
        self.c.status('refused', pid=PID1, writes_held=3)
        self.assertLine('refused', 'FAILED', 1)

    def test_planted_an_agent_that_hangs_during_the_hold(self):
        self.c.w('refused.rc', '124\n')
        self.assertLine('refused', 'FAILED', 1)

    def test_planted_a_refusal_with_other_words(self):
        self.c.w('refused.err', 'skyzfs-agent: no\n')
        self.assertLine('refused', 'FAILED', 1)

    def test_planted_a_refusal_with_exit_1(self):
        self.c.w('refused.rc', '1\n')
        self.assertLine('refused', 'FAILED', 1)

    def test_a_scrub_run_after_the_hold_ended_is_not_a_verdict(self):
        self.c.w('refused.rc', '0\n')
        self.c.w('refused.err', '')
        self.c.status('refused', pid=PID1, writes_held=0)
        self.assertLine('refused', 'ERROR', 2)

    def test_planted_a_scrub_begun_during_the_hold(self):
        self.c.w('pool-after.txt', '  scan: scrub in progress since Sat Dec 12 10:00:00 2026\n')
        self.assertLine('nothing_run', 'FAILED', 1)

    def test_planted_a_scrub_begun_and_ended_during_the_hold(self):
        # A scrub of this pool ends within a second: begun, it reads `scrub repaired`, not `in progress`.
        self.c.w('pool-after.txt', SCAN_OK)
        self.assertLine('nothing_run', 'FAILED', 1)

    def test_a_pool_status_that_did_not_return_is_the_rigs(self):
        self.c.w('pool-after.rc', '124\n')
        self.assertLine('nothing_run', 'ERROR', 2)

    def test_no_hold_is_the_rigs_and_the_bar_not_judged(self):
        self.c.w('hold.tsv', 'ms\tnone\nheld\t0\nseconds\t900\n')
        self.run_it()
        for pin in ('hold', 'refused', 'nothing_run'):
            self.assertEqual(self.verdict(pin), 'ERROR', (pin, self.got[pin]))
        self.assertEqual(self.verdict('told'), 'ok')
        self.assertEqual(self.rc, 2)

    def test_missing_files_are_the_rigs(self):
        for fn in ('refused.rc', 'pool-after.txt'):
            c = Course()
            try:
                c.rm(fn)
                rc, got = c.lines()
                self.assertEqual(rc, 2, (fn, got))
                self.assertIn('ERROR', {v[0] for v in got.values()}, fn)
            finally:
                c.close()


class ThePassThrough(CourseCase):
    def test_planted_a_hold_kept_by_serve_2(self):
        # Serve 2 reached and answering, and still holding: a verdict against the daemon.
        self.c.w('lifted.tsv', f'ms\tnone\nseconds\t300\nanswered\t290\npid\t{PID2}\nheld\t3\n')
        self.c.w('scrub-told.rc', '13\n')
        self.c.w('scrub-told.err', REFUSAL + '\n')
        self.run_it()
        self.assertEqual(self.verdict('lifted'), 'FAILED')
        self.assertEqual(self.verdict('scrub_run'), 'ERROR')
        self.assertEqual(self.rc, 1)

    def test_a_lift_seen_in_serve_1s_status_is_the_rigs(self):
        self.c.w('lifted.tsv', f'ms\t{RESCUE_MS + 5000}\nseconds\t5\nanswered\t1\npid\t{PID1}\nheld\t0\n')
        self.assertLine('lifted', 'ERROR')

    def test_serve_2_that_never_answered_is_the_rigs(self):
        for t in ('ms\tnone\nseconds\t300\nanswered\t0\npid\t\nheld\t\n',
                  # A lifted.tsv from before the ruling: no answers recorded.
                  'ms\tnone\nseconds\t300\n',
                  # Serve 2's pid, but no status of it with cache_writes_held.
                  f'ms\tnone\nseconds\t300\nanswered\t0\npid\t{PID2}\nheld\t\n'):
            c = Course()
            try:
                c.w('lifted.tsv', t)
                c.w('scrub-told.rc', '13\n')
                c.w('scrub-told.err', REFUSAL + '\n')
                rc, got = c.lines()
                self.assertEqual(got['lifted'][0], 'ERROR', got['lifted'])
                self.assertEqual(got['scrub_run'][0], 'ERROR', got['scrub_run'])
                self.assertEqual(rc, 2, got)
            finally:
                c.close()

    def test_an_answer_that_was_not_serve_2s_is_the_rigs(self):
        # serve 1's status file read after the kill, still saying its held writes.
        self.c.w('lifted.tsv', f'ms\tnone\nseconds\t300\nanswered\t290\npid\t{PID1}\nheld\t3\n')
        self.assertLine('lifted', 'ERROR')

    def test_no_serve2_pid_with_the_hold_kept_is_the_rigs(self):
        self.c.w('lifted.tsv', f'ms\tnone\nseconds\t300\nanswered\t290\npid\t{PID2}\nheld\t3\n')
        self.c.w('work.tsv', f'rescue_ms\t{RESCUE_MS}\n')
        self.run_it()
        self.assertNotEqual(self.got.get('lifted', ('ERROR',))[0], 'FAILED')

    def test_planted_a_refusal_with_no_write_held(self):
        self.c.w('scrub-told.rc', '13\n')
        self.c.w('scrub-told.err', REFUSAL + '\n')
        self.assertLine('scrub_run', 'FAILED', 1)

    def test_planted_a_scrub_that_does_not_end(self):
        self.c.w('scrub-told.tsv', f'rc\t0\nstart_ms\t{A}\nend_ms\t{B}\nwait_rc\t124\nscrubbed_ms\t{A + 900_000}\n')
        self.assertLine('scrub_run', 'FAILED', 1)

    def test_no_tell_to_judge_where_the_scrub_was_refused(self):
        self.c.w('scrub-told.rc', '13\n')
        self.c.w('scrub-told.err', REFUSAL + '\n')
        self.assertLine('tell', 'ERROR')

    def test_planted_a_daemon_that_refuses_the_tell(self):
        self.c.w('scrub-told.err', 'skyzfs-agent: the daemon was not told that a scrub of tank runs (answered '
                                   '`no-answer`): its misses are read through the cache\n')
        self.assertLine('tell', 'FAILED', 1)

    def test_planted_a_scrub_never_passed_through(self):
        self.c.edit(A, EXPIRY_SEEN, scrub=0, passed=0)
        self.c.status('expired', scrub=0, passed=0, filled=100, expired=1)
        self.run_it()
        self.assertEqual(self.verdict('told'), 'FAILED')
        self.assertEqual(self.verdict('passed'), 'FAILED')
        self.assertEqual(self.rc, 1)

    def test_planted_a_tell_not_seen_in_a_short_window(self):
        # Only polls within the status's lag after the tell, none reading 1: not seen at all.
        self.c.rows = [r for r in self.c.rows if not (B + bc.LAG_MS <= r['ms'] < A + bc.EXPIRES_MS)]
        self.c.edit(B, B + bc.LAG_MS, scrub=0, passed=0)
        self.assertLine('told', 'FAILED', 1)

    def test_planted_a_pass_through_that_ends_early(self):
        self.c.edit(A + 50_000, EXPIRY_SEEN, scrub=0)
        self.assertLine('told', 'FAILED', 1)

    def test_planted_a_miss_stored_during_the_pass_through(self):
        self.c.edit(A + 5000, EXPIRY_SEEN, filled=101)
        self.assertLine('not_stored', 'FAILED', 1)

    def test_planted_misses_stored_before_the_first_poll_reading_1(self):
        # #265's review, B1: a scrub that ends within a second stores every miss before the first poll that
        # reads cache_scrub 1; every such poll then reads the same, higher cache_filled. Passed under the old
        # check, which compared only polls reading 1 with each other.
        self.c.edit(A + 1000, LAST, filled=100 + 18086)
        self.c.status('expired', scrub=0, passed=500, filled=100 + 18086, expired=1)
        self.assertLine('not_stored', 'FAILED', 1)

    def test_planted_misses_stored_seen_only_after_the_expiry(self):
        self.c.status('expired', scrub=0, passed=500, filled=150, expired=1)
        self.assertLine('not_stored', 'FAILED', 1)

    def test_a_scrub_past_its_90_s_holds_only_the_polls(self):
        self.c.w('scrub-told.tsv', f'rc\t0\nstart_ms\t{A}\nend_ms\t{B}\nwait_rc\t0\nscrubbed_ms\t{A + 100_000}\n')
        self.c.status('expired', scrub=0, passed=500, filled=150, expired=1)
        self.assertLine('not_stored', 'ok', 0)

    def test_fill_figures_missing_are_the_rigs(self):
        self.c.status('pre-told', scrub=0, passed=0, filled=None)
        self.assertLine('not_stored', 'ERROR', 2)
        c = Course()
        try:
            c.edit(A + 5000, A + 6000, filled=None)
            rc, got = c.lines()
            self.assertEqual(got['not_stored'][0], 'ERROR', got['not_stored'])
        finally:
            c.close()

    def test_planted_nothing_passed(self):
        self.c.status('expired', scrub=0, passed=0, filled=100, expired=1)
        self.assertLine('passed', 'FAILED', 1)

    def test_planted_a_pass_through_that_never_expires(self):
        self.c.edit(EXPIRY_SEEN, LAST, scrub=1, expired=0)
        self.c.serve_log('')
        self.c.status('rest', scrub=1, passed=500, filled=600, expired=0)
        self.run_it()
        self.assertEqual(self.verdict('expired'), 'FAILED')
        self.assertEqual(self.verdict('expiry_said'), 'FAILED')
        self.assertEqual(self.rc, 1)

    def test_planted_an_end_said_too_late(self):
        # The count right at rest, but the status said the end past 90 s and its 20 s of lag.
        since = B + bc.EXPIRES_MS + bc.LAG_MS + bc.SLACK_MS
        self.c.edit(EXPIRY_SEEN, since + 5000, scrub=1, expired=0)
        self.assertLine('expired', 'FAILED', 1)

    def test_planted_an_expiry_ahead_of_its_90_s(self):
        self.c.edit(A + 60_000, EXPIRY_SEEN, scrub=0, expired=1)
        self.run_it()
        self.assertEqual(self.verdict('expired'), 'FAILED')
        self.assertEqual(self.verdict('told'), 'FAILED')

    def test_planted_two_expiries(self):
        self.c.status('rest', scrub=0, passed=500, filled=600, expired=2)
        self.assertLine('expired', 'FAILED', 1)

    def test_planted_an_expiry_counted_and_not_said(self):
        self.c.serve_log('')
        self.assertLine('expiry_said', 'FAILED', 1)

    def test_planted_an_expiry_line_with_another_count(self):
        self.c.serve_log(EXPIRY.replace('(cache_scrub_expired 1)', '(cache_scrub_expired 2)') + '\n')
        self.assertLine('expiry_said', 'FAILED', 1)

    def test_planted_an_expiry_said_twice(self):
        self.c.serve_log(EXPIRY + '\n' + EXPIRY + '\n')
        self.assertLine('expiry_said', 'FAILED', 1)

    def test_planted_a_scrub_with_errors(self):
        self.c.w('scrub-told-status.txt', '  scan: scrub repaired 0B in 00:00:15 with 4 errors on x\n')
        self.assertLine('scrub_clean', 'FAILED', 1)

    def test_planted_a_seed_file_read_back_changed(self):
        self.c.w('seed-read.sha256', seed_sums(bad=1))
        self.assertLine('seed_digests', 'FAILED', 1)

    def test_a_course_that_ended_too_early_for_the_expiry_is_the_rigs(self):
        self.c.rows = [r for r in self.c.rows if r['ms'] < A + 80_000]
        self.assertLine('expired', 'ERROR', 2)

    def test_no_poll_in_the_tells_window_is_the_rigs(self):
        self.c.rows = [r for r in self.c.rows if not (B <= r['ms'] < A + bc.EXPIRES_MS)]
        self.assertLine('told', 'ERROR')


class TheControl(CourseCase):
    def test_planted_an_untold_scrub_passed_through(self):
        # The daemon passes misses through with no tell: the pins would not tell the told scrub from it.
        self.c.edit(C, C_END, scrub=1, passed=900, filled=300)
        self.c.status('untold-after', scrub=0, passed=900, filled=600, expired=1)
        self.assertLine('ctl_untold', 'FAILED', 1)

    def test_planted_an_untold_scrub_counted_as_passed_only(self):
        self.c.status('untold-after', scrub=0, passed=900, filled=600, expired=1)
        self.assertLine('ctl_untold', 'FAILED', 1)

    def test_nothing_absent_shows_nothing(self):
        self.c.status('untold-after', scrub=0, passed=500, filled=300, expired=1)
        self.assertLine('ctl_untold', 'ERROR', 2)

    def test_no_poll_during_the_untold_scrub_is_the_rigs(self):
        self.c.rows = [r for r in self.c.rows if r['ms'] < C]
        self.assertLine('ctl_untold', 'ERROR')

    def test_a_control_that_did_not_run_is_the_rigs(self):
        self.c.rm('scrub-untold.tsv')
        self.assertLine('ctl_untold', 'ERROR', 2)

    def test_a_control_begun_under_the_pass_through_is_the_rigs(self):
        self.c.status('pre-untold', scrub=1, passed=500, filled=300, expired=0)
        self.assertLine('ctl_untold', 'ERROR')


class TheCourse(CourseCase):
    def test_a_writer_never_ended_ends_the_course(self):
        self.c.w('lost.txt', 'the writer had not ended 600 s after serve 2 took the device over\n')
        self.c.w('verdicts.tsv', 'workload\tthe writer had not ended 600 s after serve 2 took the device over\n')
        self.run_it()
        self.assertEqual(self.verdict('course_ended'), 'ERROR')
        self.assertEqual(self.verdict('course_workload'), 'FAILED')
        self.assertNotIn('told', self.got)
        self.assertEqual(self.rc, 1)

    def test_a_verdict_of_the_course_is_failed(self):
        self.c.w('verdicts.tsv', 'first_commit\tno first commit\n')
        self.assertLine('course_first_commit', 'FAILED', 1)

    def test_no_serve2_pid_is_the_rigs(self):
        self.c.w('work.tsv', f'rescue_ms\t{RESCUE_MS}\n')
        self.assertLine('rig_error', 'ERROR', 2)

    def test_the_module_names_the_course_and_its_words(self):
        self.assertEqual(bc.COURSES, ('cbar',))
        self.assertEqual(bc.EXPECTED, {'ctl': ('told', 'passed')})
        self.assertEqual(bc.EXPIRES_MS, 90_000)
        self.assertEqual(bc.LAG_MS, 20_000)


class Main(unittest.TestCase):
    def test_main_writes_results_and_exits_by_the_worst(self):
        c = Course()
        try:
            c.lines()
            argv = sys.argv
            sys.argv = ['cache_bar_check.py', 'cbar', c.rdir, '-', '-', str(512 << 20)]
            try:
                with redirect_stdout(io.StringIO()):
                    rc = bc.main()
            finally:
                sys.argv = argv
            self.assertEqual(rc, 0)
            with open(os.path.join(c.rdir, 'results.tsv')) as fh:
                keys = [ln.split('\t')[0] for ln in fh]
            self.assertIn('ctl_untold', keys)
            self.assertEqual(keys[-1], 'time')
        finally:
            c.close()

    def test_another_course_is_the_rigs(self):
        d = tempfile.mkdtemp()
        try:
            argv = sys.argv
            sys.argv = ['cache_bar_check.py', 'cevict', d, '-', '-', '1']
            try:
                with redirect_stdout(io.StringIO()):
                    rc = bc.main()
            finally:
                sys.argv = argv
            self.assertEqual(rc, 2)
        finally:
            shutil.rmtree(d)


if __name__ == '__main__':
    unittest.main()
