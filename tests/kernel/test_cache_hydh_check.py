#!/usr/bin/env python3
"""Tests of the course chydh's check (cache_hydh_check.py): a course
directory made here as cache-hydh-record.sh leaves it, from a daemon that
holds the promotion while a cut taken with blocks absent is held, reads as
EXPECTED says; one from a daemon that promotes over the cut and commits
the later write (before #392) is FAILED by the pins that are for it, with
every premise ok. Each premise is then shown to be needed (no cut held, no
block absent, the cut uploaded or abandoned before the write, a cut taken
after it: ERROR, never a pass), and each pin to catch a fault planted in
what the daemon did. No kernel, no daemon.

Run: python3 tests/kernel/test_cache_hydh_check.py
"""
import hashlib
import io
import os
import shutil
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from functools import lru_cache

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import cache_check as cc  # noqa: E402
import cache_hydh_check as xc  # noqa: E402
import cache_hydu_check as uc  # noqa: E402

MIB = 1 << 20
SIZE = 8 * MIB
CHUNKS = SIZE // MIB
BLOCKS = SIZE // 4096
HEAD, WHOLE, HEAD1, HEAD2 = 'ab' * 32, '12' * 32, 'cd' * 32, 'ef' * 32
L = 'ext4-h'
T = 4
B = T * 256 + 1
LCHUNKS = (0, CHUNKS - 1)
NUDGES = {'u1': 'a1' * 32, 'u2': 'a2' * 32}
WRITTEN = hashlib.sha256(b'written').digest() * 128


def sha(b):
    return hashlib.sha256(b).hexdigest()


@lru_cache(maxsize=None)
def base_chunk(c):
    return bytes((i * 7 + 3 + c) % 250 + 1 for i in range(MIB))


@lru_cache(maxsize=None)
def later_chunk():
    at = (B % 256) * 4096
    return base_chunk(T)[:at] + WRITTEN + base_chunk(T)[at + 4096:]


@lru_cache(maxsize=None)
def label_chunk(i, label):
    data = bytearray(bytes([i + 1]) * MIB)
    for a, b in uc.label_ranges(i, SIZE):
        data[a:b] = label * (b - a)
    return bytes(data)


NB_LABELS = {i: sha(label_chunk(i, b'\x01')) for i in LCHUNKS}
LABELS = {i: sha(label_chunk(i, b'\x02')) for i in LCHUNKS}
# What the nudges changed: chunk 2 before the cuts, then chunk 5; and the
# later write.
U1 = {2: 'c' * 64}
LATER = {T: sha(later_chunk())}
U2 = {**U1, **LATER, 5: 'd' * 64}


def status(**kv):
    return ''.join(f'{k} {v}\n' for k, v in kv.items())


def read_tsv(salt=None):
    salt = salt or {}
    return ''.join(f'C\t{i}\t{salt.get(i, sha(base_chunk(i)))}\t0\n' for i in range(CHUNKS)) + f'end\t{SIZE}\tok\n'


CACHE = dict(magic='SKYZVOL2', policy='cache', files='home.img intent.map lock present.map remote volume')
COMPLETE = dict(magic='SKYZVOL1', policy='complete', files='home.img intent.map lock remote volume')


def vfile(magic, policy, files):
    return f'magic\t{magic}\npolicy\t{policy}\nfiles\t{files}\n'


KEYS = ('cache_hydrate cache_hydrated cache_hydrate_total cache_hydrate_fetched cache_hydrate_filled '
        'cache_present_blocks cache_filled cache_evicted cache_passes upload_eviction cache_used_image').split()
HELD = dict(cuts=6, cuts_held=2, cuts_abandoned=0, uploaded=0)


def poll_rows(rows):
    return 'ms\t' + '\t'.join(KEYS) + '\n' + ''.join(
        '\t'.join([str(1000 + i)] + [str(r.get(k, '')) for k in KEYS]) + '\n' for i, r in enumerate(rows))


class Course:
    def __init__(self):
        self.rdir = tempfile.mkdtemp()
        self.h = os.path.join(self.rdir, 'h')
        os.makedirs(self.h)
        w = self.w
        w('kind.txt', 'held\n')
        w('hooks.txt', 'ok\n')
        w('size.txt', f'{SIZE}\n')
        w('verdicts.tsv', '')
        w('rounds.tsv', f'{L}\t-\n')
        w('ext4-row.txt', f'head\t{HEAD}\t3\nrow\t0a0b\t7\t42\n')
        w('ext4-base.tsv', read_tsv())
        w('ext4-base.rc', '0\n')
        self.wb(f'ext4-base-chunk-{T}.bin', base_chunk(T))
        w(f'{L}-volume.txt', f'volume id=00 size={SIZE} block=4096 uploads=yes base={HEAD}\n')
        for s in ('s1', 's3'):
            w(f'{L}-{s}.log', 'skyzfsd: serving device 0 (added)\n')
        w(f'{L}-s2.log', 'skyzfsd: serving device 0 (taken over)\n'
                         f'skyzfsd: every block is local; {xc.WAITS_LINE} 1, which counts the whole volume\n')
        w(f'{L}-held.txt', status(cut_state='begun', cache_present_blocks=700, upload_state='no_lease', **HELD))
        w(f'{L}-holes.tsv', f'length\t{SIZE}\nallocated\t{3 * MIB}\nhole\t{3 * MIB}\t{6 * MIB}\n')
        w(f'{L}-chunk.txt', f'{T}\n')
        w(f'{L}-decided.txt', 'waits\n')
        self.hydrated(**HELD)
        w(f'{L}-written.txt', status(cut_state='taken_up', **HELD))
        for when in ('hydrated', 'killed'):
            w(f'{L}-vfile-{when}.txt', vfile(**CACHE))
        w(f'{L}-writes.tsv', f'{B}\tfilled\t0\n')
        self.wb(f'{L}-w{B}.bin', WRITTEN)
        self.wb(f'{L}-written-chunk.bin', later_chunk())
        w(f'{L}-written-chunk.rc', '0\n')
        w(f'{L}-s3-start.txt', status(cut_state='taken_up', **HELD))
        w(f'{L}-log.txt', f'commit\t{HEAD1}\t{WHOLE}\t48\t9\ncommit\t{WHOLE}\t{HEAD}\t45\t9\n'
                          f'commit\t{HEAD}\tnone\t42\t3\n')
        w(f'{L}-commits.tsv', f'1\t{HEAD1}\n2\t{WHOLE}\n')
        for k in (1, 2):
            self.wb(f'{L}-commit-{k}.bin', base_chunk(T))
        w(f'{L}-polls.tsv', poll_rows([dict(cache_hydrate='promoted')]))
        w(f'{L}-wait.tsv', 'seconds\t0\nword\tpromoted\nlimit\t300\n')
        w(f'{L}-vfile.txt', vfile(**COMPLETE))
        w(f'{L}-read.tsv', read_tsv({**U1, **LABELS, **LATER}))
        w(f'{L}-read.rc', '0\n')
        w(f'{L}-u2-before.txt', status(cuts=6, uploaded=2, upload_state='idle'))
        for u, head, salt, c in (('u1', HEAD1, U1, dict(cuts=6, uploaded=2)),
                                 ('u2', HEAD2, U2, dict(cuts=9, uploaded=4))):
            w(f'{L}-{u}-drain.txt', 'seconds 3\n' + status(upload_state='idle', cuts_held=0, cuts_abandoned=0, **c))
            w(f'{L}-{u}-row.txt', f'head\t{head}\t9\nrow\t0a0c\t9\t44\n')
            w(f'{L}-{u}-dev.tsv', read_tsv({**salt, **LABELS}))
            w(f'{L}-{u}-dev.rc', '0\n')
            w(f'{L}-{u}-nodeb.tsv', read_tsv({**salt, **NB_LABELS}))
            w(f'{L}-{u}-nodeb.rc', '0\n')
            for i in LCHUNKS:
                self.wb(f'{L}-{u}-nodeb-chunk-{i}.bin', label_chunk(i, b'\x01'))
                self.wb(f'{L}-{u}-dev-chunk-{i}.bin', label_chunk(i, b'\x02'))
                w(f'{L}-{u}-dev-chunk-{i}.rc', '0\n')
            w(f'{L}-{u}-import.rc', '0\n')
            w(f'{L}-{u}-import.out', '')
            upto = uc.UPLOADS[:uc.UPLOADS.index(u) + 1]
            w(f'{L}-{u}-digests.tsv', ''.join(f'nudge-{L}-{v}\t{NUDGES[v]}\t{NUDGES[v]}\n' for v in upto))
        w(f'{L}-nudges.tsv', ''.join(f'nudge-{L}-{v}\t{NUDGES[v]}\n' for v in uc.UPLOADS))

    def hydrated(self, word='running', local=BLOCKS, **kv):
        self.w(f'{L}-hydrated.txt', status(cut_state='taken_up', cache_hydrate=word, cache_hydrated=local, **kv))

    def before_the_fix(self):
        """What a daemon from before #392 leaves: the promotion over the
        held cuts, and the later write in both commits."""
        self.w(f'{L}-s2.log', 'skyzfsd: the volume is promoted: every block is local\n')
        self.w(f'{L}-decided.txt', 'promoted\n')
        self.hydrated('promoted', **HELD)
        for when in ('hydrated', 'killed'):
            self.w(f'{L}-vfile-{when}.txt', vfile(**COMPLETE))
        self.w(f'{L}-u1-nodeb.tsv', read_tsv({**U1, **NB_LABELS, **LATER}))
        for k in (1, 2):
            self.wb(f'{L}-commit-{k}.bin', later_chunk())

    def w(self, fn, text):
        with open(os.path.join(self.h, fn), 'w') as fh:
            fh.write(text)

    def wb(self, fn, data):
        with open(os.path.join(self.h, fn), 'wb') as fh:
            fh.write(data)

    def drop(self, fn):
        os.remove(os.path.join(self.h, fn))

    def lines(self):
        rep = cc.Report('chydh')
        try:
            with redirect_stdout(io.StringIO()):
                xc.judge('chydh', self.rdir, SIZE, rep)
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

    def assertPin(self, pin, want, rc=None):
        got, r, lines = self.got()
        key = f'ext4_h_{pin}'
        self.assertIn(key, got, lines)
        self.assertEqual(got[key], want, lines[key])
        if rc is not None:
            self.assertEqual(r, rc, lines)
        return lines[key][1]

    def assertNotReached(self, pin):
        """PIN, a premise, is ERROR, and nothing that rests on it passes."""
        d = self.assertPin(pin, 'ERROR', 2)
        got, _, lines = self.got()
        for p in ('u1_nodeb', 'commits'):
            self.assertEqual(got[f'ext4_h_{p}'], 'ERROR', lines)
        return d


class Whole(Base):
    def test_a_working_daemon_reads_as_expected(self):
        got, rc, lines = self.got()
        self.assertEqual(got, xc.EXPECTED, lines)
        self.assertEqual(rc, 0, lines)

    def test_the_figures_are_said(self):
        _, _, lines = self.got()
        self.assertIn('cuts_held 2', lines['ext4_h_hydrated'][1])
        self.assertIn('cuts_held 2, and the promotion waits', lines['ext4_h_waits'][1])
        self.assertIn('each of 2 commits of held cuts (groups 45 48)', lines['ext4_h_commits'][1])

    def test_a_daemon_from_before_the_fix_is_caught_with_its_premises_ok(self):
        self.c.before_the_fix()
        got, rc, lines = self.got()
        bad = ('ext4_h_waits', 'ext4_h_u1_nodeb', 'ext4_h_commits')
        self.assertEqual(got, {**xc.EXPECTED, **{k: 'FAILED' for k in bad}}, lines)
        self.assertEqual(rc, 1, lines)
        self.assertIn('promoted to complete with cuts_held 2', lines['ext4_h_waits'][1])
        self.assertIn(f'block {B} as written after the newest cut\'s instant', lines['ext4_h_u1_nodeb'][1])
        self.assertIn('2 of 2 commits', lines['ext4_h_commits'][1])


class Premises(Base):
    def held(self, **kv):
        self.c.w(f'{L}-held.txt', status(**{**dict(cut_state='begun', cache_present_blocks=700), **HELD, **kv}))

    def test_no_cut_held_at_rest_is_not_reached(self):
        self.held(cuts_held=0)
        self.assertIn('no cut held', self.assertNotReached('held'))

    def test_no_cut_taken_is_not_reached(self):
        self.held(cuts=0)
        self.assertNotReached('held')

    def test_a_cut_uploaded_at_rest_is_not_reached(self):
        self.held(uploaded=1)
        self.assertIn('uploaded or abandoned', self.assertNotReached('held'))

    def test_a_cut_abandoned_at_rest_is_not_reached(self):
        self.held(cuts_abandoned=1)
        self.assertNotReached('held')

    def test_every_block_present_at_the_cuts_is_not_reached(self):
        self.held(cache_present_blocks=BLOCKS)
        self.assertIn('no block was absent', self.assertNotReached('held'))

    def test_a_state_serve_1_took_up_is_not_reached(self):
        self.held(cut_state='taken_up')
        self.assertNotReached('held')

    def test_the_chunk_not_whole_in_a_hole_is_not_reached(self):
        self.c.w(f'{L}-holes.tsv', f'hole\t{3 * MIB}\t{5 * MIB - 4096}\n')
        self.assertNotReached('absent')

    def test_a_chunk_of_head_with_zeros_is_not_reached(self):
        self.c.w('ext4-base.tsv', read_tsv().replace(f'C\t{T}\t{sha(base_chunk(T))}\t0\n',
                                                     f'C\t{T}\t{sha(base_chunk(T))}\t2\n'))
        self.assertNotReached('absent')

    def test_a_copy_of_heads_chunk_not_the_chunk_read_is_not_reached(self):
        self.c.wb(f'ext4-base-chunk-{T}.bin', base_chunk(T + 1))
        self.assertNotReached('absent')

    def test_no_cut_held_when_hydration_ends_is_not_reached(self):
        # The heart of the course: with nothing held the promotion is
        # right to come, and a head without the write shows nothing.
        self.c.hydrated(**{**HELD, 'cuts_held': 0})
        self.assertIn('no cut held', self.assertNotReached('hydrated'))

    def test_the_cuts_uploaded_when_hydration_ends_is_not_reached(self):
        self.c.hydrated(**{**HELD, 'uploaded': 1})
        self.assertNotReached('hydrated')

    def test_the_cuts_abandoned_when_hydration_ends_is_not_reached(self):
        self.c.hydrated(**{**HELD, 'cuts_abandoned': 1})
        self.assertNotReached('hydrated')

    def test_another_cut_taken_during_the_walk_is_not_reached(self):
        self.c.hydrated(**{**HELD, 'cuts': 7})
        self.assertIn('cuts was 6', self.assertNotReached('hydrated'))

    def test_a_walk_not_at_its_end_is_not_reached(self):
        self.c.hydrated(local=BLOCKS - 1, **HELD)
        self.assertIn('not every block', self.assertNotReached('hydrated'))

    def test_a_cut_taken_after_the_write_is_not_reached(self):
        self.c.w(f'{L}-written.txt', status(**{**HELD, 'cuts': 7}))
        self.assertIn('the cuts moved', self.assertNotReached('written'))

    def test_a_cut_let_go_before_the_kill_is_not_reached(self):
        self.c.w(f'{L}-written.txt', status(**{**HELD, 'cuts_held': 1, 'uploaded': 1}))
        self.assertNotReached('written')

    def test_a_write_of_the_bytes_that_were_there_is_not_reached(self):
        self.c.wb(f'{L}-w{B}.bin', base_chunk(T)[4096:8192])
        self.c.wb(f'{L}-written-chunk.bin', base_chunk(T))
        self.assertNotReached('written')

    def test_no_line_and_no_promotion_is_an_error(self):
        self.c.w(f'{L}-s2.log', 'skyzfsd: serving device 0 (taken over)\n')
        self.c.w(f'{L}-decided.txt', 'neither\n')
        self.assertIn('neither promoted nor said', self.assertPin('waits', 'ERROR', 2))

    def test_the_line_with_a_walk_not_running_is_an_error(self):
        self.c.hydrated('held', **HELD)
        self.assertPin('waits', 'ERROR', 2)

    def test_a_cut_taken_by_serve_3_before_the_drain_is_an_error(self):
        self.c.w(f'{L}-u1-drain.txt', status(cuts=7, uploaded=2, upload_state='idle', cuts_held=0, cuts_abandoned=0))
        self.assertIn('a cut was taken after the write', self.assertPin('u1_cut', 'ERROR', 2))
        self.assertPin('u1_nodeb', 'ERROR', 2)

    def test_no_cuts_held_key_waits(self):
        self.c.w(f'{L}-held.txt', status(cut_state='begun', cache_present_blocks=700, cuts=6, cuts_abandoned=0,
                                         uploaded=0))
        self.assertPin('held', 'WAITING')
        self.assertPin('u1_nodeb', 'ERROR', 2)

    def test_no_hydrate_in_the_help_waits(self):
        self.c.w('hooks.txt', 'missing --hydrate\n')
        self.assertEqual(self.got()[0], {'hooks': 'WAITING'})

    def test_the_round_not_begun_is_an_error(self):
        self.c.w('rounds.tsv', '')
        self.assertPin('round', 'ERROR', 2)

    def test_a_plants_line_is_an_error(self):
        self.c.w(f'{L}-s3.log', 'skyzfsd: test hook --plant hydrate-evicts: planted\n')
        self.assertPin('planted', 'ERROR', 2)


class Pins(Base):
    def test_a_promotion_said_by_the_status_alone_fails(self):
        self.c.hydrated('promoted', **HELD)
        self.assertPin('waits', 'FAILED', 1)

    def test_a_promotion_between_the_status_and_the_kill_fails(self):
        self.c.w(f'{L}-vfile-killed.txt', vfile(**COMPLETE))
        self.assertIn('the volume file killed', self.assertPin('waits', 'FAILED', 1))

    def test_a_map_removed_under_a_cache_file_fails(self):
        self.c.w(f'{L}-vfile-hydrated.txt', vfile(**{**CACHE, 'files': 'home.img volume'}))
        self.assertPin('waits', 'FAILED', 1)

    def test_a_chunk_filled_wrong_fails(self):
        self.c.w(f'{L}-u1-dev.tsv', read_tsv({**U1, **LABELS, T: 'e' * 64}))
        self.assertPin('filled', 'FAILED', 1)
        for p in ('u1_nodeb', 'commits'):
            self.assertIn('ext4_h_filled', self.assertPin(p, 'ERROR', 1))

    def test_a_write_refused_fails(self):
        self.c.w(f'{L}-writes.tsv', f'{B}\tfilled\t124\n')
        self.assertIn('not answered', self.assertPin('written', 'FAILED', 1))

    def test_a_write_not_read_back_fails(self):
        self.c.wb(f'{L}-written-chunk.bin', base_chunk(T))
        self.assertPin('written', 'FAILED', 1)

    def test_a_chunk_not_read_after_the_write_fails(self):
        self.c.w(f'{L}-written-chunk.rc', '1\n')
        self.c.w(f'{L}-written-chunk.err', "dd: error reading '/dev/ublkb0': Input/output error\n")
        self.assertPin('written', 'FAILED', 1)

    def drain(self, **kv):
        self.c.w(f'{L}-u1-drain.txt', status(**{**dict(cuts=6, uploaded=2, upload_state='idle', cuts_held=0,
                                                       cuts_abandoned=0), **kv}))

    def test_held_cuts_not_taken_up_fail(self):
        self.c.w(f'{L}-s3-start.txt', status(cut_state='begun', **HELD))
        self.assertIn('did not take', self.assertPin('u1_cut', 'FAILED', 1))

    def test_held_cuts_abandoned_fail_and_the_commit_is_not_judged(self):
        self.drain(cuts_abandoned=2)
        self.assertIn('were abandoned', self.assertPin('u1_cut', 'FAILED', 1))
        self.assertIn('not judged', self.assertPin('u1_nodeb', 'INFO', 1))
        self.assertPin('commits', 'INFO', 1)

    def test_an_uploader_that_does_not_drain_fails(self):
        self.drain(upload_state='stopped')
        self.assertPin('u1_cut', 'FAILED', 1)

    def test_a_cut_left_held_fails(self):
        self.drain(cuts_held=1)
        self.assertPin('u1_cut', 'FAILED', 1)

    def test_nothing_uploaded_fails(self):
        self.drain(uploaded=0)
        self.assertPin('u1_cut', 'FAILED', 1)

    def test_a_head_that_did_not_move_fails(self):
        self.c.w(f'{L}-u1-row.txt', f'head\t{HEAD}\t3\n')
        self.assertPin('u1_cut', 'FAILED', 1)

    def test_the_later_write_in_head_fails(self):
        self.c.w(f'{L}-u1-nodeb.tsv', read_tsv({**U1, **NB_LABELS, **LATER}))
        self.assertIn('the later write was committed', self.assertPin('u1_nodeb', 'FAILED', 1))

    def test_the_nudge_not_in_head_fails(self):
        self.c.w(f'{L}-u1-nodeb.tsv', read_tsv(NB_LABELS))
        self.assertNotIn('later write', self.assertPin('u1_nodeb', 'FAILED', 1))

    def test_the_later_write_in_the_whole_cuts_commit_alone_fails(self):
        self.c.wb(f'{L}-commit-2.bin', later_chunk())
        d = self.assertPin('commits', 'FAILED', 1)
        self.assertIn('1 of 2 commits', d)
        self.assertIn(f'{WHOLE[:16]} (group 45)', d)

    def test_the_later_write_in_the_cut_held_with_it_alone_fails(self):
        self.c.wb(f'{L}-commit-1.bin', later_chunk())
        self.assertIn(f'{HEAD1[:16]} (group 48)', self.assertPin('commits', 'FAILED', 1))

    def test_a_commit_with_zeros_there_fails(self):
        self.c.wb(f'{L}-commit-2.bin', bytes(MIB))
        self.assertIn('neither', self.assertPin('commits', 'FAILED', 1))

    def test_a_commit_not_fetched_is_an_error(self):
        self.c.w(f'{L}-commits.tsv', f'1\t{HEAD1}\n')
        self.assertPin('commits', 'ERROR', 2)

    def test_a_log_without_the_phases_head_is_an_error(self):
        self.c.w(f'{L}-log.txt', f'commit\t{HEAD1}\t{WHOLE}\t48\t9\ncommit\t{WHOLE}\t{HEAD}\t45\t9\n')
        self.assertPin('commits', 'ERROR', 2)

    def test_an_import_refused_fails(self):
        self.c.w(f'{L}-u1-import.rc', '1\n')
        self.assertPin('u1_import', 'FAILED', 1)

    def test_never_promoted_once_the_cuts_are_committed_fails(self):
        self.c.w(f'{L}-polls.tsv', poll_rows([dict(cache_hydrate='running')]))
        self.c.w(f'{L}-wait.tsv', 'seconds\tnone\nword\trunning\nlimit\t300\n')
        self.assertPin('promoted', 'FAILED', 1)

    def test_a_volume_file_still_cache_at_the_end_fails(self):
        self.c.w(f'{L}-vfile.txt', vfile(**CACHE))
        self.assertPin('file', 'FAILED', 1)

    def test_the_later_write_lost_on_the_device_fails(self):
        self.c.w(f'{L}-read.tsv', read_tsv({**U1, **LABELS}))
        self.assertIn(f'({T};', self.assertPin('kept', 'FAILED', 1))

    def test_another_chunk_changed_on_the_device_fails(self):
        self.c.w(f'{L}-read.tsv', read_tsv({**U1, **LABELS, **LATER, 6: 'e' * 64}))
        self.assertPin('kept', 'FAILED', 1)

    def test_the_later_write_not_in_the_next_upload_fails(self):
        self.c.w(f'{L}-u2-nodeb.tsv', read_tsv({**U1, 5: 'd' * 64, **NB_LABELS}))
        self.assertPin('u2_nodeb', 'FAILED', 1)

    def test_no_cut_after_the_promotion_fails(self):
        self.c.w(f'{L}-u2-before.txt', status(cuts=9, uploaded=4, upload_state='idle'))
        self.assertPin('u2_cut', 'FAILED', 1)

    def test_a_missing_file_is_an_error(self):
        for fn, pin in ((f'{L}-hydrated.txt', 'hydrated'), (f'{L}-s3-start.txt', 'u1_cut'), (f'{L}-log.txt', 'commits'),
                        (f'{L}-vfile-killed.txt', 'waits'), (f'{L}-holes.tsv', 'absent')):
            with self.subTest(fn):
                self.c.done()
                self.c = Course()
                self.c.drop(fn)
                self.assertPin(pin, 'ERROR', 2)


class Pick(unittest.TestCase):
    def test_the_chunk_nearest_the_middle_whole_in_a_hole(self):
        text = f'length\t{SIZE}\nhole\t{MIB // 2}\t{3 * MIB}\nhole\t{5 * MIB + 4096}\t{SIZE}\n'
        # Whole in a hole: 1, 2, 6 and 7, and 7 holds labels.
        self.assertEqual(xc.pick(text, SIZE), 2)

    def test_none_but_the_label_chunks(self):
        self.assertIsNone(xc.pick(f'hole\t0\t{MIB}\nhole\t{7 * MIB}\t{SIZE}\n', SIZE))

    def test_as_the_course_calls_it(self):
        with tempfile.NamedTemporaryFile('w') as fh:
            fh.write(f'hole\t{3 * MIB}\t{6 * MIB}\n')
            fh.flush()
            out = io.StringIO()
            with redirect_stdout(out):
                self.assertEqual(xc.main(['x', '--pick', fh.name, str(SIZE)]), 0)
            self.assertEqual(out.getvalue(), '4\n')


if __name__ == '__main__':
    unittest.main()
