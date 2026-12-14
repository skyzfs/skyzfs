#!/usr/bin/env python3
"""Tests of the course chydm's check (cache_hydm_check.py): a course
directory made here as cache-hydm-record.sh leaves it, from a daemon whose
walk waits for object storage as #271 and its PR 2 built it, passes every
line as EXPECTED says, the control CAUGHT; each pin is then shown to catch
a fault planted in what the daemon did (the status never waiting, a local
read that hangs or reads wrong while storage is down, a write not taken,
more than eight fetches begun, a word other than waiting, never promoted,
a block filled twice or lost, the volume file not complete, a fill over a
write, a block that is not head's, a restart served as cache); each
premise not met is ERROR, a status key missing is WAITING, a file missing
is ERROR, and the control reads CAUGHT, FAILED, ERROR or WAITING as it
should. No kernel, no daemon.

Run: python3 tests/kernel/test_cache_hydm_check.py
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
import cache_hydm_check as mc  # noqa: E402

MIB = 1 << 20
SIZE = 8 * MIB
CHUNKS = SIZE // MIB
BLOCKS = SIZE // 4096
HEAD = 'ab' * 32
# Serve 1 reads the first P chunks; udev's read of the last block adds 3.
P = 4
A0 = P * 256
PRESENT = A0 + 3
# The walk had asked 192 blocks (three fetches) and filled 64 when the
# status said waiting.
FETCHED, FILLED = 192, 64
WRITES = [(P * 256 // 2 + 1, 'present'), ((CHUNKS - 3) * 256 + 1, 'ahead')] + \
    [(A0 + FETCHED - 32 - 64 * k, 'asked') for k in range(3)]
WCHUNKS = sorted({b // 256 for b, _ in WRITES})


def status(**kv):
    return ''.join(f'{k} {v}\n' for k, v in kv.items())


@lru_cache(maxsize=None)
def base_chunk(c):
    return bytes((i * 7 + 3 + c) % 251 for i in range(MIB))


@lru_cache(maxsize=None)
def written_block(b):
    return hashlib.sha256(str(b).encode()).digest() * 128


def with_writes(c, writes, keep=True):
    data = bytearray(base_chunk(c))
    if keep:
        for b, _ in writes:
            if b // 256 == c:
                data[(b % 256) * 4096:(b % 256 + 1) * 4096] = written_block(b)
    return bytes(data)


def sha(i):
    return f'{i:04x}'.ljust(64, '0')


def read_tsv(chunks=range(CHUNKS), salt=None):
    salt = salt or {}
    return ''.join(f'C\t{i}\t{salt.get(i, sha(i))}\t0\n' for i in chunks) + f'end\t{len(list(chunks)) * MIB}\tok\n'


def vfile(magic='SKYZVOL1', policy='complete', files='home.img intent.map lock remote volume volume.start'):
    return f'magic\t{magic}\npolicy\t{policy}\nfiles\t{files}\n'


KEYS = ('cache_hydrate cache_hydrated cache_hydrate_total cache_hydrate_fetched cache_hydrate_filled '
        'cache_present_blocks cache_filled cache_evicted cache_passes upload_eviction cache_used_image').split()


def poll_rows(rows):
    return 'ms\t' + '\t'.join(KEYS) + '\n' + ''.join(
        '\t'.join([str(1000 + i)] + [str(r.get(k, '')) for k in KEYS]) + '\n' for i, r in enumerate(rows))


class Course:
    """chydm's DIR as cache-hydm-record.sh leaves it after a working daemon."""

    def __init__(self, plant='offered'):
        self.rdir = tempfile.mkdtemp()
        self.h = os.path.join(self.rdir, 'h')
        os.makedirs(self.h)
        w = self.w
        w('kind.txt', 'outage\n')
        w('hooks.txt', 'ok\n')
        w('plant.txt', f'{plant} {mc.PLANT}\n')
        w('size.txt', f'{SIZE}\n')
        w('verdicts.tsv', '')
        rounds = []
        for fs in mc.FSES:
            w(f'{fs}-row.txt', f'head\t{HEAD}\t3\nrow\t0a0b\t7\t42\n')
            w(f'{fs}-base.tsv', read_tsv())
            w(f'{fs}-base.rc', '0\n')
            for c in WCHUNKS:
                self.wb(f'{fs}-base-chunk-{c}.bin', base_chunk(c))
            self.round(f'{fs}-m')
            rounds.append(f'{fs}-m\t-')
        if plant == 'offered':
            self.round('ext4-mc', mc.PLANT)
            rounds.append(f'ext4-mc\t{mc.PLANT}')
        w('rounds.tsv', ''.join(r + '\n' for r in rounds))

    def w(self, fn, text):
        with open(os.path.join(self.h, fn), 'w') as fh:
            fh.write(text)

    def wb(self, fn, data):
        with open(os.path.join(self.h, fn), 'wb') as fh:
            fh.write(data)

    def drop(self, fn):
        os.remove(os.path.join(self.h, fn))

    def round(self, L, plant=None):
        w = self.w
        w(f'{L}-volume.txt', f'volume id=00 size={SIZE} block=4096 uploads=yes base={HEAD}\n')
        w(f'{L}-part.tsv', read_tsv(range(P)))
        w(f'{L}-part.rc', '0\n')
        w(f'{L}-rest.txt', status(cache_present_blocks=PRESENT, cache_volume=1))
        w(f'{L}-s1.log', 'skyzfsd: serving device 0 (added)\n')
        line = f'skyzfsd: test hook --plant {plant}: planted, the store breaks this rule on purpose\n' if plant else ''
        w(f'{L}-s2.log', 'skyzfsd: serving device 0 (taken over)\n' + line)
        w(f'{L}-s3.log', 'skyzfsd: serving device 0 (taken over)\n')
        w(f'{L}-lead-wait.tsv', 'seconds\t1\nlimit\t120\n')
        w(f'{L}-lead-status.txt', status(cache_hydrate='running', cache_hydrated=PRESENT + 128,
                                         cache_hydrate_total=BLOCKS))
        w(f'{L}-waiting-wait.tsv', 'seconds\t6\nlimit\t90\n')
        w(f'{L}-waiting-status.txt', status(cache_hydrate='waiting', cache_hydrated=PRESENT + FILLED,
                                            cache_hydrate_total=BLOCKS, cache_hydrate_fetched=FETCHED,
                                            cache_hydrate_filled=FILLED))
        w(f'{L}-present.tsv', read_tsv(range(P)))
        w(f'{L}-present.rc', '0\n')
        w(f'{L}-writes.tsv', ''.join(f'{b}\t{k}\t0\n' for b, k in WRITES))
        for b, _ in WRITES:
            self.wb(f'{L}-w{b}.bin', written_block(b))
        out = dict(cache_hydrate='waiting', cache_hydrated=PRESENT + FILLED + 2, cache_hydrate_total=BLOCKS,
                   cache_hydrate_fetched=FETCHED, cache_hydrate_filled=FILLED)
        w(f'{L}-outage-polls.tsv', poll_rows([out] * 4))
        w(f'{L}-outage-end.txt', status(**out))
        rows = [dict(cache_hydrate='waiting'), dict(cache_hydrate='running'), dict(cache_hydrate='promoted')]
        w(f'{L}-polls.tsv', poll_rows(rows))
        w(f'{L}-wait.tsv', 'seconds\t40\nword\tpromoted\nlimit\t300\n')
        absent = BLOCKS - PRESENT
        # Every absent block filled but those written first: under the plant
        # the fills went over the asked writes, which then count as filled.
        filled = absent - 1 - (0 if plant else 3)
        w(f'{L}-status.txt', status(cache_hydrate='promoted', cache_hydrated=BLOCKS, cache_hydrate_total=BLOCKS,
                                    cache_hydrate_fetched=absent, cache_hydrate_filled=filled, cache_filled=filled))
        w(f'{L}-vfile.txt', vfile())
        w(f'{L}-vfile-restart.txt', vfile())
        w(f'{L}-restart.txt', status(cache_volume=0))
        # Under the plant the walk's fill went over the asked writes.
        kept = [x for x in WRITES if not plant or x[1] != 'asked']
        salt = {c: 'e' * 64 for c in WCHUNKS}
        for part in ('read', 'restart-read'):
            w(f'{L}-{part}.tsv', read_tsv(salt=salt))
            w(f'{L}-{part}.rc', '0\n')
        for c in WCHUNKS:
            for part in ('chunk', 'restart-chunk'):
                self.wb(f'{L}-{part}-{c}.bin', with_writes(c, kept))
                w(f'{L}-{part}-{c}.rc', '0\n')

    def lines(self):
        rep = cc.Report('chydm')
        try:
            with redirect_stdout(io.StringIO()):
                mc.judge('chydm', self.rdir, SIZE, rep)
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
    plant = 'offered'

    def setUp(self):
        self.c = Course(self.plant)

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

    def st(self, fn, **kv):
        self.c.w(fn, status(**kv))


class Working(Base):
    def test_a_working_daemon_reads_as_expected(self):
        got, rc, lines = self.got()
        self.assertEqual(got, mc.EXPECTED, lines)
        self.assertEqual(rc, 0, lines)

    def test_the_premises_and_figures_are_said(self):
        _, _, lines = self.got()
        self.assertIn('6 s', lines['ext4_m_waits'][1])
        self.assertIn('3 writes among the blocks asked', lines['xfs_m_asked'][1])
        self.assertIn('caught by ext4_mc_writes_kept: 3 writes into blocks the walk had asked for',
                      lines['ctl_overwrites'][1])
        self.assertIn('at most 10 s', lines['ext4_m_waits'][1])


class Outage(Base):
    def test_never_waiting_fails(self):
        self.c.w('ext4-m-waiting-wait.tsv', 'seconds\tnone\nlimit\t90\n')
        self.st('ext4-m-waiting-status.txt', cache_hydrate='running', cache_hydrate_fetched=FETCHED,
                cache_hydrate_filled=FILLED)
        self.assertPin('ext4_m_waits', 'FAILED', 1)
        self.assertEqual(self.got()[0]['ext4_m_outage'], 'INFO')

    def test_waiting_past_the_bound_fails(self):
        # The daemon says waiting once a fetch is 5 s old: 30 s is not that.
        self.c.w('ext4-m-waiting-wait.tsv', 'seconds\t30\nlimit\t90\n')
        self.assertIn('past 10 s', self.assertPin('ext4_m_waits', 'FAILED', 1))

    def test_waiting_at_the_bound_passes(self):
        self.c.w('xfs-m-waiting-wait.tsv', f'seconds\t{mc.WAITS_S}\nlimit\t90\n')
        self.assertPin('xfs_m_waits', 'ok', 0)

    def test_a_walk_not_under_way_is_not_reached(self):
        self.st('xfs-m-lead-status.txt', cache_hydrate='promoted', cache_hydrated=BLOCKS, cache_hydrate_total=BLOCKS)
        self.assertPin('xfs_m_walking', 'ERROR', 2)
        self.assertPin('xfs_m_waits', 'INFO')

    def test_a_walk_with_nothing_past_the_local_is_not_reached(self):
        self.st('xfs-m-lead-status.txt', cache_hydrate='running', cache_hydrated=A0, cache_hydrate_total=BLOCKS)
        self.assertPin('xfs_m_walking', 'ERROR', 2)

    def test_a_local_read_that_hangs_fails(self):
        self.c.w('ext4-m-present.rc', '124\n')
        self.assertIn('did not end', self.assertPin('ext4_m_present', 'FAILED', 1))

    def test_a_local_read_that_errs_fails(self):
        stopped = read_tsv(range(2)).replace(f'end\t{2 * MIB}\tok', f'end\t{2 * MIB}\tchunk 2: EIO')
        self.c.w('ext4-m-present.tsv', stopped)
        self.c.w('ext4-m-present.rc', '1\n')
        self.assertPin('ext4_m_present', 'FAILED', 1)

    def test_a_local_chunk_not_heads_fails(self):
        self.c.w('xfs-m-present.tsv', read_tsv(range(P), salt={1: 'f' * 64}))
        self.assertPin('xfs_m_present', 'FAILED', 1)

    def test_a_write_not_taken_fails(self):
        self.c.w('ext4-m-writes.tsv', ''.join(f'{b}\t{k}\t{124 if k == "ahead" else 0}\n' for b, k in WRITES))
        self.assertIn('not answered', self.assertPin('ext4_m_writes', 'FAILED', 1))

    def test_nothing_under_way_is_not_reached(self):
        self.st('ext4-m-waiting-status.txt', cache_hydrate='waiting', cache_hydrate_fetched=FETCHED,
                cache_hydrate_filled=FETCHED)
        self.assertPin('ext4_m_asked', 'ERROR', 2)

    def test_no_write_among_the_asked_is_not_reached(self):
        self.st('ext4-m-waiting-status.txt', cache_hydrate='waiting', cache_hydrate_fetched=16,
                cache_hydrate_filled=0)
        self.st('ext4-m-outage-end.txt', cache_hydrate='waiting', cache_hydrate_fetched=16)
        self.assertPin('ext4_m_asked', 'ERROR', 2)

    def test_more_asked_after_the_writes_is_not_reached(self):
        self.st('ext4-m-outage-end.txt', cache_hydrate='waiting', cache_hydrate_fetched=FETCHED + 64)
        self.assertPin('ext4_m_asked', 'ERROR', 2)

    def test_running_while_storage_is_down_fails(self):
        out = dict(cache_hydrate='waiting', cache_hydrate_fetched=FETCHED, cache_hydrate_filled=FILLED)
        self.c.w('ext4-m-outage-polls.tsv', poll_rows([out, dict(out, cache_hydrate='running'), out]))
        self.assertIn('running', self.assertPin('ext4_m_outage', 'FAILED', 1))

    def test_promoted_while_storage_is_down_fails(self):
        out = dict(cache_hydrate='waiting', cache_hydrated=BLOCKS - 9, cache_hydrate_total=BLOCKS)
        self.c.w('xfs-m-outage-polls.tsv',
                 poll_rows([out, dict(out, cache_hydrate='promoted', cache_hydrated=BLOCKS)]))
        self.assertPin('xfs_m_outage', 'FAILED', 1)

    def test_more_than_eight_fetches_while_down_fails(self):
        out = dict(cache_hydrate='waiting', cache_hydrate_fetched=FILLED + 8 * 64 + 64, cache_hydrate_filled=FILLED)
        self.c.w('ext4-m-outage-polls.tsv', poll_rows([out]))
        self.assertIn('past the walk', self.assertPin('ext4_m_outage', 'FAILED', 1))

    def test_eight_fetches_while_down_pass(self):
        out = dict(cache_hydrate='held', cache_hydrate_fetched=FILLED + 8 * 64, cache_hydrate_filled=FILLED)
        self.c.w('ext4-m-outage-polls.tsv', poll_rows([out]))
        self.assertPin('ext4_m_outage', 'ok', 0)

    def test_no_word_in_the_polls_waits(self):
        self.c.w('ext4-m-outage-polls.tsv', poll_rows([dict(cache_present_blocks=1)]))
        self.assertPin('ext4_m_outage', 'WAITING')

    def test_no_hydrate_key_at_waiting_waits(self):
        self.st('xfs-m-lead-status.txt', cache_hydrated=PRESENT + 128, cache_hydrate_total=BLOCKS)
        self.assertPin('xfs_m_walking', 'WAITING')


class AfterIt(Base):
    def final(self, label='ext4-m', **kv):
        absent = BLOCKS - PRESENT
        st = dict(cache_hydrate='promoted', cache_hydrated=BLOCKS, cache_hydrate_total=BLOCKS,
                  cache_hydrate_fetched=absent, cache_hydrate_filled=absent - 4, cache_filled=absent - 4)
        st.update(kv)
        self.c.w(f'{label}-status.txt', status(**st))

    def test_never_promoted_fails(self):
        self.c.w('ext4-m-wait.tsv', 'seconds\tnone\nword\twaiting\nlimit\t300\n')
        self.assertPin('ext4_m_promoted', 'FAILED', 1)
        self.assertPin('ext4_m_fetched', 'INFO')

    def test_promoted_with_no_running_after_storage_came_back_fails(self):
        # Storage back, and the walk never said running before promoted.
        rows = [dict(cache_hydrate='waiting'), dict(cache_hydrate='promoted')]
        self.c.w('xfs-m-polls.tsv', poll_rows(rows))
        self.assertIn('no poll saying running', self.assertPin('xfs_m_promoted', 'FAILED', 1))

    def test_a_block_filled_twice_fails(self):
        self.final(cache_filled=BLOCKS - PRESENT + 1)
        self.assertIn('more blocks filled', self.assertPin('ext4_m_fetched', 'FAILED', 1))

    def test_a_block_neither_filled_nor_written_fails(self):
        self.final(cache_filled=BLOCKS - PRESENT - 4 - 1)
        self.assertIn('fewer blocks filled', self.assertPin('ext4_m_fetched', 'FAILED', 1))

    def test_writes_filled_first_pass(self):
        # The asked blocks were filled before their writes: every absent block filled.
        self.final(cache_filled=BLOCKS - PRESENT)
        self.assertPin('ext4_m_fetched', 'ok', 0)

    def test_not_every_block_local_fails(self):
        self.final(cache_hydrated=BLOCKS - 1)
        self.assertPin('ext4_m_fetched', 'FAILED', 1)

    def test_the_walk_filling_more_than_asked_fails(self):
        self.final(cache_hydrate_fetched=10)
        self.assertPin('ext4_m_fetched', 'FAILED', 1)

    def test_a_volume_file_still_cache_fails(self):
        self.c.w('xfs-m-vfile.txt', vfile('SKYZVOL3', 'cache', 'home.img present.map volume'))
        self.assertPin('xfs_m_file', 'FAILED', 1)

    def test_a_fill_over_a_write_fails(self):
        c = WRITES[2][0] // 256
        self.c.wb(f'ext4-m-chunk-{c}.bin', with_writes(c, [x for x in WRITES if x != WRITES[2]]))
        d = self.assertPin('ext4_m_writes_kept', 'FAILED', 1)
        self.assertIn('the fill went over the write', d)

    def test_a_lost_present_write_fails(self):
        c = WRITES[0][0] // 256
        self.c.wb(f'xfs-m-chunk-{c}.bin', with_writes(c, []))
        self.assertPin('xfs_m_writes_kept', 'FAILED', 1)

    def test_a_chunk_not_heads_fails(self):
        self.c.w('ext4-m-read.tsv', read_tsv(salt={**{c: 'e' * 64 for c in WCHUNKS}, 1: 'f' * 64}))
        self.assertPin('ext4_m_blocks', 'FAILED', 1)

    def test_another_block_of_a_written_chunk_not_heads_fails(self):
        c = WRITES[1][0] // 256
        data = bytearray(with_writes(c, WRITES))
        data[200 * 4096] ^= 1
        self.c.wb(f'ext4-m-chunk-{c}.bin', bytes(data))
        self.assertIn(f'{c}:200', self.assertPin('ext4_m_blocks', 'FAILED', 1))

    def test_a_read_that_stops_after_the_promotion_fails(self):
        self.c.w('xfs-m-read.tsv', read_tsv(range(3)).replace(f'end\t{3 * MIB}\tok', f'end\t{3 * MIB}\tchunk 3: EIO'))
        self.c.w('xfs-m-read.rc', '1\n')
        self.assertPin('xfs_m_blocks', 'FAILED', 1)

    def test_a_restart_served_as_cache_fails(self):
        self.st('ext4-m-restart.txt', cache_volume=1)
        self.assertPin('ext4_m_restart', 'FAILED', 1)

    def test_a_write_lost_in_the_restart_fails(self):
        c = WRITES[1][0] // 256
        self.c.wb(f'xfs-m-restart-chunk-{c}.bin', with_writes(c, []))
        self.assertPin('xfs_m_restart', 'FAILED', 1)

    def test_a_restart_chunk_not_heads_fails(self):
        self.c.w('xfs-m-restart-read.tsv', read_tsv(salt={**{c: 'e' * 64 for c in WCHUNKS}, 0: 'f' * 64}))
        self.assertPin('xfs_m_restart', 'FAILED', 1)


class ChunkRead(Base):
    """A written chunk read alone by dd (kept_in): the device's answer
    (dd's "error reading" with rc 1, or a short chunk) is FAILED; a read
    that is no evidence (no .rc, the limit's 124, "failed to open", rc 1
    with no read error said) is ERROR."""

    EIO = "dd: error reading '/dev/ublkb0': Input/output error\n"

    def chunk_read(self, label, c, rc, err=None):
        self.c.w(f'{label}-{c}.rc', f'{rc}\n')
        if err is not None:
            self.c.w(f'{label}-{c}.err', err)

    def test_a_written_chunk_read_on_eio_fails(self):
        c = WRITES[0][0] // 256
        self.chunk_read('ext4-m-chunk', c, 1, self.EIO)
        d = self.assertPin('ext4_m_writes_kept', 'FAILED', 1)
        self.assertIn(f'chunk {c} (1 writes in it): the read ended 1: dd: error reading', d)

    def test_a_written_chunk_read_short_fails(self):
        c = WRITES[1][0] // 256
        self.c.wb(f'xfs-m-chunk-{c}.bin', with_writes(c, WRITES)[:MIB // 2])
        d = self.assertPin('xfs_m_writes_kept', 'FAILED', 1)
        self.assertIn(f'the read ended 0 with {MIB // 2} bytes of {MIB}', d)

    def test_blocks_a_written_chunk_read_on_eio_fails(self):
        c = WRITES[1][0] // 256
        self.chunk_read('xfs-m-chunk', c, 1, self.EIO)
        self.assertIn('written chunks not read back', self.assertPin('xfs_m_blocks', 'FAILED', 1))

    def test_blocks_a_written_chunk_read_short_fails(self):
        c = WRITES[0][0] // 256
        self.c.wb(f'ext4-m-chunk-{c}.bin', b'')
        self.assertIn(f'the read ended 0 with 0 bytes of {MIB}', self.assertPin('ext4_m_blocks', 'FAILED', 1))

    def test_a_restart_chunk_read_on_eio_fails(self):
        c = WRITES[2][0] // 256
        self.chunk_read('ext4-m-restart-chunk', c, 1, self.EIO)
        self.assertIn('dd: error reading', self.assertPin('ext4_m_restart', 'FAILED', 1))

    def test_a_restart_chunk_read_short_fails(self):
        c = WRITES[1][0] // 256
        self.c.wb(f'xfs-m-restart-chunk-{c}.bin', with_writes(c, WRITES)[:4096])
        self.assertIn(f'4096 bytes of {MIB}', self.assertPin('xfs_m_restart', 'FAILED', 1))

    def test_a_refused_chunk_fails_with_no_whole_read(self):
        # The whole read left no status (Missing) and a written chunk was
        # refused by the device: the device's answer is FAILED, not hidden
        # behind the rig's ERROR. Planted: the whole read judged first.
        c = WRITES[1][0] // 256
        self.c.drop('xfs-m-read.rc')
        self.chunk_read('xfs-m-chunk', c, 1, self.EIO)
        d = self.assertPin('xfs_m_blocks', 'FAILED', 1)
        self.assertIn('written chunks not read back', d)
        self.assertIn('the whole read is no evidence', d)

    def test_a_chunk_not_heads_fails_with_no_whole_read(self):
        c = WRITES[0][0] // 256
        data = bytearray(with_writes(c, WRITES))
        mine = {b for b, _ in WRITES}
        j = next(j for j in range(256) if c * 256 + j not in mine)
        data[j * 4096] ^= 1
        self.c.wb(f'ext4-m-chunk-{c}.bin', bytes(data))
        self.c.drop('ext4-m-read.tsv')
        detail = self.assertPin('ext4_m_blocks', 'FAILED', 1)
        self.assertIn('not head\'s', detail)

    def test_the_whole_read_no_evidence_alone_is_an_error(self):
        # No chunk shows anything wrong: the rig's fault stays ERROR.
        # Planted: the Missing swallowed.
        self.c.drop('xfs-m-read.rc')
        detail = self.assertPin('xfs_m_blocks', 'ERROR', 2)
        self.assertEqual("no xfs-m-read.rc: the read's end was not recorded",
                         detail)

    def test_a_whole_read_failed_stays_failed_with_a_chunk_read_no_evidence(self):
        # The whole read shows a chunk that is not head's (outside the
        # written ones), and a written chunk's own read left no status: the
        # daemon's answer stays FAILED, the chunk's no evidence said beside
        # it. Planted: kept_in's Missing raised before the whole read.
        c = WRITES[0][0] // 256
        self.c.w('ext4-m-read.tsv', read_tsv(salt={**{w: 'e' * 64 for w in WCHUNKS}, 1: 'f' * 64}))
        self.c.drop(f'ext4-m-chunk-{c}.rc')
        d = self.assertPin('ext4_m_blocks', 'FAILED', 1)
        self.assertIn(f'no ext4-m-chunk-{c}.rc', d)

    def test_a_written_chunk_read_with_no_status_is_an_error(self):
        c = WRITES[0][0] // 256
        self.c.drop(f'ext4-m-chunk-{c}.rc')
        d = self.assertPin('ext4_m_writes_kept', 'ERROR', 2)
        self.assertIn(f'no ext4-m-chunk-{c}.rc', d)
        self.assertIn(f'no ext4-m-chunk-{c}.rc', self.assertPin('ext4_m_blocks', 'ERROR', 2))

    def test_a_written_chunk_read_past_its_limit_is_an_error(self):
        c = WRITES[1][0] // 256
        self.chunk_read('xfs-m-chunk', c, 124, self.EIO)
        self.assertIn('did not end in its limit', self.assertPin('xfs_m_writes_kept', 'ERROR', 2))

    def test_a_written_chunk_read_that_could_not_open_is_an_error(self):
        c = WRITES[0][0] // 256
        self.chunk_read('ext4-m-chunk', c, 1, "dd: failed to open '/dev/ublkb0': No such file or directory\n")
        self.assertIn('no read error said: dd: failed to open', self.assertPin('ext4_m_writes_kept', 'ERROR', 2))

    def test_a_written_chunk_read_that_said_nothing_is_an_error(self):
        c = WRITES[1][0] // 256
        self.chunk_read('xfs-m-chunk', c, 1)
        self.assertIn('no read error said: no message', self.assertPin('xfs_m_writes_kept', 'ERROR', 2))

    def test_a_restart_chunk_read_past_its_limit_is_an_error(self):
        c = WRITES[0][0] // 256
        self.chunk_read('xfs-m-restart-chunk', c, 124)
        self.assertIn('did not end in its limit', self.assertPin('xfs_m_restart', 'ERROR', 2))

    def test_an_asked_chunk_read_on_eio_under_the_plant_is_not_known(self):
        # writes_kept FAILED on the device's answer, but what the fill did
        # to the asked writes is not known: the control is ERROR, not
        # CAUGHT and not FAILED.
        c = [b for b, k in WRITES if k == 'asked'][0] // 256
        self.chunk_read('ext4-mc-chunk', c, 1, self.EIO)
        self.assertIn('(under --plant hydrate-overwrites) FAILED', self.assertPin('ext4_mc_writes_kept', 'INFO'))
        self.assertIn('what it lost is not known', self.assertPin('ctl_overwrites', 'ERROR', 2))


class Control(Base):
    def test_the_control_not_caught_fails(self):
        for c in WCHUNKS:
            self.c.wb(f'ext4-mc-chunk-{c}.bin', with_writes(c, WRITES))
        self.assertIn('not caught', self.assertPin('ctl_overwrites', 'FAILED', 1))

    def test_the_pin_an_error_under_the_plant_is_not_caught(self):
        # A chunk read that failed makes writes_kept ERROR: the control
        # shows nothing, it is not CAUGHT.
        c = [b for b, k in WRITES if k == 'asked'][0] // 256
        self.c.w(f'ext4-mc-chunk-{c}.rc', '1\n')
        self.assertIn('(under --plant hydrate-overwrites)', self.assertPin('ext4_mc_writes_kept', 'ERROR'))
        self.assertIn('read ERROR under the plant', self.assertPin('ctl_overwrites', 'ERROR', 2))

    def test_a_loss_that_is_not_the_plants_is_not_caught(self):
        # Under the plant the asked writes were kept and a present write
        # was lost: writes_kept FAILED, but not by the fill over a write
        # the walk had asked for.
        for c in WCHUNKS:
            self.c.wb(f'ext4-mc-chunk-{c}.bin', with_writes(c, [x for x in WRITES if x[1] != 'present']))
        self.assertIn('(under --plant hydrate-overwrites) FAILED', self.assertPin('ext4_mc_writes_kept', 'INFO'))
        self.assertIn('not caught by its own fault', self.assertPin('ctl_overwrites', 'FAILED', 1))

    def test_caught_with_an_unread_chunk_holding_no_asked_write(self):
        # The fill went over the asked writes, and a chunk that holds only
        # a present write was refused: the control is still CAUGHT, since
        # the unread chunk holds no write the walk had asked for.
        # Planted: any unread chunk taken as blinding the control.
        c = WRITES[0][0] // 256
        self.assertNotIn(c, {b // 256 for b, k in WRITES if k == 'asked'})
        self.c.w(f'ext4-mc-chunk-{c}.rc', '1\n')
        self.c.w(f'ext4-mc-chunk-{c}.err', ChunkRead.EIO)
        d = self.assertPin('ctl_overwrites', 'CAUGHT', 0)
        self.assertIn('caught by ext4_mc_writes_kept: 3 writes', d)

    def test_found_overwrites_are_not_hidden_by_an_unread_asked_chunk(self):
        # Asked writes found holding head's bytes in a chunk read back, and
        # another chunk with an asked write unread: what was found is the
        # plant's own fault, and the unread chunk does not make it unknown.
        # Planted: any unread asked chunk raising Missing (`if blind:`).
        # The course's asked writes are all in one chunk, so kept_in is
        # given its answer here.
        real = mc.kept_in
        try:
            mc.kept_in = lambda f, label, fs, prefix: (
                [(1100, 'asked', mc.HEADS), (1200, 'present', mc.HEADS)], [],
                [(6, 'EIO', [(1600, 'asked')])], [])
            self.assertEqual(mc.overwritten(None, 'ext4-mc', 'ext4'), [1100])
            mc.kept_in = lambda f, label, fs, prefix: ([], [], [(6, 'EIO', [(1600, 'asked')])], [])
            with self.assertRaises(mc.Missing):
                mc.overwritten(None, 'ext4-mc', 'ext4')
            mc.kept_in = lambda f, label, fs, prefix: ([], [], [(6, 'EIO', [(1600, 'present')])], [])
            self.assertEqual(mc.overwritten(None, 'ext4-mc', 'ext4'), [])
        finally:
            mc.kept_in = real

    def test_not_caught_when_only_unasked_chunks_are_unread(self):
        # The asked writes kept, and only a chunk without an asked write
        # refused: writes_kept FAILED, but not by the fill over an asked
        # write. Planted: an unread chunk taken as the plant's loss, or as
        # not known (ERROR).
        for c in WCHUNKS:
            self.c.wb(f'ext4-mc-chunk-{c}.bin', with_writes(c, WRITES))
        c = WRITES[0][0] // 256
        self.c.w(f'ext4-mc-chunk-{c}.rc', '1\n')
        self.c.w(f'ext4-mc-chunk-{c}.err', ChunkRead.EIO)
        d = self.assertPin('ctl_overwrites', 'FAILED', 1)
        self.assertIn('not caught by its own fault', d)

    def test_an_asked_write_holding_neither_is_not_caught(self):
        # An asked write lost to bytes that are not head's is not the fill.
        for c in WCHUNKS:
            data = bytearray(with_writes(c, WRITES))
            for b, k in WRITES:
                if k == 'asked' and b // 256 == c:
                    data[(b % 256) * 4096] ^= 1
            self.c.wb(f'ext4-mc-chunk-{c}.bin', bytes(data))
        self.assertPin('ctl_overwrites', 'FAILED', 1)

    def test_the_plant_not_said_is_an_error(self):
        self.c.w('ext4-mc-s2.log', 'skyzfsd: serving device 0 (taken over)\n')
        self.assertPin('ctl_overwrites', 'ERROR', 2)

    def test_the_writes_not_under_a_fetch_is_an_error(self):
        self.st('ext4-mc-waiting-status.txt', cache_hydrate='waiting', cache_hydrate_fetched=FETCHED,
                cache_hydrate_filled=FETCHED)
        self.assertPin('ctl_overwrites', 'ERROR', 2)

    def test_a_round_line_under_the_plant_is_info(self):
        self.assertIn('(under --plant hydrate-overwrites) FAILED', self.assertPin('ext4_mc_writes_kept', 'INFO'))

    def test_a_plant_line_in_a_plain_round_is_an_error(self):
        self.c.w('xfs-m-s2.log', 'skyzfsd: test hook --plant hydrate-overwrites: planted\n')
        self.assertPin('xfs_m_planted', 'ERROR', 2)


class NoPlant(Base):
    plant = 'missing'

    def test_the_control_waits_and_the_rest_runs(self):
        got, rc, lines = self.got()
        self.assertEqual(got['ctl_overwrites'], 'WAITING', lines)
        self.assertNotIn('ext4_mc_round', got)
        self.assertEqual(rc, 0, lines)
        self.assertTrue(all(got[k] == 'ok' for k in got if k.startswith(('ext4_m_', 'xfs_m_'))), lines)


class Course_(Base):
    def test_no_hydrate_in_the_help_waits_and_nothing_else(self):
        self.c.w('hooks.txt', 'missing --hydrate\n')
        got, rc, lines = self.got()
        self.assertEqual(got, {'hooks': 'WAITING'}, lines)

    def test_a_round_not_begun_is_an_error(self):
        self.c.w('rounds.tsv', f'ext4-m\t-\next4-mc\t{mc.PLANT}\n')
        self.assertPin('xfs_m_round', 'ERROR', 2)

    def test_a_missing_file_is_an_error(self):
        self.c.drop('xfs-m-outage-end.txt')
        self.assertPin('xfs_m_asked', 'ERROR', 2)

    def test_a_missing_base_is_an_error(self):
        self.c.drop('xfs-base.tsv')
        self.assertPin('xfs_base', 'ERROR', 2)
        self.assertPin('xfs_m_round', 'ERROR', 2)

    def test_a_verdict_of_the_course_fails(self):
        self.c.w('verdicts.tsv', 'daemon_stopped\tserve 3 ended with 1 on SIGTERM\n')
        self.assertPin('course_daemon_stopped', 'FAILED', 1)

    def test_the_rigs_error_is_kept(self):
        self.c.w('rig-error.txt', 'node B\'s get failed\n')
        self.assertPin('rig_error', 'ERROR', 2)

    def test_a_wrong_kind_is_the_rigs(self):
        self.c.w('kind.txt', 'latency\n')
        self.assertPin('rig_error', 'ERROR', 2)

    def test_the_writes_are_the_scripts(self):
        with open(os.path.join(HERE, 'cache-hydm-record.sh')) as fh:
            s = fh.read()
        self.assertIn(f'HM_IN_FLIGHT={mc.IN_FLIGHT}\n', s)
        self.assertIn(f'HB_FETCH_BLOCKS={mc.FETCH_BLOCKS}\n', s)
        self.assertIn(f'HM_PLANT={mc.PLANT}\n', s)


if __name__ == '__main__':
    unittest.main()
