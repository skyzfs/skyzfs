#!/usr/bin/env python3
"""Tests of the course chydu's check (cache_hydu_check.py): a course
directory made here as cache-hydu-record.sh leaves it, from a daemon that
uploads across the promotion, reads as EXPECTED says; each pin is then
shown to catch a fault planted in what the daemon did (never promoted, the
volume file not complete, a block not head's after the promotion, a
nudge that took no cut, an uploader that stops or never uploads, a head
that does not move, node B's head not the volume's, its label chunks not
the volume's outside the labels, node B's head that does not import or
whose nudge files read back wrong, a restart served as cache); the labels
themselves are said and not judged, a status key missing is WAITING, a
file missing or a read that is no evidence (no end recorded, the device
not opened, the limit) is ERROR, and a read of the device that stopped
on its answer (EIO, short, its end) or a label chunk it read two ways is
FAILED. No kernel, no daemon.

Run: python3 tests/kernel/test_cache_hydu_check.py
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
import cache_hydu_check as uc  # noqa: E402

MIB = 1 << 20
SIZE = 8 * MIB
CHUNKS = SIZE // MIB
HEAD, HEAD1, HEAD2 = 'ab' * 32, 'cd' * 32, 'ef' * 32
# What each upload's nudge changed (chunk 3, then chunk 5).
U1 = {3: 'c' * 64}
U2 = {**U1, 5: 'd' * 64}
LCHUNKS = (0, CHUNKS - 1)
# The nudges' files and their digests.
NUDGES = {'u1': 'a1' * 32, 'u2': 'a2' * 32}


def label_chunk(i, label=b'\x01', flip=None):
    """Label chunk I: its own bytes, LABEL in the labels' ranges, the
    byte at FLIP changed."""
    data = bytearray(bytes([i % 251 + 1]) * MIB)
    for a, b in uc.label_ranges(i, SIZE):
        data[a:b] = label * (b - a)
    if flip is not None:
        data[flip] ^= 1
    return bytes(data)


def sha(b):
    return hashlib.sha256(b).hexdigest()


# Node B holds the labels of the last cut; the device the export's, which
# no cut holds.
NB_LABELS = {i: sha(label_chunk(i)) for i in LCHUNKS}
LABELS = {i: sha(label_chunk(i, b'\x02')) for i in LCHUNKS}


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
            w(f'{L}-{u}-nodeb.tsv', read_tsv({**salt, **NB_LABELS}))
            w(f'{L}-{u}-nodeb.rc', '0\n')
            for i in LCHUNKS:
                self.wb(f'{L}-{u}-nodeb-chunk-{i}.bin', label_chunk(i))
                self.wb(f'{L}-{u}-dev-chunk-{i}.bin', label_chunk(i, b'\x02'))
                w(f'{L}-{u}-dev-chunk-{i}.rc', '0\n')
            w(f'{L}-{u}-import.rc', '0\n')
            w(f'{L}-{u}-import.out', '')
            upto = uc.UPLOADS[:uc.UPLOADS.index(u) + 1]
            w(f'{L}-{u}-digests.tsv', ''.join(f'nudge-{L}-{v}\t{NUDGES[v]}\t{NUDGES[v]}\n' for v in upto))
        w(f'{L}-nudges.tsv', ''.join(f'nudge-{L}-{v}\t{NUDGES[v]}\n' for v in uc.UPLOADS))

    def w(self, fn, text):
        with open(os.path.join(self.h, fn), 'w') as fh:
            fh.write(text)

    def wb(self, fn, data):
        with open(os.path.join(self.h, fn), 'wb') as fh:
            fh.write(data)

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
        self.assertIn(f'0: 128 label blocks differ; {CHUNKS - 1}: 128 label blocks differ: the export',
                      lines['ext4_u_u1_nodeb'][1])
        self.assertIn('nudge-ext4-u-u1 nudge-ext4-u-u2 read back', lines['ext4_u_u2_import'][1])
        self.assertIn(f'3 chunks of the new head not the phase\'s head\'s (0 3 {CHUNKS - 1})',
                      lines['ext4_u_u1_changed'][1])
        self.assertIn('4 chunks of the new head', lines['ext4_u_u2_changed'][1])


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

    def test_a_nudge_with_no_cut_fails(self):
        # The promoted volume took no cut for the nudge: the regression
        # this course is for, the daemon's, not the rig's.
        self.c.w('ext4-u-u1-before.txt', status(cuts=8, uploaded=0, upload_state='idle'))
        self.assertIn('the nudge took no cut', self.assertPin('ext4_u_u1_cut', 'FAILED', 1))

    def test_node_bs_head_not_the_volumes_fails(self):
        self.c.w('ext4-u-u1-nodeb.tsv', read_tsv({3: 'e' * 64, **NB_LABELS}))
        self.assertPin('ext4_u_u1_nodeb', 'FAILED', 1)

    def test_node_bs_head_with_the_base_where_the_volume_was_written_fails(self):
        # The upload went up from the base's map, not the promoted volume's.
        self.c.w('ext4-u-u2-nodeb.tsv', read_tsv({**U1, **NB_LABELS}))
        self.assertPin('ext4_u_u2_nodeb', 'FAILED', 1)

    def test_labels_the_same_pass(self):
        for i in LCHUNKS:
            self.c.wb(f'ext4-u-u1-nodeb-chunk-{i}.bin', label_chunk(i, b'\x02'))
        self.c.w('ext4-u-u1-nodeb.tsv', read_tsv({**U1, **LABELS}))
        self.assertIn('0: 0 label blocks differ', self.assertPin('ext4_u_u1_nodeb', 'ok', 0))

    def label_chunk_flipped(self, i, at):
        data = label_chunk(i, flip=at)
        self.c.wb(f'ext4-u-u2-nodeb-chunk-{i}.bin', data)
        self.c.w('ext4-u-u2-nodeb.tsv', read_tsv({**U2, **NB_LABELS, i: sha(data)}))

    def test_the_first_chunk_not_the_volumes_outside_the_labels_fails(self):
        # A byte past the first labels (512 KiB) in chunk 0.
        self.label_chunk_flipped(0, (512 << 10) + 7)
        self.assertIn('chunk 0 of node B', self.assertPin('ext4_u_u2_nodeb', 'FAILED', 1))

    def test_the_last_chunk_not_the_volumes_outside_the_labels_fails(self):
        # A byte before the last labels in the last chunk.
        self.label_chunk_flipped(CHUNKS - 1, 4096)
        self.assertIn(f'chunk {CHUNKS - 1} of node B', self.assertPin('ext4_u_u2_nodeb', 'FAILED', 1))

    def test_a_byte_inside_the_labels_is_said(self):
        self.label_chunk_flipped(0, 100)
        self.assertPin('ext4_u_u2_nodeb', 'ok', 0)

    def test_a_copy_of_node_bs_chunk_not_the_chunk_read_is_the_rigs(self):
        self.c.wb('ext4-u-u1-nodeb-chunk-0.bin', label_chunk(0, flip=MIB - 1))
        self.assertPin('ext4_u_u1_nodeb', 'ERROR', 2)

    def test_the_devices_label_chunk_read_two_ways_fails(self):
        self.c.wb(f'ext4-u-u1-dev-chunk-{CHUNKS - 1}.bin', label_chunk(CHUNKS - 1, b'\x02', flip=5))
        self.assertIn('two ways', self.assertPin('ext4_u_u1_nodeb', 'FAILED', 1))

    def test_a_label_chunk_not_copied_is_an_error(self):
        self.c.drop('ext4-u-u1-nodeb-chunk-0.bin')
        self.assertPin('ext4_u_u1_nodeb', 'ERROR', 2)

    def test_an_import_refused_fails(self):
        self.c.w('ext4-u-u1-import.rc', '1\n')
        self.c.w('ext4-u-u1-import.out', "cannot import 'skzcut': I/O error\n")
        self.assertIn('ended 1: cannot import', self.assertPin('ext4_u_u1_import', 'FAILED', 1))

    def test_an_import_that_hangs_fails(self):
        self.c.w('ext4-u-u2-import.rc', '124\n')
        self.assertIn('did not end', self.assertPin('ext4_u_u2_import', 'FAILED', 1))

    def test_a_nudge_with_another_digest_fails(self):
        L = 'ext4-u'
        self.c.w(f'{L}-u2-digests.tsv', f'nudge-{L}-u1\t{NUDGES["u1"]}\t{NUDGES["u1"]}\n'
                                        f'nudge-{L}-u2\t{NUDGES["u2"]}\t{"0" * 64}\n')
        self.assertIn('nudge-ext4-u-u2 another digest', self.assertPin('ext4_u_u2_import', 'FAILED', 1))

    def test_a_nudge_unreadable_fails(self):
        L = 'ext4-u'
        self.c.w(f'{L}-u1-digests.tsv', f'nudge-{L}-u1\t{NUDGES["u1"]}\tunreadable\n')
        self.assertIn('unreadable', self.assertPin('ext4_u_u1_import', 'FAILED', 1))

    def test_u2_without_u1s_nudge_is_the_rigs(self):
        L = 'ext4-u'
        self.c.w(f'{L}-u2-digests.tsv', f'nudge-{L}-u2\t{NUDGES["u2"]}\t{NUDGES["u2"]}\n')
        self.assertIn('not each nudge so far', self.assertPin('ext4_u_u2_import', 'ERROR', 2))

    def test_no_import_recorded_is_an_error(self):
        self.c.drop('ext4-u-u1-import.rc')
        self.assertPin('ext4_u_u1_import', 'ERROR', 2)

    def test_node_bs_image_not_whole_is_the_rigs(self):
        self.c.w('ext4-u-u1-nodeb.tsv', read_tsv(U1).replace(f'end\t{SIZE}\tok', f'end\t{SIZE - MIB}\tshort'))
        self.assertPin('ext4_u_u1_nodeb', 'ERROR', 2)

    def stopped(self, u, salt, status, keep=CHUNKS, rc='1'):
        """The device's whole read after U's drain, ended by itself on
        STATUS after KEEP chunks."""
        lines = read_tsv(salt).splitlines()[:keep]
        self.c.w(f'ext4-u-{u}-dev.tsv', '\n'.join(lines) + f'\nend\t{keep * MIB}\t{status}\n')
        self.c.w(f'ext4-u-{u}-dev.rc', f'{rc}\n')

    # A read of the complete, drained volume that stops on the device's
    # answer is the daemon's wrong answer: FAILED. A read that recorded
    # no end, could not open the device or did not end in its limit is
    # no evidence: ERROR.

    def test_a_device_read_that_stops_on_eio_fails(self):
        self.stopped('u2', {**U2, **LABELS}, 'chunk 7: [Errno 5] Input/output error', keep=7)
        self.assertIn('chunk 7: [Errno 5]', self.assertPin('ext4_u_u2_nodeb', 'FAILED', 1))

    def test_a_device_read_short_fails(self):
        self.stopped('u1', {**U1, **LABELS}, f'chunk 4: 4096 bytes of {MIB}', keep=4)
        self.assertIn('4096 bytes of', self.assertPin('ext4_u_u1_nodeb', 'FAILED', 1))

    def test_a_device_that_ends_early_fails(self):
        self.stopped('u1', {**U1, **LABELS}, f'chunk 6 is past the device\'s end ({6 * MIB} bytes)', keep=6)
        self.assertIn('past the device', self.assertPin('ext4_u_u1_nodeb', 'FAILED', 1))

    def test_a_device_read_that_could_not_open_is_an_error(self):
        self.c.w('ext4-u-u1-dev.tsv', "end\t0\topen: [Errno 2] No such file or directory: '/dev/ublkb0'\n")
        self.c.w('ext4-u-u1-dev.rc', '1\n')
        self.assertIn('could not open', self.assertPin('ext4_u_u1_nodeb', 'ERROR', 2))

    def test_a_device_read_with_no_end_line_is_an_error(self):
        self.c.w('ext4-u-u2-dev.tsv', ''.join(read_tsv(U2).splitlines(True)[:3]))
        self.c.w('ext4-u-u2-dev.rc', '124\n')
        self.assertIn('no end line', self.assertPin('ext4_u_u2_nodeb', 'ERROR', 2))

    def test_a_device_read_past_its_limit_is_an_error(self):
        self.stopped('u1', {**U1, **LABELS}, 'chunk 2: [Errno 5] Input/output error', keep=2, rc='124')
        self.assertIn('limit', self.assertPin('ext4_u_u1_nodeb', 'ERROR', 2))

    def test_a_device_read_with_no_status_is_an_error(self):
        self.c.drop('ext4-u-u1-dev.rc')
        self.assertPin('ext4_u_u1_nodeb', 'ERROR', 2)

    def label_read(self, u, i, rc, err=None):
        self.c.w(f'ext4-u-{u}-dev-chunk-{i}.rc', f'{rc}\n')
        if err is not None:
            self.c.w(f'ext4-u-{u}-dev-chunk-{i}.err', err)

    def test_a_device_label_chunk_read_on_eio_fails(self):
        self.label_read('u1', CHUNKS - 1, 1, "dd: error reading '/dev/ublkb0': Input/output error\n")
        self.assertIn(f'label chunk {CHUNKS - 1} after the drain: the read ended 1: dd: error reading',
                      self.assertPin('ext4_u_u1_nodeb', 'FAILED', 1))

    def test_a_device_label_chunk_read_short_fails(self):
        self.c.wb('ext4-u-u2-dev-chunk-0.bin', label_chunk(0, b'\x02')[:MIB // 2])
        self.assertIn(f'{MIB // 2} bytes of {MIB}', self.assertPin('ext4_u_u2_nodeb', 'FAILED', 1))

    def test_a_device_label_chunk_read_that_could_not_open_is_an_error(self):
        self.label_read('u1', 0, 1, "dd: failed to open '/dev/ublkb0': No such file or directory\n")
        self.assertPin('ext4_u_u1_nodeb', 'ERROR', 2)

    def test_a_device_label_chunk_read_past_its_limit_is_an_error(self):
        self.label_read('u2', CHUNKS - 1, 124)
        self.assertIn('limit', self.assertPin('ext4_u_u2_nodeb', 'ERROR', 2))

    def test_a_device_label_chunk_read_that_said_nothing_is_an_error(self):
        self.label_read('u1', 0, 1)
        self.assertIn('no read error said', self.assertPin('ext4_u_u1_nodeb', 'ERROR', 2))

    def test_a_device_label_chunk_read_with_no_status_is_an_error(self):
        self.c.drop('ext4-u-u1-dev-chunk-0.rc')
        self.assertPin('ext4_u_u1_nodeb', 'ERROR', 2)

    # R_blocks (hc.held_to_base) judges the same events the same way.

    def read_after_promotion(self, tsv, rc):
        self.c.w('ext4-u-read.tsv', tsv)
        self.c.w('ext4-u-read.rc', f'{rc}\n')

    def test_blocks_a_read_that_stops_on_eio_fails(self):
        lines = read_tsv().splitlines()[:5]
        self.read_after_promotion('\n'.join(lines) + f'\nend\t{5 * MIB}\tchunk 5: [Errno 5] Input/output error\n', 1)
        self.assertIn('chunk 5: [Errno 5]', self.assertPin('ext4_u_blocks', 'FAILED', 1))

    def test_blocks_a_read_that_could_not_open_is_an_error(self):
        self.read_after_promotion("end\t0\topen: [Errno 2] No such file or directory: '/dev/ublkb0'\n", 1)
        self.assertPin('ext4_u_blocks', 'ERROR', 2)

    def test_blocks_a_read_with_no_end_line_is_an_error(self):
        self.read_after_promotion(''.join(read_tsv().splitlines(True)[:3]), 124)
        self.assertPin('ext4_u_blocks', 'ERROR', 2)

    def test_blocks_a_read_past_its_limit_is_an_error(self):
        lines = read_tsv().splitlines()[:5]
        self.read_after_promotion('\n'.join(lines) + f'\nend\t{5 * MIB}\tchunk 5: [Errno 5] Input/output error\n',
                                  124)
        self.assertPin('ext4_u_blocks', 'ERROR', 2)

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
