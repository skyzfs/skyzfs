#!/usr/bin/env python3
"""Tests of the course crebase's check and its control's
(cache_rebase_check.py): a course directory made here as
cache-rebase-record.sh leaves it, from a daemon and an agent whose rebase
works as M3.8 Q8 built it, reads every line as EXPECTED says; each pin is
then shown to catch a fault planted in what the daemon or the agent did
(the controls the binaries do not offer among them: the punch skipped,
the mark kept after an advance, the agent passing skyzfsd's 5 straight
through), each premise not met is ERROR and not a verdict, a file the
course did not leave is ERROR, and the control reads WAITING or ERROR as
it should. The present map's header reader is held against pages built
here as present.rs writes them. No kernel, no daemon.

Run: python3 tests/kernel/test_cache_rebase_check.py
"""
import io
import os
import shutil
import struct
import sys
import tempfile
import unittest
from contextlib import redirect_stdout

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import cache_check as cc  # noqa: E402
import cache_rebase_check as rc  # noqa: E402

MIB = 1 << 20
SIZE = 8 * MIB
CHUNKS = SIZE // MIB


def h(n):
    """A commit whose first 16 hex digits (what a reason names) differ from every other's."""
    return f'{n:016x}' * 4


H0, HA, HA2, HB2, C1, C2, CE1, D1, DK, H1, CE2 = (h(0x100 + i) for i in range(11))
# Case D: the head node B commits before each kill, and C's base before it.
KH = tuple(h(0x200 + i) for i in range(len(rc.KILLS)))
KB = tuple(h(0x300 + i) for i in range(len(rc.KILLS)))
SLOTS_FULL = {'slots': 8, 'slots_used': 8, 'present_blocks': 2048}
SLOTS_EMPTY = {'slots': 8, 'slots_used': 0, 'present_blocks': 0}
DK_FILES = {'copies.img': 'f6', 'intent.map': '17', 'volume': '28'}
STATE = '3c' * 16
TOKEN = '7e' * 16
LEASE = ('runner:abc', '4', '1765000000000')
POOL_GUID = '1234567890'
ALT_GUID = POOL_GUID


def status(**kv):
    return ''.join(f'{k} {v}\n' for k, v in kv.items())


def read_of(seed):
    return ''.join(f'C\t{i}\t{(seed * 1000 + i):064x}\t0\n' for i in range(CHUNKS)) + f'end\t{SIZE}\tok\n'


def header(**kv):
    want = {'version': '3', 'seq': '7', 'mark': 'none', 'base': H0, 'pending': 'no', 'approved_head': 'none',
            'approved_row': 'none', 'approved_commit': 'none', 'approved_token': 'none', 'versions': '3,3,3'}
    want.update(kv)
    return ''.join(f'{k} {v}\n' for k, v in want.items())


def row(head, state=STATE, n=4, g=50, commit=None, token=TOKEN, lease=None):
    t = f'head\t{head}\t9\nrow\t{state}\t{n}\t{g}\nrow_commit\t{commit or head}\nrow_token\t{token}\n'
    return t + (f'lease\t{lease[0]}\t{lease[1]}\t{lease[2]}\n' if lease else 'lease\tnone\n')


def log(*chain):
    """chain from head down: (commit, parent)."""
    return ''.join(f'commit\t{c}\t{p or "none"}\t{40 + i}\t1\n' for i, (c, p) in enumerate(chain))


class Course:
    """A course's DIR as cache-rebase-record.sh leaves it after a daemon and an agent whose rebase works."""

    def __init__(self, name='crebase'):
        self.name = name
        self.kind = rc.COURSES[name]
        self.rdir = tempfile.mkdtemp()
        self.r = os.path.join(self.rdir, 'r')
        os.makedirs(self.r)
        w = self.w
        w('kind.txt', self.kind + '\n')
        w('verdicts.tsv', '')
        w('plant.txt', ''.join(f'missing {p}\n' for p in rc.CONTROLS))
        if self.kind == 'planted':
            return
        w('fs-ext4.txt', 'ext4 /dev/loop3 rw,relatime\n')
        w('fs-xfs.txt', 'xfs /dev/loop4 rw,relatime\n')
        w('fs-size.tsv', 'dirty_data_max\t1646960640\nreserve_mb\t4712\nfs_mb\t7784\n')
        for label, (code, words, ran) in rc.REFUSALS.items():
            self.refusal(label, code, words, ran)
        # 1: at rest, head the base; the agent's publishes.
        w('rest-1.txt', 'seconds 3\n' + status(upload_state='idle', cuts_held=0, uploaded=3))
        w('rest-1-row.txt', row(H0))
        w('header-rest-1.tsv', header())
        w('ag1-publish.rc', '0\n')
        w('ag1-record.txt', f'enrolled skzcut pool_guid={POOL_GUID} leaf_guid=987\n')
        w('ag2-publish.rc', '7\n')
        w('ag2-record.txt', f'enrolled skzcut pool_guid={POOL_GUID} leaf_guid=987\npublish crb2 phase=begun\n')
        # A: node B commits, the stop.
        # Serve 2's import committed a cut first: C's base at the stop is H1, past rest-1's H0.
        w('a-row.txt', row(H1, g=60))
        self.moved('a', HA)
        self.wait('a', 4, upload_state='no_descent', upload_eviction='stopped', cuts_held=1,
                  upload_why=f'cut 2 waits: head {HA[:16]} not from base {H1[:16]}, pending none',
                  upload='stopped: head moved; the way out is `skyzfsd rebase` (or `skyzfs-agent rebase`)')
        w('b-lock-held.txt', 'held\n')
        w('b-unreadable-set.txt.rc', '0\n')
        w('b_dry_run.out', f'head {HA}\nhead_parent {H1}\nbase {H1}\npending none\nrow {STATE}:4:50\nlease '
                           f'holder={LEASE[0]} epoch={LEASE[1]} expires_unix_ms={LEASE[2]}\nheld_copies_bytes 4194304\n'
                           f'present_bytes 8388608\napprove skyzfsd rebase --dir /v --run-dir /r --discard-local '
                           f'--pool-exported --onto {HA} --yes\n')
        # C (a) and (b).
        self.case('a', HA, HA2, 'ext4', agent=True,
                  approved_row=(rc.FOREIGN_STATE, 1, 1060, HA, rc.FOREIGN_TOKEN))
        w('b-rolled.txt', f'head\t{H0}\n')
        w('b-rolled.txt.rc', '0\n')
        self.case('b', H0, HB2, 'xfs', agent=False, approved_row=(STATE, 9, 90, HA2, TOKEN))
        # C (c).
        self.moved('c1', C1)
        self.moved('c2', C2)
        w('c_rebase.rc', '0\n')
        w('c_rebase.out', f'rebased onto {C1}: discarded 0 bytes of held cuts\' copies and 0 present bytes\n')
        self.wait('c', 3, upload_state='no_descent', upload_eviction='stopped', uploaded=0,
                  upload_why=f'no cut held: head {C2[:16]} not from base {C1[:16]}, pending none')
        w('c_dry.rc', '2\n')
        w('c_dry.out', f'head {C2}\nlease holder={LEASE[0]} epoch={LEASE[1]} expires_unix_ms={LEASE[2]}\n')
        w('c-lease-row.txt', row(C2, lease=LEASE))
        w('c_rebase2.rc', '0\n')
        # C (e).
        w('e-kill.tsv', 'status\t137\nhow\thook\n')
        w('serve-7.log', f'{rc.HOOK_LINE} swap:1\n')
        w('e-row.txt', row(CE1))
        w('e-log.txt', log((CE1, C2), (C2, C1), (C1, HB2)))
        w('header-e-before.tsv', header(version=4, mark='rebased', pending='yes', approved_head=C2, base=C2,
                                        approved_row=f'{STATE}:4:50', approved_commit=C2, approved_token=TOKEN))
        self.wait('e', 2, upload_bases_advanced=1, upload_eviction='allowed', upload_found_committed=1,
                  upload_state='idle')
        # Serve 8 advanced to CE1, then committed a cut of its own (run 49071575213): head CE2.
        w('e-end-row.txt', row(CE2))
        w('header-e-end.tsv', header(base=CE2, versions='3,4,4'))
        # D: a kill at each point, the start, other --onto, the re-run, 12.
        self.kills()
        # C (d).
        self.moved('d1', D1)
        w('d_rebase.rc', '0\n')
        w('d-snap.txt.rc', '0\n')
        w('d-kill.tsv', 'status\t137\nhow\thook\n')
        w('serve-9.log', f'{rc.HOOK_LINE} swap:1\n')
        w('d-killed-row.txt', row(DK))
        w('d-rolled.txt', f'head\t{D1}\n')
        w('d-rolled.txt.rc', '0\n')
        self.wait('d', 5, upload_checked='head_moved', uploaded=0, upload_mismatches=1, upload_found_committed=1)
        w('d-end-status.txt', status(upload_checked='head_moved', uploaded=0))
        w('d-row-after.txt', row(D1, commit=DK))
        # The end.
        w('detach-10.rc', '6\n')
        w('z-list.txt', f'skzrb\t{ALT_GUID}\n')
        w('z-status-P.txt', '  pool: skzrb\n state: ONLINE\n')
        w('z-status-Pg.txt', '  pool: skzrb\n')
        w('z-state.txt', 'SUSPENDED\n')

    def w(self, fn, text):
        with open(os.path.join(self.r, fn), 'w') as fh:
            fh.write(text)

    def drop(self, fn):
        os.remove(os.path.join(self.r, fn))

    def sums(self, label, **changed):
        files = {'home.img': 'a1', 'present.map': 'b2', 'remote': 'c3', 'lock': 'd4', 'volume.start': 'e5'}
        files.update(changed)
        self.w(f'{label}.sha256', ''.join(f'{(v * 32)[:64]}  {k}\n' for k, v in sorted(files.items()) if v))

    def refusal(self, label, code, words, ran):
        self.w(f'{label}.rc', f'{code}\n')
        err = words
        if ran:
            err = f'skyzfsd: rebase: a daemon holds this volume\n{words}'
        elif label == 'b_agent_imported':
            err = f'skyzfs-agent: rebase: {words}(GUID {POOL_GUID}): it is named skzcut, it has the enrolled pool GUID'
        elif label == 'b_agent_guid':
            err = (f'skyzfs-agent: rebase: the volume\'s pool is imported: {words}(GUID {ALT_GUID}): it has the '
                   f'enrolled pool GUID {POOL_GUID}, it has /dev/ublkb0 as a vdev')
        elif label == 'b_agent_suspended':
            err = 'skyzfs-agent: rebase: the imported pools could not be read (limit). Nothing was done'
        self.w(f'{label}.err', err + '\n')
        if label != 'b_dry_run':
            self.w(f'{label}.out', '')
        for k in ('pre0', 'pre', 'post'):
            self.sums(f'{label}-{k}')

    def resum(self, out, label=None, **changed):
        """OUT.sha256 as LABEL.sha256 (OUT's own by default), with CHANGED (None: the file gone)."""
        with open(os.path.join(self.r, f'{label or out}.sha256')) as fh:
            files = {k: v[:2] for k, v in cc.read_sums(fh.read()).items()}
        files.update(changed)
        self.sums(out, **files)

    def kills(self):
        """Case D as a daemon whose steps are inplace/rebase.rs's leaves it."""
        w = self.w
        for i, p in enumerate(rc.KILLS):
            lab, hp, ob = f'dk_{p}', KH[i], KB[i]
            self.moved(lab, hp)
            w(f'{lab}-row.txt', row(ob))
            w(f'{lab}-approved-row.txt', row(hp, commit=ob))
            # The serve in the stop advances no base: after the last point's
            # re-run the map is still version 4, marked rebased onto ob (run
            # 49088469044); before record (after C (e)) and map (after serve
            # 20's advance) it is version 3.
            if p in ('record', 'map'):
                w(f'header-{lab}-pre.tsv', header(base=ob, **SLOTS_FULL))
            else:
                w(f'header-{lab}-pre.tsv', self.kill_header('rebased', ob, ob, ob, empty=False))
            w(f'alloc-{lab}-pre.tsv', f'fstype\txfs\nallocated\t{SIZE}\nlength\t{SIZE}\n')
            self.kill_state(p, hp, ob)
            w(f'{lab}_kill.rc', '137\n')
            w(f'{lab}_kill.err', f'skyzfsd: test hook --kill-at-rebase: killed {p}\n')
            w(f'{lab}_kill.out', '')
            if p != 'removed':
                for label in (f'{lab}_start', 'dk_begun_header') if p == 'begun' else (f'{lab}_start',):
                    w(f'{label}-dev-pre.txt', '')
                    w(f'{label}-dev-post.txt', '')
                w(f'{lab}_rerun.rc', '0\n')
                w(f'{lab}_rerun.out', f'rebased onto {hp}: discarded 0 bytes of held cuts\' copies and {SIZE} present '
                                      'bytes\n')
                w(f'{lab}_rerun.err', '')
                # The re-run's directory: it ran each step again, R3's new
                # start token included (run 49088469044: a new token at
                # every point).
                self.resum(f'{lab}_rerun-pre0', label=f'{lab}_kill-post')
                self.resum(f'{lab}_rerun-pre', label=f'{lab}_kill-post')
                self.resum(f'{lab}_rerun-post', label=f'{lab}_kill-post',
                           **{'rebase.record': None, 'copies.img': None, 'volume.start': '0e',
                              'present.map': 'a9', 'home.img': '91'})
                w(f'header-{lab}-end.tsv', self.kill_header('rebased', hp, hp, ob, empty=True))
                w(f'alloc-{lab}-end.tsv', f'fstype\txfs\nallocated\t0\nlength\t{SIZE}\n')
                w(f'files-{lab}-end.txt', 'home.img\nintent.map\nlock\npresent.map\nremote\nvolume\nvolume.start\n')
        w('dk_begun_header-aside.txt', 'moved\n')
        # The start after the slots' re-run (serve 20).
        w('dk-start.txt', status(cuts_held=0, writes=0, cache_used_image=640 * 4096, cache_present_blocks=640,
                                 cache_filled=640, cache_slots_used=6, cache_fetches=10, upload_eviction='not_told'))
        w('dk-read.tsv', read_of(3))
        w('dk-read.rc', '0\n')
        w('dk-head.tsv', read_of(3))
        w('dk-head.rc', '0\n')
        w(f'dk_{rc.START_AFTER}-warm.tsv', read_of(4))
        w(f'dk_{rc.START_AFTER}-warm.rc', '0\n')
        self.wait('dk-first', 5, uploaded=1, uploaded_whole=1, upload_rule='whole', upload_mismatches=0,
                  upload_checked='matched', upload_state='idle', upload_why='-')

    def kill_header(self, mark, base, approved, ob, empty):
        kv = SLOTS_EMPTY if empty else SLOTS_FULL
        if mark == 'none':
            return header(base=base, **kv)
        return header(version=4, mark=mark, base=base, approved_head=approved, approved_row=f'{STATE}:4:50',
                      approved_commit=ob, approved_token=TOKEN, versions='4,3,3', **kv)

    def kill_state(self, p, hp, ob):
        """The files after the kill at P: each step up to P done."""
        at, i = rc.KILLS.index(p), rc.KILLS.index
        pre = dict(DK_FILES)
        post = dict(pre)
        if at < i('removed'):
            post['rebase.record'] = '0d'
        if at >= i('begun'):
            post['present.map'] = '9b'
        if at >= i('token'):
            post['volume.start'], post['copies.img'] = '9e', None
        if at >= i('punch'):
            post['home.img'] = '91'
        lab = f'dk_{p}'
        self.sums(f'{lab}_kill-pre0', **pre)
        self.sums(f'{lab}_kill-pre', **pre)
        self.sums(f'{lab}_kill-post', **post)
        mark = 'none' if at < i('begun') else 'begun' if at < i('map') else 'rebased'
        base = ob if at < i('map') else hp
        if mark == 'none':
            # R1 writes no map: the header as it was before the kill.
            with open(os.path.join(self.r, f'header-{lab}-pre.tsv')) as fh:
                self.w(f'header-{lab}-kill.tsv', fh.read())
        else:
            self.w(f'header-{lab}-kill.tsv', self.kill_header(mark, base, hp, ob, empty=at >= i('slots')))
        allocated = SIZE if at < i('punch') else 0
        self.w(f'alloc-{lab}-kill.tsv', f'fstype\txfs\nallocated\t{allocated}\nlength\t{SIZE}\n')

    def moved(self, label, head):
        self.w(f'{label}-moved.rc', '0\n')
        self.w(f'{label}-moved.txt', f'head\t{head}\n')

    def wait(self, label, seconds, **st):
        self.w(f'{label}-wait.tsv', f'seconds\t{seconds}\nlimit\t90\n')
        self.w(f'{label}-status.txt', status(**st))

    def case(self, x, approved, end, fs, agent, approved_row):
        w = self.w
        st, n, g, commit, token = approved_row
        w(f'{x}-approved-row.txt', row(approved, state=st, n=n, g=g, commit=commit, token=token))
        w(f'{x}_rebase.rc', '0\n')
        w(f'{x}_rebase.out', f'rebased onto {approved}: discarded 4194304 bytes of held cuts\' copies and 8388608 '
                             'present bytes\n')
        w(f'{x}_rebase.err', 'skyzfs-agent: rebase: skyzfsd rebase exited with status 0 (agent exit 0)\n'
          if agent else '')
        w(f'files-{x}-after.txt', 'home.img\nlock\npresent.map\nremote\nvolume.start\n')
        w(f'header-{x}-after.tsv', header(version=4, mark='rebased', base=approved, approved_head=approved,
                                          approved_row=f'{st}:{n}:{g}', approved_commit=commit,
                                          approved_token=token, versions='4,3,3'))
        w(f'alloc-{x}-before.tsv', f'fstype\t{fs}\nallocated\t{12 * MIB}\nlength\t{SIZE}\n')
        w(f'alloc-{x}-after.tsv', f'fstype\t{fs}\nallocated\t4096\nlength\t{SIZE}\n')
        # udev's probe as the device is added: 640 blocks fetched before the first status (run 49071575213).
        w(f'{x}-start.txt', status(cuts_held=0, writes=0, cache_used_image=640 * 4096, cache_present_blocks=640,
                                   cache_filled=640, cache_slots_used=6, cache_fetches=10, upload_eviction='not_told'))
        w(f'{x}-read.tsv', read_of(1))
        w(f'{x}-read.rc', '0\n')
        w(f'{x}-head.tsv', read_of(1))
        w(f'{x}-head.rc', '0\n')
        w(f'{x}-stop-read.tsv', read_of(2))
        w(f'{x}-stop-read.rc', '0\n')
        self.wait(f'{x}-first', 6, uploaded=1, uploaded_whole=1, upload_rule='whole', upload_mismatches=0,
                  upload_checked='matched', upload_state='idle', upload_why='-')
        w(f'{x}-log.txt', log((end, approved), (approved, H0 if approved != H0 else None)))
        w(f'{x}-log.txt.rc', '0\n')
        w(f'{x}-end-row.txt', row(end))
        end_status = status(upload_state='idle', cuts_held=0, upload_bases_advanced=2, upload_eviction='allowed',
                            upload_mismatches=0)
        w(f'{x}-end.txt', 'seconds 2\n' + end_status)
        w(f'header-{x}-end.tsv', header(base=end, versions='3,4,3'))

    def lines(self):
        rep = cc.Report(self.name)
        try:
            with redirect_stdout(io.StringIO()):
                rc.judge(self.name, self.rdir, SIZE, rep)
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
    name = 'crebase'

    def setUp(self):
        self.c = Course(self.name)

    def tearDown(self):
        self.c.done()

    def got(self):
        lines, r = self.c.lines()
        return {k: v for k, (v, _) in lines.items()}, r, lines

    def assertPin(self, key, want, code=None):
        got, r, lines = self.got()
        self.assertEqual(got.get(key), want, f'{key}: {lines.get(key)}')
        if code is not None:
            self.assertEqual(r, code, lines)
        return lines


class Good(Base):
    def test_every_line_as_expected(self):
        got, r, lines = self.got()
        for k, want in rc.EXPECTED:
            self.assertEqual(got.get(k), want, f'{k}: {lines.get(k)}')
        self.assertEqual(r, 0, lines)
        self.assertEqual(set(got), {k for k, _ in rc.EXPECTED})

    def test_the_lines_come_in_expecteds_order(self):
        _, _, lines = self.got()
        self.assertEqual(list(lines), [k for k, _ in rc.EXPECTED])

    def test_the_figures_are_the_rigs(self):
        with open(os.path.join(HERE, 'cache-rebase-record.sh')) as fh:
            sh = fh.read()
        self.assertIn(f'RB_ALT_POOL={rc.ALT_POOL}\n', sh)
        self.assertIn(f'RB_FOREIGN_TOKEN={rc.FOREIGN_TOKEN}\n', sh)
        with open(os.path.join(HERE, 'cache-record.sh')) as fh:
            self.assertIn(f'CACHE_FOREIGN_STATE={rc.FOREIGN_STATE}', fh.read())
        planned = sh.split('RB_PLANNED="', 1)[1].split('"', 1)[0].split()
        self.assertEqual(sorted(p.split(':', 1)[1] for p in planned), sorted(rc.CONTROLS))


class Refusals(Base):
    """Each refusal against a wrong exit, missing words, a changed directory, a directory not at rest."""

    def test_a_wrong_exit_fails_each(self):
        for label, (code, _, _) in rc.REFUSALS.items():
            with self.subTest(label):
                self.c.w(f'{label}.rc', f'{0 if code else 1}\n')
                self.assertPin(label, 'FAILED', 1)
                self.c.w(f'{label}.rc', f'{code}\n')

    def test_a_changed_directory_fails_each(self):
        for label in rc.REFUSALS:
            with self.subTest(label):
                self.c.sums(f'{label}-post', **{'present.map': 'ee'})
                self.assertPin(label, 'FAILED', 1)
                self.c.sums(f'{label}-post')

    def test_a_new_file_fails(self):
        self.c.sums('b_serving-post', **{'rebase.record': 'ff'})
        self.assertPin('b_serving', 'FAILED', 1)

    def test_missing_words_fail(self):
        self.c.w('b_waiting.err', 'skyzfsd: rebase: something else\n')
        self.assertPin('b_waiting', 'FAILED', 1)

    def test_not_ended_in_the_limit_fails(self):
        self.c.w('b_agent_suspended.rc', '124\n')
        lines = self.assertPin('b_agent_suspended', 'FAILED', 1)
        self.assertIn('not ended in its limit', lines['b_agent_suspended'][1])

    def test_not_at_rest_is_not_reached(self):
        self.c.sums('b_lock-pre0', **{'home.img': '99'})
        self.c.sums('b_lock-post', **{'home.img': '77'})
        self.assertPin('b_lock', 'ERROR', 2)

    def test_a_missing_read_is_not_reached(self):
        self.c.drop('b_onto-pre.sha256')
        self.assertPin('b_onto', 'ERROR', 2)

    def test_a_refusal_not_run_is_not_reached(self):
        self.c.drop('b_deleted.rc')
        self.assertPin('b_deleted', 'ERROR', 2)

    def test_the_agent_running_skyzfsd_before_its_own_check_fails(self):
        """Under way, imported: the agent must refuse before skyzfsd."""
        for label in ('b_agent_under_way', 'b_agent_imported', 'b_agent_guid', 'b_agent_suspended'):
            with self.subTest(label):
                code, words, _ = rc.REFUSALS[label]
                self.c.w(f'{label}.err', f'{words}\nskyzfs-agent: rebase: skyzfsd rebase exited with status 5 '
                                         f'(agent exit {code})\n')
                self.assertPin(label, 'FAILED', 1)
                self.c.refusal(label, *rc.REFUSALS[label])

    def test_control_agent_passing_5_through(self):
        """The planted rebase-pass-held: the agent exits with skyzfsd's 5."""
        self.c.w('b_agent_held.rc', '5\n')
        self.c.w('b_agent_held.err', 'skyzfsd: rebase: a daemon holds this volume\n'
                                     'skyzfs-agent: rebase: skyzfsd rebase exited with status 5 (agent exit 5)\n')
        for pin in rc.CONTROLS['rebase-pass-held']:
            self.assertPin(pin, 'FAILED', 1)

    def test_the_agent_not_printing_skyzfsds_status_fails(self):
        self.c.w('b_agent_held.err', 'skyzfs-agent: rebase: refused\n')
        self.assertPin('b_agent_held', 'FAILED', 1)

    def test_the_guid_match_must_name_the_enrolled_guid(self):
        self.c.w('b_agent_guid.err', "skyzfs-agent: rebase: the volume's pool is imported: pool skzrb (GUID 5): it "
                                     'has /dev/ublkb0 as a vdev\n')
        self.assertPin('b_agent_guid', 'FAILED', 1)

    def test_the_end_refusals_need_the_device_held(self):
        self.c.w('detach-10.rc', '0\n')
        got, r, _ = self.got()
        self.assertEqual(got['bz_detach'], 'ERROR')
        for k in ('b_deleted', 'b_no_flag', 'b_agent_guid'):
            self.assertEqual(got[k], 'ERROR', k)
        self.assertEqual(r, 2)

    def test_a_pool_not_suspended_is_not_reached(self):
        self.c.w('z-state.txt', 'ONLINE\n')
        got, r, _ = self.got()
        self.assertEqual((got['bz_suspended'], got['b_agent_suspended'], r), ('ERROR', 'ERROR', 2))

    def test_the_lock_not_taken_is_not_reached(self):
        self.c.w('b-lock-held.txt', 'not taken\n')
        self.assertPin('b_lock', 'ERROR', 2)


class Stop(Base):
    def test_no_no_descent_fails(self):
        self.c.w('a-wait.tsv', 'seconds\tnone\nlimit\t90\n')
        self.assertPin('a_stop', 'FAILED', 1)

    def test_eviction_not_stopped_fails(self):
        self.c.w('a-status.txt', status(upload_state='no_descent', upload_eviction='allowed', cuts_held=1))
        self.assertPin('a_stop', 'FAILED', 1)

    def test_a_reason_without_the_hashes_fails(self):
        self.c.w('a-status.txt', status(upload_state='no_descent', upload_eviction='stopped', cuts_held=1,
                                        upload_why='cut 2 waits', upload='the way out is `skyzfsd rebase`'))
        self.assertPin('a_why', 'FAILED', 1)

    def test_a_text_without_the_way_out_fails(self):
        self.c.w('a-status.txt', status(upload_state='no_descent', upload_eviction='stopped', cuts_held=1,
                                        upload_why=f'cut 2 waits: head {HA[:16]} not from base {H0[:16]}',
                                        upload='stopped'))
        self.assertPin('a_text', 'FAILED', 1)

    def test_the_dry_run_must_say_node_bs_head(self):
        self.c.w('b_dry_run.out', f'head {C1}\nbase {H0}\nheld_copies_bytes 1\napprove x --onto {C1} --yes\n')
        self.assertPin('b_dry_run', 'FAILED', 1)

    def test_the_dry_run_must_say_held_bytes(self):
        self.c.w('b_dry_run.out', f'head {HA}\nbase {H0}\nheld_copies_bytes 0\napprove x --onto {HA} --yes\n')
        self.assertPin('b_dry_run', 'FAILED', 1)

    def test_the_base_at_rest_before_serve_2_is_not_cs_base_at_the_stop(self):
        """The reason and the dry run name the base the guarded commit read (a-row.txt), not rest-1's."""
        self.c.w('a-status.txt', status(upload_state='no_descent', upload_eviction='stopped', cuts_held=1,
                                        upload_why=f'cut 2 waits: head {HA[:16]} not from base {H0[:16]}',
                                        upload='the way out is `skyzfsd rebase`'))
        self.assertPin('a_why', 'FAILED', 1)

    def test_a_commit_between_node_bs_head_and_row_reads(self):
        """Astra's P2 (r4902658966): `nodeb row` reads head (H0) and then the row, which C's commit in between
        made name H1; the move held to that row, so C's base is H1. The old check took head and read FAILED."""
        self.c.w('a-row.txt', row(H0, g=60, commit=H1))
        got, r, lines = self.got()
        self.assertEqual((got['a_moved'], got['a_why'], got['b_dry_run'], r), ('ok', 'ok', 'ok', 0), lines)

    def test_the_dry_runs_base_must_be_cs_at_the_stop(self):
        self.c.w('b_dry_run.out', f'head {HA}\nbase {H0}\nheld_copies_bytes 1\napprove x --onto {HA} --yes\n')
        self.assertPin('b_dry_run', 'FAILED', 1)

    def test_no_row_before_the_commit_is_not_reached(self):
        self.c.drop('a-row.txt')
        got, r, _ = self.got()
        self.assertEqual((got['a_moved'], got['a_why'], got['b_dry_run'], r), ('ERROR', 'ERROR', 'ERROR', 2))

    def test_head_not_moved_is_not_reached(self):
        self.c.w('a-moved.rc', '6\n')
        got, r, _ = self.got()
        self.assertEqual((got['a_moved'], got['a_why'], r), ('ERROR', 'ERROR', 2))


class Discard(Base):
    """C (a) and (b): each pin against a fault in the discard or the start after it."""

    def each(self, fn):
        for x in 'ab':
            with self.subTest(x):
                self.tearDown()
                self.setUp()
                fn(x)

    def test_a_failed_rebase_fails(self):
        def f(x):
            self.c.w(f'{x}_rebase.rc', '1\n')
            self.assertPin(f'c{x}_rebased', 'FAILED', 1)
        self.each(f)

    def test_the_agents_exit_must_be_skyzfsds_0(self):
        self.c.w('a_rebase.err', '')
        self.assertPin('ca_rebased', 'FAILED', 1)

    def test_the_record_left_fails(self):
        def f(x):
            self.c.w(f'files-{x}-after.txt', 'home.img\nrebase.record\n')
            self.assertPin(f'c{x}_dropped', 'FAILED', 1)
        self.each(f)

    def test_held_copies_left_fail(self):
        self.c.w('files-b-after.txt', 'copies.img\nhome.img\n')
        self.assertPin('cb_dropped', 'FAILED', 1)

    def test_the_header_not_rebased_fails(self):
        def f(x):
            appr = HA if x == 'a' else H0
            self.c.w(f'header-{x}-after.tsv', header(version=4, mark='begun', base=appr, approved_head=appr))
            self.assertPin(f'c{x}_header_rebased', 'FAILED', 1)
        self.each(f)

    def test_the_approved_row_not_kept_fails(self):
        """Astra's third finding: the row approved at --yes must be in the v4 header, cut, commit and token."""
        for x, approved in (('a', HA), ('b', H0)):
            for change in ({'approved_row': 'none', 'approved_commit': 'none', 'approved_token': 'none'},
                           {'approved_commit': h(0x555)}, {'approved_token': '00' * 16}):
                with self.subTest(x=x, change=change):
                    good = os.path.join(self.c.r, f'header-{x}-after.tsv')
                    with open(good) as fh:
                        keep = fh.read()
                    hd = cc.read_status(keep)
                    hd.update(change)
                    self.c.w(f'header-{x}-after.tsv', ''.join(f'{k} {v}\n' for k, v in hd.items()))
                    self.assertPin(f'c{x}_header_rebased', 'FAILED', 1)
                    self.c.w(f'header-{x}-after.tsv', keep)

    def test_no_approved_row_read_is_not_reached(self):
        self.c.drop('b-approved-row.txt')
        self.assertPin('cb_header_rebased', 'ERROR', 2)

    def test_the_old_base_kept_fails(self):
        self.c.w('header-a-after.tsv', header(version=4, mark='rebased', base=H0, approved_head=HA))
        self.assertPin('ca_header_rebased', 'FAILED', 1)

    def test_an_unreadable_map_fails(self):
        self.c.w('header-b-after.tsv', 'error no whole copy of the header\n')
        self.assertPin('cb_header_rebased', 'FAILED', 1)

    def test_control_punch_skipped(self):
        """The planted rebase-no-punch: the image's blocks still allocated after the discard."""
        for x in 'ab':
            self.c.w(f'alloc-{x}-after.tsv', f'fstype\t{"ext4" if x == "a" else "xfs"}\nallocated\t{12 * MIB}\n'
                                             f'length\t{SIZE}\n')
        got, r, _ = self.got()
        for pin in rc.CONTROLS['rebase-no-punch']:
            self.assertEqual(got[pin], 'FAILED', pin)
        self.assertEqual(r, 1)

    def test_nothing_to_punch_is_not_reached(self):
        self.c.w('alloc-a-before.tsv', f'fstype\text4\nallocated\t{MIB}\nlength\t{SIZE}\n')
        self.assertPin('ca_punched', 'ERROR', 2)

    def test_the_wrong_file_system_is_not_reached(self):
        self.c.w('alloc-b-after.tsv', f'fstype\text4\nallocated\t0\nlength\t{SIZE}\n')
        self.assertPin('cb_punched', 'ERROR', 2)

    def test_used_at_the_start_fails(self):
        """A block present that this serve did not fetch is the dropped history kept."""
        def f(x):
            self.c.w(f'{x}-start.txt', status(cuts_held=0, writes=0, cache_used_image=641 * 4096,
                                              cache_present_blocks=641, cache_filled=640, cache_slots_used=6))
            self.assertPin(f'c{x}_used_zero', 'FAILED', 1)
        self.each(f)

    def test_image_bytes_past_the_present_blocks_fail(self):
        self.c.w('a-start.txt', status(cuts_held=0, writes=0, cache_used_image=MIB * 64, cache_present_blocks=640,
                                       cache_filled=640, cache_slots_used=6))
        self.assertPin('ca_used_zero', 'FAILED', 1)

    def test_a_chunk_present_in_part_counts_its_256_kib(self):
        """Astra's P3 (r4902766599): a 64 KiB read-ahead leaves one chunk with 16 blocks, counted 256 KiB
        (present.rs slot_count). The old pin (used == present x 4096) read FAILED on this correct daemon."""
        self.c.w('a-start.txt', status(cuts_held=0, writes=0, cache_used_image=256 << 10, cache_present_blocks=16,
                                       cache_filled=16, cache_slots_used=1))
        self.assertPin('ca_used_zero', 'ok', 0)

    def test_bytes_under_the_slots_minimum_fail(self):
        self.c.w('a-start.txt', status(cuts_held=0, writes=0, cache_used_image=16 * 4096, cache_present_blocks=16,
                                       cache_filled=16, cache_slots_used=1))
        self.assertPin('ca_used_zero', 'FAILED', 1)

    def test_a_chunk_counted_twice_fails(self):
        """Codex's P3 (r4903110300): one slot with 64 blocks counts exactly 256 KiB. A daemon that charges
        the chunk twice (its bytes plus the minimum, 512 KiB) gave the old upper bound, the sum, and passed."""
        self.c.w('a-start.txt', status(cuts_held=0, writes=0, cache_used_image=2 * (256 << 10),
                                       cache_present_blocks=64, cache_filled=64, cache_slots_used=1))
        self.assertPin('ca_used_zero', 'FAILED', 1)

    def test_no_slots_count_is_not_reached(self):
        self.c.w('b-start.txt', status(cuts_held=0, writes=0, cache_used_image=0, cache_present_blocks=0,
                                       cache_filled=0))
        self.assertPin('cb_used_zero', 'ERROR', 2)

    def test_a_cut_held_at_the_start_fails(self):
        self.c.w('b-start.txt', status(cuts_held=1, writes=0, cache_used_image=0, cache_present_blocks=0,
                                       cache_filled=0, cache_slots_used=0))
        self.assertPin('cb_used_zero', 'FAILED', 1)

    def test_a_write_before_the_first_status_is_not_reached(self):
        self.c.w('a-start.txt', status(cuts_held=0, writes=3, cache_used_image=0, cache_present_blocks=0,
                                       cache_filled=0))
        self.assertPin('ca_used_zero', 'ERROR', 2)

    def test_a_block_of_the_dropped_history_fails(self):
        def f(x):
            t = read_of(1).replace(f'C\t3\t{(1000 + 3):064x}', f'C\t3\t{(2000 + 3):064x}')
            self.c.w(f'{x}-read.tsv', t)
            self.assertPin(f'c{x}_reads_head', 'FAILED', 1)
        self.each(f)

    def test_a_short_device_read_fails(self):
        self.c.w('a-read.tsv', read_of(1).replace(f'end\t{SIZE}\tok', f'end\t{MIB}\tEIO'))
        self.assertPin('ca_reads_head', 'FAILED', 1)

    def test_node_bs_short_read_is_not_reached(self):
        self.c.w('a-head.rc', '3\n')
        self.assertPin('ca_reads_head', 'ERROR', 2)

    def test_the_local_control_needs_a_difference(self):
        def f(x):
            self.c.w(f'{x}-stop-read.tsv', read_of(1))
            self.assertPin(f'ctl_c{x}_local', 'FAILED', 1)
        self.each(f)

    def test_a_delta_first_fails(self):
        def f(x):
            self.c.w(f'{x}-first-status.txt', status(uploaded=1, uploaded_whole=0, upload_mismatches=0))
            self.assertPin(f'c{x}_first_whole', 'FAILED', 1)
        self.each(f)

    def test_a_match_after_the_limit_is_not_come(self):
        """Astra's P2 (r4902659066): the course records the seconds it took; past the limit is not in time."""
        self.c.w('a-first-wait.tsv', 'seconds\t99\nlimit\t90\n')
        self.assertPin('ca_first_whole', 'FAILED', 1)
        self.c.w('a-first-wait.tsv', 'seconds\t90\nlimit\t90\n')
        self.assertPin('ca_first_whole', 'ok', 0)

    def test_no_upload_fails(self):
        self.c.w('b-first-wait.tsv', 'seconds\tnone\nlimit\t90\n')
        self.assertPin('cb_first_whole', 'FAILED', 1)

    def test_a_mismatch_fails(self):
        self.c.w('a-first-status.txt', status(uploaded=1, uploaded_whole=1, upload_mismatches=1))
        self.assertPin('ca_first_whole', 'FAILED', 1)

    def test_no_commit_onto_the_approved_head_fails(self):
        def f(x):
            self.c.w(f'{x}-log.txt', log((h(0x999), h(0x998)), (h(0x998), None)))
            self.assertPin(f'c{x}_parent', 'FAILED', 1)
        self.each(f)

    def test_a_broken_log_is_not_reached(self):
        self.c.w('a-log.txt', log((HA2, HA), (H0, None)))
        self.assertPin('ca_parent', 'ERROR', 2)

    def test_the_second_instances_row_kept_fails(self):
        def f(x):
            self.c.w(f'{x}-end-row.txt', row(HA2, state=rc.FOREIGN_STATE, token=rc.FOREIGN_TOKEN))
            self.assertPin(f'c{x}_row', 'FAILED', 1)
        self.each(f)

    def test_a_row_on_another_commit_fails(self):
        self.c.w('a-end-row.txt', row(HA2, commit=HA))
        self.assertPin('ca_row', 'FAILED', 1)

    def test_not_advanced_fails(self):
        def f(x):
            self.c.w(f'{x}-end.txt', status(upload_state='idle', cuts_held=0, upload_bases_advanced=0,
                                            upload_eviction='stopped', upload_mismatches=0))
            self.assertPin(f'c{x}_advanced', 'FAILED', 1)
        self.each(f)

    def test_control_mark_kept_after_the_advance(self):
        """The planted rebase-keep-mark: the header stays version 4 with its mark after a base advanced."""
        for x, end in (('a', HA2), ('b', HB2)):
            self.c.w(f'header-{x}-end.tsv', header(version=4, mark='rebased', base=end, approved_head=end))
        self.c.w('header-e-end.tsv', header(version=4, mark='rebased', base=CE2, approved_head=C2))
        got, r, _ = self.got()
        for pin in rc.CONTROLS['rebase-keep-mark']:
            self.assertEqual(got[pin], 'FAILED', pin)
        self.assertEqual(r, 1)

    def test_the_rollback_not_done_leaves_b_not_reached(self):
        self.c.w('b-rolled.txt.rc', '3\n')
        got, r, _ = self.got()
        self.assertEqual(got['cb_rolled'], 'ERROR')
        for k, _ in rc.EXPECTED:
            if k.startswith('cb_') or k == 'ctl_cb_local':
                self.assertEqual(got[k], 'ERROR', k)
        self.assertEqual(got['ca_rebased'], 'ok')
        self.assertEqual(r, 2)


class Moved(Base):
    """C (c), (e), (d)."""

    def test_a_start_that_uploads_after_head_moved_fails(self):
        self.c.w('c-status.txt', status(upload_state='no_descent', upload_eviction='stopped', uploaded=1,
                                        upload_why=f'no cut held: head {C2[:16]} not from base {C1[:16]}'))
        self.assertPin('cc_stops_again', 'FAILED', 1)

    def test_no_stop_after_head_moved_fails(self):
        self.c.w('c-wait.tsv', 'seconds\tnone\nlimit\t90\n')
        self.assertPin('cc_stops_again', 'FAILED', 1)

    def test_the_rebase_before_not_done_is_not_reached(self):
        self.c.w('c_rebase.rc', '2\n')
        got, r, _ = self.got()
        self.assertEqual((got['cc_rebased'], got['cc_stops_again'], got['cc_lease'], r), ('ERROR',) * 3 + (2,))

    def test_a_lease_line_not_node_bs_fails(self):
        self.c.w('c_dry.out', f'head {C2}\nlease none\n')
        self.assertPin('cc_lease', 'FAILED', 1)

    def test_no_lease_at_node_b_is_not_reached(self):
        self.c.w('c-lease-row.txt', row(C2))
        self.assertPin('cc_lease', 'ERROR', 2)

    def test_the_mark_dropped_with_the_pending_cut_fails(self):
        self.c.w('header-e-before.tsv', header(version=3, pending='yes', base=C2))
        self.assertPin('ce_header_pending', 'FAILED', 1)

    def test_the_kill_not_by_the_hook_is_not_reached(self):
        self.c.w('e-kill.tsv', 'status\t137\nhow\trig\n')
        got, r, _ = self.got()
        for k in ('ce_killed', 'ce_header_pending', 'b_nostop_pending', 'ce_advance', 'ce_header_v3'):
            self.assertEqual(got[k], 'ERROR', k)
        self.assertEqual(r, 2)

    def test_the_base_at_serve_8s_end_is_node_bs_head_then(self):
        self.c.w('header-e-end.tsv', header(base=CE1))
        self.assertPin('ce_header_v3', 'FAILED', 1)

    def test_no_head_after_serve_8_is_not_reached(self):
        self.c.drop('e-end-row.txt')
        self.assertPin('ce_header_v3', 'ERROR', 2)

    def test_no_advance_at_the_start_fails(self):
        self.c.w('e-wait.tsv', 'seconds\tnone\nlimit\t90\n')
        self.assertPin('ce_advance', 'FAILED', 1)

    def test_eviction_not_allowed_after_the_advance_fails(self):
        self.c.w('e-status.txt', status(upload_bases_advanced=1, upload_eviction='stopped'))
        self.assertPin('ce_advance', 'FAILED', 1)

    def test_an_upload_after_the_rollback_fails(self):
        self.c.w('d-status.txt', status(upload_checked='head_moved', uploaded=1))
        self.assertPin('cd_head_moved', 'FAILED', 1)

    def test_no_head_moved_fails(self):
        self.c.w('d-wait.tsv', 'seconds\tnone\nlimit\t90\n')
        self.assertPin('cd_head_moved', 'FAILED', 1)

    def test_head_moved_by_the_daemon_fails(self):
        self.c.w('d-row-after.txt', row(h(0x777)))
        self.assertPin('cd_head_kept', 'FAILED', 1)

    def test_the_rollback_not_landed_is_not_reached(self):
        self.c.w('d-rolled.txt', 'head\tmoved\n')
        got, r, _ = self.got()
        self.assertEqual((got['cd_ready'], got['cd_head_moved'], got['cd_head_kept'], r), ('ERROR',) * 3 + (2,))


class Kills(Base):
    """Case D: each kill point's pins against a fault planted in what the daemon left."""

    def kill_keys(self, p):
        return [k for k in rc.kill_keys(p) if k.startswith(f'dk_{p}_') or k == 'dk_begun_header']

    def test_the_points_are_the_daemons_and_the_courses(self):
        with open(os.path.join(HERE, '..', '..', 'bins', 'skyzfsd', 'src', 'cli.rs')) as fh:
            cli = fh.read()
        self.assertIn(f'--kill-at-rebase {"|".join(rc.KILLS)}]', cli)
        with open(os.path.join(HERE, 'cache-rebase-record.sh')) as fh:
            sh = fh.read()
        self.assertIn(f'RB_KILLS="{" ".join(rc.KILLS)}"\n', sh)
        self.assertIn(f'RB_START_AFTER={rc.START_AFTER}\n', sh)

    def test_a_point_not_reached_is_error_and_its_case_too(self):
        for p in rc.KILLS:
            with self.subTest(p):
                self.tearDown()
                self.setUp()
                self.c.w(f'dk_{p}_kill.rc', '2\n')
                self.c.w(f'dk_{p}_kill.err', 'skyzfsd: rebase: refused\n')
                got, r, lines = self.got()
                self.assertEqual(r, 2, lines)
                for k in self.kill_keys(p):
                    self.assertEqual(got[k], 'ERROR', (k, lines[k]))

    def test_a_build_without_the_hook_is_not_reached(self):
        self.c.w('dk_map_kill.rc', '0\n')
        self.c.w('dk_map_kill.err', '')
        self.c.w('dk_map_kill.out', f'rebased onto {KH[4]}\n')
        self.assertPin('dk_map_killed', 'ERROR', 2)

    def test_killed_at_another_step_fails(self):
        self.c.w('dk_slots_kill.err', 'skyzfsd: test hook --kill-at-rebase: killed map\n')
        self.assertPin('dk_slots_killed', 'FAILED', 1)

    def test_a_volume_with_nothing_present_before_the_kill_is_not_reached(self):
        self.c.w('header-dk_slots-pre.tsv', header(base=KB[3], **SLOTS_EMPTY))
        got, r, _ = self.got()
        self.assertEqual({got[k] for k in self.kill_keys('slots')}, {'ERROR'})
        self.assertEqual(r, 2)

    def test_a_volume_marked_begun_before_the_kill_is_not_reached(self):
        self.c.w('header-dk_punch-pre.tsv', self.c.kill_header('begun', KB[5], KB[5], KB[5], empty=False))
        self.assertPin('dk_punch_killed', 'ERROR', 2)

    def test_r1_changing_the_header_of_a_rebased_map_fails(self):
        """Before the kill at record the map is still marked rebased onto the last point's head: R1 keeps it."""
        self.c.w('header-dk_record-pre.tsv', self.c.kill_header('rebased', KB[0], KB[0], KB[0], empty=False))
        self.c.w('header-dk_record-kill.tsv', header(base=KB[0], **SLOTS_FULL))
        self.assertPin('dk_record_state', 'FAILED', 1)

    def test_node_bs_commit_not_landed_is_not_reached(self):
        self.c.w('dk_token-moved.rc', '6\n')
        self.assertPin('dk_token_killed', 'ERROR', 2)

    def test_not_at_rest_before_the_kill_is_not_reached(self):
        self.c.sums('dk_punch_kill-pre0', **dict(DK_FILES, **{'home.img': '55'}))
        self.assertPin('dk_punch_killed', 'ERROR', 2)

    def test_control_no_new_token(self):
        """The planted rebase-no-new-token: R3 leaves the start token."""
        for p in rc.KILLS[rc.KILLS.index('token'):]:
            self.c.resum(f'dk_{p}_kill-post', **{'volume.start': 'e5'})
        for pin in rc.CONTROLS['rebase-no-new-token']:
            self.assertPin(pin, 'FAILED', 1)

    def test_control_header_before_slots(self):
        """The planted rebase-header-before-slots: at the gap, the header already rebased."""
        self.c.w('header-dk_slots-kill.tsv', self.c.kill_header('rebased', KH[3], KH[3], KB[3], empty=False))
        for pin in rc.CONTROLS['rebase-header-before-slots']:
            self.assertPin(pin, 'FAILED', 1)

    def test_the_slots_not_emptied_at_the_gap_fail(self):
        self.c.w('header-dk_slots-kill.tsv', self.c.kill_header('begun', KB[3], KH[3], KB[3], empty=False))
        lines = self.assertPin('dk_slots_state', 'FAILED', 1)
        self.assertIn('present_blocks 2048, not 0', lines['dk_slots_state'][1])

    def test_control_punch_before_map(self):
        """The planted rebase-punch-before-map: the image goes at R2, before the map says it is absent."""
        for p in rc.KILLS[rc.KILLS.index('begun'):rc.KILLS.index('punch')]:
            self.c.w(f'alloc-dk_{p}-kill.tsv', f'fstype\txfs\nallocated\t0\nlength\t{SIZE}\n')
            self.c.resum(f'dk_{p}_kill-post', **{'home.img': '91'})
        for pin in rc.CONTROLS['rebase-punch-before-map']:
            self.assertPin(pin, 'FAILED', 1)

    def test_the_image_not_punched_at_r5_fails(self):
        """The image's blocks kept past R5: its allocated size alone says so (home.img's bytes read the same)."""
        for p in ('punch', 'removed'):
            self.c.w(f'alloc-dk_{p}-kill.tsv', f'fstype\txfs\nallocated\t{SIZE}\nlength\t{SIZE}\n')
            self.c.resum(f'dk_{p}_kill-post', **{'home.img': 'a1'})
        got, r, _ = self.got()
        self.assertEqual((got['dk_punch_state'], got['dk_removed_state'], r), ('FAILED', 'FAILED', 1))

    def test_the_image_deallocated_before_r5_fails(self):
        """Blocks of the image gone before R5, its bytes read the same (zeros where they were)."""
        self.c.w('alloc-dk_map-kill.tsv', f'fstype\txfs\nallocated\t0\nlength\t{SIZE}\n')
        self.assertPin('dk_map_state', 'FAILED', 1)

    def test_the_image_truncated_at_r5_fails(self):
        """A home.img cut to length 0 has nothing allocated either: its length tells it from one punched."""
        for p in ('punch', 'removed'):
            self.c.w(f'alloc-dk_{p}-kill.tsv', 'fstype\txfs\nallocated\t0\nlength\t0\n')
        got, r, lines = self.got()
        self.assertEqual((got['dk_punch_state'], got['dk_removed_state'], r), ('FAILED', 'FAILED', 1))
        self.assertIn(f'length 0, not {SIZE}', lines['dk_punch_state'][1])

    def test_the_image_of_another_length_before_r5_fails(self):
        self.c.w('alloc-dk_token-kill.tsv', f'fstype\txfs\nallocated\t{SIZE}\nlength\t{2 * SIZE}\n')
        self.assertPin('dk_token_state', 'FAILED', 1)

    def test_a_rerun_that_truncates_the_image_fails(self):
        for p in ('record', 'punch'):
            self.c.w(f'alloc-dk_{p}-end.tsv', 'fstype\txfs\nallocated\t0\nlength\t0\n')
        got, r, lines = self.got()
        self.assertEqual((got['dk_record_rerun'], got['dk_punch_rerun'], r), ('FAILED', 'FAILED', 1))
        self.assertIn(f'length 0, not {SIZE}', lines['dk_record_rerun'][1])

    def test_a_rerun_that_skips_r3_after_an_early_kill_fails(self):
        """Killed before R3, a re-run that writes no start token keeps the held cuts' state: FAILED."""
        for p in ('record', 'begun'):
            self.c.resum(f'dk_{p}_rerun-post', **{'volume.start': 'e5'})
        got, r, lines = self.got()
        self.assertEqual((got['dk_record_rerun'], got['dk_begun_rerun'], r), ('FAILED', 'FAILED', 1))
        self.assertIn('no new start token', lines['dk_begun_rerun'][1])

    def test_a_rerun_that_leaves_no_start_token_fails(self):
        self.c.resum('dk_map_rerun-post', **{'volume.start': None})
        self.assertPin('dk_map_rerun', 'FAILED', 1)

    def test_a_rerun_whose_directory_is_not_read_is_error(self):
        self.c.drop('dk_slots_rerun-post.sha256')
        self.assertPin('dk_slots_rerun', 'ERROR', 2)

    def test_the_record_left_after_r6_fails(self):
        self.c.resum('dk_removed_kill-post', **{'rebase.record': '0d'})
        self.assertPin('dk_removed_state', 'FAILED', 1)

    def test_no_record_after_r1_fails(self):
        self.c.resum('dk_record_kill-post', **{'rebase.record': None})
        self.assertPin('dk_record_state', 'FAILED', 1)

    def test_a_file_no_step_writes_changed_fails(self):
        self.c.resum('dk_begun_kill-post', **{'intent.map': '99'})
        lines = self.assertPin('dk_begun_state', 'FAILED', 1)
        self.assertIn('intent.map', lines['dk_begun_state'][1])

    def test_the_header_marked_before_r2_fails(self):
        self.c.w('header-dk_record-kill.tsv', self.c.kill_header('begun', KB[0], KH[0], KB[0], empty=False))
        self.assertPin('dk_record_state', 'FAILED', 1)

    def test_another_approved_row_fails(self):
        self.c.w('dk_map-approved-row.txt', row(KH[4], commit=KB[4], g=51))
        self.assertPin('dk_map_state', 'FAILED', 1)

    def test_control_open_ignores_the_record(self):
        """The planted rebase-open-ignores-record: the start serves (its token, its device), killed at its limit."""
        for pin in rc.CONTROLS['rebase-open-ignores-record']:
            self.c.w(f'{pin}.rc', '137\n')
            self.c.w(f'{pin}.err', '')
            self.c.w(f'{pin}.out', 'ready /dev/ublkb0\n')
            self.c.sums(f'{pin}-post', **{'volume.start': '77'})
            self.c.w(f'{pin}-dev-post.txt', 'ublkb0\nublkc0\n')
        for pin in rc.CONTROLS['rebase-open-ignores-record']:
            self.assertPin(pin, 'FAILED', 1)

    def test_control_open_ignores_the_begun_header(self):
        self.c.w('dk_begun_header.rc', '137\n')
        self.c.w('dk_begun_header.err', '')
        for pin in rc.CONTROLS['rebase-open-ignores-begun']:
            self.assertPin(pin, 'FAILED', 1)

    def test_a_refusal_that_adds_a_device_fails(self):
        self.c.w('dk_token_start-dev-post.txt', 'ublkc3\n')
        self.assertPin('dk_token_start', 'FAILED', 1)

    def test_the_devices_not_read_is_not_reached(self):
        self.c.drop('dk_map_start-dev-pre.txt')
        self.assertPin('dk_map_start', 'ERROR', 2)

    def test_the_record_not_set_aside_is_not_reached(self):
        self.c.w('dk_begun_header-aside.txt', 'no record\n')
        self.assertPin('dk_begun_header', 'ERROR', 2)
        self.c.w('dk_begun_header-aside.txt', 'moved\n')
        self.c.sums('dk_begun_header-pre', **{'rebase.record': '0d'})
        self.assertPin('dk_begun_header', 'ERROR', 2)

    def test_control_record_head_not_compared(self):
        """The planted rebase-record-head-not-compared: another --onto ends the rebase onto it."""
        for pin in rc.CONTROLS['rebase-record-head-not-compared']:
            self.c.w(f'{pin}.rc', '0\n')
            self.c.w(f'{pin}.err', '')
            self.c.w(f'{pin}.out', f'rebased onto {H0}\n')
            self.c.sums(f'{pin}-post', **{'present.map': '42'})
        for pin in rc.CONTROLS['rebase-record-head-not-compared']:
            self.assertPin(pin, 'FAILED', 1)

    def test_a_rerun_that_does_not_end_fails(self):
        self.c.w('dk_token_rerun.rc', '1\n')
        self.assertPin('dk_token_rerun', 'FAILED', 1)

    def test_a_rerun_that_leaves_slots_fails(self):
        self.c.w('header-dk_map-end.tsv', self.c.kill_header('rebased', KH[4], KH[4], KB[4], empty=False))
        self.assertPin('dk_map_rerun', 'FAILED', 1)

    def test_a_rerun_that_leaves_the_record_or_the_image_fails(self):
        self.c.w('files-dk_begun-end.txt', 'home.img\nrebase.record\n')
        self.c.w('alloc-dk_punch-end.tsv', f'fstype\txfs\nallocated\t{SIZE}\nlength\t{SIZE}\n')
        got, r, _ = self.got()
        self.assertEqual((got['dk_begun_rerun'], got['dk_punch_rerun'], r), ('FAILED', 'FAILED', 1))

    def test_a_rerun_onto_another_head_fails(self):
        self.c.w('header-dk_record-end.tsv', self.c.kill_header('rebased', KB[0], KB[0], KB[0], empty=True))
        self.assertPin('dk_record_rerun', 'FAILED', 1)

    def test_again_after_a_failed_rerun_is_not_reached(self):
        self.c.w('dk_slots_rerun.rc', '1\n')
        got, r, _ = self.got()
        self.assertEqual(got['dk_slots_again'], 'ERROR')
        for k in ('dk_used_zero', 'dk_reads_head', 'ctl_dk_local', 'dk_first_whole'):
            self.assertEqual(got[k], 'ERROR', k)
        self.assertEqual(r, 1)

    def test_a_complete_rebase_run_again_must_exit_12(self):
        for p in rc.KILLS:
            with self.subTest(p):
                self.c.w(f'dk_{p}_again.rc', '0\n')
                self.assertPin(f'dk_{p}_again', 'FAILED', 1)
                self.c.w(f'dk_{p}_again.rc', '12\n')

    def test_the_start_after_reads_the_dropped_history(self):
        self.c.w('dk-read.tsv', read_of(4))
        self.assertPin('dk_reads_head', 'FAILED', 1)

    def test_the_local_control_needs_a_difference(self):
        self.c.w(f'dk_{rc.START_AFTER}-warm.tsv', read_of(3))
        self.assertPin('ctl_dk_local', 'FAILED', 1)

    def test_the_start_after_uploads_a_delta_first(self):
        self.c.w('dk-first-status.txt', status(uploaded=1, uploaded_whole=0, upload_rule='delta', upload_mismatches=0))
        self.assertPin('dk_first_whole', 'FAILED', 1)

    def test_the_start_after_used_before_its_reads(self):
        self.c.w('dk-start.txt', status(cuts_held=0, writes=0, cache_used_image=2048 * 4096, cache_present_blocks=2048,
                                        cache_filled=640, cache_slots_used=8, cache_fetches=10))
        self.assertPin('dk_used_zero', 'FAILED', 1)


class Premises(Base):
    def test_no_size_against_the_reserve_is_not_reached(self):
        self.c.drop('fs-size.tsv')
        self.assertPin('fs', 'ERROR', 2)

    def test_one_file_system_is_not_reached(self):
        self.c.w('fs-xfs.txt', 'ext4 /dev/loop4 rw\n')
        self.assertPin('fs', 'ERROR', 2)

    def test_head_not_the_base_is_not_reached(self):
        self.c.w('header-rest-1.tsv', header(base=HA))
        got, r, _ = self.got()
        self.assertEqual((got['rest_1'], got['b_nostop_base'], r), ('ERROR', 'ERROR', 2))

    def test_a_publish_left_under_way_in_ag1_leaves_its_cases_not_reached(self):
        """Run 49071575213 on amd64: AG1's publish ran out its limit; the agent then rightly refused every case
        with AG1 for the publish under way. Those are not verdicts."""
        self.c.w('ag1-publish.rc', '7\n')
        self.c.w('ag1-record.txt', f'enrolled skzcut pool_guid={POOL_GUID} leaf_guid=987\npublish skz-1 phase=asked\n')
        for label in ('b_agent_held', 'b_agent_imported', 'b_agent_guid', 'b_agent_suspended'):
            self.c.w(f'{label}.rc', '1\n')
            self.c.w(f'{label}.err', 'skyzfs-agent: rebase: publishes under way: skz-1. Nothing was done\n')
        self.c.w('a_rebase.rc', '1\n')
        got, r, _ = self.got()
        self.assertEqual(got['ag1_enrolled'], 'ERROR')
        for k in ('b_agent_held', 'b_agent_imported', 'b_agent_guid', 'b_agent_suspended', 'ca_rebased', 'ca_punched',
                  'ctl_ca_local', 'ca_header_v3'):
            self.assertEqual(got[k], 'ERROR', k)
        self.assertEqual(got['b_serving'], 'ok')
        self.assertEqual(r, 2)

    def test_settled_but_a_publish_under_way_is_not_reached(self):
        self.c.w('ag1-record.txt', f'enrolled skzcut pool_guid={POOL_GUID} leaf_guid=987\npublish skz-1 phase=asked\n')
        self.assertPin('ag1_enrolled', 'ERROR', 2)

    def test_no_enrolment_is_not_reached(self):
        self.c.w('ag1-record.txt', 'enrolled -\n')
        self.assertPin('ag1_enrolled', 'ERROR', 2)

    def test_no_publish_under_way_is_not_reached(self):
        self.c.w('ag2-record.txt', 'enrolled -\n')
        got, r, _ = self.got()
        self.assertEqual((got['ag2_under_way'], got['b_agent_under_way'], r), ('ERROR', 'ERROR', 2))

    def test_every_file_left_out_is_error_and_never_a_pass(self):
        names = sorted(os.listdir(self.c.r))
        for fn in names:
            if fn in ('kind.txt', 'verdicts.tsv', 'plant.txt'):
                continue
            with self.subTest(fn):
                self.tearDown()
                self.setUp()
                self.c.drop(fn)
                got, r, lines = self.got()
                self.assertIn(r, (1, 2), fn)
                changed = {k: v for k, v in got.items() if v != dict(rc.EXPECTED).get(k)}
                self.assertTrue(changed, fn)
                self.assertTrue(all(v in ('ERROR', 'FAILED') for v in changed.values()), (fn, changed))

    def test_the_courses_verdicts_and_its_error_are_lines(self):
        self.c.w('verdicts.tsv', 'e_killed\tserve 7 had not ended\n')
        self.c.w('rig-error.txt', 'node B row failed (2)\n')
        got, r, _ = self.got()
        self.assertEqual((got['course_e_killed'], got['rig_error'], r), ('FAILED', 'ERROR', 1))

    def test_the_wrong_kind_is_the_rigs_error(self):
        self.c.w('kind.txt', 'planted\n')
        got, r, _ = self.got()
        self.assertEqual((set(got), r), ({'rig_error'}, 2))


class Control(Base):
    name = 'crebasec'

    def test_waiting_while_none_is_offered(self):
        got, r, lines = self.got()
        self.assertEqual(got, {rc.CTL_KEY: 'WAITING'}, lines)
        self.assertEqual(r, 0)

    def test_an_offered_plant_is_an_error_until_the_course_runs_it(self):
        self.c.w('plant.txt', ''.join(f'{"offered" if p == "rebase-no-punch" else "missing"} {p}\n'
                                      for p in rc.CONTROLS))
        got, r, _ = self.got()
        self.assertEqual((got, r), ({rc.CTL_KEY: 'ERROR'}, 2))

    def test_a_plant_list_not_the_checks_is_the_rigs_error(self):
        self.c.w('plant.txt', 'missing rebase-no-punch\n')
        got, r, _ = self.got()
        self.assertEqual((set(got), r), ({'rig_error'}, 2))

    def test_no_plant_list_is_the_rigs_error(self):
        self.c.drop('plant.txt')
        got, r, _ = self.got()
        self.assertEqual((set(got), r), ({'rig_error'}, 2))

    def test_each_planned_plant_has_a_pin_that_catches_it(self):
        pins = {k for k, _ in rc.EXPECTED}
        for plant, caught in rc.CONTROLS.items():
            self.assertTrue(caught and set(caught) <= pins, plant)


# --- The present map's header, built as present.rs writes it. ---

PAGE = 4096


def crc32c_ref(data):
    """A bitwise CRC32C, independent of the check's table."""
    c = 0xFFFFFFFF
    for b in data:
        c ^= b
        for _ in range(8):
            c = (c >> 1) ^ (0x82F63B78 * (c & 1))
    return c ^ 0xFFFFFFFF


def page(seq, version=3, mark=0, base=None, pending=False, approved=None, row_named=False, seal=True, number=0):
    p = bytearray(PAGE)
    struct.pack_into('<QQ', p, 0, number, seq)
    p[16:24] = b'SKZPRSNT'
    struct.pack_into('<I', p, 24, version)
    if base:
        p[80] = 1
        p[88:120] = bytes.fromhex(base)
    if pending:
        p[81] = 1
        p[82] = 1
    if version == 4:
        p[83] = mark
        if approved:
            p[168:200] = bytes.fromhex(approved)
        if row_named:
            p[84], p[85], p[86] = 1, 1, 1
            p[200:216] = bytes.fromhex(STATE)
            struct.pack_into('<QQ', p, 216, 12, 345)
            p[232:264] = bytes.fromhex(C1)
            p[264:280] = bytes.fromhex(TOKEN)
    if seal:
        struct.pack_into('<I', p, PAGE - 4, crc32c_ref(bytes(p[:PAGE - 4])))
    return bytes(p)


def slot_page(p, seq, slots, seal=True):
    """Logical page P's copy: SLOTS {index in the page: (chunk, firm words, tentative words)}, the rest
    zero, as present.rs writes a slot (chunk, 4 + 4 words, flags)."""
    b = bytearray(PAGE)
    struct.pack_into('<QQ', b, 0, p, seq)
    for j, (chunk, firm, tent) in slots.items():
        struct.pack_into('<Q8QQ', b, 16 + j * 80, chunk, *firm, *tent, 0)
    if seal:
        struct.pack_into('<I', b, PAGE - 4, crc32c_ref(bytes(b[:PAGE - 4])))
    return bytes(b)


FREE_SLOT = (rc.FREE, (0,) * 4, (0,) * 4)


def table(n, used):
    """A map of N slots, USED {slot: (chunk, firm, tentative)}, each page's three copies (the newest last)."""
    h = bytearray(page(3, base=H0))
    struct.pack_into('<Q', h, 56, n)
    struct.pack_into('<I', h, PAGE - 4, crc32c_ref(bytes(h[:PAGE - 4])))
    raw = bytes(h) + page(1) + page(2)
    for p in range(1, (n + rc.SLOTS_PER_PAGE - 1) // rc.SLOTS_PER_PAGE + 1):
        first = (p - 1) * rc.SLOTS_PER_PAGE
        slots = {i - first: used.get(i, FREE_SLOT) for i in range(first, min(n, first + rc.SLOTS_PER_PAGE))}
        raw += slot_page(p, 1, {}) + slot_page(p, 2, {}) + slot_page(p, 5, slots)
    return raw


class Slots(unittest.TestCase):
    def test_fifty_slots_a_page(self):
        self.assertEqual(rc.SLOTS_PER_PAGE, 50)

    def test_the_slots_used_and_the_blocks_present(self):
        used = {0: (3, (1, 0, 0, 0), (2, 0, 0, 0)), 51: (7, (0xff,) * 4, (0,) * 4),
                59: (9, (0,) * 4, (1 << 63,) + (0,) * 3)}
        got = rc.read_slots(table(60, used))
        self.assertEqual(got, {'slots': '60', 'slots_used': '3', 'present_blocks': str(2 + 32 + 1)})

    def test_firm_and_tentative_on_one_block_count_once(self):
        got = rc.read_slots(table(8, {2: (4, (5, 0, 0, 0), (4, 0, 0, 0))}))
        self.assertEqual(got['present_blocks'], '2')

    def test_an_empty_table(self):
        self.assertEqual(rc.read_slots(table(60, {})), {'slots': '60', 'slots_used': '0', 'present_blocks': '0'})

    def test_the_newest_whole_copy_of_a_page_is_read(self):
        raw = bytearray(table(8, {}))
        at = 3 * PAGE * 1 + 2 * PAGE
        raw[at:at + PAGE] = slot_page(1, 9, {0: (1, (1, 0, 0, 0), (0,) * 4)}, seal=False)
        slots = {0: (1, (3, 0, 0, 0), (0,) * 4), **{j: FREE_SLOT for j in range(1, 8)}}
        raw[3 * PAGE:4 * PAGE] = slot_page(1, 7, slots)
        self.assertEqual(rc.read_slots(bytes(raw))['present_blocks'], '2')

    def test_a_page_with_no_whole_copy_or_a_free_slot_with_marks_is_an_error(self):
        raw = bytearray(table(8, {}))
        for c in range(3):
            raw[(3 + c) * PAGE:(4 + c) * PAGE] = slot_page(1, 1, {}, seal=False)
        with self.assertRaises(ValueError):
            rc.read_slots(bytes(raw))
        with self.assertRaises(ValueError):
            rc.read_slots(table(8, {1: (rc.FREE, (1, 0, 0, 0), (0,) * 4)}))

    def test_the_command_says_the_slots_or_why_not(self):
        d = tempfile.mkdtemp()
        try:
            pm, out = os.path.join(d, 'present.map'), os.path.join(d, 'h.tsv')
            with open(pm, 'wb') as fh:
                fh.write(table(8, {1: (2, (1, 0, 0, 0), (0,) * 4)}))
            rc.header_main(pm, out)
            with open(out) as fh:
                got = cc.read_status(fh.read())
            self.assertEqual((got['slots_used'], got['present_blocks'], got['base']), ('1', '1', H0))
            with open(pm, 'wb') as fh:
                fh.write(table(8, {})[:3 * PAGE])
            rc.header_main(pm, out)
            with open(out) as fh:
                got = cc.read_status(fh.read())
            self.assertIn('slots_error', got)
            self.assertEqual(got['base'], H0)
        finally:
            shutil.rmtree(d)


class Header(unittest.TestCase):
    def test_crc32c_is_castagnolis(self):
        self.assertEqual(rc.crc32c(b'123456789'), 0xE3069283)
        self.assertEqual(rc.crc32c(b'skyzfs' * 100), crc32c_ref(b'skyzfs' * 100))

    def test_the_newest_whole_copy_is_read(self):
        raw = page(5, base=H0) + page(7, version=4, mark=2, base=HA, approved=HA, row_named=True) + page(6, base=H0)
        got = rc.read_header(raw + bytes(PAGE * 3))
        self.assertEqual(got, {'version': '4', 'seq': '7', 'mark': 'rebased', 'base': HA, 'pending': 'no',
                               'approved_head': HA, 'approved_row': f'{STATE}:12:345', 'approved_commit': C1,
                               'approved_token': TOKEN, 'versions': '3,4,3'})

    def test_a_torn_copy_is_passed_over(self):
        raw = page(5, base=H0) + page(9, version=4, mark=1, base=HA, seal=False) + page(6, base=C1)
        got = rc.read_header(raw)
        self.assertEqual((got['seq'], got['base'], got['version'], got['versions']), ('6', C1, '3', '3,4,3'))

    def test_a_row_approved_absent(self):
        got = rc.read_header(page(3, version=4, mark=2, base=C2, approved=C2) + page(1) + page(2))
        self.assertEqual((got['approved_row'], got['approved_commit'], got['approved_token']), ('none',) * 3)

    def test_the_begun_mark_and_the_pending_cut(self):
        got = rc.read_header(page(3, version=4, mark=1, base=C2, pending=True, approved=C2) + page(1) + page(2))
        self.assertEqual((got['mark'], got['pending'], got['approved_head']), ('begun', 'yes', C2))

    def test_version_3_has_no_mark(self):
        got = rc.read_header(page(3, base=CE1) + page(4, version=4, mark=2, base=C2, seal=False) + page(1))
        self.assertEqual((got['version'], got['mark'], got['approved_head'], got['base']), ('3', 'none', 'none', CE1))

    def test_another_pages_copy_is_not_the_header(self):
        raw = page(9, number=1) + page(2, base=H0) + page(1)
        self.assertEqual(rc.read_header(raw)['seq'], '2')

    def test_nothing_whole_is_an_error(self):
        with self.assertRaises(ValueError):
            rc.read_header(page(1, seal=False) * 3)
        with self.assertRaises(ValueError):
            rc.read_header(page(1)[:100])

    def test_the_command_writes_lines_or_an_error(self):
        d = tempfile.mkdtemp()
        try:
            pm, out = os.path.join(d, 'present.map'), os.path.join(d, 'h.tsv')
            with open(pm, 'wb') as fh:
                fh.write(page(2, version=4, mark=2, base=HA, approved=HA) + page(1) + page(0))
            self.assertEqual(rc.header_main(pm, out), 0)
            with open(out) as fh:
                got = cc.read_status(fh.read())
            self.assertEqual((got['mark'], got['base']), ('rebased', HA))
            self.assertEqual(rc.header_main(os.path.join(d, 'none'), out), 0)
            with open(out) as fh:
                self.assertTrue(fh.read().startswith('error '))
        finally:
            shutil.rmtree(d)


class Wiring(unittest.TestCase):
    def test_cache_check_hands_both_courses_over(self):
        self.assertEqual(cc.REBASE_COURSES, ('crebase', 'crebasec'))
        self.assertEqual(tuple(rc.COURSES), cc.REBASE_COURSES)

    def test_cut_record_knows_both(self):
        with open(os.path.join(HERE, 'cut-record.sh')) as fh:
            sh = fh.read()
        self.assertIn('CREBASE_NAMED="crebase crebasec"', sh)
        upload_known = [ln for ln in sh.splitlines() if 'KNOWN="$ALL $UPLOAD_NAMED' in ln]
        self.assertEqual(len(upload_known), 1)
        self.assertIn('$CREBASE_NAMED', upload_known[0])
        self.assertIn('cache-rebase-record.sh', sh)

    def test_the_workflow_names_both_and_runs_the_tests(self):
        with open(os.path.join(HERE, '..', '..', '.github', 'workflows', 'skyzfs-cache-rig.yml')) as fh:
            yml = fh.read()
        self.assertIn('crebasec crebase ckevict"', yml)
        self.assertIn('runs last in its job: dispatch `crebasec crebase`', yml)
        self.assertIn('python3 tests/kernel/test_cache_rebase_check.py', yml)
        self.assertIn('bash tests/kernel/test_cache_rebase_record.sh', yml)
        self.assertIn('xfsprogs', yml)


if __name__ == '__main__':
    unittest.main()
