#!/usr/bin/env python3
"""Tests of the courses cfull, cfullb and cfullu's check
(cache_full_check.py): a course directory made here as
cache-full-record.sh leaves it, from a daemon that does what the M3.8
design note and #245 (step 3) say, passes every line on each policy;
each pin is then shown to catch a fault planted in what a daemon did
(ENOSPC fails the volume, a held write answered before the retry, a hold
that never wakes, the reserve ignored, a word or a field of the status
or of a line dropped or changed, an agent that serves on a node it must
refuse), and a file the course did not leave reads ERROR, not FAILED.
No kernel, no daemon.

Run: python3 tests/kernel/test_cache_full_check.py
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
import cache_full_check as fc  # noqa: E402
import cache_under_check as uc  # noqa: E402

D = 16 << 20
F = uc.floor_of(D)
BOUND = 900 << 20
T0 = 1_765_000_000_000


def free_line(policy='complete', free=F - (3 << 20), reserve=F):
    return (f"skyzfsd: writes are held on this {policy} volume: its image's file system has {free} bytes free, "
            f"under the reserve of {reserve} (the free-space hold, cache_hold free_space). They go on, and nothing "
            f"fails, once it has room again: it is looked at each second and at each release of a cut\n")


def enospc_line(policy='complete'):
    return (f"skyzfsd: writes are held on this {policy} volume: a write of its image found the file system full "
            f"(ENOSPC; the ENOSPC hold, cache_hold enospc). It is tried again each second and at each release of "
            f"a cut, and nothing fails\n")


def agent_err(mode, hung):
    w = fc.refusal_words(mode, hung)
    # The daemon wraps nothing, but the check must not depend on it: wrapped here.
    return 'skyzfs-agent: ' + w.replace(' for space', '\nfor space') + '\n'


class Course:
    """A course's DIR as cache-full-record.sh leaves it after #245's daemon: KIND complete, bounded or
    unbounded."""

    def __init__(self, kind='complete'):
        self.kind = kind
        self.name = {v: k for k, v in fc.COURSES.items()}[kind]
        self.policy = fc.POLICY[kind]
        self.rdir = tempfile.mkdtemp()
        self.f = os.path.join(self.rdir, 'f')
        os.makedirs(self.f)
        self.log = ['skyzfsd: serving device 0 (added)\n']
        self.phases = []
        self.poll = []
        self.t = T0
        w = self.w
        w('kind.txt', kind + '\n')
        w('dirty.txt', f'{D}\n')
        w('floor.txt', f'{F}\n')
        w('bound.txt', f'{BOUND}\n' if kind == 'bounded' else 'none\n')
        w('verdicts.tsv', '')
        self.status('s0')
        self.mark('a-begin')
        self.tick(3000, 'none', 0)
        self.say(free_line(self.policy))
        self.mark('a-held')
        self.status('a1', hold='free_space', held=3, fs_free=F - (3 << 20), age=400)
        self.tick(10000, 'free_space', 3, F - (3 << 20))
        self.status('a2', hold='free_space', held=5, fs_free=F - (3 << 20), age=10400)
        w('sync-a-at-release.txt', 'pending\n')
        self.mark('a-release')
        rel = self.t
        self.tick(1500, 'none', 0, 400 << 20)
        w('sync-a.tsv', f'{rel - 10000}\t{self.t}\t0\n')
        self.status('a3', most=5)
        self.mark('a-end')
        self.mark('b1-begin')
        self.tick(2000, 'none', 0, 300 << 20)
        self.mark('b1-fill')
        self.tick(300, 'none', 0, 0)
        self.say(enospc_line(self.policy))
        self.mark('b1-held')
        self.tick(300, 'enospc', 2, 300 << 20)
        self.status('b1-1', hold='enospc', held=2, fs_free=300 << 20, age=200)
        self.tick(700, 'free_space', 4, 0)
        self.tick(10000, 'free_space', 4, 0)
        self.status('b1-2', hold='free_space', held=4, fs_free=0, age=10900)
        w('sync-b1-at-release.txt', 'pending\n')
        self.mark('b1-release')
        rel = self.t
        self.tick(1200, 'none', 0, 380 << 20)
        w('sync-b1.tsv', f'{rel - 10000}\t{self.t}\t0\n')
        self.status('b1-3', most=5)
        self.mark('b1-end')
        w('tries.txt', '1\n')
        files = ''.join(f'w{k}\t{"%064x" % k}\n' for k in range(1, 31))
        w('files.tsv', files)
        w('writer.tsv', 'rc\t0\nfiles\t30\nended\tyes\n')
        w('writer.err', '')
        w('sync-final.tsv', f'{self.t}\t{self.t + 800}\t0\n')
        w('pool-status.txt', uc_pool_ok())
        w('pool-status-read.txt', uc_pool_ok())
        w('digests.tsv', ''.join(f'w{k}\t{"%064x" % k}\t{"%064x" % k}\n' for k in range(1, 31)))
        if kind == 'complete':
            for label, (mode, hung, refused) in fc.AGENT_CASES.items():
                w(f'agent-{label}.set', f'{mode} {hung}\n')
                w(f'agent-{label}.rc', f'{5 if refused else 0}\n')
                w(f'agent-{label}.err', agent_err(mode, hung) if refused else '')
                w(f'agent-{label}.out', '' if refused else 'snap/t1 published\n')
        self.status('end', most=5)
        self.flush()

    def w(self, fn, text):
        with open(os.path.join(self.f, fn), 'w') as fh:
            fh.write(text)

    def say(self, line):
        self.log.append(line)

    def mark(self, name):
        self.phases.append(f'{name}\t{self.t}\t{len("".join(self.log).encode())}\n')

    def tick(self, ms, hold, held, fs_free=F + (32 << 20)):
        for _ in range(max(ms // 100, 1)):
            self.t += 100
            self.poll.append(f'{self.t}\t{hold}\t{held}\t{fs_free}\tserving\t{fs_free}\n')

    def status(self, label, hold='none', held=0, fs_free=400 << 20, age=0, most=0, **over):
        d = {'state': 'serving', 'cut_state': 'x', 'cache_volume': '0' if self.kind == 'complete' else '1',
             'cache_bound': str(BOUND) if self.kind == 'bounded' else '0', 'cache_dirty_data_max': str(D),
             'cache_floor': str(F), 'cache_reserve': str(F), 'cache_hold': hold, 'cache_writes_held': str(held),
             'cache_writes_held_max': str(max(most, held)), 'cache_held_oldest_ms': str(age),
             'cache_fs_free': str(fs_free)}
        d.update(over)
        self.w(f'status-{label}.txt', ''.join(f'{k} {v}\n' for k, v in d.items() if v is not None))
        self.w(f't-{label}.txt', f'{self.t}\n')
        self.w(f'fs-{label}.txt', f'{fs_free}\n')

    def flush(self):
        self.w('phases.tsv', ''.join(self.phases))
        self.w('poll.tsv', ''.join(self.poll))
        with open(os.path.join(self.rdir, 'serve.log'), 'w') as fh:
            fh.write(''.join(self.log))

    def lines(self):
        rep = cc.Report(self.name)
        with redirect_stdout(io.StringIO()):
            try:
                fc.judge(self.name, self.rdir, rep)
            except cc.RigError as e:
                rep.put('rig_error', 'ERROR', str(e))
        return {ln.split('\t')[0]: ln.split('\t')[1] for ln in rep.lines}, rep

    def remove(self, fn):
        os.remove(os.path.join(self.f, fn))

    def edit(self, fn, old, new):
        p = os.path.join(self.f, fn)
        with open(p) as fh:
            t = fh.read()
        assert old in t, (fn, old)
        with open(p, 'w') as fh:
            fh.write(t.replace(old, new))


def uc_pool_ok():
    return ('  pool: skzcut\n state: ONLINE\nconfig:\n\n\tNAME          STATE     READ WRITE CKSUM\n'
            '\tskzcut        ONLINE       0     0     0\n\t  ublkb0      ONLINE       0     0     0\n\n'
            'errors: No known data errors\n')


PINS_ALL = ('dirty_data_max', 'floor', 'reserve', 'cache_volume', 'cache_bound', 'start_hold', 'start_held',
            'a_held', 'a_hold_word', 'a_writes_held', 'a_fs_free', 'a_fs_free_read', 'a_age', 'a_line',
            'a_line_policy', 'a_line_free', 'a_line_reserve', 'a_sync_waited', 'a_woke', 'a_after', 'a_held_max',
            'b_enospc_line', 'b_enospc_line_policy', 'b_enospc_word', 'b_writes_held', 'b_sync_waited', 'b_woke',
            'b_after', 'not_failed', 'writer', 'next_sync', 'pool_clean', 'pool_clean_read', 'digests')
PINS_AGENT = ('agent_continue', 'agent_panic', 'agent_hung', 'agent_accepted')


class Base(unittest.TestCase):
    kind = 'complete'

    def setUp(self):
        self.c = Course(self.kind)

    def tearDown(self):
        shutil.rmtree(self.c.rdir, ignore_errors=True)

    def judged(self):
        lines, rep = self.c.lines()
        return lines, rep.rc

    def assertCaught(self, key, verdict='FAILED'):
        lines, rc = self.judged()
        self.assertEqual(lines.get(key), verdict, f'{key}: {lines}')
        self.assertEqual(rc, 1 if verdict == 'FAILED' else 2 if 'FAILED' not in lines.values() else 1)
        return lines


class TheGoodCourse(Base):
    def test_every_pin_passes_on_each_policy(self):
        for kind in ('complete', 'bounded', 'unbounded'):
            c = Course(kind)
            try:
                lines, rep = c.lines()
                pins = PINS_ALL + (PINS_AGENT if kind == 'complete' else ())
                for key in pins:
                    self.assertEqual(lines.get(key), 'ok', f'{kind} {key}: {lines}')
                self.assertEqual(rep.rc, 0, f'{kind}: {lines}')
                if kind != 'complete':
                    self.assertFalse(any(k.startswith('agent_') for k in lines), kind)
            finally:
                shutil.rmtree(c.rdir, ignore_errors=True)

    def test_the_record_scripts_words_are_the_checks(self):
        with open(os.path.join(HERE, 'cache-full-record.sh')) as fh:
            script = fh.read()
        self.assertIn(f"FULL_ENOSPC_WORDS='{fc.ENOSPC_WORDS}'", script)
        cases = [c.split(':') for c in script.split('FULL_AGENT_CASES="')[1].split('"')[0].split()]
        self.assertEqual({lb: (m, h) for lb, m, h in cases}, {k: v[:2] for k, v in fc.AGENT_CASES.items()})
        self.assertIn("FULL_WAKE_S=60\n", script)
        self.assertEqual(fc.WAKE_MS, 60_000)

    def test_the_lines_are_the_daemons_words(self):
        self.assertTrue(fc.FREE_LINE.fullmatch(free_line().strip()))
        self.assertTrue(fc.ENOSPC_LINE.fullmatch(enospc_line('cache').strip()))
        self.assertFalse(fc.FREE_LINE.fullmatch(enospc_line().strip()))


class TheStart(Base):
    def test_a_complete_volume_with_no_reserve_as_before_step_3(self):
        # Step 2 wrote a complete volume's part as zeros.
        self.c.status('s0', cache_reserve='0', cache_floor='0', cache_dirty_data_max='0')
        lines, _ = self.judged()
        self.assertEqual((lines['reserve'], lines['floor'], lines['dirty_data_max']), ('FAILED',) * 3)

    def test_each_field_on_its_own(self):
        for key, field, value in (('dirty_data_max', 'cache_dirty_data_max', str(2 * D)),
                                  ('floor', 'cache_floor', str(F + (4 << 20))),
                                  ('reserve', 'cache_reserve', str(F - 4096)),
                                  ('cache_volume', 'cache_volume', '1'),
                                  ('cache_bound', 'cache_bound', '4096'),
                                  ('start_hold', 'cache_hold', '0'),
                                  ('start_held', 'cache_writes_held', '1')):
            with self.subTest(key=key):
                c = Course()
                try:
                    c.status('s0', **{field: value})
                    lines, _ = c.lines()
                    self.assertEqual(lines[key], 'FAILED')
                    others = [k for k in ('dirty_data_max', 'floor', 'reserve', 'cache_volume', 'cache_bound',
                                          'start_hold', 'start_held') if k != key]
                    self.assertTrue(all(lines[k] == 'ok' for k in others), lines)
                finally:
                    shutil.rmtree(c.rdir, ignore_errors=True)

    def test_a_field_dropped(self):
        self.c.status('s0', cache_reserve=None)
        self.assertCaught('reserve')

    def test_the_bound_of_a_bounded_clone(self):
        c = Course('bounded')
        try:
            c.status('s0', cache_bound='0')
            lines, _ = c.lines()
            self.assertEqual(lines['cache_bound'], 'FAILED')
            c.remove('bound.txt')
            lines, _ = c.lines()
            self.assertEqual(lines['cache_bound'], 'ERROR')
        finally:
            shutil.rmtree(c.rdir, ignore_errors=True)

    def test_no_start_status_is_the_rigs(self):
        self.c.remove('status-s0.txt')
        lines, _ = self.judged()
        self.assertEqual(lines['reserve'], 'ERROR')


class PhaseA(Base):
    def test_the_reserve_ignored(self):
        # Nothing held though the file system went under the reserve.
        self.c.phases = [p for p in self.c.phases if not p.startswith('a-held')]
        self.c.flush()
        self.c.w('fs-a1.txt', f'{F - (8 << 20)}\n')
        self.assertCaught('a_held')

    def test_the_reserve_ignored_by_the_rigs_own_reads(self):
        # A daemon before step 3 writes cache_fs_free 0: only the rig's column says the file system was low.
        self.c.phases = [p for p in self.c.phases if not p.startswith('a-held')]
        self.c.poll = [p.replace(f'\t{F - (3 << 20)}\tserving\t', '\t0\tserving\t') for p in self.c.poll]
        self.c.flush()
        self.c.w('fs-a1.txt', f'{F + (9 << 20)}\n')
        self.assertCaught('a_held')
        self.c.poll = [p.rsplit('\t', 1)[0] + f'\t{F + (9 << 20)}\n' for p in self.c.poll]
        self.c.flush()
        lines, _ = self.judged()
        self.assertEqual(lines['a_held'], 'ERROR')

    def test_never_under_the_reserve_is_the_rigs(self):
        self.c.phases = [p for p in self.c.phases if not p.startswith('a-held')]
        self.c.poll = [p.replace(f'\t{F - (3 << 20)}', f'\t{F + (9 << 20)}') for p in self.c.poll]
        self.c.flush()
        self.c.w('fs-a1.txt', f'{F + (9 << 20)}\n')
        lines, rc = self.judged()
        self.assertEqual(lines['a_held'], 'ERROR')

    def test_the_word_dropped_or_changed(self):
        for word in ('2', 'bound', 'enospc', None):
            with self.subTest(word=word):
                self.c.status('a1', hold=word, held=3, fs_free=F - (3 << 20), age=400)
                lines, _ = self.judged()
                self.assertEqual(lines['a_hold_word'], 'FAILED')

    def test_no_write_held_in_the_status(self):
        self.c.status('a2', hold='free_space', held=0, fs_free=F - (3 << 20), age=10400)
        self.assertCaught('a_writes_held')

    def test_free_space_not_under_the_reserve(self):
        self.c.status('a1', hold='free_space', held=3, fs_free=F, age=400)
        self.assertCaught('a_fs_free')

    def test_free_space_not_read(self):
        self.c.status('a2', hold='free_space', held=5, fs_free=0, age=10400)
        self.c.w('fs-a2.txt', f'{F - (3 << 20)}\n')
        self.assertCaught('a_fs_free_read')

    def test_the_age_not_reposted(self):
        # The timer does not post the status while held: the age stands still.
        self.c.status('a2', hold='free_space', held=5, fs_free=F - (3 << 20), age=400)
        self.assertCaught('a_age')

    def test_no_line(self):
        c2 = Course(self.kind)
        try:
            c2.log = [ln for ln in c2.log if 'free-space hold' not in ln]
            # The marks' lengths of standard error as they would be without the line.
            shift = len(free_line(c2.policy).encode())
            c2.phases = [p if p.split('\t')[0] in ('a-begin',) else
                         '\t'.join(p.split('\t')[:2] + [str(int(p.split('\t')[2]) - shift)]) + '\n' for p in c2.phases]
            c2.flush()
            lines, _ = c2.lines()
            self.assertEqual(lines['a_line'], 'FAILED')
            self.assertEqual(lines['a_line_policy'], 'FAILED')
        finally:
            shutil.rmtree(c2.rdir, ignore_errors=True)

    def test_the_line_twice(self):
        c2 = Course(self.kind)
        try:
            c2.log.insert(2, free_line(c2.policy))
            shift = len(free_line(c2.policy).encode())
            c2.phases = [p if p.split('\t')[0] in ('a-begin', 'a-held') else
                         '\t'.join(p.split('\t')[:2] + [str(int(p.split('\t')[2]) + shift)]) + '\n' for p in c2.phases]
            c2.flush()
            lines, _ = c2.lines()
            self.assertEqual(lines['a_line'], 'FAILED')
        finally:
            shutil.rmtree(c2.rdir, ignore_errors=True)

    def test_the_line_said_each_second(self):
        # As #245 at 8a351ca5 does (run 48755121339): the timer runs the lane again, the lane is empty for a
        # moment, and the first write held again says the line again. The count fails; the fields are read.
        c2 = Course(self.kind)
        try:
            extra = free_line(c2.policy) * 10
            c2.log.insert(2, extra)
            shift = len(extra.encode())
            c2.phases = [p if p.split('\t')[0] in ('a-begin', 'a-held') else
                         '\t'.join(p.split('\t')[:2] + [str(int(p.split('\t')[2]) + shift)]) + '\n' for p in c2.phases]
            c2.flush()
            lines, _ = c2.lines()
            self.assertEqual(lines['a_line'], 'FAILED')
            self.assertEqual([lines[k] for k in ('a_line_policy', 'a_line_free', 'a_line_reserve')], ['ok'] * 3)
        finally:
            shutil.rmtree(c2.rdir, ignore_errors=True)

    def test_an_enospc_line_in_place_of_the_free_space_line(self):
        # Phase A must say the free-space hold's words: an ENOSPC line there is not taken for it.
        c2 = Course(self.kind)
        try:
            i = c2.log.index(free_line(c2.policy))
            c2.log[i] = enospc_line(c2.policy)
            shift = len(enospc_line(c2.policy).encode()) - len(free_line(c2.policy).encode())
            c2.phases = [p if p.split('\t')[0] in ('a-begin',) else
                         '\t'.join(p.split('\t')[:2] + [str(int(p.split('\t')[2]) + shift)]) + '\n' for p in c2.phases]
            c2.flush()
            lines, _ = c2.lines()
            self.assertEqual(lines['a_line'], 'FAILED')
            self.assertEqual(lines['a_line_policy'], 'FAILED')
        finally:
            shutil.rmtree(c2.rdir, ignore_errors=True)

    def test_an_enospc_line_beside_the_free_space_line(self):
        # One free-space line and an ENOSPC line in phase A: two lines of a hold, not one.
        c2 = Course(self.kind)
        try:
            i = c2.log.index(free_line(c2.policy))
            c2.log.insert(i + 1, enospc_line(c2.policy))
            shift = len(enospc_line(c2.policy).encode())
            c2.phases = [p if p.split('\t')[0] in ('a-begin', 'a-held') else
                         '\t'.join(p.split('\t')[:2] + [str(int(p.split('\t')[2]) + shift)]) + '\n' for p in c2.phases]
            c2.flush()
            lines, _ = c2.lines()
            self.assertEqual(lines['a_line'], 'FAILED')
        finally:
            shutil.rmtree(c2.rdir, ignore_errors=True)

    def test_each_field_of_the_line(self):
        for key, line in (('a_line_policy', free_line('cache')),
                          ('a_line_free', free_line(free=F + 4096)),
                          ('a_line_reserve', free_line(reserve=F + (4 << 20), free=F))):
            with self.subTest(key=key):
                c2 = Course('complete')
                try:
                    c2.log[1] = line
                    shift = len(line.encode()) - len(free_line().encode())
                    c2.phases = [p if p.split('\t')[0] in ('a-begin', 'a-held') else
                                 '\t'.join(p.split('\t')[:2] + [str(int(p.split('\t')[2]) + shift)]) + '\n'
                                 for p in c2.phases]
                    c2.flush()
                    lines, _ = c2.lines()
                    self.assertEqual(lines[key], 'FAILED', lines)
                    self.assertEqual(lines['a_line'], 'ok')
                finally:
                    shutil.rmtree(c2.rdir, ignore_errors=True)

    def test_after_with_writes_still_held(self):
        # cache_hold none, and writes still held: a_after reads both.
        self.c.status('a3', hold='none', held=2, most=5)
        self.assertCaught('a_after')

    def test_acked_before_the_retry(self):
        # The sync begun in the hold returned in it: the held writes were answered unwritten.
        self.c.w('sync-a-at-release.txt', 'returned\n')
        self.assertCaught('a_sync_waited')

    def test_acked_before_the_retry_by_its_time(self):
        rel = int([p for p in self.c.phases if p.startswith('a-release')][0].split('\t')[1])
        self.c.w('sync-a.tsv', f'{rel - 9000}\t{rel - 5000}\t0\n')
        self.assertCaught('a_sync_waited')

    def test_the_hold_never_wakes(self):
        self.c.remove('sync-a.tsv')
        self.c.status('a3', hold='free_space', held=5, most=5)
        lines = self.assertCaught('a_woke')
        self.assertEqual(lines['a_after'], 'FAILED')

    def test_wakes_too_late_or_fails(self):
        rel = int([p for p in self.c.phases if p.startswith('a-release')][0].split('\t')[1])
        self.c.w('sync-a.tsv', f'{rel - 9000}\t{rel + 61_000}\t0\n')
        self.assertCaught('a_woke')
        self.c.w('sync-a.tsv', f'{rel - 9000}\t{rel + 1000}\t5\n')
        self.assertCaught('a_woke')

    def test_the_most_held_not_kept(self):
        self.c.status('a3', most=0)
        self.assertCaught('a_held_max')

    def test_missing_files_are_the_rigs(self):
        for fn, key in (('status-a1.txt', 'a_hold_word'), ('sync-a-at-release.txt', 'a_sync_waited'),
                        ('fs-a2.txt', 'a_fs_free_read'), ('t-a2.txt', 'a_age'), ('status-a3.txt', 'a_after')):
            with self.subTest(fn=fn):
                c2 = Course()
                try:
                    c2.remove(fn)
                    lines, _ = c2.lines()
                    self.assertEqual(lines[key], 'ERROR', lines)
                finally:
                    shutil.rmtree(c2.rdir, ignore_errors=True)

    def test_no_serve_log_is_the_rigs(self):
        os.remove(os.path.join(self.c.rdir, 'serve.log'))
        lines, _ = self.judged()
        self.assertEqual(lines['a_line'], 'ERROR')
        self.assertEqual(lines['b_enospc_line'], 'ERROR')


class PhaseB(Base):
    kind = 'unbounded'

    def test_enospc_fails_the_volume(self):
        # As before step 3: the volume fails at the ENOSPC; the course ends there.
        c = self.c
        c.w('lost.txt', 'the volume failed (state failed: needs --acknowledge-failure): write: no space left\n')
        c.w('verdicts.tsv', 'not_failed\tthe volume failed\n')
        for fn in ('writer.tsv', 'sync-final.tsv', 'digests.tsv', 'status-end.txt', 'pool-status.txt'):
            c.remove(fn)
        lines = self.assertCaught('not_failed')
        self.assertEqual(lines['course_not_failed'], 'FAILED')
        self.assertNotIn('next_sync', lines)

    def test_the_status_says_failed(self):
        self.c.status('b1-2', hold='free_space', held=4, state='failed: needs --acknowledge-failure')
        self.assertCaught('not_failed')

    def test_a_poll_says_failed(self):
        self.c.poll[-3] = self.c.poll[-3].replace('serving', 'failed, held by a client')
        self.c.flush()
        self.assertCaught('not_failed')

    def test_no_enospc_line(self):
        c = self.c
        c.log = [ln for ln in c.log if 'ENOSPC' not in ln]
        c.phases = [p if not p.startswith(('b1-held', 'b1-release', 'b1-end')) else
                    '\t'.join(p.split('\t')[:2] + [str(int(p.split('\t')[2]) - len(enospc_line('cache')))]) + '\n'
                    for p in c.phases]
        c.flush()
        lines = self.assertCaught('b_enospc_line')
        self.assertEqual(lines['b_enospc_line_policy'], 'FAILED')

    def test_an_enospc_line_after_the_first_line_of_the_hold(self):
        # The try's first line is the free-space hold's: an ENOSPC line after it is not the ENOSPC hold's start.
        c = self.c
        i = c.log.index(enospc_line('cache'))
        c.log.insert(i, free_line('cache'))
        shift = len(free_line('cache').encode())
        c.phases = [p if not p.startswith(('b1-held', 'b1-release', 'b1-end')) else
                    '\t'.join(p.split('\t')[:2] + [str(int(p.split('\t')[2]) + shift)]) + '\n' for p in c.phases]
        c.flush()
        lines, rep = c.lines()
        self.assertNotEqual(lines['b_enospc_line'], 'ok')
        self.assertIn('1: free space', ''.join(ln for ln in rep.lines if ln.startswith('b_tries\t')))

    def test_after_the_enospc_hold_with_writes_still_held(self):
        self.c.status('b1-3', hold='none', held=1, most=5)
        self.assertCaught('b_after')

    def test_every_try_held_for_free_space_first_is_the_rigs(self):
        c = self.c
        c.log = [free_line('cache') if 'ENOSPC' in ln else ln for ln in c.log]
        shift = len(free_line('cache').encode()) - len(enospc_line('cache').encode())
        c.phases = [p if not p.startswith(('b1-held', 'b1-release', 'b1-end')) else
                    '\t'.join(p.split('\t')[:2] + [str(int(p.split('\t')[2]) + shift)]) + '\n' for p in c.phases]
        c.flush()
        lines, rc = self.judged()
        self.assertEqual(lines['b_enospc_line'], 'ERROR')

    def test_enospc_not_provoked_judges_no_enospc_pin_failed(self):
        # A missed race is the rig's: no ENOSPC verdict is FAILED, so the
        # course ends 2, not 1 (the review of #246).
        c = self.c
        c.log = [free_line('cache') if 'ENOSPC' in ln else ln for ln in c.log]
        shift = len(free_line('cache').encode()) - len(enospc_line('cache').encode())
        c.phases = [p if not p.startswith(('b1-held', 'b1-release', 'b1-end')) else
                    '\t'.join(p.split('\t')[:2] + [str(int(p.split('\t')[2]) + shift)]) + '\n' for p in c.phases]
        c.poll = [p.replace('\tenospc\t', '\tfree_space\t') for p in c.poll]
        c.flush()
        lines, rc = self.judged()
        for key in ('b_enospc_line', 'b_enospc_line_policy', 'b_enospc_word'):
            self.assertEqual(lines[key], 'ERROR', key)
        self.assertNotIn('FAILED', lines.values())
        self.assertEqual(rc, 2)

    def test_the_full_file_system_and_nothing_held(self):
        c = self.c
        c.phases = [p for p in c.phases if not p.startswith('b1-held')]
        c.flush()
        self.assertCaught('b_enospc_line')

    def test_the_enospc_word_never_said(self):
        self.c.poll = [p.replace('\tenospc\t', '\tfree_space\t') for p in self.c.poll]
        self.c.flush()
        lines = self.assertCaught('b_enospc_word')
        self.assertEqual(lines['b_enospc_line'], 'ok')

    def test_the_enospc_line_of_the_other_policy(self):
        c = self.c
        c.log = [enospc_line('complete') if 'ENOSPC' in ln else ln for ln in c.log]
        shift = len(enospc_line('complete').encode()) - len(enospc_line('cache').encode())
        c.phases = [p if not p.startswith(('b1-held', 'b1-release', 'b1-end')) else
                    '\t'.join(p.split('\t')[:2] + [str(int(p.split('\t')[2]) + shift)]) + '\n' for p in c.phases]
        c.flush()
        self.assertCaught('b_enospc_line_policy')

    def test_acked_never_woke_and_left_held(self):
        self.c.w('sync-b1-at-release.txt', 'returned\n')
        self.assertCaught('b_sync_waited')
        self.c.w('sync-b1-at-release.txt', 'pending\n')
        self.c.remove('sync-b1.tsv')
        self.assertCaught('b_woke')
        self.c.status('b1-3', hold='enospc', held=1)
        self.assertCaught('b_after')

    def test_a_second_try(self):
        # The first try saw the free-space hold alone; the second the ENOSPC hold: judged on the second.
        c = Course('unbounded')
        try:
            c.phases = [p.replace('b1-', 'b2-') for p in c.phases]
            first = c.phases.index([p for p in c.phases if p.startswith('b2-begin')][0])
            n = len(''.join(c.log[:2]).encode())
            c.phases[first:first] = [f'b1-begin\t{T0}\t{n}\n', f'b1-fill\t{T0 + 1}\t{n}\n',
                                     f'b1-held\t{T0 + 2}\t{n}\n', f'b1-release\t{T0 + 3}\t{n}\n']
            c.w('tries.txt', '2\n')
            for fn in ('status-b1-1.txt', 'status-b1-3.txt', 'sync-b1.tsv', 'sync-b1-at-release.txt'):
                os.rename(os.path.join(c.f, fn), os.path.join(c.f, fn.replace('b1', 'b2')))
            c.flush()
            lines, rep = c.lines()
            self.assertEqual(lines['b_enospc_line'], 'ok', lines)
            self.assertEqual(rep.rc, 0, lines)
        finally:
            shutil.rmtree(c.rdir, ignore_errors=True)


class TheEnd(Base):
    def test_the_writer_failed(self):
        self.c.w('writer.err', 'writing w7 failed\n')
        self.c.w('writer.tsv', 'rc\t3\nfiles\t6\nended\tyes\n')
        self.assertCaught('writer')

    def test_the_next_sync(self):
        self.c.w('sync-final.tsv', f'{T0}\t{T0 + 10}\t1\n')
        self.assertCaught('next_sync')
        self.c.remove('sync-final.tsv')
        self.assertCaught('next_sync')

    def test_pool_errors(self):
        self.c.edit('pool-status-read.txt', 'ONLINE       0     0     0\n\t  ublkb0      ONLINE       0     0     0',
                    'ONLINE       0     0     3\n\t  ublkb0      ONLINE       0     0     3')
        self.assertCaught('pool_clean_read')

    def test_a_digest_differs(self):
        self.c.edit('digests.tsv', f'w7\t{"%064x" % 7}\t{"%064x" % 7}', f'w7\t{"%064x" % 7}\t{"%064x" % 8}')
        self.assertCaught('digests')

    def test_every_row_a_copy_of_the_first_is_caught(self):
        self.c.w('digests.tsv', f'w1\t{"%064x" % 1}\t{"%064x" % 1}\n' * 30)
        self.assertCaught('digests')

    def test_a_file_read_back_under_the_wrong_digest_of_the_manifest(self):
        # The row agrees with itself and not with files.tsv.
        self.c.edit('digests.tsv', f'w7\t{"%064x" % 7}\t{"%064x" % 7}', f'w7\t{"%064x" % 9}\t{"%064x" % 9}')
        self.assertCaught('digests')

    def test_a_row_not_of_the_manifest_in_place_of_one(self):
        self.c.edit('digests.tsv', f'w7\t{"%064x" % 7}\t{"%064x" % 7}', f'x7\t{"%064x" % 7}\t{"%064x" % 7}')
        self.assertCaught('digests')

    def test_a_poll_of_five_columns_reads(self):
        # A recording from before the rig read the free bytes itself.
        c = self.c
        c.poll = ['\t'.join(p.split('\t')[:5]) + '\n' for p in c.poll]
        c.flush()
        lines, rc = self.judged()
        self.assertEqual(rc, 0, {k: v for k, v in lines.items() if v not in ('ok', 'INFO')})

    def test_a_file_not_read_back(self):
        self.c.edit('digests.tsv', f'w30\t{"%064x" % 30}\t{"%064x" % 30}\n', '')
        self.assertCaught('digests')

    def test_missing_end_files_are_the_rigs(self):
        for fn, key in (('writer.tsv', 'writer'), ('digests.tsv', 'digests'), ('pool-status.txt', 'pool_clean'),
                        ('status-end.txt', 'not_failed'), ('poll.tsv', 'not_failed')):
            with self.subTest(fn=fn):
                c = Course()
                try:
                    c.remove(fn)
                    lines, _ = c.lines()
                    self.assertEqual(lines[key], 'ERROR', lines)
                finally:
                    shutil.rmtree(c.rdir, ignore_errors=True)

    def test_a_course_verdict(self):
        self.c.w('verdicts.tsv', 'daemon_stopped\tserve ended with 3 on SIGTERM\n')
        self.assertCaught('course_daemon_stopped')


class TheAgent(Base):
    def test_each_refusal_accepted(self):
        for label in ('continue', 'panic', 'hung'):
            with self.subTest(label=label):
                c = Course()
                try:
                    c.w(f'agent-{label}.rc', '0\n')
                    c.w(f'agent-{label}.err', '')
                    lines, _ = c.lines()
                    self.assertEqual(lines[f'agent_{label}'], 'FAILED')
                    self.assertTrue(all(lines[f'agent_{o}'] == 'ok' for o in fc.AGENT_CASES if o != label))
                finally:
                    shutil.rmtree(c.rdir, ignore_errors=True)

    def test_panic_refused_with_continues_words(self):
        self.c.w('agent-panic.err', agent_err('continue', '0').replace('`continue`', '`panic`'))
        self.assertCaught('agent_panic')

    def test_refused_with_another_exit(self):
        self.c.w('agent-hung.rc', '1\n')
        self.assertCaught('agent_hung')

    def test_the_node_as_wanted_refused(self):
        self.c.w('agent-accepted.rc', '5\n')
        self.c.w('agent-accepted.err', agent_err('continue', '0'))
        self.assertCaught('agent_accepted')

    def test_the_node_as_wanted_failed_with_no_words(self):
        # Not a refusal, and not a publish: any exit but 0 fails.
        for rc in ('1', '2', '124'):
            with self.subTest(rc=rc):
                self.c.w('agent-accepted.rc', f'{rc}\n')
                self.c.w('agent-accepted.err', '')
                self.assertCaught('agent_accepted')

    def test_a_setting_that_did_not_hold_is_the_rigs(self):
        self.c.w('agent-panic.set', 'wait 0\n')
        lines, _ = self.judged()
        self.assertEqual(lines['agent_panic'], 'ERROR')


class TheRigsOwn(Base):
    def test_no_course_directory(self):
        shutil.rmtree(self.c.f)
        lines, rc = self.judged()
        self.assertEqual(lines['rig_error'], 'ERROR')
        self.assertEqual(rc, 2)

    def test_another_kind(self):
        self.c.w('kind.txt', 'bounded\n')
        lines, _ = self.judged()
        self.assertEqual(lines['rig_error'], 'ERROR')

    def test_main_writes_results(self):
        argv = sys.argv
        try:
            sys.argv = ['x', 'cfull', self.c.rdir, '-', '-', str(512 << 20)]
            with redirect_stdout(io.StringIO()):
                rc = fc.main()
        finally:
            sys.argv = argv
        self.assertEqual(rc, 0)
        with open(os.path.join(self.c.rdir, 'results.tsv')) as fh:
            self.assertIn('b_enospc_word\tok', fh.read())

    def test_the_rigs_check_hands_the_courses_over(self):
        self.assertEqual(cc.FULL_COURSES, tuple(fc.COURSES))


if __name__ == '__main__':
    unittest.main()
