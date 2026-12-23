#!/usr/bin/env python3
"""Tests of the course cunder's check (cache_under_check.py): a course
directory made here as cache-under-record.sh leaves it, from a daemon
that does what the M3.8 design note says of steps 1 and 2 (#241, #243),
passes every line; one of step 1 alone fails the pins of step 2; each line
is then shown to catch a fault planted in what a daemon did (one that
accepts a bound under the floor, refuses with other words or leaves
something behind, refuses its own least bound, refuses to start after
the raise, has no cache_under_floor in its status, stalls the writes),
and the rig's own errors read ERROR, not FAILED. No kernel, no daemon.

Run: python3 tests/kernel/test_cache_under_check.py
"""
import io
import os
import re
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
# The pins step 2 (#243) built, and the table WAITING as it was before (#242), with the pin count (added
# with the flip) in it as a pin of step 2.
STEP2_PINS = ('under_floor_1', 'under_floor_2', 'start_line')
STEP1_TABLE = {k: 'step 2' for k in STEP2_PINS + ('count', 'count_files')}


def counted(image, copies=0, state=221184, most=None):
    """The count's keys as step 2 writes them (status.rs, version 24): the used bytes by kind, the overshoot
    (used less the bound where above 0), its running most, the hold as a word."""
    over = max(image + copies + state - M, 0)
    return {'cache_used_image': str(image), 'cache_used_copies': str(copies), 'cache_used_state': str(state),
            'cache_overshoot': str(over), 'cache_overshoot_max': str(over if most is None else most),
            'cache_past_bound': '0', 'cache_hold': 'none', 'cache_writes_held_max': '0'}


# The count after the work and after the export, as in run 48725565863 (ubuntu-26.04), and the files'
# lengths at rest that END's copies and state are: 221184 = present.map + intent.map + 64 KiB.
WORK = counted(386252800, 80003072)
END = counted(386387968, 80003072)
SIZES = {'copies.img': 80003072, 'present.map': 122880, 'intent.map': 32768}


def sizes(**over):
    d = dict(SIZES, **over)
    return ''.join(f'{k} {"absent" if v is None else v}\n' for k, v in d.items())


def status(k, step2=True, count=None, **over):
    """Serve K's status; without STEP2, as #241's daemon writes it (none of the cache_* keys)."""
    d = {'cut_state': 'x', 'upload_state': 'idle', 'cuts_held': '0'}
    if not step2:
        pass
    elif k == 1:
        d.update(cache_volume='1', cache_bound=str(M), cache_dirty_data_max=str(D_LOW),
                 cache_floor=str(uc.floor_of(D_LOW)), cache_reserve=str(uc.floor_of(D_LOW)), cache_under_floor='0',
                 **(count or counted(2621440)))
    else:
        d.update(cache_volume='1', cache_bound=str(M), cache_dirty_data_max=str(D0),
                 cache_floor=str(uc.floor_of(D0)), cache_reserve=str(uc.floor_of(D0)), cache_under_floor='1',
                 **(count or counted(2621440)))
    d.update(over)
    return ''.join(f'{k} {v}\n' for k, v in d.items() if v is not None)


POOL_OK = ('  pool: skzcut\n state: ONLINE\nconfig:\n\n\tNAME          STATE     READ WRITE CKSUM\n'
           '\tskzcut        ONLINE       0     0     0\n\t  ublkb0      ONLINE       0     0     0\n\n'
           'errors: No known data errors\n')


CLONE_DIR = 'clone\nhome.img\nlock\nremote\nvolume\n'
CLONE_SUMS = ''.join(f'{"%064x" % k}  ./{f}\n' for k, f in enumerate(('clone', 'home.img', 'remote', 'volume')))


def bound_of(rule, least):
    return {'probe': 4096, 'least-1': least - 1, 'least': least, 'least+4096': least + 4096, 'none': None}[rule]


def other(d, recorded, given):
    """The refusal of a clone run again with another bound, as other_bound words it."""
    r, g = uc.said_bound(recorded), uc.said_bound(given)
    return (f'skyzfsd: {d} holds this clone\'s volume, made with {r}, and this command gives {g}: a clone\'s bound '
            f'is set when its volume is made, and running the command again does not change it. Run it with {r} '
            f'to take the volume as it is, or delete the clone (skyzfsd delete --clone ... --dir {d}) and clone it '
            f'again with {g}. Nothing was done\n')


def start_line(bound=M, low=D_LOW, now=D0, **over):
    """The line a start under the floor says, word for word as serve.rs's under_floor_said. OVER: a field of
    the line (bound, least, floor, multiple, now, made) said as given."""
    f = {'bound': bound, 'least': bound - uc.floor_of(low) + uc.floor_of(now), 'floor': uc.floor_of(now),
         'multiple': 3, 'now': now, 'made': low}
    f.update(over)
    return (f'skyzfsd: the bound {f["bound"]} is under the least this node allows now, {f["least"]} bytes: the '
            f'floor {f["floor"]} is {f["multiple"]} x zfs_dirty_data_max {f["now"]} now, in 4 MiB regions '
            f'({f["made"]} when the volume was made). The volume is served all the same, and its status says so '
            f'(cache_under_floor 1)\n')


class Dir:
    """A cunder directory DIR/u, as cache-under-record.sh leaves it after a daemon that does what the note
    says of steps 1 and 2 (#241, #243). Without STEP2, a daemon of step 1 alone: no cache_* key in its status,
    no line at a start under the floor."""

    def __init__(self, step2=True):
        self.rdir = tempfile.mkdtemp()
        self.u = os.path.join(self.rdir, 'u')
        self.least = {}
        os.makedirs(self.u)
        self.put('size.txt', f'{SIZE}\n')
        self.put('dirty-0.txt', f'{D0}\n')
        self.put('dirty-low.txt', f'{D_LOW}\n')
        self.put('dirty-raised.txt', f'{D0}\n')
        self.put('verdicts.tsv', '')
        for label in uc.CASES:
            self.case(label, M)
        self.put('start-1.txt', 'ready\n')
        self.put('status-1.txt', status(1, step2))
        self.put('start-2.txt', 'ready\n')
        self.put('status-2.txt', status(2, step2))
        self.put('serve-1.log', 'serving device 0 (added)\n')
        self.put('serve-2.log', 'serving device 0 (taken over)\n' + step2 * start_line())
        self.put('work.tsv', f'written\t{2 * M + (4 << 20)}\nrc\t0\nended\tyes\nseconds\t41\nstore\tdown\n')
        self.put('status-work.txt', status(2, step2, WORK))
        self.put('pool-status.txt', POOL_OK)
        self.put('end-status.txt', 'seconds 4\n' + status(2, step2, END))
        self.put('sizes-a.txt', sizes())
        self.put('status-sizes.txt', status(2, step2, END))
        self.put('sizes-b.txt', sizes())

    def put(self, fn, text):
        with open(os.path.join(self.u, fn), 'w') as fh:
            fh.write(text)

    def rm(self, fn):
        os.remove(os.path.join(self.u, fn))

    def run(self, label, cmd, bound, rc, out='', err='', after='absent\n', bucket_after=BUCKET, pins_after=PINS,
            before='absent\n', sums=('absent\n', 'absent\n'), of=None):
        self.put(f'run-{label}.args', f'{cmd}\n{"none" if bound is None else bound}\n/w/u-{of or label}\nv\n')
        self.put(f'run-{label}.out', out)
        self.put(f'run-{label}.err', err)
        self.put(f'run-{label}.rc', f'{rc}\n')
        self.put(f'run-{label}.before', before)
        self.put(f'run-{label}.dir', after)
        self.put(f'run-{label}.sum.before', sums[0])
        self.put(f'run-{label}.sum.after', sums[1])
        for side, b, p in (('before', BUCKET, PINS), ('after', bucket_after, pins_after)):
            self.put(f'bucket-{label}.{side}', b)
            self.put(f'bucket-{label}.{side}.rc', '0\n')
            self.put(f'pins-{label}.{side}', p)

    def again(self, label, rc, out='', err='', after=CLONE_DIR, sums=(CLONE_SUMS, CLONE_SUMS), before=CLONE_DIR,
              **kw):
        """A run again of a clone in its directory, which holds CLONE_DIR."""
        cmd, rule, _, _, of = uc.CASES[label]
        self.run(label, cmd, bound_of(rule, self.least[cmd]), rc, out=out, err=err, after=after, before=before,
                 sums=sums, of=of, **kw)

    def case(self, label, least, **kw):
        """LABEL as a daemon that does what #241 does makes it, with LEAST its command's least bound and KW the
        words' figures."""
        cmd, rule, want, _, of = uc.CASES[label]
        self.least[cmd] = least
        bound = bound_of(rule, least)
        if want == 'refused':
            self.run(label, cmd, bound, rc=2, err=refusal(cmd, bound, **kw))
        elif want == 'made':
            self.run(label, cmd, bound, rc=0, out=f'{cmd}d\n', after=CLONE_DIR, sums=('absent\n', CLONE_SUMS))
        elif want == 'again':
            self.again(label, rc=0, out='cloned (found as a clone left it)\n')
        else:
            recorded = bound_of(uc.CASES[of][1], least)
            self.again(label, rc=2, err=other(f'/w/u-{of}', recorded, bound))

    def plant(self, cmd, **kw):
        """A daemon whose words for CMD are refusal(**kw): its probe, and the runs whose bound the course takes
        from the probe's words, as the course would make them."""
        give = uc.words(cc.flat(refusal(cmd, 4096, **kw)))['give']
        for label, (c, *_) in uc.CASES.items():
            if c == cmd:
                self.case(label, give, **kw)

    def skip(self, label, why='the probe named no least bound'):
        for fn in os.listdir(self.u):
            if fn.startswith((f'run-{label}.', f'bucket-{label}.', f'pins-{label}.')):
                self.rm(fn)
        self.put(f'run-{label}.skipped', why + '\n')

    def lines(self, waiting=None):
        """The check's lines, with the table WAITING (or WAITING given: {} for step 2's table flipped)."""
        rep = cc.Report('cunder')
        with redirect_stdout(io.StringIO()):
            try:
                uc.judge(self.rdir, rep, waiting)
            except uc.RigError as e:
                rep.put('rig_error', 'ERROR', str(e))
        return {ln.split('\t')[0]: ln.split('\t')[1:] for ln in rep.lines}, rep.rc

    def close(self):
        shutil.rmtree(self.rdir)


class Base(unittest.TestCase):
    # The daemon the directory is made after, and the table WAITING it is judged with (None: the check's).
    STEP2 = True
    TABLE = None

    def setUp(self):
        self.d = Dir(self.STEP2)

    def tearDown(self):
        self.d.close()

    def verdicts(self):
        lines, rc = self.d.lines(self.TABLE)
        return {k: v[0] for k, v in lines.items()}, rc, lines

    def caught(self, key, verdict='FAILED'):
        v, rc, lines = self.verdicts()
        self.assertEqual(v.get(key), verdict, lines)
        self.assertEqual(rc, 1 if verdict == 'FAILED' else 2 if verdict == 'ERROR' else rc, lines)
        return lines


def every_pin(test, v, lines, waiting):
    """Every pin but WAITING's ok, and those WAITING."""
    for label, (_, _, want, _, _) in uc.CASES.items():
        keys = {'refused': ('refused', 'least', 'nothing_made'), 'made': ('made',),
                'again': ('again', 'unchanged'), 'other': ('refused', 'unchanged')}[want]
        for k in keys:
            test.assertEqual(v[f'{k}_{label}'], 'ok', (label, lines))
    for k in ('start_1', 'under_floor_1', 'raised', 'start_2', 'under_floor_2', 'start_line', 'workload',
              'pool_clean', 'count', 'count_files', 'at_rest'):
        test.assertEqual(v[k], 'WAITING' if k in waiting else 'ok', (k, lines))
    test.assertEqual([k for k, x in v.items() if x not in ('ok', 'INFO')], sorted(waiting, key=list(v).index))


class TheGoodDaemon(Base):
    def test_the_table_flipped(self):
        """Step 2 has landed: nothing WAITING, the figures required."""
        self.assertEqual(uc.WAITING, {})
        self.assertTrue(uc.FIGURES_REQUIRED)

    def test_step_2_every_pin_ok(self):
        """A daemon of steps 1 and 2 under the check's table: every pin ok, the figures ok, exit 0."""
        v, rc, lines = self.verdicts()
        self.assertEqual(rc, 0, lines)
        every_pin(self, v, lines, {})
        self.assertEqual((v['figures_1'], v['figures_2']), ('ok', 'ok'))

    def test_step_1_alone_fails_now(self):
        """#241's daemon under the check's table: the three pins of step 2 and the figures FAILED."""
        self.d.close()
        self.d = Dir(step2=False)
        v, rc, lines = self.verdicts()
        self.assertEqual(rc, 1, lines)
        for k in STEP2_PINS + ('figures_1', 'figures_2', 'count'):
            self.assertEqual(v[k], 'FAILED', (k, lines))
        self.assertIn('the status has no cache_under_floor', lines['under_floor_2'][1])

    def test_step_1_under_its_table_exactly_the_three_waiting(self):
        """#241's daemon under the table as it was (#242): exit 0 with exactly the three WAITING."""
        self.d.close()
        self.d = Dir(step2=False)
        with mock.patch.object(uc, 'FIGURES_REQUIRED', False):
            lines, rc = self.d.lines(STEP1_TABLE)
        v = {k: x[0] for k, x in lines.items()}
        self.assertEqual(rc, 0, lines)
        every_pin(self, v, lines, STEP1_TABLE)
        self.assertIn('(step 2, not built yet) the status has no cache_under_floor', lines['under_floor_2'][1])
        self.assertEqual((v['figures_1'], v['figures_2'], v['past_bound']), ('INFO', 'INFO', 'INFO'))


class PlantedWaiting(Base):
    """The table WAITING read both ways (the lead's ruling on #242), with the table as it was before step 2
    landed, against #241's daemon unless a test says otherwise."""
    STEP2 = False
    TABLE = STEP1_TABLE

    def setUp(self):
        super().setUp()
        # The figures were INFO when absent then; they flip with the table.
        patch = mock.patch.object(uc, 'FIGURES_REQUIRED', False)
        patch.start()
        self.addCleanup(patch.stop)

    def test_a_pin_left_waiting_after_step_2_fails(self):
        """Step 2 has landed and one pin was left in the table: that pin FAILED, the course exits 1."""
        for k in STEP2_PINS:
            with self.subTest(k=k):
                d = Dir(step2=True)
                try:
                    lines, rc = d.lines({k: 'step 2'})
                    self.assertEqual((lines[k][0], rc), ('FAILED', 1), lines)
                    self.assertIn('take it out of WAITING', lines[k][1])
                    for other in set(STEP2_PINS) - {k}:
                        self.assertEqual(lines[other][0], 'ok', lines)
                finally:
                    d.close()

    def test_an_extra_red_pin_fails(self):
        self.d.put('pool-status.txt', POOL_OK.replace('state: ONLINE', 'state: SUSPENDED'))
        v, rc, lines = self.verdicts()
        self.assertEqual((v['pool_clean'], rc), ('FAILED', 1), lines)
        self.assertEqual(v['under_floor_2'], 'WAITING')

    def test_an_extra_red_run_fails(self):
        self.d.again('clother', rc=0)
        v, rc, lines = self.verdicts()
        self.assertEqual((v['refused_clother'], rc), ('FAILED', 1), lines)

    def test_a_waiting_pin_that_passes_fails(self):
        """A daemon of step 2 under the table of step 1: each of the three FAILED, so the table is flipped on
        purpose."""
        self.d.close()
        self.d = Dir(step2=True)
        v, rc, lines = self.verdicts()
        self.assertEqual(rc, 1, lines)
        for k in STEP2_PINS:
            self.assertEqual(v[k], 'FAILED', (k, lines))
            self.assertIn('take it out of WAITING', lines[k][1])

    def test_one_waiting_pin_that_passes_fails(self):
        self.d.put('status-1.txt', status(1, cache_under_floor='0'))
        v, rc, lines = self.verdicts()
        self.assertEqual((v['under_floor_1'], v['under_floor_2'], v['start_line'], rc),
                         ('FAILED', 'WAITING', 'WAITING', 1), lines)

    def test_the_values_swapped_fail(self):
        """A step-2 build that says 1 at serve 1 and 0 at serve 2, writes no line, and has its figures right:
        built and wrong, so FAILED and not WAITING (the review of #242)."""
        self.d.close()
        self.d = Dir(step2=True)
        self.d.put('status-1.txt', status(1, cache_under_floor='1'))
        self.d.put('status-2.txt', status(2, cache_under_floor='0'))
        self.d.put('serve-2.log', 'serving device 0 (taken over)\n')
        v, rc, lines = self.verdicts()
        self.assertEqual((v['under_floor_1'], v['under_floor_2'], v['start_line'], rc),
                         ('FAILED', 'FAILED', 'FAILED', 1), lines)
        self.assertEqual((v['figures_1'], v['figures_2']), ('ok', 'ok'), lines)
        for k in STEP2_PINS:
            self.assertIn('built, and wrong', lines[k][1])

    def test_garbage_values_fail(self):
        for k, garbage in ((1, 'yes'), (2, 'yes'), (1, ''), (2, '2'), (2, '-1')):
            with self.subTest(k=k, garbage=garbage):
                d = Dir(step2=False)
                try:
                    d.put(f'status-{k}.txt', status(k, False, cache_under_floor=garbage))
                    lines, rc = d.lines(STEP1_TABLE)
                    self.assertEqual((lines[f'under_floor_{k}'][0], rc), ('FAILED', 1), lines)
                    self.assertIn('built, and wrong', lines[f'under_floor_{k}'][1])
                    self.assertEqual(lines[f'under_floor_{3 - k}'][0], 'WAITING', lines)
                finally:
                    d.close()
                d = Dir(step2=True)
                try:
                    d.put(f'status-{k}.txt', status(k, cache_under_floor=garbage))
                    lines, rc = d.lines({})
                    self.assertEqual((lines[f'under_floor_{k}'][0], rc), ('FAILED', 1), lines)
                    self.assertIn(f'{uc.UNDER_KEY} {garbage}, not', lines[f'under_floor_{k}'][1])
                    self.assertEqual(lines[f'under_floor_{3 - k}'][0], 'ok', lines)
                finally:
                    d.close()

    def test_a_status_with_the_key_and_no_line_fails(self):
        """Serve 2's status has cache_under_floor right and the start writes no line: the line is built and
        missing, so FAILED (the status of serve 1 alone is as #241's)."""
        self.d.put('status-2.txt', status(2, cache_under_floor='1'))
        v, rc, lines = self.verdicts()
        self.assertEqual((v['under_floor_1'], v['under_floor_2'], v['start_line'], rc),
                         ('WAITING', 'FAILED', 'FAILED', 1), lines)
        self.assertIn('take it out of WAITING', lines['under_floor_2'][1])
        self.assertIn('built, and wrong', lines['start_line'][1])

    def test_a_line_and_no_key_waits(self):
        """No status key in serve 2's status: the line, even one that names the figures, is not judged met by
        itself (only the key says step 2 is built), so a line that does not name them all still WAITS."""
        self.d.put('serve-2.log', f'the bound {M} is under the floor {uc.floor_of(D0)}\n')
        v, rc, lines = self.verdicts()
        self.assertEqual((v['start_line'], rc), ('WAITING', 0), lines)
        self.assertIn(f'its status has no {uc.UNDER_KEY}', lines['start_line'][1])

    def test_not_built_outside_the_table_fails(self):
        """With the table flipped, a pin not built is FAILED with the same words."""
        lines, rc = self.d.lines({})
        self.assertEqual(rc, 1, lines)
        for k in STEP2_PINS:
            self.assertEqual(lines[k][0], 'FAILED', (k, lines))
        self.assertIn('the status has no cache_under_floor', lines['under_floor_1'][1])

    def test_a_waiting_pin_not_judged_is_the_rigs(self):
        for fn in ('start-1.txt', 'start-2.txt'):
            self.d.rm(fn)
        v, rc, lines = self.verdicts()
        self.assertEqual(rc, 2, lines)
        for k in STEP2_PINS:
            self.assertEqual(v[k], 'ERROR', (k, lines))

    def test_a_waiting_pin_not_judged_after_a_verdict(self):
        self.d.put('start-2.txt', 'ended 4\n')
        v, rc, lines = self.verdicts()
        self.assertEqual((v['start_2'], rc), ('FAILED', 1), lines)
        self.assertNotIn('under_floor_2', v)

    def test_the_table_waits_only_for_pins_it_holds(self):
        d = Dir(step2=True)
        try:
            lines, _ = d.lines({})
            self.assertLessEqual(set(STEP2_PINS), set(lines))
        finally:
            d.close()


    def test_the_table_is_the_courses(self):
        """Each command is probed, refused one byte under its least and made at it; the clone made at the least
        is run again after the raise with its bound, another and none, and the unbounded one with a bound."""
        for cmd in ('create', 'clone'):
            rules = sorted((r, w) for c, r, w, at, _ in uc.CASES.values() if c == cmd and at == 'low')
            want = [('least', 'made'), ('least-1', 'refused'), ('probe', 'refused')]
            self.assertEqual(rules, sorted(want + [('none', 'made')] * (cmd == 'clone')), cmd)
        again = sorted((r, w, of) for c, r, w, at, of in uc.CASES.values() if at == 'raised')
        self.assertEqual(again, [('least', 'again', 'clat'), ('least', 'other', 'clfree'),
                                 ('least+4096', 'other', 'clat'), ('none', 'other', 'clat')])
        self.assertEqual((uc.CASES['clat'][1], uc.CASES['clfree'][1]), ('least', 'none'))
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
        for label in ('clagain', 'clother', 'clnone'):
            self.d.skip(label, 'clat, whose clone it runs again, was not made')
        self.caught('made_clat')


class PlantedRunsAgain(Base):
    """A fault planted in a clone run again after the raise is caught (#241: the lead's ruling and its
    review)."""

    def test_its_own_bound_refused_after_the_raise(self):
        # The bug #241's review found: the find-only place checked the least again with the value now.
        self.d.again('clagain', rc=2, err=refusal('clone', M, dirty=D0, lst=least(D0), give=least(D0)))
        self.assertIn(f'zfs_dirty_data_max {D0} ended 2', self.caught('again_clagain')['again_clagain'][1])

    def test_its_own_bound_that_rewrites_a_file(self):
        self.d.again('clagain', rc=0, sums=(CLONE_SUMS, CLONE_SUMS.replace('0' * 63 + '3', 'f' * 64)))
        self.assertIn('./volume', self.caught('unchanged_clagain')['unchanged_clagain'][1])

    def test_its_own_bound_that_adds_a_file(self):
        self.d.again('clagain', rc=0, after=CLONE_DIR + 'volume.tmp\n')
        self.caught('unchanged_clagain')

    def test_its_own_bound_that_pins_again(self):
        self.d.again('clagain', rc=0, pins_after='pin\tclone:clu-clat-cunder\npin\tclone:x\n')
        self.caught('unchanged_clagain')

    def test_its_own_bound_that_writes_to_the_bucket(self):
        self.d.again('clagain', rc=0, bucket_after=BUCKET + 'b/clu-clat-cunder/commit-2/xl.meta\n')
        self.assertIn('1 new', self.caught('unchanged_clagain')['unchanged_clagain'][1])

    def test_another_bound_taken(self):
        self.d.again('clother', rc=0, out='cloned (found as a clone left it)\n')
        self.assertIn('the volume taken', self.caught('refused_clother')['refused_clother'][1])

    def test_no_bound_taken(self):
        self.d.again('clnone', rc=0)
        self.caught('refused_clnone')

    def test_a_bound_on_an_unbounded_clone_taken(self):
        self.d.again('clextra', rc=0)
        self.caught('refused_clextra')

    def test_another_bound_refused_with_exit_1(self):
        self.d.again('clother', rc=1, err=other('/w/u-clat', M, M + 4096))
        self.caught('refused_clother')

    def test_another_bound_refused_without_the_words(self):
        self.d.again('clnone', rc=2, err='skyzfsd: /w/u-clat holds another volume. Nothing was done\n')
        self.assertIn('without the other bound', self.caught('refused_clnone')['refused_clnone'][1])

    def test_the_words_naming_the_wrong_bounds(self):
        self.d.again('clother', rc=2, err=other('/w/u-clat', M + 4096, M))
        self.caught('refused_clother')
        self.d.again('clextra', rc=2, err=other('/w/u-clfree', M, M))
        self.caught('refused_clextra')

    def test_a_refusal_that_removes_a_file(self):
        self.d.again('clextra', rc=2, err=other('/w/u-clfree', None, M), after=CLONE_DIR.replace('lock\n', ''))
        self.caught('unchanged_clextra')

    def test_the_state_without_its_small_files(self):
        self.d.plant('clone', state=4096)
        self.assertIn('small files', self.caught('least_clprobe')['least_clprobe'][1])

    def test_a_run_again_of_a_clone_not_there(self):
        self.d.again('clagain', rc=0, before='absent\n')
        self.caught('unchanged_clagain', 'ERROR')

    def test_a_run_again_of_a_clone_not_made(self):
        self.d.run('clfree', 'clone', None, rc=1, err='refused\n')
        v, rc, lines = self.verdicts()
        self.assertEqual((v['made_clfree'], v['rig_error'], rc), ('FAILED', 'ERROR', 1), lines)

    def test_no_run_again_when_the_raise_is_wrong(self):
        self.d.put('dirty-raised.txt', f'{D_LOW}\n')
        lines = self.caught('raised', 'ERROR')
        self.assertNotIn('again_clagain', lines)


class PlantedStarts(Base):
    """A fault planted in a start, its status or its work is caught: against a daemon of step 2, with the table
    WAITING as the check has it since step 2 landed (empty)."""
    STEP2 = True
    TABLE = None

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
        """The real line with only the value at create taken out: FAILED for that alone (the review of #244)."""
        line = start_line()
        self.assertIn(f' ({D_LOW} when the volume was made)', line)
        self.d.put('serve-2.log', line.replace(f' ({D_LOW} when the volume was made)', ''))
        self.caught('start_line')

    def test_a_line_with_the_values_swapped(self):
        """The value now and the value at create swapped in the line, every other field right (Codex on #244)."""
        self.d.put('serve-2.log', start_line(now=D_LOW, made=D0, least=M - uc.floor_of(D_LOW) + uc.floor_of(D0),
                                             floor=uc.floor_of(D0)))
        detail = self.caught('start_line')['start_line'][1]
        self.assertIn(f'now {D_LOW}, not {D0}', detail)
        self.assertIn(f'made {D0}, not {D_LOW}', detail)

    def test_each_field_of_the_line(self):
        """Each field off by 4096 (the multiple by 1), every other right: FAILED, naming that field."""
        right = {'bound': M, 'least': M - uc.floor_of(D_LOW) + uc.floor_of(D0), 'floor': uc.floor_of(D0),
                 'multiple': 3, 'now': D0, 'made': D_LOW}
        for field, value in right.items():
            with self.subTest(field=field):
                wrong = value + (1 if field == 'multiple' else 4096)
                self.d.put('serve-2.log', start_line(**{field: wrong}))
                detail = self.caught('start_line')['start_line'][1]
                self.assertIn(f'{field} {wrong}, not {value}', detail)
        self.assertEqual(sorted(right), sorted(uc.START_LINE.groupindex))

    def test_the_real_line_is_met(self):
        v, _, lines = self.verdicts()
        self.assertEqual(v['start_line'], 'ok', lines)
        self.assertIn('under the least this node allows now', lines['start_line'][1])

    def test_a_line_with_the_least_at_create(self):
        self.d.put('serve-2.log', start_line().replace(f'now, {M - uc.floor_of(D_LOW) + uc.floor_of(D0)} bytes',
                                                       f'now, {M} bytes'))
        self.caught('start_line')

    def test_a_line_with_the_floor_at_create(self):
        line = start_line().replace(f'the floor {uc.floor_of(D0)}', f'the floor {uc.floor_of(D_LOW)}')
        self.d.put('serve-2.log', line)
        self.caught('start_line')

    def test_the_count_ok(self):
        v, _, lines = self.verdicts()
        self.assertEqual(v['count'], 'ok', lines)
        over = 386252800 + 80003072 + 221184 - M
        self.assertIn(f'overshoot {over}, most {over}, hold none', lines['count'][1])

    def test_a_most_that_stays_when_the_overshoot_falls(self):
        """A running most: the overshoot falls after the work, the most stays at its peak: ok."""
        self.d.put('end-status.txt', 'seconds 4\n' + status(2, count=counted(300000000, most=WORK['cache_overshoot'])))
        v, _, lines = self.verdicts()
        self.assertEqual(v['count'], 'ok', lines)

    def test_an_overshoot_not_the_used_less_the_bound(self):
        wrong = dict(WORK, cache_overshoot=str(int(WORK['cache_overshoot']) + 4096))
        self.d.put('status-work.txt', status(2, count=wrong))
        self.assertIn('not the used', self.caught('count')['count'][1])

    def test_an_overshoot_counted_without_the_copies(self):
        self.d.put('status-work.txt', status(2, count=dict(WORK, cache_overshoot=str(386252800 + 221184 - M),
                                                           cache_overshoot_max=str(386252800 + 221184 - M))))
        self.caught('count')

    def test_a_most_under_the_overshoot(self):
        self.d.put('status-work.txt', status(2, count=dict(WORK, cache_overshoot_max='0')))
        self.assertIn('under cache_overshoot', self.caught('count')['count'][1])

    def test_a_most_that_falls(self):
        """The most as the overshoot now and not a running most: it falls with it."""
        self.d.put('end-status.txt', 'seconds 4\n' + status(2, count=counted(386252800, 0)))
        self.assertIn('fell from', self.caught('count')['count'][1])

    def test_the_hold_as_a_number(self):
        for said in ('0', '1', 'unsaid', ''):
            with self.subTest(said=said):
                self.d.put('end-status.txt', 'seconds 4\n' + status(2, count=dict(END, cache_hold=said)))
                self.assertIn('cache_hold', self.caught('count')['count'][1])

    def test_the_hold_words_are_status_rs(self):
        """The words are pinned here and read from status.rs's HoldShown: a word dropped from either fails."""
        self.assertEqual(uc.HOLD_WORDS, ('none', 'bound', 'free_space', 'enospc'))
        rs = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', '..', 'crates', 'skyzfs-ublk', 'src',
                          'status.rs')
        with open(rs) as fh:
            text = fh.read()
        body = re.search(r'\n    HoldShown \{(.*?)\n    \}', text, re.S)
        self.assertIsNotNone(body, 'no HoldShown in status.rs')
        self.assertEqual(tuple(re.findall(r'= \d+, "([a-z_]+)";', body[1])), uc.HOLD_WORDS)

    def test_each_hold_word(self):
        for said in ('none', 'bound', 'free_space', 'enospc'):
            with self.subTest(said=said):
                self.d.put('status-work.txt', status(2, count=dict(WORK, cache_hold=said)))
                v, _, lines = self.verdicts()
                self.assertEqual(v['count'], 'ok', lines)

    def test_a_count_key_missing(self):
        self.d.put('status-work.txt', status(2, count=dict(WORK, cache_used_copies=None)))
        self.assertIn('not in the status: cache_used_copies', self.caught('count')['count'][1])

    def test_a_count_not_a_number(self):
        self.d.put('end-status.txt', 'seconds 4\n' + status(2, count=dict(END, cache_used_image='-1')))
        self.caught('count')

    def test_count_files_ok(self):
        v, _, lines = self.verdicts()
        self.assertEqual(v['count_files'], 'ok', lines)
        self.assertIn('copies 80003072, state 221184', lines['count_files'][1])

    def test_copies_not_copies_img(self):
        self.d.put('sizes-a.txt', sizes(**{'copies.img': 80003072 + 4096}))
        self.d.put('sizes-b.txt', sizes(**{'copies.img': 80003072 + 4096}))
        self.assertIn('not copies.img', self.caught('count_files')['count_files'][1])

    def test_state_without_the_small_files(self):
        self.d.put('status-sizes.txt', status(2, count=dict(END, cache_used_state=str(122880 + 32768))))
        self.assertIn('not present.map', self.caught('count_files')['count_files'][1])

    def test_state_without_the_intent_map(self):
        self.d.put('status-sizes.txt', status(2, count=dict(END, cache_used_state=str(122880 + 65536))))
        self.caught('count_files')

    def test_an_intent_map_absent_counts_0(self):
        self.d.put('sizes-a.txt', sizes(**{'intent.map': None}))
        self.d.put('sizes-b.txt', sizes(**{'intent.map': None}))
        self.d.put('status-sizes.txt', status(2, count=dict(END, cache_used_state=str(122880 + 65536))))
        v, _, lines = self.verdicts()
        self.assertEqual(v['count_files'], 'ok', lines)

    def test_a_reserve_not_the_floor(self):
        self.d.put('status-sizes.txt', status(2, count=END, cache_reserve=str(uc.floor_of(D_LOW))))
        self.assertIn('cache_reserve', self.caught('count_files')['count_files'][1])
        self.d.put('status-sizes.txt', status(2, count=END))
        self.d.put('status-1.txt', status(1, cache_reserve=str(uc.floor_of(D_LOW) + (4 << 20))))
        self.assertIn('cache_reserve', self.caught('figures_1')['figures_1'][1])

    def test_count_files_keys_missing(self):
        self.d.put('status-sizes.txt', status(2, count=dict(END, cache_used_copies=None)))
        self.assertIn('cache_used_copies', self.caught('count_files')['count_files'][1])
        self.d.put('status-sizes.txt', status(2, False))
        self.caught('count_files')

    def test_files_not_at_rest_is_the_rigs(self):
        self.d.put('sizes-b.txt', sizes(**{'copies.img': 80003072 + 4096}))
        self.assertIn('not at rest', self.caught('count_files', 'ERROR')['count_files'][1])

    def test_no_lengths_is_the_rigs(self):
        self.d.rm('sizes-a.txt')
        self.caught('count_files', 'ERROR')

    def test_never_past_the_bound_is_the_rigs(self):
        self.d.put('status-work.txt', status(2, count=counted(1 << 20)))
        self.d.put('end-status.txt', 'seconds 4\n' + status(2, count=counted(1 << 20)))
        self.assertIn('did not take the volume past its bound', self.caught('count', 'ERROR')['count'][1])

    def test_writes_held(self):
        self.d.put('work.tsv', f'written\t{M // 2}\nrc\t-\nended\tlimit\nseconds\t900\nstore\tback 300\n')
        self.assertIn('writes held', self.caught('workload')['workload'][1])

    def test_the_store_brought_back_during_the_work(self):
        """A work.tsv from a course before #371's review, whose writer ended after the course brought the store
        back (store back N; the course now keeps it down): read, ok, and the line says when."""
        self.d.put('work.tsv', f'written\t{2 * M + (4 << 20)}\nrc\t0\nended\tyes\nseconds\t340\nstore\tback 300\n')
        v, rc, lines = self.verdicts()
        self.assertEqual((v['workload'], rc), ('ok', 0), lines)
        self.assertIn('brought back 300 s in', lines['workload'][1])
        self.d.put('work.tsv', f'written\t{2 * M + (4 << 20)}\nrc\t0\nended\tyes\nseconds\t41\nstore\tdown\n')
        self.assertIn('down throughout', self.d.lines()[0]['workload'][1])

    def test_the_writer_asked_the_status(self):
        """work.tsv's past and files: said on the workload's line; past no leaves the count the rig's ERROR."""
        self.d.put('work.tsv', f'written\t{2 * M + (8 << 20)}\nrc\t0\nended\tyes\nseconds\t41\nstore\tdown\n'
                               f'past\tyes\nfiles\t40\nlive_files\t16\n')
        v, rc, lines = self.verdicts()
        self.assertEqual((v['workload'], rc), ('ok', 0), lines)
        self.assertIn('the status said past the bound after 40 files, 2.5 passes of 16 files', lines['workload'][1])
        self.d.put('work.tsv', f'written\t{2 * M + (8 << 20)}\nrc\t0\nended\tyes\nseconds\t720\nstore\tback 300\n'
                               f'past\tno\nfiles\t400\nlive_files\t16\n')
        self.d.put('status-work.txt', status(2, count=counted(1 << 20)))
        self.d.put('end-status.txt', 'seconds 4\n' + status(2, count=counted(1 << 20)))
        lines = self.caught('count', 'ERROR')
        self.assertEqual(lines['workload'][0], 'ok')
        self.assertIn('not past the bound at UNDER_PAST_S after 400 files, 25.0 passes', lines['workload'][1])

    def test_the_writer_says_when_the_status_said_past(self):
        """work.tsv's past_s and checks: the second and the status read at which the status said past."""
        self.d.put('work.tsv', f'written\t{2 * M + (8 << 20)}\nrc\t0\nended\tyes\nseconds\t41\nstore\tdown\n'
                               f'past\tyes\npast_s\t37\nchecks\t3\nfiles\t40\nlive_files\t16\n')
        v, rc, lines = self.verdicts()
        self.assertEqual((v['workload'], rc), ('ok', 0), lines)
        self.assertIn('2.5 passes of 16 files, 37 s after the store went down, at the status read 3 from the bytes on',
                      lines['workload'][1])

    def test_a_write_that_fails(self):
        self.d.put('work.tsv', f'written\t{M}\nrc\t3\nended\tyes\nseconds\t9\nstore\tdown\n')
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


TRAIL_HEAD = 'seconds\tfiles\tused_image\tused_copies\tevicted\tpasses\talloc\tfrag\n'
# The trail of run 50130180188's shape: the image held at 188 MB under a bound of 320 MB.
TRAIL = TRAIL_HEAD + '2\t153\t188000000\t80003072\t0\t3\t400000000\t12\n531\t6192\t188000000\t80003072\t0\t40\t' \
                     '410000000\t31\n'
PAST_NO = (f'written\t25970000000\nrc\t0\nended\tyes\nseconds\t720\nstore\tback 300\npast\tno\npast_s\t-\n'
           f'checks\t6040\nfiles\t6192\nlive_files\t16\n')
PAST_YES = (f'written\t{2 * M + (8 << 20)}\nrc\t0\nended\tyes\nseconds\t41\nstore\tdown\npast\tyes\npast_s\t37\n'
            f'checks\t3\nfiles\t40\nlive_files\t16\n')


class Trail(unittest.TestCase):
    """work-trail.tsv as cache-under-record.sh writes it, read by the check."""

    def test_the_lines_by_column(self):
        rows = uc.read_trail(TRAIL)
        self.assertEqual(len(rows), 2)
        self.assertEqual(rows[-1], {'seconds': '531', 'files': '6192', 'used_image': '188000000',
                                    'used_copies': '80003072', 'evicted': '0', 'passes': '40',
                                    'alloc': '410000000', 'frag': '31'})
        self.assertEqual(uc.read_trail(TRAIL_HEAD), [])
        self.assertEqual(uc.read_trail(''), [])

    def test_reads_before_the_bytes(self):
        """The course's reads every UNDER_TRAIL_S before the writer's bytes are lines of the same columns, read
        as the others, in the order written; the writer's latest read is the one said."""
        trail = (TRAIL_HEAD + '16\t8\t30000000\t0\t0\t1\t40000000\t1\n31\t16\t62000000\t0\t0\t2\t72000000\t2\n'
                 '35\t18\t70000000\t0\t0\t2\t80000000\t2\n')
        rows = uc.read_trail(trail)
        self.assertEqual([(r['seconds'], r['files'], r['used_image']) for r in rows],
                         [('16', '8', '30000000'), ('31', '16', '62000000'), ('35', '18', '70000000')])
        self.assertTrue(uc.trail_said(trail).startswith(
            "the trail's latest read (3 status reads): seconds 35, files 18,"))

    def test_said_is_the_writers_latest_read(self):
        """A read of the course's in the background, begun before the writer's bytes and written after the
        writer's first line, is not the one said: the writer's latest read (the most files) is."""
        trail = (TRAIL_HEAD + '10\t8\t30000000\t0\t0\t1\t40000000\t1\n'
                 '300\t153\t70000000\t0\t601\t27\t80000000\t2\n'
                 '301\t150\t69000000\t0\t600\t26\t80000000\t2\n')
        self.assertEqual(uc.latest_read(uc.read_trail(trail))['files'], '153')
        self.assertTrue(uc.trail_said(trail).startswith(
            "the trail's latest read (3 status reads): seconds 300, files 153,"), uc.trail_said(trail))

    def test_another_first_line_is_the_rigs(self):
        with self.assertRaisesRegex(uc.RigError, 'not the columns'):
            uc.read_trail(TRAIL.replace('evicted\tpasses', 'passes\tevicted'))

    def test_a_line_short_of_a_field_is_the_rigs(self):
        with self.assertRaisesRegex(uc.RigError, 'a line of 7 fields, not 8'):
            uc.read_trail(TRAIL_HEAD + '2\t153\t188000000\t80003072\t0\t3\t400000000\n')

    def test_said(self):
        self.assertEqual(uc.trail_said(TRAIL), (
            "the trail's latest read (2 status reads): seconds 531, files 6192, used_image 188000000, used_copies "
            "80003072, evicted 0, passes 40, alloc 410000000, frag 31"))
        self.assertEqual(uc.trail_said(None), 'no work-trail.tsv')
        self.assertEqual(uc.trail_said(TRAIL_HEAD), 'work-trail.tsv has no status read')
        self.assertIn('not the columns', uc.trail_said('x\n'))


class Premise(Base):
    """premise_past: a writer that ends past no with the count's most 0 after the work is the rig's error, the
    count not judged; where the premise held, the count is judged as it was."""

    def never_past(self):
        self.d.put('work.tsv', PAST_NO)
        self.d.put('work-trail.tsv', TRAIL)
        self.d.put('status-work.txt', status(2, count=counted(188000000)))
        self.d.put('end-status.txt', 'seconds 4\n' + status(2, count=counted(188000000)))

    def test_past_no_is_the_rigs_with_the_trail(self):
        self.never_past()
        lines = self.caught('premise_past', 'ERROR')
        self.assertEqual(lines['premise_past'][1], (
            "the touched set stayed under the bound after 25970000000 bytes written (6192 files, 6040 status reads, "
            "720 s): the status not past the bound at UNDER_PAST_S, the count's premise; the trail's latest read "
            "(2 status reads): seconds 531, files 6192, used_image 188000000, used_copies 80003072, evicted 0, "
            "passes 40, alloc 410000000, frag 31"))
        self.assertEqual(lines['count'][0], 'ERROR')
        self.assertTrue(lines['count'][1].startswith('not judged: its premise does not hold (premise_past)'),
                        lines['count'])
        self.assertEqual(lines['workload'][0], 'ok')

    def test_past_no_without_a_trail_says_so(self):
        self.never_past()
        self.d.rm('work-trail.tsv')
        self.assertIn('; no work-trail.tsv', self.caught('premise_past', 'ERROR')['premise_past'][1])

    def test_an_overshoot_with_nothing_past_fails(self):
        """past no and an overshoot with the used under the bound: the count FAILED, exit 1, no premise line."""
        self.never_past()
        self.d.put('status-work.txt', status(2, count=dict(counted(188000000), cache_overshoot='4096',
                                                           cache_overshoot_max='4096')))
        v, rc, lines = self.verdicts()
        self.assertEqual((v['count'], rc), ('FAILED', 1), lines)
        self.assertNotIn('premise_past', v)

    def test_a_count_wrong_where_the_premise_failed_fails(self):
        """A most of 0 with a used above the bound: the count FAILED, whatever the premise says."""
        self.never_past()
        self.d.put('status-work.txt', status(2, count=dict(WORK, cache_overshoot='0', cache_overshoot_max='0')))
        v, rc, lines = self.verdicts()
        self.assertEqual((v['count'], v['premise_past'], rc), ('FAILED', 'ERROR', 1), lines)

    def test_past_no_and_past_after_the_last_read_is_judged(self):
        """The writer stopped asking before the status said past, and the status after the work says past: the
        premise held, the count judged (ok), no premise line."""
        self.never_past()
        self.d.put('status-work.txt', status(2, step2=True, count=WORK))
        self.d.put('end-status.txt', 'seconds 4\n' + status(2, count=END))
        v, rc, lines = self.verdicts()
        self.assertEqual((v['count'], rc), ('ok', 0), lines)
        self.assertNotIn('premise_past', v)

    def test_past_yes_is_judged_as_before(self):
        """A run that went past: the same lines with the trail as without it, and no premise line."""
        self.d.put('work.tsv', PAST_YES)
        before, rc0 = self.d.lines()
        self.d.put('work-trail.tsv', TRAIL)
        after, rc1 = self.d.lines()
        strip = lambda ls: {k: v for k, v in ls.items() if k != 'time'}  # noqa: E731
        self.assertEqual((strip(after), rc1), (strip(before), rc0))
        self.assertEqual((after['count'][0], rc1), ('ok', 0), after)
        self.assertNotIn('premise_past', after)

    def test_past_yes_with_a_most_of_0_keeps_its_words(self):
        """past yes and a most of 0 after the work (the status read later): the count's ERROR as it was."""
        self.d.put('work.tsv', PAST_YES)
        self.d.put('work-trail.tsv', TRAIL)
        self.d.put('status-work.txt', status(2, count=counted(1 << 20)))
        self.d.put('end-status.txt', 'seconds 4\n' + status(2, count=counted(1 << 20)))
        lines = self.caught('count', 'ERROR')
        self.assertTrue(lines['count'][1].startswith('the writer did not take the volume past its bound by the '
                                                     'count: after the work: used'), lines['count'])
        self.assertNotIn('premise_past', lines)

    def test_a_course_from_before_the_writer_asked(self):
        """work.tsv with no past: the count's ERROR as it was, no premise line."""
        self.d.put('status-work.txt', status(2, count=counted(1 << 20)))
        self.d.put('end-status.txt', 'seconds 4\n' + status(2, count=counted(1 << 20)))
        lines = self.caught('count', 'ERROR')
        self.assertTrue(lines['count'][1].startswith('the writer did not take'), lines['count'])
        self.assertNotIn('premise_past', lines)


class TheRigsOwn(Base):
    """What the rig did not do reads ERROR, not a verdict."""

    def test_wrote_too_little(self):
        self.d.put('work.tsv', f'written\t{M}\nrc\t0\nended\tyes\nseconds\t9\nstore\tdown\n')
        self.caught('workload', 'ERROR')

    def test_the_store_not_down_for_the_work(self):
        """A work.tsv with no store field (a course that left the store up, as before step 4), or one the check
        does not know: ERROR, the rig's, not a pass."""
        for store in ('', 'store\tup\n', 'store\tback\n', 'store\tback 3x\n'):
            self.d.put('work.tsv', f'written\t{2 * M + (4 << 20)}\nrc\t0\nended\tyes\nseconds\t41\n{store}')
            self.assertIn('object storage was down', self.caught('workload', 'ERROR')['workload'][1], store)

    def test_writes_held_stays_the_verdict_whatever_the_store(self):
        """A writer not ended at its limit is FAILED with or without the store's field: the check of the store
        does not come before the verdict."""
        for store in ('', 'store\tdown\n', 'store\tback 300\n'):
            self.d.put('work.tsv', f'written\t{M // 2}\nrc\t-\nended\tlimit\nseconds\t900\n{store}')
            self.assertIn('writes held', self.caught('workload')['workload'][1])

    def test_a_writer_stalled_with_the_store_down(self):
        """work.tsv's ended stalled (the store kept down until the writer reached its bytes and a status read
        showed the count, and UNDER_DOWN_S came first): the rig's ERROR on the workload's line, in its own
        words, not writes held and not premise_past; nothing after the work is judged."""
        for fn in ('status-work.txt', 'pool-status.txt', 'end-status.txt', 'sizes-a.txt', 'status-sizes.txt',
                   'sizes-b.txt'):
            self.d.rm(fn)
        for want_s, read_s, words in (
                ('-', '-', f'it did not reach its {2 * M} bytes in 600 s (UNDER_DOWN_S), 4194304 bytes'),
                ('319', '-', f'it reached its {2 * M} bytes 319 s after the store went down and no status read from '
                             f'there on showed the count in 600 s'),
                ('19', '20', f'it reached its {2 * M} bytes 19 s after the store went down, a status read showed the '
                             f'count 20 s in, and none said the volume past its bound in 600 s')):
            self.d.put('work.tsv', f'written\t4194304\nrc\t0\nended\tstalled\nseconds\t600\nstore\tdown\npast\t-\n'
                                   f'past_s\t-\nchecks\t0\nfiles\t1\nlive_files\t16\nwant\t{2 * M}\n'
                                   f'want_s\t{want_s}\nread_s\t{read_s}\n')
            v, rc, lines = self.verdicts()
            self.assertEqual((v['workload'], rc), ('ERROR', 2), lines)
            self.assertIn('the writer stalled with the store down: ' + words, lines['workload'][1])
            # The course reads the bytes once the writer has stopped, not at the stall: the line says so.
            self.assertIn(', 4194304 bytes written by the time it stopped;', lines['workload'][1])
            self.assertIn('not premise_past', lines['workload'][1])
            self.assertNotIn('writes held', lines['workload'][1])
            for key in ('premise_past', 'count', 'pool_clean', 'rig_error'):
                self.assertNotIn(key, v)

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
        for label in ('clunder', 'clat', 'crunder', 'crat', 'clagain', 'clother', 'clnone', 'clextra'):
            self.d.skip(label)
        for fn in ('start-1.txt', 'start-2.txt'):
            self.d.rm(fn)
        v, rc, lines = self.verdicts()
        self.assertEqual(rc, 1, lines)
        self.assertEqual((v['refused_crprobe'], v['refused_clprobe']), ('FAILED', 'FAILED'))
        for k in ('refused_clunder', 'made_clat', 'refused_crunder', 'made_crat', 'again_clagain',
                  'refused_clother', 'refused_clextra', 'start_1'):
            self.assertEqual(v[k], 'INFO', (k, lines))

    def test_a_skipped_run_with_words_is_the_rigs(self):
        self.d.skip('crunder')
        lines = self.caught('refused_crunder', 'INFO')
        self.assertEqual(lines['refused_crunder'][0], 'INFO')

    def test_no_work_is_the_rigs(self):
        """Serve 2 came ready and there is no work.tsv: ERROR, not a pass (the review of #244)."""
        self.d.rm('work.tsv')
        v, rc, lines = self.verdicts()
        self.assertEqual((v['workload'], rc), ('ERROR', 2), lines)

    def test_no_start_is_the_rigs(self):
        """The volume made at the least is there and a start-K.txt is missing: ERROR, not a pass."""
        for k in (1, 2):
            with self.subTest(k=k):
                d = Dir()
                try:
                    d.rm(f'start-{k}.txt')
                    lines, rc = d.lines()
                    self.assertEqual((lines[f'start_{k}'][0], rc), ('ERROR', 2), lines)
                finally:
                    d.close()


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
            d.put('status-2.txt', status(2, cache_under_floor='0'))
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
