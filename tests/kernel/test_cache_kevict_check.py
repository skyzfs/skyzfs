#!/usr/bin/env python3
"""Tests of cache_kevict_check.py (the course ckevict): a recording that
passes, then one fault planted a pin, each caught by its own line (FAILED
for the daemon's, ERROR for the rig's), the control's CAUGHT, MISSED and
ERROR, and the reader against a file. No kernel, no daemon.

Run: python3 tests/kernel/test_cache_kevict_check.py -v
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
import cache_kevict_check as kc  # noqa: E402

CHUNKS = 4
SIZE = CHUNKS * kc.CHUNK
FULL = (1 << kc.BLOCKS) - 1
POOL_STATUS = """  pool: skzcut
 state: ONLINE
config:

\tNAME          STATE     READ WRITE CKSUM
\tskzcut        ONLINE       0     0     0
\t  ublkb0      ONLINE       0     0     0

errors: No known data errors
"""


def daemon_plant_line(name):
    """The line the daemon says for `--plant NAME`, from its source
    (bins/skyzfsd/src/serve.rs), not from the check's constant."""
    import re
    with open(os.path.join(HERE, '..', '..', 'bins', 'skyzfsd', 'src', 'serve.rs')) as fh:
        src = fh.read()
    m = re.search(r'"(skyzfsd: test hook --plant \{name\}: planted[^"\\]*)\\n"', src)
    if not m:
        raise AssertionError('serve.rs says no line for a plant')
    return m.group(1).replace('{name}', name)


LINES = {
    'mark': 'mark:1: eviction 1 cleared the marks of chunks [2, 3] in memory, before the map\'s pages are written',
    'page': 'page:1: eviction 1 wrote the map\'s pages, before the map\'s sync',
    'sync': 'sync:1: eviction 1 synced the map, before its punches',
    'punch': 'punch:1: eviction 1 punched chunk 2',
}


def sha(i, salt=''):
    return f'{i:02x}{salt}'.ljust(64, 'a')[:64]


def read_text(chunks, zeros=None, status='ok', size=None):
    """The reader's file of CHUNKS (an index, or (index, digest)); ZEROS: index -> zero blocks."""
    zeros = zeros or {}
    out = ''
    for c in chunks:
        i, d = c if isinstance(c, tuple) else (c, sha(c))
        out += f'C\t{i}\t{d}\t{zeros.get(i, 0):x}\n'
    done = len(chunks) * kc.CHUNK if size is None else size
    return out + f'end\t{done}\t{status}\n'


def status(**kv):
    base = {'state': 'serving', 'status_version': '25', 'cache_present_blocks': '512', 'cache_slots_used': '2',
            'cache_used_image': str(2 * kc.CHUNK), 'cache_filled': '1024', 'cache_evicted': '3',
            'cache_passes': '2'}
    base.update({k: str(v) for k, v in kv.items()})
    return ''.join(f'{k} {v}\n' for k, v in base.items() if v != 'DROP')


class Recording:
    """A recording of ckevict that passes, in a temporary directory."""

    def __init__(self):
        self.dir = tempfile.mkdtemp()
        self.k = os.path.join(self.dir, 'k')
        os.makedirs(self.k)
        w = self.write
        w('hooks.txt', 'ok\n')
        w('verdicts.tsv', '')
        w('record.tsv', read_text(range(CHUNKS)))
        w('record.rc', '0\n')
        w('status-record.txt', status())
        rounds = ''.join(f'{p}\t{p}\t-\n' for p in kc.POINTS) + 'ctl\tpunch\tpunch-first\n'
        w('rounds.tsv', rounds)
        for p in kc.POINTS:
            self.round(p, p)
        self.round('ctl', 'punch', plant=True)
        # The control: the punched chunk reads as zeros after the restart.
        w('ctl-named.tsv', f'C\t2\t{sha(2, "e")}\t{FULL:x}\nend\t{kc.CHUNK}\tok\n')
        w('ro-import.rc', '0\n')
        w('pool-status.txt', POOL_STATUS)
        w('files.tsv', 'k1\t' + 'b' * 64 + '\nk2\t' + 'c' * 64 + '\n')
        w('digests.tsv', 'k1\t' + 'b' * 64 + '\t' + 'b' * 64 + '\nk2\t' + 'c' * 64 + '\t' + 'c' * 64 + '\n')
        w('seed-want.sha256', 'd' * 64 + '  f1\n')
        w('seed-read.sha256', 'd' * 64 + '  f1\n')

    def round(self, label, point, plant=False):
        w = self.write
        w(f'{label}-kill.tsv', '137\thook\t812\n')
        log = 'skyzfsd: serving device 0 (taken over)\n'
        if plant:
            log += daemon_plant_line(kc.PLANT) + '\n'
        w(f'{label}-armed.log', log + kc.HOOK_LINE + LINES[point] + '\n')
        w(f'{label}-start.txt', status(cache_evicted=0))
        named = kc.named_in(kc.HOOK_LINE + LINES[point])
        w(f'{label}-named.tsv', read_text(named) if named else 'end\t0\tnone named\n')
        w(f'{label}-named.rc', '0\n')
        w(f'{label}-read.tsv', read_text(range(CHUNKS)))
        w(f'{label}-read.rc', '0\n')
        w(f'{label}-after.txt', status())
        w(f'{label}-trigger.rc', '0\n')
        w(f'{label}-prenamed.txt', status(cache_evicted=0))
        restart = 'skyzfsd: serving device 0 (taken over)\n'
        if plant:
            restart += daemon_plant_line(kc.RESTART_PLANT) + '\n'
        w(f'{label}-restart.log', restart)

    def write(self, name, text):
        with open(os.path.join(self.k, name), 'w') as fh:
            fh.write(text)

    def remove(self, name):
        os.remove(os.path.join(self.k, name))

    def judge(self):
        rep = cc.Report('ckevict')
        try:
            with redirect_stdout(io.StringIO()):
                kc.judge(self.dir, SIZE, rep)
        except cc.RigError as e:
            return {'rig_error': ('ERROR', str(e))}, 2
        out = {}
        for ln in rep.lines:
            k, v, d = ln.split('\t', 2)
            out[k] = (v, d)
        return out, rep.rc

    def close(self):
        shutil.rmtree(self.dir)


class Check(unittest.TestCase):
    def setUp(self):
        self.r = Recording()

    def tearDown(self):
        self.r.close()

    def verdicts(self):
        lines, rc = self.r.judge()
        return {k: v for k, (v, _) in lines.items()}, rc

    def assertLine(self, key, want):
        got, rc = self.verdicts()
        self.assertEqual(got.get(key), want, f'{key}: {got}')
        return got, rc

    def test_the_recording_passes(self):
        got, rc = self.verdicts()
        self.assertEqual(rc, 0, got)
        for p in kc.POINTS:
            for pin in ('reached', 'ready', 'status_version', 'named', 'blocks', 'zeros', 'present', 'cover',
                        'evicted_after'):
                self.assertEqual(got[f'{p}_{pin}'], 'ok', f'{p}_{pin}')
        for k in ('hooks', 'record', 'base_not_zeros', 'pool_import', 'pool_clean', 'pool_files', 'ctl_planted'):
            self.assertEqual(got[k], 'ok', k)
        self.assertEqual(got['ctl_punch_first'], 'CAUGHT')
        self.assertEqual(got['ctl_named'], 'INFO')

    def test_a_daemon_without_the_hooks_waits(self):
        self.r.write('hooks.txt', 'missing --kill-at-evict\n')
        got, rc = self.verdicts()
        self.assertEqual(got, {'hooks': 'WAITING'})
        self.assertEqual(rc, 0)

    def test_no_hooks_file_is_the_rigs_error(self):
        self.r.remove('hooks.txt')
        self.assertLine('rig_error', 'ERROR')

    # --- The record. ---
    def test_a_record_that_failed_to_read_fails(self):
        self.r.write('record.tsv', read_text(range(2), status='chunk 2: [Errno 5] Input/output error'))
        self.r.write('record.rc', '1\n')
        got, rc = self.assertLine('record', 'FAILED')
        self.assertEqual(got['mark_blocks'], 'ERROR')

    def test_a_record_short_of_the_device_fails(self):
        self.r.write('record.tsv', read_text(range(CHUNKS - 1)))
        self.assertLine('record', 'FAILED')

    def test_a_record_cut_by_its_limit_is_the_rigs(self):
        self.r.write('record.rc', '124\n')
        self.assertLine('record', 'ERROR')

    def test_a_base_of_zeros_is_the_rigs_error(self):
        self.r.write('record.tsv', read_text(range(CHUNKS), zeros={0: FULL, 1: FULL}))
        self.assertLine('base_not_zeros', 'ERROR')

    # --- A round. ---
    def test_a_point_never_reached_fails(self):
        self.r.write('sync-kill.tsv', '137\trig\t180000\n')
        self.assertLine('sync_reached', 'FAILED')

    def test_no_line_of_the_hook_fails(self):
        self.r.write('page-armed.log', 'skyzfsd: serving device 0 (taken over)\n')
        self.assertLine('page_reached', 'FAILED')

    def test_the_line_of_another_point_fails(self):
        self.r.write('page-armed.log', kc.HOOK_LINE + LINES['sync'] + '\n')
        self.assertLine('page_reached', 'FAILED')

    def test_a_serve_that_did_not_end_by_sigkill_fails(self):
        self.r.write('punch-kill.tsv', '0\thook\t300\n')
        self.assertLine('punch_reached', 'FAILED')

    def test_an_early_end_by_the_hook_is_reached(self):
        self.r.write('mark-kill.tsv', '137\tearly\t0\n')
        self.assertLine('mark_reached', 'ok')

    def test_a_restart_not_ready_fails(self):
        self.r.write('verdicts.tsv', 'sync_daemon_ready\tskyzfsd serve 5 ended (status 1) before it was ready\n')
        got, rc = self.assertLine('sync_ready', 'FAILED')
        self.assertEqual(got['course_sync_daemon_ready'], 'FAILED')

    def test_a_restart_not_serving_fails(self):
        self.r.write('mark-start.txt', status(state='failed', cache_evicted=0))
        self.assertLine('mark_ready', 'FAILED')

    def test_a_restart_never_reached_is_the_rigs(self):
        self.r.remove('mark-start.txt')
        self.assertLine('mark_ready', 'ERROR')

    def test_a_status_before_version_25_fails(self):
        self.r.write('page-start.txt', status(status_version=24, cache_evicted=0))
        self.assertLine('page_status_version', 'FAILED')

    def test_a_named_chunk_that_differs_fails(self):
        self.r.write('punch-named.tsv', f'C\t2\t{sha(2, "d")}\t0\nend\t{kc.CHUNK}\tok\n')
        self.assertLine('punch_named', 'FAILED')

    def test_a_named_chunk_not_read_fails(self):
        self.r.write('mark-named.tsv', read_text([2]))
        self.assertLine('mark_named', 'FAILED')

    def test_a_named_chunk_of_zeros_in_the_record_is_the_rigs(self):
        self.r.write('record.tsv', read_text(range(CHUNKS), zeros={2: FULL}))
        self.r.write('punch-named.tsv', read_text([2], zeros={2: FULL}))
        self.assertLine('punch_named', 'ERROR')

    def test_page_and_sync_name_no_chunk(self):
        got, _ = self.verdicts()
        self.assertEqual(got['page_named'], 'ok')
        self.assertEqual(got['sync_named'], 'ok')

    def test_a_mark_line_that_names_no_chunk_is_the_rigs(self):
        self.r.write('mark-armed.log', kc.HOOK_LINE + 'mark:1: eviction 1 cleared the marks\n')
        self.assertLine('mark_named', 'ERROR')

    def test_a_chunk_that_differs_after_the_restart_fails(self):
        self.r.write('sync-read.tsv', read_text([0, 1, (2, sha(2, 'd')), 3]))
        self.assertLine('sync_blocks', 'FAILED')

    def test_a_read_that_failed_after_the_restart_fails(self):
        self.r.write('page-read.tsv', read_text(range(2), status='chunk 2: [Errno 5] Input/output error'))
        self.r.write('page-read.rc', '1\n')
        self.assertLine('page_blocks', 'FAILED')

    def test_a_read_cut_by_its_limit_is_the_rigs(self):
        self.r.write('page-read.rc', '124\n')
        self.assertLine('page_blocks', 'ERROR')

    def test_a_block_of_zeros_where_the_record_has_data_fails(self):
        self.r.write('mark-read.tsv', read_text([0, 1, 2, (3, sha(3, 'e'))], zeros={3: 1}))
        got, _ = self.assertLine('mark_zeros', 'FAILED')
        self.assertEqual(got['mark_blocks'], 'FAILED')

    def test_zeros_where_the_record_has_zeros_pass(self):
        self.r.write('record.tsv', read_text(range(CHUNKS), zeros={3: 1}))
        self.r.write('mark-read.tsv', read_text(range(CHUNKS), zeros={3: 1}))
        self.assertLine('mark_zeros', 'ok')

    def test_zeros_in_the_named_read_fail(self):
        self.r.write('punch-named.tsv', f'C\t2\t{sha(2)}\t{FULL:x}\nend\t{kc.CHUNK}\tok\n')
        self.assertLine('punch_zeros', 'FAILED')

    def test_more_blocks_present_than_slots_hold_fails(self):
        self.r.write('sync-start.txt', status(cache_present_blocks=600, cache_used_image=600 * 4096, cache_evicted=0))
        self.assertLine('sync_present', 'FAILED')

    def test_used_image_under_the_slots_fails(self):
        self.r.write('punch-after.txt', status(cache_present_blocks=10, cache_used_image=40960))
        self.assertLine('punch_present', 'FAILED')

    def test_used_image_under_the_blocks_present_fails(self):
        self.r.write('mark-after.txt', status(cache_slots_used=1, cache_present_blocks=200,
                                              cache_used_image=300 << 10))
        self.assertLine('mark_present', 'FAILED')

    def test_used_image_over_the_slots_fails(self):
        self.r.write('page-start.txt', status(cache_used_image=3 * kc.CHUNK, cache_evicted=0))
        self.assertLine('page_present', 'FAILED')

    def test_a_present_key_missing_fails(self):
        self.r.write('page-after.txt', status(cache_slots_used='DROP'))
        self.assertLine('page_present', 'FAILED')

    def test_blocks_neither_present_nor_filled_fail(self):
        self.r.write('sync-after.txt', status(cache_filled=100))
        self.assertLine('sync_cover', 'FAILED')

    def test_no_eviction_after_the_restart_fails(self):
        self.r.write('punch-after.txt', status(cache_evicted=0))
        self.assertLine('punch_evicted_after', 'FAILED')

    def test_no_cache_evicted_key_fails(self):
        self.r.write('mark-after.txt', status(cache_evicted='DROP'))
        self.assertLine('mark_evicted_after', 'FAILED')

    def test_a_round_not_run_is_the_rigs(self):
        self.r.write('rounds.tsv', 'mark\tmark\t-\npage\tpage\t-\n')
        got, rc = self.assertLine('sync_round', 'ERROR')
        self.assertEqual(got['ctl_punch_first'], 'ERROR')
        self.assertEqual(rc, 2)

    def test_a_round_run_with_another_point_is_the_rigs(self):
        self.r.write('rounds.tsv', 'mark\tpage\t-\n')
        self.assertLine('rig_error', 'ERROR')

    # --- The pool. ---
    def test_a_refused_import_fails(self):
        self.r.write('ro-import.rc', '1\n')
        self.assertLine('pool_import', 'FAILED')

    def test_a_pool_with_errors_fails(self):
        self.r.write('pool-status.txt', POOL_STATUS.replace('ONLINE       0     0     0\n\t  ublkb0',
                                                            'ONLINE       0     0     2\n\t  ublkb0'))
        self.assertLine('pool_clean', 'FAILED')

    def test_a_file_not_read_back_as_written_fails(self):
        self.r.write('digests.tsv', 'k1\t' + 'b' * 64 + '\tunreadable\nk2\t' + 'c' * 64 + '\t' + 'c' * 64 + '\n')
        self.assertLine('pool_files', 'FAILED')

    def test_a_digest_row_whose_want_is_not_the_writers_is_the_rigs(self):
        # Codex on 4c28d4f (P2): GOT is held against files.tsv, not
        # against the row's own WANT.
        self.r.write('digests.tsv', 'k1\t' + 'e' * 64 + '\t' + 'e' * 64 + '\nk2\t' + 'c' * 64 + '\t' + 'c' * 64 + '\n')
        self.assertLine('rig_error', 'ERROR')

    def test_a_file_missing_from_the_digests_fails(self):
        self.r.write('digests.tsv', 'k1\t' + 'b' * 64 + '\t' + 'b' * 64 + '\n')
        self.assertLine('pool_files', 'FAILED')

    def test_a_seed_file_that_differs_fails(self):
        self.r.write('seed-read.sha256', 'e' * 64 + '  f1\n')
        self.assertLine('pool_files', 'FAILED')

    # --- The control. ---
    def test_a_control_not_seen_fails(self):
        self.r.write('ctl-named.tsv', read_text([2]))
        got, rc = self.assertLine('ctl_punch_first', 'FAILED')
        self.assertEqual(rc, 1)

    def test_a_control_caught_by_the_whole_read(self):
        self.r.write('ctl-named.tsv', read_text([2]))
        self.r.write('ctl-read.tsv', read_text([0, 1, (2, sha(2, 'e')), 3], zeros={2: FULL}))
        got, _ = self.assertLine('ctl_punch_first', 'CAUGHT')
        self.assertEqual(got['ctl_blocks'], 'INFO')

    def test_a_control_that_did_not_reach_punch_is_the_rigs(self):
        self.r.write('ctl-kill.tsv', '137\trig\t180000\n')
        self.assertLine('ctl_punch_first', 'ERROR')

    def test_a_control_with_no_plant_line_is_the_rigs(self):
        self.r.write('ctl-armed.log', kc.HOOK_LINE + LINES['punch'] + '\n')
        got, _ = self.assertLine('ctl_punch_first', 'ERROR')
        self.assertEqual(got['ctl_planted'], 'ERROR')

    def test_a_control_whose_read_was_cut_is_the_rigs(self):
        self.r.write('ctl-named.tsv', read_text([2]))
        self.r.write('ctl-read.rc', '124\n')
        self.assertLine('ctl_punch_first', 'ERROR')

    # #255's review, B1: the daemon's own line, with its words after
    # `planted`, is the plant's.
    def test_the_plants_line_is_matched_as_the_daemon_says_it(self):
        line = daemon_plant_line(kc.PLANT)
        self.assertTrue(line.startswith(kc.PLANT_LINE) and line != kc.PLANT_LINE, line)
        self.assertTrue(daemon_plant_line(kc.RESTART_PLANT).startswith(kc.RESTART_PLANT_LINE))
        self.assertLine('ctl_planted', 'ok')

    def test_a_plant_line_of_another_plant_is_not_the_plants(self):
        self.r.write('ctl-armed.log', daemon_plant_line('no-wake') + '\n' + kc.HOOK_LINE + LINES['punch'] + '\n')
        self.assertLine('ctl_punch_first', 'ERROR')

    # B2: the restart under no-evict, nothing evicted before the named read.
    def test_a_control_restart_not_under_no_evict_is_the_rigs(self):
        self.r.write('ctl-restart.log', 'skyzfsd: serving device 0 (taken over)\n')
        self.assertLine('ctl_punch_first', 'ERROR')

    def test_a_control_restart_that_evicted_before_the_named_read_is_the_rigs(self):
        self.r.write('ctl-prenamed.txt', status(cache_evicted=3))
        self.assertLine('ctl_punch_first', 'ERROR')

    def test_a_control_with_no_status_before_the_named_read_is_the_rigs(self):
        self.r.remove('ctl-prenamed.txt')
        self.assertLine('ctl_punch_first', 'ERROR')

    # B3 and Codex's P1: a read with no status or cut by its limit is no
    # evidence, never a catch.
    def test_a_control_whose_named_read_was_cut_is_the_rigs(self):
        self.r.write('ctl-named.tsv', read_text([2]))
        for rc in ('124\n', None, '2\n'):
            if rc is None:
                self.r.remove('ctl-named.rc')
            else:
                self.r.write('ctl-named.rc', rc)
            got, code = self.assertLine('ctl_punch_first', 'ERROR')
            self.assertEqual((got['ctl_named'], code), ('INFO', 2), rc)

    def test_a_control_whose_whole_read_has_no_status_is_the_rigs(self):
        self.r.write('ctl-named.tsv', read_text([2]))
        self.r.remove('ctl-read.rc')
        self.assertLine('ctl_punch_first', 'ERROR')

    def test_a_named_read_cut_by_its_limit_is_the_rigs_not_a_failure(self):
        self.r.write('punch-named.rc', '124\n')
        self.assertLine('punch_named', 'ERROR')

    def test_a_whole_read_with_no_status_is_the_rigs_not_a_failure(self):
        self.r.remove('sync-read.rc')
        got, _ = self.assertLine('sync_blocks', 'ERROR')
        self.assertEqual(got['sync_zeros'], 'ERROR')

    def test_zeros_in_a_read_cut_by_its_limit_are_the_rigs(self):
        self.r.write('mark-read.tsv', read_text([0, 1, 2, (3, sha(3, 'e'))], zeros={3: 1}))
        self.r.write('mark-read.rc', '124\n')
        self.assertLine('mark_zeros', 'ERROR')

    def test_a_record_with_no_status_is_the_rigs(self):
        self.r.remove('record.rc')
        self.assertLine('record', 'ERROR')

    # Codex on 4c28d4f (P2): a pin ERROR comes before a catch.
    def test_a_catch_with_a_pin_in_error_is_the_rigs(self):
        self.r.remove('ctl-read.tsv')
        got, code = self.assertLine('ctl_punch_first', 'ERROR')
        self.assertEqual(code, 2)

    def test_a_control_round_not_run_is_the_rigs(self):
        self.r.write('rounds.tsv', ''.join(f'{p}\t{p}\t-\n' for p in kc.POINTS))
        self.assertLine('ctl_punch_first', 'ERROR')

    def test_a_course_verdict_fails(self):
        self.r.write('verdicts.tsv', 'daemon_stopped\tserve 3 ended with 1 on SIGTERM\n')
        self.assertLine('course_daemon_stopped', 'FAILED')

    def test_the_expected_table_names_pins_a_round_has(self):
        lines = kc.round_lines(kc.Files(self.r.k), None, 'ctl', 'punch', SIZE, [])
        self.assertTrue(set(kc.EXPECTED['ctl']) <= {p for p, _, _ in lines})


class Named(unittest.TestCase):
    def test_the_chunks_of_each_line(self):
        self.assertEqual(kc.named_in(kc.HOOK_LINE + LINES['mark']), [2, 3])
        self.assertEqual(kc.named_in(kc.HOOK_LINE + LINES['punch']), [2])
        self.assertEqual(kc.named_in(kc.HOOK_LINE + LINES['page']), [])
        self.assertEqual(kc.named_in(None), [])


class Reader(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        self.dev = os.path.join(self.dir, 'dev')
        data = bytearray(os.urandom(2 * kc.CHUNK + 3 * kc.BLOCK))
        data[kc.BLOCK:2 * kc.BLOCK] = bytes(kc.BLOCK)
        data[kc.CHUNK:2 * kc.CHUNK] = bytes(kc.CHUNK)
        data[2 * kc.CHUNK + kc.BLOCK:2 * kc.CHUNK + 2 * kc.BLOCK] = bytes(kc.BLOCK)
        self.data = bytes(data)
        with open(self.dev, 'wb') as fh:
            fh.write(self.data)

    def tearDown(self):
        shutil.rmtree(self.dir)

    def read(self, *chunks):
        out = os.path.join(self.dir, 'out.tsv')
        rc = kc.read_device(self.dev, out, list(chunks) or None, direct=False)
        with open(out) as fh:
            return rc, kc.Read(fh.read(), 'out.tsv')

    def test_every_chunk_its_digest_and_its_zero_blocks(self):
        import hashlib
        rc, r = self.read()
        self.assertEqual(rc, 0)
        self.assertTrue(r.whole(len(self.data)))
        self.assertEqual(r.chunks[0], (hashlib.sha256(self.data[:kc.CHUNK]).hexdigest(), 0b10))
        self.assertEqual(r.chunks[1][1], FULL)
        self.assertEqual(r.chunks[2], (hashlib.sha256(self.data[2 * kc.CHUNK:]).hexdigest(), 0b010))

    def test_the_chunks_named_only(self):
        rc, r = self.read(1)
        self.assertEqual((rc, sorted(r.chunks), r.status), (0, [1], 'ok'))

    def test_a_chunk_past_the_end_stops_the_read(self):
        rc, r = self.read(0, 5)
        self.assertEqual(rc, 1)
        self.assertEqual(sorted(r.chunks), [0])
        self.assertIn('past the device', r.status)

    def test_a_device_that_cannot_be_opened(self):
        out = os.path.join(self.dir, 'out.tsv')
        self.assertEqual(kc.read_device(os.path.join(self.dir, 'none'), out, direct=False), 1)
        with open(out) as fh:
            self.assertIn('open:', fh.read())

    def test_a_file_that_is_not_the_readers_is_the_rigs(self):
        with self.assertRaises(cc.RigError):
            kc.Read('C\t0\tnope\t0\nend\t0\tok\n', 'x')
        with self.assertRaises(cc.RigError):
            kc.Read(read_text([0])[:-len('end\t1048576\tok\n')], 'x')


class Wiring(unittest.TestCase):
    def test_cache_check_hands_the_course_over(self):
        self.assertEqual(cc.KEVICT_COURSES, kc.COURSES)


if __name__ == '__main__':
    unittest.main()
