#!/usr/bin/env python3
"""Tests of the courses chyd, chydk and chydc's check (cache_hyd_check.py):
a course directory made here as cache-hyd-record.sh leaves it, from a
daemon whose hydration and promotion work as #271 built them, passes
every line; each pin is then shown to catch a fault planted in what the
daemon did (never promoted, a block skipped or fetched twice, the volume
file not complete, a block that differs or reads zeros, a block evicted,
a restart served as cache, the fetch's bytes over a write, a restart
refused after a kill, a state after a kill that is not the point's), each
premise not met is ERROR and not a verdict, a status key missing is
WAITING, a file the course did not leave is ERROR, and each control reads
CAUGHT, FAILED (its pin misses the plant), ERROR or WAITING as it should.
The course's tools (--vfile, --holes) are run on files made here. No
kernel, no daemon.

Run: python3 tests/kernel/test_cache_hyd_check.py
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
import cache_hyd_check as hc  # noqa: E402

MIB = 1 << 20
SIZE = 8 * MIB
CHUNKS = SIZE // MIB
BLOCKS = SIZE // 4096
T = CHUNKS // 2
HEAD = 'ab' * 32
# Head after round a's cut, and what the cut changed: chunk 1.
HEAD_A = 'cd' * 32
CUT = {1: 'c'}
# Round a: what serve 1 wrote after its cut (the export's labels, chunks
# 0 and the last): on the device, not in head; and the chunks serve 1
# reads, every one but the two before the last.
LABELS = {0: 'f', CHUNKS - 1: 'f'}
DEVICE_A = {**CUT, **LABELS}
PART_A = [i for i in range(CHUNKS - 3)] + [CHUNKS - 1]
# Round a's bound: the default bound of a small volume (256 MiB), the
# volume and the state, so that the image's share is the volume's size.
STATE = 4096
BOUND_A = (256 << 20) + 8 * (1 << 20) + STATE
PRESENT_A = 600
# The base's zero blocks: chunk 0's first eight.
ZEROS = {0: 0xff}
FILES_COMPLETE = 'home.img intent.map lock remote volume volume.start'
FILES_CACHE = 'copies.img home.img intent.map lock present.map remote volume volume.start'


def status(**kv):
    return ''.join(f'{k} {v}\n' for k, v in kv.items())


def sha(i, salt=''):
    return f'{i:04x}{salt}'.ljust(64, '0')[:64]


def read_tsv(chunks=range(CHUNKS), salt=None, zeros=None):
    zeros = ZEROS if zeros is None else zeros
    out = ''.join(f'C\t{i}\t{sha(i, (salt or {}).get(i, ""))}\t{zeros.get(i, 0):x}\n' for i in chunks)
    return out + f'end\t{len(list(chunks)) * MIB}\tok\n'


def vfile(magic='SKYZVOL1', policy='complete', files=FILES_COMPLETE):
    return f'magic\t{magic}\npolicy\t{policy}\nfiles\t{files}\n'


def poll_rows(rows):
    head = 'ms\t' + '\t'.join(hc_keys())
    return head + '\n' + ''.join('\t'.join([str(1000 + i)] + [str(r.get(k, '')) for k in hc_keys()]) + '\n'
                                 for i, r in enumerate(rows))


def hc_keys():
    return ('cache_hydrate cache_hydrated cache_hydrate_total cache_hydrate_fetched cache_hydrate_filled '
            'cache_present_blocks cache_filled cache_evicted cache_passes upload_eviction cache_used_image').split()


BASE_CHUNK = bytes((i * 7 + 3) % 251 for i in range(MIB))
WRITTEN = bytes((i * 13 + 5) % 241 for i in range(4096))


def with_block(chunk, j, block):
    return chunk[:j * 4096] + block + chunk[(j + 1) * 4096:]


class Course:
    """A course's DIR as cache-hyd-record.sh leaves it after a daemon whose hydration and promotion work (#271).
    Under chydc each round shows its plant's fault."""

    def __init__(self, name='chyd'):
        self.name = name
        self.kind = hc.COURSES[name]
        self.rdir = tempfile.mkdtemp()
        self.h = os.path.join(self.rdir, 'h')
        os.makedirs(self.h)
        w = self.w
        w('kind.txt', self.kind + '\n')
        w('hooks.txt', 'ok\n')
        w('size.txt', f'{SIZE}\n')
        w('verdicts.tsv', '')
        rounds = []
        fses = ('ext4',) if self.kind == 'planted' else hc.FSES
        for fs in fses:
            w(f'{fs}-row.txt', f'head\t{HEAD}\t3\nrow\t0a0b\t7\t42\n')
            w(f'{fs}-base.tsv', read_tsv())
            w(f'{fs}-base.rc', '0\n')
            self.wb(f'{fs}-base-chunk.bin', BASE_CHUNK)
        if self.kind == 'plain':
            for fs in fses:
                self.round_a(fs)
                self.round_c(fs)
                rounds += [f'{fs}-a\t-', f'{fs}-c\t-']
        elif self.kind == 'kill':
            for fs in fses:
                for p in hc.POINTS:
                    self.round_k(fs, p)
                    rounds.append(f'{fs}-{p}\t-')
        else:
            w('plant.txt', ''.join(f'offered {p}\n' for p in hc.CONTROLS))
            self.round_a('ext4', 'hydrate-evicts')
            self.round_c('ext4', 'hydrate-overwrites')
            self.round_k('ext4', 'new', 'promote-map-first')
            rounds += ['ext4-a\thydrate-evicts', 'ext4-c\thydrate-overwrites', 'ext4-new\tpromote-map-first']
        w('rounds.tsv', ''.join(r + '\n' for r in rounds))

    def w(self, fn, text):
        with open(os.path.join(self.h, fn), 'w') as fh:
            fh.write(text)

    def wb(self, fn, data):
        with open(os.path.join(self.h, fn), 'wb') as fh:
            fh.write(data)

    def drop(self, fn):
        os.remove(os.path.join(self.h, fn))

    def plant_log(self, plant):
        return f'skyzfsd: test hook --plant {plant}: planted, the store breaks this rule on purpose\n' if plant else ''

    def round_a(self, fs, plant=None):
        L, w = f'{fs}-a', self.w
        absent = BLOCKS - PRESENT_A
        w(f'{L}-bound.tsv', 'least\t300000000\nneeded\t580000000\nbound\t580000000\n')
        w(f'{L}-volume.txt', f'volume id=00 size={SIZE} block=4096 uploads=yes base={HEAD}\n')
        w(f'{L}-drain.txt', 'seconds 4\nupload_state idle\ncuts_held 0\n')
        w(f'{L}-row.txt', f'head\t{HEAD_A}\t4\nrow\t0a0c\t7\t43\n')
        w(f'{L}-base.tsv', read_tsv(salt=CUT))
        w(f'{L}-base.rc', '0\n')
        w(f'{L}-part.tsv', read_tsv(PART_A, salt=DEVICE_A))
        w(f'{L}-part.rc', '0\n')
        w(f'{L}-rest.txt', status(cache_present_blocks=PRESENT_A, cache_volume=1, cache_bound=BOUND_A,
                                  cache_used_state=STATE))
        w(f'{L}-s1.log', 'skyzfsd: serving device 0 (added)\n')
        w(f'{L}-s2.log', 'skyzfsd: serving device 0 (taken over)\n' + self.plant_log(plant))
        w(f'{L}-s3.log', 'skyzfsd: serving device 0 (taken over)\n')
        # Serve 2's first status: the walk had filled 64 blocks.
        w(f'{L}-s2-start.txt', status(cache_hydrate='running', cache_hydrated=PRESENT_A + 64,
                                      cache_hydrate_total=BLOCKS, cache_hydrate_filled=64))
        common = dict(cache_hydrate_total=BLOCKS, upload_eviction='allowed', cache_passes=0)
        if plant:
            # hydrate-evicts: passes evict, present falls, never promoted.
            rows = [dict(common, cache_hydrate='running', cache_hydrated=PRESENT_A + 100 * k,
                         cache_present_blocks=PRESENT_A + 100 * k, cache_evicted=0,
                         cache_used_image=SIZE * (90 + 2 * k) // 100) for k in range(5)]
            rows += [dict(common, cache_hydrate='running', cache_hydrated=PRESENT_A + 200,
                          cache_present_blocks=PRESENT_A + 200, cache_evicted=2, cache_used_image=SIZE * 90 // 100)]
            w(f'{L}-polls.tsv', poll_rows(rows))
            w(f'{L}-wait.tsv', 'seconds\tnone\nword\trunning\nlimit\t300\n')
            w(f'{L}-status.txt', status(cache_hydrate='running', cache_hydrate_total=BLOCKS,
                                        cache_hydrated=PRESENT_A + 200, cache_hydrate_fetched=absent,
                                        cache_hydrate_filled=absent, cache_filled=absent))
            w(f'{L}-vfile.txt', vfile('SKYZVOL3', 'cache', FILES_CACHE))
            w(f'{L}-after.txt', status(cache_evicted=4, cache_passes=3))
            w(f'{L}-restart.txt', status(cache_volume=1))
            w(f'{L}-vfile-restart.txt', vfile('SKYZVOL3', 'cache', FILES_CACHE))
        else:
            rows = [dict(common, cache_hydrate='running', cache_hydrated=PRESENT_A + 300 * k,
                         cache_present_blocks=PRESENT_A + 300 * k, cache_evicted=0,
                         cache_used_image=SIZE * (90 + 3 * k) // 100) for k in range(4)]
            rows.append(dict(common, cache_hydrate='promoted', cache_hydrated=BLOCKS, cache_present_blocks=BLOCKS,
                             cache_evicted=0, cache_used_image=SIZE))
            w(f'{L}-polls.tsv', poll_rows(rows))
            w(f'{L}-wait.tsv', 'seconds\t64\nword\tpromoted\nlimit\t300\n')
            w(f'{L}-status.txt', status(cache_hydrate='promoted', cache_hydrate_total=BLOCKS, cache_hydrated=BLOCKS,
                                        cache_hydrate_fetched=absent, cache_hydrate_filled=absent,
                                        cache_filled=absent))
            w(f'{L}-vfile.txt', vfile())
            w(f'{L}-after.txt', status(cache_evicted=0, cache_passes=0))
            w(f'{L}-restart.txt', status(cache_volume=0))
            w(f'{L}-vfile-restart.txt', vfile())
        for part in ('read', 'restart-read'):
            w(f'{L}-{part}.tsv', read_tsv(salt=DEVICE_A))
            w(f'{L}-{part}.rc', '0\n')
        w(f'{L}-holes.tsv', f'length\t{SIZE}\nallocated\t{SIZE}\n')

    def round_c(self, fs, plant=None):
        L, w = f'{fs}-c', self.w
        w(f'{L}-volume.txt', f'volume id=00 size={SIZE} block=4096 uploads=yes base={HEAD}\n')
        w(f'{L}-part.tsv', read_tsv([i for i in range(CHUNKS) if i != T]))
        w(f'{L}-part.rc', '0\n')
        w(f'{L}-rest.txt', status(cache_present_blocks=BLOCKS - 256))
        w(f'{L}-s1.log', 'skyzfsd: serving device 0 (added)\n')
        w(f'{L}-s2.log', 'skyzfsd: serving device 0 (taken over)\n' + self.plant_log(plant))
        w(f'{L}-s3.log', 'skyzfsd: serving device 0 (taken over)\n')
        w(f'{L}-waiting-wait.tsv', 'seconds\t6\nlimit\t60\n')
        w(f'{L}-waiting-status.txt', status(cache_hydrate='waiting'))
        self.wb(f'{L}-written.bin', WRITTEN)
        w(f'{L}-write.rc', '0\n')
        w(f'{L}-after-write.txt', status(cache_hydrate='waiting', cache_hydrate_fetched=128, cache_hydrate_filled=0))
        rows = [dict(cache_hydrate='waiting'), dict(cache_hydrate='running'), dict(cache_hydrate='promoted')]
        w(f'{L}-polls.tsv', poll_rows(rows))
        w(f'{L}-wait.tsv', 'seconds\t12\nword\tpromoted\nlimit\t300\n')
        w(f'{L}-status.txt', status(cache_hydrate='promoted', cache_hydrate_fetched=256, cache_hydrate_filled=255))
        got = BASE_CHUNK if plant else with_block(BASE_CHUNK, hc.T_BLOCK, WRITTEN)
        for part in ('chunk', 'restart-chunk'):
            self.wb(f'{L}-{part}.bin', got)
            w(f'{L}-{part}.rc', '0\n')
        w(f'{L}-vfile.txt', vfile())
        for part in ('read', 'restart-read'):
            w(f'{L}-{part}.tsv', read_tsv(salt={T: 'e'}))
            w(f'{L}-{part}.rc', '0\n')
        w(f'{L}-restart.txt', status(cache_volume=0))

    def round_k(self, fs, p, plant=None):
        L, w = f'{fs}-{p}', self.w
        w(f'{L}-kill.tsv', 'status\t137\nhow\thook\n')
        w(f'{L}-armed.log', 'skyzfsd: serving device 0 (added)\n' + self.plant_log(plant)
          + f'skyzfsd: test hook --kill-at-promote: killed {p}: the step\n')
        if p == 'new':
            killed = vfile('SKYZVOL2', 'cache', FILES_CACHE + ' volume.new')
        elif p in ('rename', 'sync'):
            killed = vfile(files=FILES_CACHE.replace('copies.img ', ''))
        else:
            killed = vfile()
        if plant:
            # promote-map-first: the map removed before the volume file.
            killed = vfile('SKYZVOL2', 'cache', FILES_CACHE.replace('present.map ', '') + ' volume.new')
        w(f'{L}-vfile-killed.txt', killed)
        if plant:
            w(f'{L}-restart.tsv', 'outcome\tended\nstatus\t1\n')
            w(f'{L}-restart.log', 'skyzfsd: opening the store: the present map is missing or short\n')
            return
        w(f'{L}-restart.tsv', 'outcome\tready\n')
        stale = 'skyzfsd: a promoted volume\'s stale present map was removed: a promotion ...\n'
        w(f'{L}-restart.log', 'skyzfsd: serving device 0 (taken over)\n' + (stale if p in ('rename', 'sync') else ''))
        if p == 'new':
            w(f'{L}-restart-status.txt', status(cache_volume=1, cache_present_blocks=BLOCKS))
            w(f'{L}-vfile-restart.txt', vfile('SKYZVOL2', 'cache', FILES_CACHE))
            w(f'{L}-promote-wait.tsv', 'seconds\t1\nword\tpromoted\nlimit\t120\n')
            w(f'{L}-promote-status.txt', status(cache_hydrate='promoted', cache_hydrate_fetched=0))
            w(f'{L}-vfile-promote.txt', vfile())
            w(f'{L}-promote-s.log', 'skyzfsd: serving device 0 (taken over)\n')
        else:
            w(f'{L}-restart-status.txt', status(cache_volume=0))
            w(f'{L}-vfile-restart.txt', vfile())
        w(f'{L}-read.tsv', read_tsv())
        w(f'{L}-read.rc', '0\n')

    def lines(self):
        rep = cc.Report(self.name)
        try:
            with redirect_stdout(io.StringIO()):
                hc.judge(self.name, self.rdir, SIZE, rep)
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
    name = 'chyd'

    def setUp(self):
        self.c = Course(self.name)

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

    def status(self, fn, **kv):
        self.c.w(fn, status(**kv))


class Plain(Base):
    def test_a_working_daemon_passes_every_line(self):
        got, rc, lines = self.got()
        self.assertEqual(rc, 0, lines)
        bad = {k: v for k, v in got.items() if v not in ('ok', 'INFO')}
        self.assertEqual(bad, {}, lines)
        for fs in hc.FSES:
            for pin in ('base', 'a_planted', 'a_vbase', 'a_cut', 'a_rest', 'a_promoted', 'a_fetched', 'a_file',
                        'a_blocks', 'a_kept', 'a_restart', 'a_restart_blocks', 'a_zeros', 'c_planted', 'c_vbase',
                        'c_rest', 'c_waiting', 'c_promoted', 'c_write_wins', 'c_blocks', 'c_restart'):
                self.assertEqual(got[f'{fs}_{pin}'], 'ok', (fs, pin, lines))
            self.assertEqual(got[f'{fs}_a_holes'], 'INFO')
            self.assertEqual(got[f'{fs}_a_bound'], 'INFO')

    # --- Round a. ---

    def test_never_promoted_fails(self):
        self.c.w('ext4-a-wait.tsv', 'seconds\tnone\nword\trunning\nlimit\t300\n')
        self.assertIn('not promoted', self.assertPin('ext4_a_promoted', 'FAILED', 1))
        self.assertEqual(self.got()[0]['ext4_a_fetched'], 'INFO')

    def test_a_stopped_promotion_fails(self):
        rows = [dict(cache_hydrate='running'), dict(cache_hydrate='stopped')]
        self.c.w('xfs-a-polls.tsv', poll_rows(rows))
        self.assertPin('xfs_a_promoted', 'FAILED', 1)

    def test_promoted_with_no_running_fails(self):
        rows = [dict(cache_hydrate='promoted', upload_eviction='allowed', cache_evicted=0, cache_present_blocks=1)]
        self.c.w('ext4-a-polls.tsv', poll_rows(rows))
        self.assertIn('running', self.assertPin('ext4_a_promoted', 'FAILED', 1))

    def test_no_status_read_at_all_is_the_rigs_not_waiting(self):
        self.c.w('ext4-a-polls.tsv', poll_rows([{}, {}]))
        self.assertPin('ext4_a_promoted', 'ERROR', 2)
        self.assertPin('ext4_a_kept', 'ERROR', 2)

    def test_an_empty_status_is_the_rigs_not_waiting(self):
        self.c.w('ext4-a-restart.txt', '')
        self.assertPin('ext4_a_restart', 'ERROR', 2)

    def test_present_at_the_walks_start_from_serve_2(self):
        # Serve 1 evicted 128 blocks after its status at rest: the blocks
        # absent at the walk's start are serve 2's, not serve 1's at rest.
        self.status('ext4-a-rest.txt', cache_present_blocks=PRESENT_A + 128, cache_volume=1, cache_bound=BOUND_A,
                    cache_used_state=STATE)
        self.assertPin('ext4_a_fetched', 'ok', 0)
        self.assertIn(str(PRESENT_A), self.assertPin('ext4_a_rest', 'ok', 0))

    def test_more_present_at_serve_2s_start_than_at_rest_is_not_reached(self):
        self.status('ext4-a-s2-start.txt', cache_hydrate='running', cache_hydrated=PRESENT_A + 100,
                    cache_hydrate_total=BLOCKS, cache_hydrate_filled=0)
        self.assertPin('ext4_a_rest', 'ERROR', 2)

    def test_no_first_status_of_serve_2_is_the_rigs(self):
        self.c.drop('xfs-a-s2-start.txt')
        self.assertPin('xfs_a_rest', 'ERROR', 2)

    def test_no_hydrate_key_waits(self):
        self.c.w('ext4-a-polls.tsv', poll_rows([dict(cache_present_blocks=1), dict(cache_present_blocks=2)]))
        self.assertPin('ext4_a_promoted', 'WAITING')

    def a_status(self, **kv):
        absent = BLOCKS - PRESENT_A
        st = dict(cache_hydrate='promoted', cache_hydrate_total=BLOCKS, cache_hydrated=BLOCKS,
                  cache_hydrate_fetched=absent, cache_hydrate_filled=absent, cache_filled=absent)
        st.update(kv)
        self.c.w('ext4-a-status.txt', status(**{k: v for k, v in st.items() if v is not None}))

    def test_a_block_skipped_by_the_walk_fails(self):
        # The walk asked for one block fewer than were absent, and no read filled any.
        absent = BLOCKS - PRESENT_A
        self.a_status(cache_hydrate_fetched=absent - 1, cache_hydrate_filled=absent - 1, cache_filled=absent - 1)
        self.assertPin('ext4_a_fetched', 'FAILED', 1)

    def test_fetches_beyond_the_absent_fail(self):
        absent = BLOCKS - PRESENT_A
        self.a_status(cache_hydrate_fetched=absent + 64)
        self.assertPin('ext4_a_fetched', 'FAILED', 1)

    def test_a_fill_count_that_is_not_the_absent_fails(self):
        absent = BLOCKS - PRESENT_A
        self.a_status(cache_filled=absent + 10)
        self.assertPin('ext4_a_fetched', 'FAILED', 1)

    def test_fetches_short_by_a_reads_fills_pass(self):
        # A read filled 30 blocks the walk then had no need to ask for.
        absent = BLOCKS - PRESENT_A
        self.a_status(cache_hydrate_fetched=absent - 30, cache_hydrate_filled=absent - 30)
        self.assertPin('ext4_a_fetched', 'ok', 0)

    def test_not_every_block_local_fails(self):
        self.a_status(cache_hydrated=BLOCKS - 1)
        self.assertPin('ext4_a_fetched', 'FAILED', 1)

    def test_a_missing_count_waits(self):
        self.a_status(cache_hydrate_fetched=None)
        self.assertPin('ext4_a_fetched', 'WAITING')

    def test_the_volume_file_not_complete_fails(self):
        self.c.w('ext4-a-vfile.txt', vfile('SKYZVOL3', 'cache', FILES_COMPLETE))
        self.assertPin('ext4_a_file', 'FAILED', 1)

    def test_the_map_left_fails(self):
        self.c.w('xfs-a-vfile.txt', vfile(files=FILES_COMPLETE + ' present.map'))
        self.assertPin('xfs_a_file', 'FAILED', 1)

    def test_volume_new_left_fails(self):
        self.c.w('ext4-a-vfile.txt', vfile(files=FILES_COMPLETE + ' volume.new'))
        self.assertPin('ext4_a_file', 'FAILED', 1)

    def test_a_block_that_differs_after_the_promotion_fails(self):
        self.c.w('ext4-a-read.tsv', read_tsv(salt={3: 'f'}))
        self.assertPin('ext4_a_blocks', 'FAILED', 1)

    def test_a_read_that_stopped_on_the_device_fails(self):
        self.c.w('ext4-a-read.tsv', read_tsv(range(3)).replace('\tok\n', '\tchunk 3: EIO\n'))
        self.c.w('ext4-a-read.rc', '1\n')
        self.assertPin('ext4_a_blocks', 'FAILED', 1)

    def test_a_read_past_its_limit_is_the_rigs(self):
        self.c.w('ext4-a-read.rc', '124\n')
        self.assertPin('ext4_a_blocks', 'ERROR')

    def test_evicted_during_the_walk_fails(self):
        rows = [dict(cache_hydrate='running', upload_eviction='allowed', cache_evicted=0, cache_present_blocks=700),
                dict(cache_hydrate='running', upload_eviction='allowed', cache_evicted=1, cache_present_blocks=900),
                dict(cache_hydrate='promoted', upload_eviction='allowed', cache_evicted=1,
                     cache_present_blocks=BLOCKS)]
        self.c.w('ext4-a-polls.tsv', poll_rows(rows))
        self.assertIn('cache_evicted', self.assertPin('ext4_a_kept', 'FAILED', 1))

    def test_present_falling_fails(self):
        rows = [dict(cache_hydrate='running', upload_eviction='allowed', cache_evicted=0, cache_present_blocks=900),
                dict(cache_hydrate='running', upload_eviction='allowed', cache_evicted=0, cache_present_blocks=800),
                dict(cache_hydrate='promoted', upload_eviction='allowed', cache_evicted=0,
                     cache_present_blocks=BLOCKS)]
        self.c.w('ext4-a-polls.tsv', poll_rows(rows))
        self.assertIn('fell', self.assertPin('ext4_a_kept', 'FAILED', 1))

    def test_evicted_after_the_promotion_fails(self):
        self.status('xfs-a-after.txt', cache_evicted=3, cache_passes=1)
        self.assertPin('xfs_a_kept', 'FAILED', 1)

    def test_eviction_never_allowed_is_not_reached(self):
        rows = [dict(cache_hydrate='running', upload_eviction='not_told', cache_evicted=0, cache_present_blocks=900),
                dict(cache_hydrate='promoted', upload_eviction='allowed', cache_evicted=0,
                     cache_present_blocks=BLOCKS)]
        self.c.w('ext4-a-polls.tsv', poll_rows(rows))
        self.assertPin('ext4_a_kept', 'ERROR', 2)

    def test_no_cut_committed_is_not_reached(self):
        self.c.w('ext4-a-drain.txt', 'seconds 300\nupload_state uploading\ncuts_held 1\n')
        self.assertIn('upload_state', self.assertPin('ext4_a_cut', 'ERROR', 2))
        self.assertIn('no cut', self.assertPin('ext4_a_kept', 'ERROR', 2))

    def test_a_cut_held_at_the_drain_is_not_reached(self):
        self.c.w('xfs-a-drain.txt', 'seconds 300\nupload_state idle\ncuts_held 1\n')
        self.assertPin('xfs_a_cut', 'ERROR', 2)

    def test_head_not_moved_by_the_cut_is_not_reached(self):
        self.c.w('ext4-a-row.txt', f'head\t{HEAD}\t3\nrow\t0a0b\t7\t42\n')
        self.assertIn('did not move', self.assertPin('ext4_a_cut', 'ERROR', 2))

    def test_no_drain_is_the_rigs(self):
        self.c.drop('ext4-a-drain.txt')
        self.assertPin('ext4_a_cut', 'ERROR', 2)

    def test_round_a_held_to_its_own_base(self):
        # The device as the phase's base, from before the cut: chunk 1 differs.
        self.c.w('ext4-a-read.tsv', read_tsv(salt=LABELS))
        self.assertIn('(1)', self.assertPin('ext4_a_blocks', 'FAILED', 1))

    def test_round_a_held_to_serve_1s_read_where_it_read(self):
        # Head where serve 1 read: the labels it wrote after the cut differ.
        self.c.w('ext4-a-read.tsv', read_tsv(salt=CUT))
        self.assertIn(f'(0 {CHUNKS - 1})', self.assertPin('ext4_a_blocks', 'FAILED', 1))

    def test_an_absent_chunk_not_as_head_fails(self):
        self.c.w('xfs-a-restart-read.tsv', read_tsv(salt={**DEVICE_A, CHUNKS - 2: 'e'}))
        self.assertIn(f'({CHUNKS - 2})', self.assertPin('xfs_a_restart_blocks', 'FAILED', 1))

    def test_serve_1_not_reading_the_last_chunk_is_not_reached(self):
        self.c.w('ext4-a-part.tsv', read_tsv(range(CHUNKS - 2), salt=DEVICE_A))
        self.assertPin('ext4_a_rest', 'ERROR', 2)

    def test_round_as_base_not_read_is_the_rigs(self):
        self.c.drop('xfs-a-base.tsv')
        self.assertPin('xfs_a_blocks', 'ERROR', 2)
        self.assertPin('xfs_a_zeros', 'ERROR', 2)

    def test_the_image_never_where_a_pass_begins_is_not_reached(self):
        rows = [dict(cache_hydrate='running', upload_eviction='allowed', cache_evicted=0, cache_present_blocks=900,
                     cache_used_image=SIZE * 94 // 100),
                dict(cache_hydrate='promoted', upload_eviction='allowed', cache_evicted=0,
                     cache_present_blocks=BLOCKS, cache_used_image=SIZE)]
        self.c.w('ext4-a-polls.tsv', poll_rows(rows))
        self.assertIn('95 %', self.assertPin('ext4_a_kept', 'ERROR', 2))

    def test_a_rest_with_no_bound_is_the_rigs(self):
        self.status('ext4-a-rest.txt', cache_present_blocks=PRESENT_A, cache_volume=1)
        self.assertPin('ext4_a_kept', 'ERROR', 2)

    def test_a_restart_served_as_cache_fails(self):
        self.status('ext4-a-restart.txt', cache_volume=1)
        self.assertPin('ext4_a_restart', 'FAILED', 1)

    def test_a_restart_whose_file_says_cache_fails(self):
        self.c.w('xfs-a-vfile-restart.txt', vfile('SKYZVOL2', 'cache', FILES_CACHE))
        self.assertPin('xfs_a_restart', 'FAILED', 1)

    def test_a_restart_with_no_cache_volume_key_waits(self):
        self.status('ext4-a-restart.txt', state='serving')
        self.assertPin('ext4_a_restart', 'WAITING')

    def test_a_block_that_differs_in_the_restart_fails(self):
        self.c.w('xfs-a-restart-read.tsv', read_tsv(salt={7: 'f'}))
        self.assertPin('xfs_a_restart_blocks', 'FAILED', 1)

    def test_a_zero_block_that_reads_data_fails(self):
        # Chunk 0's sha left as the base's: only the zero blocks tell.
        self.c.w('ext4-a-restart-read.tsv', read_tsv(zeros={0: 0x0f}, salt=DEVICE_A))
        detail = self.assertPin('ext4_a_zeros', 'FAILED', 1)
        self.assertIn('4 in the restart', detail)
        self.assertEqual(self.got()[0]['ext4_a_restart_blocks'], 'ok')

    def test_zeros_where_the_base_has_data_fail_the_blocks(self):
        self.c.w('ext4-a-read.tsv', read_tsv(zeros={0: 0xff, 2: 0x1}, salt={**DEVICE_A, 2: 'd'}))
        self.assertIn('1 blocks zeros', self.assertPin('ext4_a_blocks', 'FAILED', 1))

    def test_holes_are_reported(self):
        self.c.w('ext4-a-holes.tsv', f'length\t{SIZE}\nallocated\t{SIZE - 32768}\nhole\t0\t32768\n')
        self.assertIn('8 of the base\'s zero blocks lie in a hole', self.assertPin('ext4_a_holes', 'INFO', 0))

    def test_serve_1_not_at_rest_is_not_reached(self):
        self.c.drop('ext4-a-rest.txt')
        self.assertPin('ext4_a_rest', 'ERROR', 2)
        self.assertEqual(self.got()[0]['ext4_a_fetched'], 'INFO')

    def test_another_base_is_the_rigs(self):
        self.c.w('ext4-a-volume.txt', f'volume id=00 size={SIZE} block=4096 uploads=yes base={"cd" * 32}\n')
        self.assertPin('ext4_a_vbase', 'ERROR', 2)

    def test_a_plant_said_with_none_asked_is_the_rigs(self):
        self.c.w('ext4-a-s2.log', 'skyzfsd: test hook --plant hydrate-evicts: planted, ...\n')
        self.assertPin('ext4_a_planted', 'ERROR', 2)

    # --- Round c. ---

    def test_the_fetch_over_the_write_fails(self):
        self.c.wb('ext4-c-chunk.bin', BASE_CHUNK)
        self.assertIn('went over the write', self.assertPin('ext4_c_write_wins', 'FAILED', 1))

    def test_a_write_refused_fails(self):
        self.c.w('xfs-c-write.rc', '1\n')
        self.c.w('xfs-c-write.err', 'dd: error writing: Input/output error\n')
        self.assertPin('xfs_c_write_wins', 'FAILED', 1)

    def test_another_block_of_the_chunk_that_differs_fails(self):
        self.c.wb('ext4-c-chunk.bin', with_block(with_block(BASE_CHUNK, hc.T_BLOCK, WRITTEN), 9, bytes(4096)))
        self.assertPin('ext4_c_blocks', 'FAILED', 1)
        self.assertEqual(self.got()[0]['ext4_c_write_wins'], 'ok')

    def test_another_chunk_that_differs_fails(self):
        self.c.w('ext4-c-read.tsv', read_tsv(salt={T: 'e', 1: 'f'}))
        self.assertPin('ext4_c_blocks', 'FAILED', 1)

    def test_the_restart_losing_the_write_fails(self):
        self.c.wb('xfs-c-restart-chunk.bin', BASE_CHUNK)
        self.assertPin('xfs_c_restart', 'FAILED', 1)

    def test_the_restart_as_cache_fails(self):
        self.status('ext4-c-restart.txt', cache_volume=1)
        self.assertPin('ext4_c_restart', 'FAILED', 1)

    def test_never_waiting_is_not_reached(self):
        self.c.w('ext4-c-waiting-wait.tsv', 'seconds\tnone\nlimit\t60\n')
        self.assertPin('ext4_c_waiting', 'ERROR', 2)

    def test_a_fill_before_the_write_is_not_reached(self):
        self.status('ext4-c-after-write.txt', cache_hydrate='waiting', cache_hydrate_fetched=128,
                    cache_hydrate_filled=64)
        self.assertPin('ext4_c_waiting', 'ERROR', 2)

    def test_round_c_not_promoted_fails(self):
        self.c.w('ext4-c-wait.tsv', 'seconds\tnone\nword\twaiting\nlimit\t300\n')
        self.assertPin('ext4_c_promoted', 'FAILED', 1)
        self.assertEqual(self.got()[0]['ext4_c_write_wins'], 'INFO')

    def test_serve_1_with_another_chunk_absent_is_not_reached(self):
        self.status('ext4-c-rest.txt', cache_present_blocks=BLOCKS - 300)
        self.assertPin('ext4_c_rest', 'ERROR', 2)

    def test_a_chunk_read_short_is_the_rigs(self):
        self.c.wb('ext4-c-chunk.bin', BASE_CHUNK[:4096])
        self.assertPin('ext4_c_write_wins', 'ERROR', 2)

    # --- The course. ---

    def test_a_round_not_begun_is_the_rigs(self):
        self.c.w('rounds.tsv', 'ext4-a\t-\next4-c\t-\nxfs-a\t-\n')
        self.assertPin('xfs_c_round', 'ERROR', 2)

    def test_a_base_not_read_whole_is_the_rigs(self):
        self.c.w('xfs-base.tsv', read_tsv(range(3)))
        got, rc, lines = self.got()
        self.assertEqual(got['xfs_base'], 'ERROR', lines)
        self.assertEqual(got['xfs_a_round'], 'ERROR', lines)

    def test_no_hydrate_in_the_help_waits(self):
        self.c.w('hooks.txt', 'missing --hydrate\n')
        got, rc, lines = self.got()
        self.assertEqual(got, {'hooks': 'WAITING'}, lines)
        self.assertEqual(rc, 0)

    def test_a_verdict_of_the_course_fails(self):
        self.c.w('verdicts.tsv', 'daemon_stopped\tserve 7 ended with 1 on SIGTERM\n')
        self.assertPin('course_daemon_stopped', 'FAILED', 1)

    def test_the_rigs_own_error_is_said(self):
        self.c.w('rig-error.txt', 'node B\'s get of head (xfs) failed\n')
        self.assertPin('rig_error', 'ERROR', 2)


class Kill(Base):
    name = 'chydk'

    def test_a_working_daemon_passes_every_line(self):
        got, rc, lines = self.got()
        self.assertEqual(rc, 0, lines)
        bad = {k: v for k, v in got.items() if v not in ('ok', 'INFO')}
        self.assertEqual(bad, {}, lines)
        for fs in hc.FSES:
            for p in hc.POINTS:
                for pin in ('planted', 'reached', 'restart', 'state', 'blocks'):
                    self.assertEqual(got[f'{fs}_{p}_{pin}'], 'ok', (fs, p, pin))
            self.assertEqual(got[f'{fs}_new_promote'], 'ok')

    def test_a_point_not_reached_is_the_rigs(self):
        self.c.w('ext4-sync-kill.tsv', 'status\t137\nhow\trig\n')
        self.c.w('ext4-sync-armed.log', 'skyzfsd: serving device 0 (added)\n')
        got, rc, lines = self.got()
        self.assertEqual(got['ext4_sync_reached'], 'ERROR', lines)
        self.assertEqual(got['ext4_sync_state'], 'INFO', lines)
        self.assertEqual(rc, 2)

    def test_an_armed_serve_that_ended_0_did_not_reach(self):
        self.c.w('xfs-rename-kill.tsv', 'status\t0\nhow\thook\n')
        self.assertPin('xfs_rename_reached', 'ERROR', 2)

    def test_a_restart_refused_fails(self):
        self.c.w('ext4-remove-restart.tsv', 'outcome\tended\nstatus\t1\n')
        got, rc, lines = self.got()
        self.assertEqual(got['ext4_remove_restart'], 'FAILED', lines)
        self.assertEqual(got['ext4_remove_state'], 'INFO', lines)
        self.assertEqual(got['ext4_remove_blocks'], 'INFO', lines)
        self.assertEqual(rc, 1)

    def test_new_restarted_as_complete_fails(self):
        self.c.w('ext4-new-vfile-restart.txt', vfile())
        self.assertPin('ext4_new_state', 'FAILED', 1)

    def test_new_promoted_with_volume_new_left_fails(self):
        self.c.w('ext4-new-vfile-promote.txt', vfile(files=FILES_COMPLETE + ' volume.new'))
        self.assertIn('volume.new', self.assertPin('ext4_new_promote', 'FAILED', 1))

    def test_new_with_a_block_absent_fails(self):
        self.status('xfs-new-restart-status.txt', cache_volume=1, cache_present_blocks=BLOCKS - 1)
        self.assertPin('xfs_new_state', 'FAILED', 1)

    def test_new_with_no_map_fails(self):
        self.c.w('ext4-new-vfile-restart.txt', vfile('SKYZVOL2', 'cache', FILES_COMPLETE))
        self.assertPin('ext4_new_state', 'FAILED', 1)

    def test_rename_with_the_map_kept_fails(self):
        self.c.w('ext4-rename-vfile-restart.txt', vfile(files=FILES_COMPLETE + ' present.map'))
        self.assertPin('ext4_rename_state', 'FAILED', 1)

    def test_sync_with_no_stale_line_fails(self):
        self.c.w('xfs-sync-restart.log', 'skyzfsd: serving device 0 (taken over)\n')
        self.assertIn('stale', self.assertPin('xfs_sync_state', 'FAILED', 1))

    def test_rename_served_as_cache_fails(self):
        self.status('ext4-rename-restart-status.txt', cache_volume=1)
        self.assertPin('ext4_rename_state', 'FAILED', 1)

    def test_remove_left_cache_fails(self):
        self.c.w('xfs-remove-vfile-restart.txt', vfile('SKYZVOL2', 'cache', FILES_CACHE))
        self.assertPin('xfs_remove_state', 'FAILED', 1)

    def test_remove_needs_no_stale_line(self):
        self.assertNotIn('stale', self.assertPin('ext4_remove_state', 'ok', 0))

    def test_a_block_that_differs_after_a_kill_fails(self):
        self.c.w('ext4-rename-read.tsv', read_tsv(salt={5: 'c'}))
        self.assertPin('ext4_rename_blocks', 'FAILED', 1)

    def test_new_promoted_with_a_fetch_fails(self):
        self.status('ext4-new-promote-status.txt', cache_hydrate='promoted', cache_hydrate_fetched=64)
        self.assertIn('fetched', self.assertPin('ext4_new_promote', 'FAILED', 1))

    def test_new_not_promoted_fails(self):
        self.c.w('xfs-new-promote-wait.tsv', 'seconds\tnone\nword\trunning\nlimit\t120\n')
        self.assertPin('xfs_new_promote', 'FAILED', 1)

    def test_new_promoted_with_the_map_kept_fails(self):
        self.c.w('ext4-new-vfile-promote.txt', vfile(files=FILES_COMPLETE + ' present.map'))
        self.assertPin('ext4_new_promote', 'FAILED', 1)

    def test_no_kill_point_in_the_help_waits(self):
        self.c.w('hooks.txt', 'missing --kill-at-promote\n')
        self.assertEqual(self.got()[0], {'hooks': 'WAITING'})


class Control(Base):
    name = 'chydc'

    def test_each_plant_caught_by_its_own_pin(self):
        got, rc, lines = self.got()
        for key in ('ctl_evicts', 'ctl_overwrites', 'ctl_map_first'):
            self.assertEqual(got[key], 'CAUGHT', lines)
        self.assertEqual(rc, 0, lines)
        self.assertNotIn('ERROR', got.values(), lines)
        self.assertIn('ext4_a_kept', lines['ctl_evicts'][1])
        self.assertIn('ext4_c_write_wins', lines['ctl_overwrites'][1])
        self.assertIn('ext4_new_restart', lines['ctl_map_first'][1])
        self.assertTrue(lines['ext4_a_kept'][1].startswith('(under --plant hydrate-evicts) FAILED'))

    def test_evicts_not_seen_by_kept_is_failed(self):
        rows = [dict(cache_hydrate='running', upload_eviction='allowed', cache_evicted=0, cache_present_blocks=900,
                     cache_used_image=SIZE * 96 // 100),
                dict(cache_hydrate='promoted', upload_eviction='allowed', cache_evicted=0,
                     cache_present_blocks=BLOCKS, cache_used_image=SIZE)]
        self.c.w('ext4-a-polls.tsv', poll_rows(rows))
        self.status('ext4-a-after.txt', cache_evicted=0)
        self.assertPin('ctl_evicts', 'FAILED', 1)

    def test_evicts_with_eviction_never_allowed_shows_nothing(self):
        rows = [dict(cache_hydrate='running', upload_eviction='not_told', cache_evicted=0, cache_present_blocks=900)]
        self.c.w('ext4-a-polls.tsv', poll_rows(rows))
        self.assertPin('ctl_evicts', 'ERROR', 2)

    def test_evicts_with_no_cut_shows_nothing(self):
        self.c.w('ext4-a-drain.txt', 'seconds 300\nupload_state uploading\ncuts_held 1\n')
        self.assertPin('ctl_evicts', 'ERROR', 2)

    def test_overwrites_not_seen_is_failed(self):
        self.c.wb('ext4-c-chunk.bin', with_block(BASE_CHUNK, hc.T_BLOCK, WRITTEN))
        self.assertPin('ctl_overwrites', 'FAILED', 1)

    def test_overwrites_with_no_write_under_fetch_shows_nothing(self):
        self.status('ext4-c-after-write.txt', cache_hydrate='running', cache_hydrate_fetched=256,
                    cache_hydrate_filled=256)
        self.assertPin('ctl_overwrites', 'ERROR', 2)

    def test_map_first_with_a_restart_served_is_failed(self):
        self.c.w('ext4-new-restart.tsv', 'outcome\tready\n')
        self.status('ext4-new-restart-status.txt', cache_volume=1, cache_present_blocks=BLOCKS)
        self.c.w('ext4-new-vfile-restart.txt', vfile('SKYZVOL2', 'cache', FILES_CACHE))
        self.c.w('ext4-new-read.tsv', read_tsv())
        self.c.w('ext4-new-read.rc', '0\n')
        self.c.w('ext4-new-promote-wait.tsv', 'seconds\t1\nword\tpromoted\nlimit\t120\n')
        self.status('ext4-new-promote-status.txt', cache_hydrate='promoted', cache_hydrate_fetched=0)
        self.c.w('ext4-new-vfile-promote.txt', vfile())
        self.assertPin('ctl_map_first', 'FAILED', 1)

    def test_map_first_not_reached_shows_nothing(self):
        self.c.w('ext4-new-kill.tsv', 'status\t1\nhow\tearly\n')
        self.assertPin('ctl_map_first', 'ERROR', 2)

    def test_a_plant_not_said_shows_nothing(self):
        self.c.w('ext4-c-s2.log', 'skyzfsd: serving device 0 (taken over)\n')
        self.assertPin('ctl_overwrites', 'ERROR', 2)

    def test_overwrites_with_a_refused_write_is_not_caught(self):
        self.c.w('ext4-c-write.rc', '1\n')
        self.c.w('ext4-c-write.err', 'dd: error writing: Input/output error\n')
        got, rc, lines = self.got()
        self.assertEqual(got['ctl_overwrites'], 'ERROR', lines)
        self.assertIn('refused', lines['ctl_overwrites'][1])

    def test_overwrites_with_neither_bytes_is_not_caught(self):
        self.c.wb('ext4-c-chunk.bin', with_block(BASE_CHUNK, hc.T_BLOCK, bytes(4096)))
        self.c.wb('ext4-c-restart-chunk.bin', with_block(BASE_CHUNK, hc.T_BLOCK, bytes(4096)))
        self.assertPin('ctl_overwrites', 'ERROR', 2)

    def test_map_first_refused_for_another_reason_is_not_caught(self):
        self.c.w('ext4-new-restart.log', 'skyzfsd: opening the store: the volume is locked by another serve\n')
        got, rc, lines = self.got()
        self.assertEqual(got['ctl_map_first'], 'ERROR', lines)
        self.assertIn('missing or short', lines['ctl_map_first'][1])

    def test_map_first_with_the_map_left_by_the_kill_is_not_caught(self):
        self.c.w('ext4-new-vfile-killed.txt', vfile('SKYZVOL2', 'cache', FILES_CACHE + ' volume.new'))
        self.assertPin('ctl_map_first', 'ERROR', 2)

    def test_a_plant_missing_from_the_help_waits(self):
        self.c.w('plant.txt', 'offered hydrate-evicts\nmissing hydrate-overwrites\noffered promote-map-first\n')
        self.c.w('rounds.tsv', 'ext4-a\thydrate-evicts\next4-new\tpromote-map-first\n')
        got, rc, lines = self.got()
        self.assertEqual(got['ctl_overwrites'], 'WAITING', lines)
        self.assertNotIn('ext4_c_write_wins', got)
        self.assertEqual(got['ctl_evicts'], 'CAUGHT', lines)

    def test_a_planted_round_not_begun_is_the_rigs(self):
        self.c.w('rounds.tsv', 'ext4-a\thydrate-evicts\next4-c\thydrate-overwrites\n')
        self.assertPin('ext4_new_round', 'ERROR', 2)


class Tools(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.mkdtemp()

    def tearDown(self):
        shutil.rmtree(self.d)

    def vol(self, data, extra=()):
        v = os.path.join(self.d, 'v')
        os.makedirs(v, exist_ok=True)
        with open(os.path.join(v, 'volume'), 'wb') as fh:
            fh.write(data)
        for n in extra:
            open(os.path.join(v, n), 'w').close()
        out = os.path.join(self.d, 'out.txt')
        hc.vfile(v, out)
        with open(out) as fh:
            return fh.read()

    def test_a_version_1_file_is_complete(self):
        t = self.vol(b'SKYZVOL1' + bytes(52), ['home.img'])
        self.assertIn('magic\tSKYZVOL1\npolicy\tcomplete\nfiles\thome.img volume\n', t)

    def test_a_version_2_file_holds_its_policy(self):
        self.assertIn('policy\tcache', self.vol(b'SKYZVOL2' + bytes(48) + (1).to_bytes(4, 'little') + bytes(4)))
        self.assertIn('policy\tcomplete', self.vol(b'SKYZVOL2' + bytes(48) + bytes(4) + bytes(4)))

    def test_a_version_3_file_is_cache(self):
        data = b'SKYZVOL3' + bytes(48) + (1).to_bytes(4, 'little') + bytes(20)
        self.assertIn('magic\tSKYZVOL3\npolicy\tcache', self.vol(data))

    def test_no_volume_file(self):
        v = os.path.join(self.d, 'empty')
        os.makedirs(v)
        out = os.path.join(self.d, 'o')
        hc.vfile(v, out)
        with open(out) as fh:
            self.assertIn('magic\tnone', fh.read())

    def test_holes_of_a_sparse_file(self):
        p = os.path.join(self.d, 'img')
        with open(p, 'wb') as fh:
            fh.truncate(4 * MIB)
            fh.seek(MIB)
            fh.write(b'x' * MIB)
        out = os.path.join(self.d, 'h')
        hc.holes(p, out)
        with open(out) as fh:
            t = fh.read()
        self.assertIn(f'length\t{4 * MIB}\n', t)
        rows = [ln.split('\t') for ln in t.splitlines() if ln.startswith('hole\t')]
        # Where the file system says where holes are, the written MiB is in none.
        for _, a, b in rows:
            self.assertFalse(int(a) < 2 * MIB and MIB < int(b) and not (int(b) <= MIB or int(a) >= 2 * MIB))


if __name__ == '__main__':
    unittest.main()
