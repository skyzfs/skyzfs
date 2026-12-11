#!/usr/bin/env python3
"""Tests of the course cunder's check (cache_under_check.py): a course
directory made here as cache-under-record.sh leaves it, from a daemon
that does what the M3.8 design note says, passes every line; each line
is then shown to catch a fault planted in what a daemon did (one that
accepts a bound under the floor, refuses with other words or leaves
something behind, refuses its own least bound, refuses to start after
the raise, has no cache_under_floor in its status, stalls the writes),
and the rig's own errors read ERROR, not FAILED. No kernel, no daemon.

Run: python3 tests/kernel/test_cache_under_check.py
"""
import io
import os
import shutil
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cache_check as cc  # noqa: E402
import cache_under_check as uc  # noqa: E402

SIZE = 512 << 20
D0 = 1717986918           # 10 % of 16 GiB, a hosted runner's default
D_LOW = 16 << 20
STATE = (3 << 20) + 12345
COPIES = uc.copies_bound(SIZE)


def least(dirty):
    return uc.floor_of(dirty) + COPIES + STATE + uc.LABELS


def refusal(cmd, bound, dirty=D_LOW, floor=None, copies=COPIES, state=STATE, labels=uc.LABELS, lst=None, give=None):
    """The refusal's words as the design note gives them, wrapped as there."""
    floor = uc.floor_of(dirty) if floor is None else floor
    lst = floor + copies + state + labels if lst is None else lst
    give = lst if give is None else give
    return (f'skyzfsd {cmd}: --bound {bound} is under the least this node allows, {lst} bytes:\n'
            f'the floor {floor} (3 x zfs_dirty_data_max {dirty}, in 4 MiB regions), the copies\' bound {copies},\n'
            f'the state {state} and the labels {labels}. Give --bound {give} or more, or lower\n'
            f'zfs_dirty_data_max on this node. Nothing was made.\n')


BUCKET = 'b/\nb/cut-cunder/\nb/cut-cunder/xl.meta\n'
PINS = 'pin\tnone\n'
M = least(D_LOW)


def status(k, **over):
    d = {'cut_state': 'x', 'upload_state': 'idle', 'cuts_held': '0', 'cache_bound': str(M)}
    if k == 1:
        d.update(cache_under_floor='0', cache_dirty_data_max=str(D_LOW), cache_floor=str(uc.floor_of(D_LOW)))
    else:
        d.update(cache_under_floor='1', cache_dirty_data_max=str(D0), cache_floor=str(uc.floor_of(D0)))
    d.update(over)
    return ''.join(f'{k} {v}\n' for k, v in d.items() if v is not None)


POOL_OK = ('  pool: skzcut\n state: ONLINE\nconfig:\n\n\tNAME          STATE     READ WRITE CKSUM\n'
           '\tskzcut        ONLINE       0     0     0\n\t  ublkb0      ONLINE       0     0     0\n\n'
           'errors: No known data errors\n')


class Dir:
    """A cunder directory DIR/u, as cache-under-record.sh leaves it after a daemon that does what the note
    says."""

    def __init__(self):
        self.rdir = tempfile.mkdtemp()
        self.u = os.path.join(self.rdir, 'u')
        os.makedirs(self.u)
        self.put('size.txt', f'{SIZE}\n')
        self.put('dirty-0.txt', f'{D0}\n')
        self.put('dirty-low.txt', f'{D_LOW}\n')
        self.put('dirty-raised.txt', f'{D0}\n')
        self.put('verdicts.tsv', '')
        for label, (cmd, rule, want) in uc.CASES.items():
            bound = {'probe': 4096, 'least-1': M - 1, 'least': M}[rule]
            if want == 'refused':
                self.run(label, cmd, bound, rc=2, err=refusal(cmd, bound))
            else:
                self.run(label, cmd, bound, rc=0, out=f'{cmd}d\n', after='volume\nhome.img\n')
        self.put('start-1.txt', 'ready\n')
        self.put('status-1.txt', status(1))
        self.put('start-2.txt', 'ready\n')
        self.put('status-2.txt', status(2))
        self.put('serve-1.log', 'serving device 0 (added)\n')
        self.put('serve-2.log', 'serving device 0 (taken over)\n'
                                f'skyzfsd serve: the bound {M} is under the floor {uc.floor_of(D0)} '
                                f'(zfs_dirty_data_max {D0} now, {D_LOW} at create): it runs past its bound '
                                f'where it must\n')
        self.put('work.tsv', f'written\t{2 * M + (4 << 20)}\nrc\t0\nended\tyes\nseconds\t41\n')
        self.put('status-work.txt', status(2, cache_past_bound='3', cache_overshoot_max='123'))
        self.put('pool-status.txt', POOL_OK)
        self.put('end-status.txt', 'seconds 4\n' + status(2))

    def put(self, fn, text):
        with open(os.path.join(self.u, fn), 'w') as fh:
            fh.write(text)

    def rm(self, fn):
        os.remove(os.path.join(self.u, fn))

    def run(self, label, cmd, bound, rc, out='', err='', after='absent\n', bucket_after=BUCKET, pins_after=PINS):
        self.put(f'run-{label}.args', f'{cmd}\n{bound}\n/w/u-{label}\n')
        self.put(f'run-{label}.out', out)
        self.put(f'run-{label}.err', err)
        self.put(f'run-{label}.rc', f'{rc}\n')
        self.put(f'run-{label}.before', 'absent\n')
        self.put(f'run-{label}.dir', after)
        for side, b, p in (('before', BUCKET, PINS), ('after', bucket_after, pins_after)):
            self.put(f'bucket-{label}.{side}', b)
            self.put(f'bucket-{label}.{side}.rc', '0\n')
            self.put(f'pins-{label}.{side}', p)

    def plant(self, cmd, **kw):
        """A daemon whose words for CMD are refusal(**kw): its probe, and the runs whose bound the course takes
        from the probe's words, as the course would make them."""
        self.run(uc.PROBE[cmd], cmd, 4096, rc=2, err=refusal(cmd, 4096, **kw))
        give = uc.words(cc.flat(refusal(cmd, 4096, **kw)))['give']
        for label, (c, rule, want) in uc.CASES.items():
            if c != cmd or rule == 'probe':
                continue
            bound = give - 1 if rule == 'least-1' else give
            if want == 'refused':
                self.run(label, cmd, bound, rc=2, err=refusal(cmd, bound, **kw))
            else:
                self.run(label, cmd, bound, rc=0, after='volume\n')

    def skip(self, label, why='the probe named no least bound'):
        for fn in os.listdir(self.u):
            if fn.startswith((f'run-{label}.', f'bucket-{label}.', f'pins-{label}.')):
                self.rm(fn)
        self.put(f'run-{label}.skipped', why + '\n')

    def lines(self):
        rep = cc.Report('cunder')
        with redirect_stdout(io.StringIO()):
            try:
                uc.judge(self.rdir, rep)
            except uc.RigError as e:
                rep.put('rig_error', 'ERROR', str(e))
        return {ln.split('\t')[0]: ln.split('\t')[1:] for ln in rep.lines}, rep.rc

    def close(self):
        shutil.rmtree(self.rdir)


class Base(unittest.TestCase):
    def setUp(self):
        self.d = Dir()

    def tearDown(self):
        self.d.close()

    def verdicts(self):
        lines, rc = self.d.lines()
        return {k: v[0] for k, v in lines.items()}, rc, lines

    def caught(self, key, verdict='FAILED'):
        v, rc, lines = self.verdicts()
        self.assertEqual(v.get(key), verdict, lines)
        self.assertEqual(rc, 1 if verdict == 'FAILED' else 2 if verdict == 'ERROR' else rc, lines)
        return lines


class TheGoodDaemon(Base):
    def test_every_line_passes(self):
        v, rc, lines = self.verdicts()
        self.assertEqual(rc, 0, lines)
        for label, (_, _, want) in uc.CASES.items():
            if want == 'refused':
                for k in ('refused', 'least', 'nothing_made'):
                    self.assertEqual(v[f'{k}_{label}'], 'ok', (label, lines))
            else:
                self.assertEqual(v[f'made_{label}'], 'ok', (label, lines))
        for k in ('start_1', 'under_floor_1', 'figures_1', 'raised', 'start_2', 'under_floor_2', 'figures_2',
                  'start_line', 'workload', 'pool_clean', 'at_rest'):
            self.assertEqual(v[k], 'ok', (k, lines))
        self.assertEqual(v['past_bound'], 'INFO')
        self.assertIn('cache_past_bound 3', lines['past_bound'][1])

    def test_the_table_is_the_courses(self):
        """Each command is probed, refused one byte under its least and made at it."""
        for cmd in ('create', 'clone'):
            rules = sorted((r, w) for c, r, w in uc.CASES.values() if c == cmd)
            self.assertEqual(rules, [('least', 'made'), ('least-1', 'refused'), ('probe', 'refused')], cmd)
        self.assertEqual(uc.CASES[uc.SERVED][:1], ('create',))
        self.assertEqual(uc.SERVES, {1: ('low', '0'), 2: ('raised', '1')})

    def test_the_floor(self):
        self.assertEqual(uc.floor_of(16 << 20), 48 << 20)
        self.assertEqual(uc.floor_of((16 << 20) + 1), 52 << 20)
        self.assertEqual(uc.floor_of(1), 4 << 20)
        self.assertEqual(uc.copies_bound(512 << 20), 256 << 20)
        self.assertEqual(uc.copies_bound(1 << 40), (1 << 40) // 256)

    def test_the_words_read_through_their_wrapping(self):
        w = uc.words(cc.flat(refusal('clone', 7)))
        self.assertEqual((w['cmd'], w['bound'], w['least'], w['give']), ('clone', 7, M, M))


class PlantedRefusals(Base):
    """A fault planted in each refusal is caught."""

    def test_accepts_a_create_under_the_floor(self):
        self.d.run('crunder', 'create', M - 1, rc=0, out='created\n', after='volume\n')
        lines = self.caught('refused_crunder')
        self.assertIn('made, not refused', lines['refused_crunder'][1])
        self.assertEqual(lines['nothing_made_crunder'][0], 'FAILED')

    def test_accepts_a_clone_under_the_floor(self):
        self.d.run('clunder', 'clone', M - 1, rc=0, out='cloned\n', after='volume\n',
                   bucket_after=BUCKET + 'b/clu-clunder/xl.meta\n', pins_after='pin\tclone:clu-clunder-cunder\n')
        lines = self.caught('refused_clunder')
        self.assertIn('new in the bucket', lines['nothing_made_clunder'][1])
        self.assertIn('pins', lines['nothing_made_clunder'][1])

    def test_accepts_the_probe(self):
        self.d.run('crprobe', 'create', 4096, rc=0, after='volume\n')
        for label in ('crunder', 'crat'):
            self.d.skip(label)
        self.caught('refused_crprobe')

    def test_refuses_with_another_exit(self):
        self.d.run('clprobe', 'clone', 4096, rc=1, err=refusal('clone', 4096))
        self.assertIn('ended 1, not 2', self.caught('refused_clprobe')['refused_clprobe'][1])

    def test_refuses_without_the_words(self):
        # A daemon without --bound at all: its usage error is exit 2 with nothing made.
        self.d.run('crunder', 'create', M - 1, rc=2, err='skyzfsd create: unknown option --bound\n')
        lines = self.caught('refused_crunder')
        self.assertIn('without the refusal\'s words', lines['refused_crunder'][1])
        self.assertEqual(lines['least_crunder'][0], 'INFO')

    def test_words_of_the_other_command(self):
        self.d.run('clunder', 'clone', M - 1, rc=2, err=refusal('create', M - 1))
        self.caught('refused_clunder')

    def test_words_of_another_bound(self):
        self.d.run('clunder', 'clone', M - 1, rc=2, err=refusal('clone', M))
        self.caught('refused_clunder')

    def test_a_floor_of_two(self):
        f = -(-2 * D_LOW // uc.REGION) * uc.REGION
        self.d.plant('create', floor=f)
        self.assertIn('the floor', self.caught('least_crprobe')['least_crprobe'][1])

    def test_a_floor_not_in_regions(self):
        self.d.plant('create', dirty=D_LOW + 1, floor=3 * (D_LOW + 1))
        self.caught('least_crprobe')

    def test_a_value_not_the_modules(self):
        self.d.plant('create', dirty=D0)
        self.assertIn('where the module read', self.caught('least_crprobe')['least_crprobe'][1])

    def test_the_copies_bound(self):
        self.d.plant('clone', copies=SIZE // 256)
        self.caught('least_clprobe')

    def test_the_labels(self):
        self.d.plant('clone', labels=512 << 10)
        self.caught('least_clprobe')

    def test_a_least_that_is_not_the_sum(self):
        self.d.plant('create', lst=M - uc.LABELS)
        self.caught('least_crprobe')

    def test_give_not_the_least(self):
        self.d.plant('create', give=M + 1)
        self.caught('least_crprobe')

    def test_a_least_that_moves(self):
        self.d.run('crunder', 'create', M - 1, rc=2, err=refusal('create', M - 1, state=STATE + 4096))
        self.assertIn('where the probe said', self.caught('least_crunder')['least_crunder'][1])

    def test_a_refusal_that_leaves_a_directory(self):
        self.d.run('crunder', 'create', M - 1, rc=2, err=refusal('create', M - 1), after='volume.lock\n')
        self.assertIn('a directory', self.caught('nothing_made_crunder')['nothing_made_crunder'][1])

    def test_a_refusal_that_writes_to_the_bucket(self):
        self.d.run('crprobe', 'create', 4096, rc=2, err=refusal('create', 4096),
                   bucket_after=BUCKET + 'b/cut-cunder/pin-x/xl.meta\n')
        self.caught('nothing_made_crprobe')

    def test_a_refusal_that_pins(self):
        self.d.run('clprobe', 'clone', 4096, rc=2, err=refusal('clone', 4096),
                   pins_after='pin\tclone:clu-clprobe-cunder\n')
        self.caught('nothing_made_clprobe')

    def test_refuses_its_own_least(self):
        self.d.run('crat', 'create', M, rc=2, err=refusal('create', M))
        lines = self.caught('made_crat')
        self.assertEqual(lines['start_1'][0], 'INFO')

    def test_refuses_the_clones_least(self):
        self.d.run('clat', 'clone', M, rc=2, err=refusal('clone', M))
        self.caught('made_clat')


class PlantedStarts(Base):
    """A fault planted in a start, its status or its work is caught."""

    def test_refuses_the_start_after_the_raise(self):
        self.d.put('start-2.txt', 'ended 2\n')
        lines = self.caught('start_2')
        self.assertIn('raised past its bound', lines['start_2'][1])
        self.assertNotIn('under_floor_2', lines)

    def test_never_ready_after_the_raise(self):
        self.d.put('start-2.txt', 'none\n')
        self.caught('start_2')

    def test_refuses_the_first_start(self):
        self.d.put('start-1.txt', 'ended 1\n')
        lines = self.caught('start_1')
        self.assertNotIn('start_2', lines)

    def test_a_status_without_under_floor(self):
        self.d.put('status-2.txt', status(2, cache_under_floor=None))
        self.assertIn('has no cache_under_floor', self.caught('under_floor_2')['under_floor_2'][1])

    def test_a_status_that_says_zero_under_the_floor(self):
        self.d.put('status-2.txt', status(2, cache_under_floor='0'))
        self.caught('under_floor_2')

    def test_a_status_that_always_says_one(self):
        self.d.put('status-1.txt', status(1, cache_under_floor='1'))
        self.caught('under_floor_1')

    def test_a_floor_from_the_value_at_create(self):
        self.d.put('status-2.txt', status(2, cache_floor=str(uc.floor_of(D_LOW))))
        self.caught('figures_2')

    def test_a_bound_not_the_ones_given(self):
        self.d.put('status-1.txt', status(1, cache_bound=str(M - 4096)))
        self.caught('figures_1')

    def test_the_figures_absent(self):
        self.d.put('status-2.txt', status(2, cache_bound=None, cache_floor=None, cache_dirty_data_max=None))
        v, rc, lines = self.verdicts()
        self.assertEqual(v['figures_2'], 'FAILED' if uc.FIGURES_REQUIRED else 'INFO', lines)
        with mock.patch.object(uc, 'FIGURES_REQUIRED', True):
            self.caught('figures_2')

    def test_no_line_at_a_start_under_the_floor(self):
        self.d.put('serve-2.log', 'serving device 0 (taken over)\n')
        self.caught('start_line')

    def test_a_line_without_the_value_at_create(self):
        self.d.put('serve-2.log', f'the bound {M} is under the floor {uc.floor_of(D0)}, zfs_dirty_data_max {D0}\n')
        self.caught('start_line')

    def test_writes_held(self):
        self.d.put('work.tsv', f'written\t{M // 2}\nrc\t-\nended\tlimit\nseconds\t900\n')
        self.assertIn('writes held', self.caught('workload')['workload'][1])

    def test_a_write_that_fails(self):
        self.d.put('work.tsv', f'written\t{M}\nrc\t3\nended\tyes\nseconds\t9\n')
        self.caught('workload')

    def test_pool_errors(self):
        self.d.put('pool-status.txt', POOL_OK.replace('ublkb0      ONLINE       0     0     0',
                                                      'ublkb0      ONLINE       0     2     0'))
        self.assertIn('write 2', self.caught('pool_clean')['pool_clean'][1])

    def test_pool_suspended(self):
        self.d.put('pool-status.txt', POOL_OK.replace('state: ONLINE', 'state: SUSPENDED')
                   .replace('No known data errors', '2 data errors'))
        self.caught('pool_clean')

    def test_uploads_not_at_rest(self):
        self.d.put('end-status.txt', 'seconds 300\n' + status(2, upload_state='uploading', cuts_held='2'))
        self.caught('at_rest')

    def test_a_course_verdict(self):
        self.d.put('verdicts.tsv', 'daemon_stopped\tserve 1 ended with 3 on SIGTERM\n')
        self.caught('course_daemon_stopped')


class TheRigsOwn(Base):
    """What the rig did not do reads ERROR, not a verdict."""

    def test_wrote_too_little(self):
        self.d.put('work.tsv', f'written\t{M}\nrc\t0\nended\tyes\nseconds\t9\n')
        self.caught('workload', 'ERROR')

    def test_not_raised(self):
        self.d.put('dirty-raised.txt', f'{D_LOW}\n')
        lines = self.caught('raised', 'ERROR')
        self.assertNotIn('start_2', lines)

    def test_a_node_whose_value_is_low(self):
        for fn in ('dirty-0.txt', 'dirty-raised.txt'):
            self.d.put(fn, f'{D_LOW}\n')
        self.caught('raised', 'ERROR')

    def test_no_raise_recorded(self):
        self.d.rm('dirty-raised.txt')
        self.caught('raised', 'ERROR')

    def test_a_bucket_not_listed(self):
        self.d.put('bucket-crunder.after.rc', '127\n')
        self.caught('nothing_made_crunder', 'ERROR')

    def test_a_directory_there_before(self):
        self.d.put('run-clunder.before', 'volume\n')
        self.caught('nothing_made_clunder', 'ERROR')

    def test_a_bound_not_the_tables(self):
        self.d.run('crunder', 'create', M - 2, rc=2, err=refusal('create', M - 2))
        self.caught('rig_error', 'ERROR')

    def test_a_command_not_the_tables(self):
        self.d.run('crunder', 'clone', M - 1, rc=2, err=refusal('clone', M - 1))
        self.caught('rig_error', 'ERROR')

    def test_no_pool_status(self):
        self.d.rm('pool-status.txt')
        self.caught('pool_clean', 'ERROR')


class NotRun(Base):
    def test_a_daemon_without_the_option(self):
        """No --bound: every probe's usage error is FAILED, and the runs that need its least are not made."""
        for label, cmd in (('crprobe', 'create'), ('clprobe', 'clone')):
            self.d.run(label, cmd, 4096, rc=2, err=f'skyzfsd {cmd}: unknown option --bound\n')
        for label in ('clunder', 'clat', 'crunder', 'crat'):
            self.d.skip(label)
        for fn in ('start-1.txt', 'start-2.txt'):
            self.d.rm(fn)
        v, rc, lines = self.verdicts()
        self.assertEqual(rc, 1, lines)
        self.assertEqual((v['refused_crprobe'], v['refused_clprobe']), ('FAILED', 'FAILED'))
        for k in ('refused_clunder', 'made_clat', 'refused_crunder', 'made_crat', 'start_1'):
            self.assertEqual(v[k], 'INFO', (k, lines))

    def test_a_skipped_run_with_words_is_the_rigs(self):
        self.d.skip('crunder')
        lines = self.caught('refused_crunder', 'INFO')
        self.assertEqual(lines['refused_crunder'][0], 'INFO')

    def test_no_work(self):
        self.d.rm('work.tsv')
        v, rc, lines = self.verdicts()
        self.assertEqual((v['workload'], rc), ('INFO', 0), lines)


class Main(unittest.TestCase):
    def test_cache_check_hands_cunder_over(self):
        d = Dir()
        try:
            argv = ['cache_check.py', 'cunder', d.rdir, '-', '-', str(SIZE)]
            with mock.patch.object(sys, 'argv', argv), redirect_stdout(io.StringIO()):
                self.assertEqual(cc.main(), 0)
            with open(os.path.join(d.rdir, 'results.tsv')) as fh:
                keys = [ln.split('\t')[0] for ln in fh]
            self.assertIn('refused_crunder', keys)
            self.assertEqual(keys[-1], 'time')
            d.put('status-2.txt', status(2, cache_under_floor=None))
            with mock.patch.object(sys, 'argv', argv), redirect_stdout(io.StringIO()):
                self.assertEqual(cc.main(), 1)
            d.rm('size.txt')
            with mock.patch.object(sys, 'argv', argv), redirect_stdout(io.StringIO()):
                self.assertEqual(cc.main(), 2)
        finally:
            d.close()

    def test_another_name(self):
        d = Dir()
        try:
            with mock.patch.object(sys, 'argv', ['x', 'cput', d.rdir, '-', '-', '1']), \
                    redirect_stdout(io.StringIO()):
                self.assertEqual(uc.main(), 2)
        finally:
            d.close()


if __name__ == '__main__':
    unittest.main()
