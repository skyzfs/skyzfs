#!/usr/bin/env python3
"""Tests of the course chydu's check (cache_hydu_check.py): a course
directory made here as cache-hydu-record.sh leaves it, from a daemon that
uploads across the promotion, reads as EXPECTED says; each pin is then
shown to catch a fault planted in what the daemon did (never promoted, the
volume file not complete, a block not head's after the promotion, an
uploader that stops or never uploads, a head that does not move, node B's
head not the volume's, a restart served as cache); a nudge that took no
cut is ERROR (not reached), a label chunk that differs is said and not
judged, a status key missing is WAITING, a file missing is ERROR. No
kernel, no daemon.

Run: python3 tests/kernel/test_cache_hydu_check.py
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
import cache_hydu_check as uc  # noqa: E402

MIB = 1 << 20
SIZE = 8 * MIB
CHUNKS = SIZE // MIB
HEAD, HEAD1, HEAD2 = 'ab' * 32, 'cd' * 32, 'ef' * 32
# What each upload's nudge changed (chunk 3, then chunk 5), and the
# labels the export wrote after the cut (chunks 0 and the last).
U1 = {3: 'c' * 64}
U2 = {**U1, 5: 'd' * 64}
LABELS = {0: 'f' * 64, CHUNKS - 1: 'f' * 64}


def status(**kv):
    return ''.join(f'{k} {v}\n' for k, v in kv.items())


def read_tsv(salt=None):
    salt = salt or {}
    return ''.join(f'C\t{i}\t{salt.get(i, f"{i:064x}")}\t0\n' for i in range(CHUNKS)) + f'end\t{SIZE}\tok\n'


def vfile(magic='SKYZVOL1', policy='complete', files='home.img intent.map lock remote volume volume.start'):
    return f'magic\t{magic}\npolicy\t{policy}\nfiles\t{files}\n'


KEYS = ('cache_hydrate cache_hydrated cache_hydrate_total cache_hydrate_fetched cache_hydrate_filled '
        'cache_present_blocks cache_filled cache_evicted cache_passes upload_eviction cache_used_image').split()


def poll_rows(rows):
    return 'ms\t' + '\t'.join(KEYS) + '\n' + ''.join(
        '\t'.join([str(1000 + i)] + [str(r.get(k, '')) for k in KEYS]) + '\n' for i, r in enumerate(rows))


class Course:
    def __init__(self):
        self.rdir = tempfile.mkdtemp()
        self.h = os.path.join(self.rdir, 'h')
        os.makedirs(self.h)
        w, L = self.w, 'ext4-u'
        w('kind.txt', 'upload\n')
        w('hooks.txt', 'ok\n')
        w('size.txt', f'{SIZE}\n')
        w('verdicts.tsv', '')
        w('rounds.tsv', f'{L}\t-\n')
        w('ext4-row.txt', f'head\t{HEAD}\t3\nrow\t0a0b\t7\t42\n')
        w('ext4-base.tsv', read_tsv())
        w('ext4-base.rc', '0\n')
        w(f'{L}-volume.txt', f'volume id=00 size={SIZE} block=4096 uploads=yes base={HEAD}\n')
        for s in ('s1', 's2'):
            w(f'{L}-{s}.log', 'skyzfsd: serving device 0 (added)\n')
        w(f'{L}-polls.tsv', poll_rows([dict(cache_hydrate='running'), dict(cache_hydrate='promoted')]))
        w(f'{L}-wait.tsv', 'seconds\t9\nword\tpromoted\nlimit\t300\n')
        w(f'{L}-vfile.txt', vfile())
        w(f'{L}-read.tsv', read_tsv())
        w(f'{L}-read.rc', '0\n')
        w(f'{L}-restart.txt', status(cache_volume=0))
        w(f'{L}-vfile-restart.txt', vfile())
        for u, head, salt, before in (('u1', HEAD1, U1, 0), ('u2', HEAD2, U2, 0)):
            w(f'{L}-{u}-before.txt', status(cuts=5, uploaded=before, upload_state='idle'))
            drained = status(cuts=8, uploaded=before + 2, upload_state='idle', cuts_held=0)
            w(f'{L}-{u}-drain.txt', 'seconds 3\n' + drained)
            w(f'{L}-{u}-row.txt', f'head\t{head}\t9\nrow\t0a0c\t9\t44\n')
            w(f'{L}-{u}-dev.tsv', read_tsv({**salt, **LABELS}))
            w(f'{L}-{u}-dev.rc', '0\n')
            w(f'{L}-{u}-nodeb.tsv', read_tsv(salt))
            w(f'{L}-{u}-nodeb.rc', '0\n')

    def w(self, fn, text):
        with open(os.path.join(self.h, fn), 'w') as fh:
            fh.write(text)

    def drop(self, fn):
        os.remove(os.path.join(self.h, fn))

    def lines(self):
        rep = cc.Report('chydu')
        try:
            with redirect_stdout(io.StringIO()):
                uc.judge('chydu', self.rdir, SIZE, rep)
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
        self.assertEqual(got, uc.EXPECTED, lines)
        self.assertEqual(rc, 0, lines)

    def test_the_figures_are_said(self):
        _, _, lines = self.got()
        self.assertIn('uploaded 0 to 2', lines['ext4_u_u1_cut'][1])
        self.assertIn(f'head {HEAD1[:16]} to {HEAD2[:16]}', lines['ext4_u_u2_cut'][1])
        self.assertIn('2 differ, as the export', lines['ext4_u_u1_nodeb'][1])
        self.assertIn('1 chunks of the new head', lines['ext4_u_u1_changed'][1])
        self.assertIn('2 chunks of the new head', lines['ext4_u_u2_changed'][1])


class Pins(Base):
    def test_never_promoted_fails(self):
        self.c.w('ext4-u-wait.tsv', 'seconds\tnone\nword\trunning\nlimit\t300\n')
        self.assertPin('ext4_u_promoted', 'FAILED', 1)

    def test_a_volume_file_still_cache_fails(self):
        self.c.w('ext4-u-vfile.txt', vfile('SKYZVOL3', 'cache', 'home.img present.map volume'))
        self.assertPin('ext4_u_file', 'FAILED', 1)

    def test_a_block_not_heads_after_the_promotion_fails(self):
        self.c.w('ext4-u-read.tsv', read_tsv({4: 'e' * 64}))
        self.assertPin('ext4_u_blocks', 'FAILED', 1)

    def test_an_uploader_that_stops_fails(self):
        stopped = status(cuts=8, uploaded=0, upload_state='stopped', cuts_held=1)
        self.c.w('ext4-u-u1-drain.txt', 'seconds 300\n' + stopped)
        d = self.assertPin('ext4_u_u1_cut', 'FAILED', 1)
        self.assertIn('did not drain', d)
        self.assertIn('no cut was uploaded', d)

    def test_no_upload_fails(self):
        self.c.w('ext4-u-u2-drain.txt', 'seconds 3\n' + status(cuts=8, uploaded=0, upload_state='idle', cuts_held=0))
        self.assertIn('no cut was uploaded', self.assertPin('ext4_u_u2_cut', 'FAILED', 1))

    def test_a_head_that_did_not_move_fails(self):
        self.c.w('ext4-u-u2-row.txt', f'head\t{HEAD1}\t9\nrow\t0a0c\t9\t44\n')
        self.assertIn('did not move', self.assertPin('ext4_u_u2_cut', 'FAILED', 1))

    def test_a_nudge_with_no_cut_is_not_reached(self):
        self.c.w('ext4-u-u1-drain.txt', 'seconds 3\n' + status(cuts=5, uploaded=0, upload_state='idle', cuts_held=0))
        self.assertPin('ext4_u_u1_cut', 'ERROR', 2)

    def test_node_bs_head_not_the_volumes_fails(self):
        self.c.w('ext4-u-u1-nodeb.tsv', read_tsv({3: 'e' * 64}))
        self.assertPin('ext4_u_u1_nodeb', 'FAILED', 1)

    def test_node_bs_head_with_the_base_where_the_volume_was_written_fails(self):
        # The upload went up from the base's map, not the promoted volume's.
        self.c.w('ext4-u-u2-nodeb.tsv', read_tsv(U1))
        self.assertPin('ext4_u_u2_nodeb', 'FAILED', 1)

    def test_label_chunks_are_said_not_judged(self):
        self.c.w('ext4-u-u1-nodeb.tsv', read_tsv({**U1, **LABELS}))
        self.assertIn('0 differ', self.assertPin('ext4_u_u1_nodeb', 'ok', 0))

    def test_node_bs_image_not_whole_is_the_rigs(self):
        self.c.w('ext4-u-u1-nodeb.tsv', read_tsv(U1).replace(f'end\t{SIZE}\tok', f'end\t{SIZE - MIB}\tshort'))
        self.assertPin('ext4_u_u1_nodeb', 'ERROR', 2)

    def test_a_device_read_that_stops_fails(self):
        self.c.w('ext4-u-u2-dev.tsv', read_tsv(U2).replace(f'end\t{SIZE}\tok', f'end\t{SIZE}\tchunk 7: EIO'))
        self.c.w('ext4-u-u2-dev.rc', '1\n')
        self.assertPin('ext4_u_u2_nodeb', 'FAILED', 1)

    def test_a_restart_served_as_cache_fails(self):
        self.c.w('ext4-u-restart.txt', status(cache_volume=1))
        self.assertPin('ext4_u_restart', 'FAILED', 1)

    def test_no_uploaded_key_waits(self):
        self.c.w('ext4-u-u1-before.txt', status(cuts=5, upload_state='idle'))
        self.assertPin('ext4_u_u1_cut', 'WAITING')

    def test_a_missing_file_is_an_error(self):
        self.c.drop('ext4-u-u2-row.txt')
        self.assertPin('ext4_u_u2_cut', 'ERROR', 2)

    def test_the_round_not_begun_is_an_error(self):
        self.c.w('rounds.tsv', '')
        self.assertPin('ext4_u_round', 'ERROR', 2)

    def test_no_hydrate_in_the_help_waits(self):
        self.c.w('hooks.txt', 'missing --hydrate\n')
        self.assertEqual(self.got()[0], {'hooks': 'WAITING'})


if __name__ == '__main__':
    unittest.main()
