#!/usr/bin/env python3
"""Tests of the wonly course's judge and writer (m39_course_wonly.py),
on made-up runs and a temporary directory (no kernel). Each rule has a
test that a wrong rule fails: a run that passes, then one fact changed
at a time."""
import io
import json
import os
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from contextlib import redirect_stdout, redirect_stderr
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, unquote, urlsplit

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import m39_course_wonly as cw  # noqa: E402
import m39_pilot as mp  # noqa: E402

T0 = 1_765_000_000_000
DOWN = T0 + 15_000
UP = DOWN + 600_000
BACK = UP + 2_000
END = BACK + 300_000
MIB = 1 << 20


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, 'w', encoding='utf-8') as f:
        f.write(text)


class Judge(unittest.TestCase):
    def setUp(self):
        self.t = tempfile.TemporaryDirectory()
        self.out = self.t.name

    def tearDown(self):
        self.t.cleanup()

    def run_(self, depth=64, leg=None, held=(5, 1, 30), polls=True, writer=None, hold_at=DOWN + 120_000):
        """A run that passes, changed by the arguments: held is
        (writes_held_max, past_bound, held_max); the writer writes
        100 MiB/s up to DOWN + 100 s, nothing until BACK + 60 s, then
        50 MiB/s."""
        d = os.path.join(self.out, f'wonly-{depth}')
        kv = {'kind': 'wonly', 'depth': depth, 'least': 5 << 30, 'bound': 5 << 30, 'fs_bytes': 11 << 30,
              'outage_s': 600, 'resume_limit_s': 900, 'depth_status': depth, 'depth_ok': 1, 'writer_ms': T0,
              'down_ms': DOWN, 'up_ms': UP, 'back_ms': BACK, 'sync_rc': 0, 'sync_ms': 240_000,
              'writer_rc': 0, 'writer_end_ms': END, 'final_sync_rc': 0, 'scrub_rc': 0,
              'pool_health': 'ONLINE', 'pool_state': "pool 'm39' is healthy",
              'pool_errors': 'errors: No known data errors',
              'pool_scan': 'scrub repaired 0B in 00:03:10 with 0 errors on Sun Dec 13 10:00:00 2026',
              'serve_rc': 0, 'detach_rc': 0, 'export_rc': 0, 'leg_index': 1 if depth == 256 else 2,
              'bucket': f'b-wonly-{depth}', 'source': 'b/m39-src', 'source_objects': 900,
              'source_bytes': 2 << 30, 'copied_objects': 900, 'copied_bytes': 2 << 30,
              'log_sha_base': 'aa11', 'log_sha_leg': 'aa11'}
        kv.update(leg or {})
        write(os.path.join(d, 'leg.tsv'), ''.join(f'{k}\t{v}\n' for k, v in kv.items() if v is not None))
        if polls:
            wh, pb, hm = held
            base = {'cache_used_image': str(5 << 30), 'cache_used_copies': '0', 'cache_used_state': '0'}
            rows = [{'ms': T0, 'free': 10 << 30, 's': dict(base, cache_writes_held_max='0', cache_past_bound='0',
                                                            held_max='3', cache_writes_held='0', cache_hold='none')},
                    {'ms': hold_at - 1000, 'free': 6 << 30,
                     's': dict(base, cache_writes_held_max='0', cache_past_bound=str(pb), held_max='9',
                               cache_writes_held='0', cache_hold='none', cache_overshoot_max='0',
                               cache_used_image=str(6 << 30))},
                    {'ms': hold_at, 'free': 0,
                     's': dict(base, cache_writes_held_max=str(wh), cache_past_bound=str(pb), held_max=str(hm),
                               cache_writes_held=str(wh), cache_hold='enospc' if wh else 'none',
                               cache_reads_waiting='2',
                               cache_held_oldest_ms='500000', cache_held_longest_ms='500000',
                               cache_fetching_bytes_max='0', cache_overshoot_max=str(5 << 30),
                               cache_used_image=str(10 << 30), cache_since_cut=str(9 << 30))},
                    {'ms': END, 'free': 5 << 30,
                     's': dict(base, cache_writes_held_max=str(wh), cache_past_bound=str(pb), held_max=str(hm),
                               cache_writes_held='0', cache_hold='none', cache_held_oldest_ms='0',
                               cache_held_longest_ms='740000', cache_fetching_bytes_max='0',
                               cache_overshoot_max=str(5 << 30))}]
            write(os.path.join(d, 'polls.jsonl'), ''.join(json.dumps(r) + '\n' for r in rows))
        if writer is None:
            writer = []
            total = 0
            for t in range(T0, END + 1, 1000):
                if t <= DOWN + 100_000:
                    total = (t - T0) // 1000 * 100 * MIB
                elif t > BACK + 60_000:
                    total += 50 * MIB
                writer.append(f'{t}\t{total}\t0\t{total // (64 * MIB)}\t0\t0\t')
        write(os.path.join(d, 'writer.tsv'), ''.join(ln + '\n' for ln in writer))
        return depth

    def verdict(self, depth=64):
        return {r['run']: r for r in cw.runs(self.out)}[str(depth)]['verdict']

    def test_a_run_that_holds_every_pin_passes(self):
        self.run_()
        self.assertEqual(self.verdict(), 'PASS')

    def test_no_held_write_is_case_not_reached(self):
        self.run_(held=(0, 1, 30))
        self.assertEqual(self.verdict(), 'ERROR case not reached (with the store down writes_held_max grew 0, '
                                         '0 statuses with a write held, past_bound grew 1; at the end 0 and 1; '
                                         'reads waiting for the store, at most 2)')

    def test_no_fallback_is_case_not_reached(self):
        self.run_(held=(5, 0, 30))
        self.assertEqual(self.verdict(), 'ERROR case not reached (with the store down writes_held_max grew 5, '
                                         '1 statuses with a write held, past_bound grew 0; at the end 5 and 0; '
                                         'reads waiting for the store, at most 2)')

    def test_holds_only_after_the_store_came_back_are_case_not_reached(self):
        # The pool stalled on a read with the store down, and held its
        # writes past the bound only once the store answered again.
        self.run_(hold_at=BACK + 10_000)
        self.assertTrue(self.verdict().startswith('ERROR case not reached (with the store down '
                                                  'writes_held_max grew 0, 0 statuses with a write held, '
                                                  'past_bound grew 0; at the end 5 and 1'), self.verdict())

    def test_holds_from_before_the_outage_do_not_count(self):
        self.run_(hold_at=DOWN - 1000)
        self.assertTrue(self.verdict().startswith('ERROR case not reached'), self.verdict())

    def polls_at(self, rows, depth=64):
        """Replace the run's statuses: (ms, writes_held_max, past_bound[,
        reads waiting])."""
        write(os.path.join(self.out, f'wonly-{depth}', 'polls.jsonl'), ''.join(json.dumps(
            {'ms': r[0], 's': {'cache_writes_held_max': str(r[1]), 'cache_past_bound': str(r[2]), 'held_max': '9',
                               'cache_reads_waiting': str(r[3] if len(r) > 3 else 0)}}) + '\n'
            for r in rows))

    # -- a case not reached is ERROR at every depth (the lead's ruling on
    #    #281), the reads that waited said in its words

    def stalled(self, depth, reads_at=DOWN + 30_000, leg=None):
        self.run_(depth=depth, leg=leg)
        self.polls_at([(T0, 0, 0), (reads_at, 0, 0, 1), (UP - 1000, 0, 0), (END, 2, 5)], depth=depth)

    def test_reads_stalling_first_is_an_error_at_every_depth(self):
        for depth in (32, 64, 128, 256):
            self.stalled(depth)
            v = self.verdict(depth)
            self.assertTrue(v.startswith('ERROR case not reached'), (depth, v))
            self.assertIn('reads waiting for the store, at most 1)', v)
        with redirect_stdout(io.StringIO()):
            self.assertEqual(mp.main(['judge', self.out, '--course', 'wonly']), 2)

    def test_a_failure_with_reads_stalling_stays_failed(self):
        self.stalled(256, leg={'serve_rc': 11})
        self.assertTrue(self.verdict(256).startswith('FAILED serve ended 11'), self.verdict(256))

    def test_the_disk_under_the_guard_at_the_end_is_the_rigs_error(self):
        self.run_(depth=64, leg={'free_end': (5 << 30) + 1, 'guard_bytes': 6 << 30, 'serve_rc': 11})
        self.run_(depth=256, leg={'free_end': 6 << 30, 'guard_bytes': 6 << 30})
        self.assertTrue(self.verdict(64).startswith('ERROR the runner disk had 5.0 GiB free'), self.verdict(64))
        self.assertEqual(self.verdict(256), 'PASS')

    # -- the window: the store down, from down_ms to up_ms

    def test_a_write_held_before_the_outage_does_not_count(self):
        self.run_()
        self.polls_at([(T0, 0, 0), (DOWN - 1000, 4, 0), (DOWN + 60_000, 4, 2), (END, 4, 2)])
        self.assertTrue(self.verdict().startswith('ERROR case not reached (with the store down writes_held_max '
                                                  'grew 0, 0 statuses with a write held, past_bound grew 2'),
                        self.verdict())

    def test_a_write_held_with_the_store_down_under_an_earlier_peak_counts(self):
        # writes_held_max peaked at 4 with the store up; with it down a
        # write is held (cache_writes_held 2) and the peak does not move.
        self.run_()
        rows = [(T0, 0, 0), (DOWN - 1000, 4, 0), (DOWN + 60_000, 4, 2), (END, 4, 2)]
        polls = [{'ms': ms, 's': {'cache_writes_held_max': str(wh), 'cache_past_bound': str(pb), 'held_max': '9',
                                  'cache_writes_held': '2' if ms == DOWN + 60_000 else '0'}}
                 for ms, wh, pb in rows]
        write(os.path.join(self.out, 'wonly-64', 'polls.jsonl'), ''.join(json.dumps(r) + '\n' for r in polls))
        self.assertEqual(self.verdict(), 'PASS')

    def test_a_write_held_only_after_the_store_started_does_not_count(self):
        self.run_()
        rows = [(T0, 4, 0), (DOWN + 60_000, 4, 2), (UP + 1000, 4, 2), (END, 4, 2)]
        polls = [{'ms': ms, 's': {'cache_writes_held_max': str(wh), 'cache_past_bound': str(pb), 'held_max': '9',
                                  'cache_writes_held': '2' if ms > UP else '0'}}
                 for ms, wh, pb in rows]
        write(os.path.join(self.out, 'wonly-64', 'polls.jsonl'), ''.join(json.dumps(r) + '\n' for r in polls))
        self.assertTrue(self.verdict().startswith('ERROR case not reached'), self.verdict())

    def test_a_write_held_only_up_to_the_stop_does_not_count(self):
        # The lower edge: a status at down_ms or before, with a write
        # held then, is the store up; the peak does not grow after it.
        self.run_()
        rows = [(T0, 4, 0), (DOWN - 1000, 4, 0), (DOWN, 4, 0), (DOWN + 60_000, 4, 2), (END, 4, 2)]
        polls = [{'ms': ms, 's': {'cache_writes_held_max': str(wh), 'cache_past_bound': str(pb), 'held_max': '9',
                                  'cache_writes_held': '2' if ms <= DOWN else '0'}}
                 for ms, wh, pb in rows]
        write(os.path.join(self.out, 'wonly-64', 'polls.jsonl'), ''.join(json.dumps(r) + '\n' for r in polls))
        self.assertTrue(self.verdict().startswith('ERROR case not reached (with the store down writes_held_max '
                                                  'grew 0, 0 statuses with a write held, past_bound grew 2'),
                        self.verdict())

    # -- a fresh leg's pool that does not import: the daemon's

    def import_failed(self, depth=64, leg=None):
        """A leg that ended at its import, as wonly_leg leaves it: no
        writer, no outage, a few statuses, the serve stopped."""
        d = self.run_(depth=depth, leg=dict({'import_failed': "cannot import 'm39': I/O error"}, **(leg or {})))
        for k in ('writer_ms', 'down_ms', 'up_ms', 'back_ms', 'sync_rc', 'sync_ms', 'writer_rc', 'writer_end_ms',
                  'final_sync_rc', 'scrub_rc', 'pool_health', 'pool_state', 'pool_errors', 'pool_scan'):
            path = os.path.join(self.out, f'wonly-{d}', 'leg.tsv')
            with open(path) as f:
                kept = [ln for ln in f if not ln.startswith(k + '\t')]
            write(path, ''.join(kept))
        os.remove(os.path.join(self.out, f'wonly-{d}', 'writer.tsv'))
        return d

    def test_a_fresh_leg_that_does_not_import_fails(self):
        self.import_failed()
        self.assertEqual(self.verdict(), "FAILED the pool of the fresh leg did not import: cannot import 'm39': I/O error")
        with redirect_stdout(io.StringIO()):
            self.assertEqual(mp.main(['judge', self.out, '--course', 'wonly']), 1)

    def test_a_leg_not_built_as_the_others_is_an_error_before_its_import(self):
        self.import_failed(leg={'copied_objects': 899})
        self.assertTrue(self.verdict().startswith("ERROR the leg's bucket holds 899 objects"), self.verdict())
        self.import_failed(leg={'depth_ok': 0})
        self.assertTrue(self.verdict().startswith('ERROR wrong depth'), self.verdict())

    def test_the_fallback_after_the_store_started_does_not_count(self):
        # past_bound grows between up_ms (docker start) and back_ms.
        self.run_()
        self.polls_at([(T0, 0, 0), (DOWN + 60_000, 4, 0), (UP + 1000, 4, 1), (END, 4, 1)])
        self.assertTrue(self.verdict().startswith('ERROR case not reached (with the store down writes_held_max '
                                                  'grew 4, 0 statuses with a write held, past_bound grew 0'),
                        self.verdict())

    # -- every leg built the same way: a bucket of its own, a copy of one
    # -- exported source

    def test_legs_each_a_copy_of_one_source_pass(self):
        self.run_(depth=256)
        self.run_(depth=64)
        self.assertEqual((self.verdict(256), self.verdict(64)), ('PASS', 'PASS'))
        self.assertEqual([r['run'] for r in cw.runs(self.out)], ['256', '64'])

    def test_a_leg_with_no_fresh_volume_recorded_is_an_error(self):
        for k in ('bucket', 'source', 'source_objects', 'source_bytes', 'copied_objects', 'copied_bytes',
                  'log_sha_base', 'log_sha_leg'):
            self.run_(depth=256, leg={k: None})
            self.assertEqual(self.verdict(256), f'ERROR the leg recorded no fresh volume ({k})')

    def test_two_legs_in_one_bucket_are_an_error(self):
        self.run_(depth=256, leg={'bucket': 'b'})
        self.run_(depth=64, leg={'bucket': 'b'})
        self.assertEqual(self.verdict(256), 'ERROR the leg shares its bucket b with wonly-64')
        self.assertEqual(self.verdict(64), 'ERROR the leg shares its bucket b with wonly-256')

    def test_a_copy_that_differs_from_its_source_is_an_error(self):
        g = 2 << 30
        self.run_(depth=256, leg={'copied_objects': 899})
        self.assertEqual(self.verdict(256), f"ERROR the leg's bucket holds 899 objects of {g} bytes, its source 900 of {g}")
        self.run_(depth=256, leg={'copied_bytes': 5})
        self.assertEqual(self.verdict(256), f"ERROR the leg's bucket holds 900 objects of 5 bytes, its source 900 of {g}")
        self.run_(depth=256, leg={'log_sha_leg': 'bb22'})
        self.assertEqual(self.verdict(256), "ERROR the leg's log device is not a copy of the exported one")

    def test_legs_of_two_sources_are_an_error(self):
        g = 2 << 30
        for k, v, copied in (('source', 'b/other', None), ('source_objects', 901, 'copied_objects'),
                             ('source_bytes', 7, 'copied_bytes'), ('log_sha_base', 'cc33', 'log_sha_leg')):
            self.run_(depth=256)
            self.run_(depth=64, leg=dict({k: v}, **({copied: v} if copied else {})))
            other = {'source': 'b/m39-src', 'source_objects': 900, 'source_bytes': g, 'log_sha_base': 'aa11'}
            other[k] = v
            other = ' '.join(str(other[x]) for x in ('source', 'source_objects', 'source_bytes', 'log_sha_base'))
            mine = f'b/m39-src 900 {g} aa11'
            self.assertEqual(self.verdict(256), f"ERROR the leg's source ({mine}) is not wonly-64's ({other})", k)
            self.assertEqual(self.verdict(64), f"ERROR the leg's source ({other}) is not wonly-256's ({mine})", k)

    def test_the_default_order_is_256_then_64_and_can_be_given(self):
        sh = os.path.join(HERE, 'm39-course-wonly.sh')
        prog = 'whole() { :; }; HERE=.; WORK=/x; . "$1"; echo "$WONLY_DEPTHS"'
        env = {k: v for k, v in os.environ.items() if not k.startswith('M39_')}
        got = subprocess.run(['bash', '-c', prog, 'bash', sh], capture_output=True, text=True, env=env, check=True)
        self.assertEqual(got.stdout.strip(), '256 64')
        env['M39_WONLY_DEPTHS'] = '64,128'
        got = subprocess.run(['bash', '-c', prog, 'bash', sh], capture_output=True, text=True, env=env, check=True)
        self.assertEqual(got.stdout.strip(), '64 128')

    def test_each_leg_is_a_cache_volume_of_the_exported_source_in_its_own_bucket(self):
        with open(os.path.join(HERE, 'm39-course-wonly.sh')) as f:
            body = f.read()
        leg = body[body.index('wonly_leg() {'):body.index('wonly_abandon() {')]
        course = body[body.index('course_wonly() {'):body.index('wonly_leg() {')]
        # No clone, no rewind, no restore: a plain import of an exported pool.
        for word in ('clone', ' -F', ' -f ', ' -m ', 'restore', 'devlinks', '$T'):
            self.assertNotIn(word, leg)
        self.assertIn('zpool import -d "$WORK/wonly-devs" -o cachefile=none m39 ', leg)
        self.assertIn('--bucket "$bucket" --volume m39-src --cache-of-head --bound "$least"', leg)
        self.assertIn('bucket=$M39_BUCKET-$label', leg)
        self.assertIn('copy-bucket --endpoint "$ENDPOINT" --from "$M39_BUCKET" --to "$bucket"', leg)
        # The import's directory: the volume's device and the leg's copy
        # of the exported log device, nothing else.
        self.assertEqual(leg.count('ln -s'), 2)
        self.assertIn('ln -s "$DEV" "$WORK/wonly-devs/data"', leg)
        self.assertIn('ln -s "$loop" "$WORK/wonly-devs/log"', leg)
        self.assertIn('cp --sparse=always "$WONLY_LOGBASE" "$WONLY_LOG"', leg)
        self.assertIn('cp --sparse=always "$WORK/m39-log.img" "$WONLY_LOGBASE"', course)
        order = [leg.index(w) for w in ('copy-bucket', '--cache-of-head', 'serve_depth', 'log_sha_leg',
                                        'zpool import', 'zfs create')]
        self.assertEqual(order, sorted(order))
        self.assertIn('import-status.txt', leg)
        # A plain import that fails is the daemon's: FAILED, not the rig's.
        imp = leg[leg.index('zpool import'):]
        imp = imp[:imp.index('\n    fi\n')]
        self.assertIn("printf 'import_failed", imp)
        self.assertNotIn('rig_error', imp)
        self.assertNotIn('phase_fail', imp)
        self.assertIn('wonly_abandon', imp)
        # Only a source exported and drained.
        self.assertIn('[ "${SRC_DRAINED[m39]:-}" = 1 ] ||', course)
        with open(os.path.join(HERE, 'm39-pilot.sh')) as f:
            pilot = f.read()
        stop = pilot[pilot.index('stop_src() {'):]
        stop = stop[:stop.index('\n}\n')]
        self.assertIn('SRC_DRAINED[$p]=0\n    if drain ', stop)
        self.assertIn('[ "$rc" != 0 ] || SRC_DRAINED[$p]=1', stop)
        # The stall course writes the source's head: the flag is cleared
        # before it touches anything.
        with open(os.path.join(HERE, 'm39-course-stall.sh')) as f:
            stall = f.read()
        stall = stall[stall.index('course_stall() {'):]
        self.assertLess(stall.index("SRC_DRAINED['m39']=0"), stall.index('least_bound'))

    def test_grew(self):
        polls = [{'ms': 1, 's': {'k': '2'}}, {'ms': 5, 's': {'k': '3'}}, {'ms': 9, 's': {'k': '7'}}]
        self.assertEqual(cw.grew(polls, 'k', 5, 8), 0)
        self.assertEqual(cw.grew(polls, 'k', 4, 9), 5)
        self.assertEqual(cw.grew(polls, 'k', 0, 9), 7)
        self.assertIsNone(cw.grew(polls, 'k', None, 9))

    def test_case_not_reached_is_said_after_a_failure(self):
        self.run_(held=(0, 0, 30), leg={'pool_health': 'SUSPENDED'})
        self.assertTrue(self.verdict().startswith('FAILED the pool is SUSPENDED; and case not reached (with the '
                                                  'store down writes_held_max grew 0, 0 statuses with a write '
                                                  'held, past_bound grew 0; at the end 0 and 0'), self.verdict())

    def test_a_wrong_depth_is_an_error(self):
        self.run_(leg={'depth_status': 256, 'depth_ok': 0})
        self.assertTrue(self.verdict().startswith('ERROR wrong depth'), self.verdict())

    def test_the_rigs_own_error_is_an_error(self):
        self.run_(leg={'rig_error': 'the small file system could not be made'})
        self.assertEqual(self.verdict(), 'ERROR the small file system could not be made')

    def test_an_outage_under_600_s_is_an_error(self):
        self.run_(leg={'up_ms': DOWN + 599_000})
        self.assertTrue(self.verdict().startswith('ERROR the store was down 599 s'), self.verdict())

    def test_no_status_read_is_an_error(self):
        self.run_(polls=False)
        self.assertIn('no status read', self.verdict())
        self.assertTrue(self.verdict().startswith('ERROR'))

    def test_no_writer_counts_is_an_error(self):
        self.run_(writer=[])
        self.assertTrue(self.verdict().startswith('ERROR no writer counts'), self.verdict())

    def test_a_writer_that_crashed_is_an_error(self):
        self.run_(leg={'writer_rc': 1})
        self.assertEqual(self.verdict(), 'ERROR the writer ended 1')

    def test_a_full_pool_is_the_rigs_error_and_another_write_error_fails(self):
        rows = [f'{T0}\t0\t0\t0\t0\t0\t', f'{BACK + 1000}\t{MIB}\t0\t0\t0\t2\tOSError 28 [Errno 28] No space left on device',
                f'{END}\t{2 * MIB}\t0\t0\t0\t2\tOSError 28 [Errno 28] No space left on device']
        self.run_(depth=64, writer=rows)
        self.assertTrue(self.verdict(64).startswith('ERROR the pool was full'), self.verdict(64))
        rows = [r.replace('OSError 28 [Errno 28] No space left on device', 'OSError 5 [Errno 5] Input/output error')
                for r in rows]
        self.run_(depth=256, writer=rows)
        self.assertEqual(self.verdict(256), 'FAILED 2 write errors (last: OSError 5 [Errno 5] Input/output error)')

    def test_held_max_at_the_depth_fails_and_under_it_passes(self):
        self.run_(depth=64, held=(5, 1, 64))
        self.run_(depth=256, held=(5, 1, 255))
        self.assertEqual(self.verdict(64), 'FAILED held_max reached the depth (64 of 64)')
        self.assertEqual(self.verdict(256), 'PASS')

    def test_a_pool_not_healthy_after_the_scrub_fails(self):
        self.run_(leg={'pool_scan': 'scrub repaired 0B in 00:03:10 with 4 errors on Sun Dec 13 10:00:00 2026'})
        self.assertTrue(self.verdict().startswith('FAILED scrub:'), self.verdict())

    def test_a_sync_that_did_not_return_fails(self):
        self.run_(leg={'sync_rc': 124, 'sync_ms': 900_000})
        self.assertEqual(self.verdict(), "FAILED the zpool sync begun at the store's return ended 124 "
                                         "(124: not returned in 900 s)")

    def test_a_sync_over_the_limit_fails(self):
        self.run_(leg={'sync_ms': 900_001})
        self.assertEqual(self.verdict(), "FAILED the zpool sync begun at the store's return took 900001 ms, "
                                         "over 900 s")

    def test_a_writer_that_wrote_nothing_after_the_store_fails(self):
        rows = [f'{t}\t{min(t - T0, 100_000) * MIB}\t0\t0\t0\t0\t' for t in range(T0, END + 1, 1000)]
        self.run_(writer=rows)
        self.assertEqual(self.verdict(), 'FAILED the writer wrote nothing after the store came back')

    def test_a_writer_that_did_not_stop_fails(self):
        self.run_(leg={'writer_rc': 'stuck'})
        self.assertEqual(self.verdict(), 'FAILED the writer had not stopped 600 s after it was told')

    def test_a_final_sync_that_failed_fails(self):
        self.run_(leg={'final_sync_rc': 124})
        self.assertEqual(self.verdict(), 'FAILED the final zpool sync ended 124')

    def test_a_serve_not_ending_0_fails(self):
        self.run_(leg={'serve_rc': 11})
        self.assertEqual(self.verdict(), 'FAILED serve ended 11 at its SIGTERM')

    def test_an_error_comes_before_a_failure(self):
        self.run_(leg={'depth_ok': 0, 'serve_rc': 11})
        self.assertTrue(self.verdict().startswith('ERROR'), self.verdict())

    def test_the_figures(self):
        self.run_()
        r = cw.runs(self.out)[0]
        self.assertEqual(r['write MiB/s (up / down / back)'], '100.0 / 16.7 / 40.0')
        self.assertEqual(r['holds seen'], 'enospc')
        self.assertEqual(r['held / past bound with the store down'], '+5 (1 s held) / +1')
        self.assertEqual(r['reads waiting (max, store down)'], '2')
        self.assertEqual(r['first hold after the stop'], '120 s')
        self.assertEqual(r['oldest hold ms (seen / longest)'], '500000 / 740000')
        self.assertTrue(r['past the bound (max)'].startswith('5.00 GiB used over'), r['past the bound (max)'])
        self.assertEqual(r['bound / file system'], '5.00 / 11.00 GiB')
        self.assertIn('least free of the small file system 0 MiB', r['notes'])

    def test_judge_exit_codes(self):
        self.run_()
        with redirect_stdout(io.StringIO()) as o:
            self.assertEqual(mp.main(['judge', self.out, '--course', 'wonly']), 0)
        self.assertIn('| 64 |', o.getvalue())
        self.run_(depth=256)
        self.polls_at([(T0, 0, 0), (END, 0, 0)], depth=256)
        with redirect_stdout(io.StringIO()):
            self.assertEqual(mp.main(['judge', self.out, '--course', 'wonly']), 2)


class Writer(unittest.TestCase):
    def test_the_writer_writes_files_and_overwrites_and_stops(self):
        with tempfile.TemporaryDirectory() as t:
            data = os.path.join(t, 'data')
            with redirect_stdout(io.StringIO()):
                self.assertEqual(cw.main(['prep', '--dir', data, '--rand-mb', '8']), 0)
            self.assertEqual(os.path.getsize(os.path.join(data, 'rand')), 8 * MIB)
            out, stop = os.path.join(t, 'writer.tsv'), os.path.join(t, 'stop')
            p = subprocess.Popen([sys.executable, '-I', os.path.join(HERE, 'm39_course_wonly.py'), 'writer',
                                  '--dir', data, '--out', out, '--stop', stop, '--rand-mb', '8', '--keep-gb', '0',
                                  '--file-mb', '8'])
            time.sleep(2.5)
            write(stop, '')
            self.assertEqual(p.wait(30), 0)
            rows = cw.read_writer(out)
            self.assertGreaterEqual(len(rows), 3)
            ms, total, files, errs, _ = rows[-1]
            self.assertGreater(total, 8 * MIB)
            self.assertGreater(files, 0)
            self.assertEqual(errs, 0)
            # --keep-gb 0: each file is unlinked once written.
            self.assertEqual([f for f in os.listdir(data) if f.startswith('seq-') and
                              os.path.getsize(os.path.join(data, f)) == 8 * MIB], [])
            self.assertEqual(os.path.getsize(os.path.join(data, 'rand')), 8 * MIB)

    def test_the_overwriter_writes_its_file_in_place_round_and_round(self):
        with tempfile.TemporaryDirectory() as t:
            data = os.path.join(t, 'data')
            with redirect_stdout(io.StringIO()):
                self.assertEqual(cw.main(['prep', '--dir', data, '--mode', 'over', '--rand-mb', '0',
                                          '--over-mb', '8']), 0)
            with redirect_stdout(io.StringIO()) as o:
                self.assertEqual(cw.main(['warm', '--dir', data]), 0)
            self.assertIn(f'over {8 * MIB} bytes', o.getvalue())
            self.assertIn('1 data extents', o.getvalue())
            ino = os.stat(os.path.join(data, 'over')).st_ino
            out, stop = os.path.join(t, 'writer.tsv'), os.path.join(t, 'stop')
            p = subprocess.Popen([sys.executable, '-I', os.path.join(HERE, 'm39_course_wonly.py'), 'writer',
                                  '--dir', data, '--out', out, '--stop', stop, '--mode', 'over', '--over-mb', '8'])
            time.sleep(2.5)
            write(stop, '')
            self.assertEqual(p.wait(30), 0)
            _ms, total, passes, errs, _ = cw.read_writer(out)[-1]
            self.assertGreater(total, 16 * MIB)
            self.assertGreaterEqual(passes, 2)
            self.assertEqual(errs, 0)
            # The one file, the same file, its size kept; nothing else.
            self.assertEqual(sorted(os.listdir(data)), ['over'])
            self.assertEqual(os.stat(os.path.join(data, 'over')).st_ino, ino)
            self.assertEqual(os.path.getsize(os.path.join(data, 'over')), 8 * MIB)

    def test_the_writer_opens_nothing_for_reading(self):
        with open(os.path.join(HERE, 'm39_course_wonly.py'), encoding='utf-8') as f:
            src = f.read()
        body = src[src.index('# -------------------------------------------------------------- writer'):
                   src.index('# ---------------------------------------------------------------- warm')]
        self.assertNotIn('O_RDONLY', body)
        self.assertNotIn('O_RDWR', body)
        self.assertNotIn('os.read(', body)
        self.assertNotIn('pread', body)
        # Only the new files are truncated: the overwriter's file never.
        over = body[body.index('def over_writer'):body.index('def writer')]
        self.assertNotIn('O_TRUNC', over)
        self.assertIn('os.O_WRONLY)', over)


class FakeS3(BaseHTTPRequestHandler):
    """Enough of S3 for copy-bucket: ListObjectsV2 with max-keys and a
    continuation token, a bucket made by PUT, CopyObject. The store is
    the server's `buckets` ({bucket: {key: bytes}}); `fail` names a key
    whose copy answers 500, `drop` one the copy leaves out."""
    def log_message(self, *args):
        pass

    def answer(self, code, body=''):
        b = body.encode()
        self.send_response(code)
        self.send_header('Content-Length', str(len(b)))
        self.end_headers()
        self.wfile.write(b)

    def do_GET(self):
        u = urlsplit(self.path)
        q = {k: v[0] for k, v in parse_qs(u.query).items()}
        objs = self.server.buckets.get(unquote(u.path).strip('/'))
        if objs is None or q.get('list-type') != '2':
            return self.answer(404, '<Error><Code>NoSuchBucket</Code></Error>')
        keys = sorted(objs)
        start = int(q.get('continuation-token', '0'))
        n = int(q.get('max-keys', '1000'))
        part = keys[start:start + n]
        more = start + n < len(keys)
        ns = 'http://s3.amazonaws.com/doc/2006-03-01/'
        body = f'<ListBucketResult xmlns="{ns}"><IsTruncated>{"true" if more else "false"}</IsTruncated>'
        body += ''.join(f'<Contents><Key>{k}</Key><Size>{len(objs[k])}</Size></Contents>' for k in part)
        if more:
            body += f'<NextContinuationToken>{start + n}</NextContinuationToken>'
        self.answer(200, body + '</ListBucketResult>')

    def do_PUT(self):
        parts = unquote(urlsplit(self.path).path).strip('/').split('/', 1)
        src = self.headers.get('x-amz-copy-source')
        if len(parts) == 1:
            if parts[0] in self.server.buckets:
                return self.answer(409, '<Error><Code>BucketAlreadyOwnedByYou</Code></Error>')
            self.server.buckets[parts[0]] = {}
            return self.answer(200)
        sb, sk = unquote(src).lstrip('/').split('/', 1)
        if sk == self.server.fail:
            return self.answer(500, '<Error><Code>InternalError</Code></Error>')
        if sk == self.server.fail200:
            # S3 may answer a copy 200 and say in the body that it failed.
            return self.answer(200, '<Error><Code>InternalError</Code></Error>')
        if sk != self.server.drop:
            self.server.buckets[parts[0]][parts[1]] = self.server.buckets[sb][sk]
        self.answer(200, '<CopyObjectResult><ETag>x</ETag></CopyObjectResult>')


class CopyBucket(unittest.TestCase):
    def setUp(self):
        self.srv = ThreadingHTTPServer(('127.0.0.1', 0), FakeS3)
        self.srv.buckets = {'src': {f'm39-src/seg/{i:04d}': b'x' * i for i in range(1, 8)}}
        self.srv.buckets['src']['m39-src/refs/head'] = b'r' * 34
        self.srv.fail = self.srv.fail200 = self.srv.drop = None
        threading.Thread(target=self.srv.serve_forever, daemon=True).start()
        self.endpoint = f'http://127.0.0.1:{self.srv.server_address[1]}'

    def tearDown(self):
        self.srv.shutdown()
        self.srv.server_close()

    def copy(self, to='dst'):
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            rc = cw.main(['copy-bucket', '--endpoint', self.endpoint, '--from', 'src', '--to', to, '--page', '3'])
        lines = dict(line.split('\t') for line in out.getvalue().splitlines())
        return rc, lines, err.getvalue()

    def test_every_object_is_copied_key_for_key_across_pages(self):
        rc, lines, err = self.copy()
        self.assertEqual(rc, 0, err)
        self.assertEqual(self.srv.buckets['dst'], self.srv.buckets['src'])
        self.assertEqual((lines['source_objects'], lines['source_bytes']), ('8', str(sum(range(1, 8)) + 34)))
        self.assertEqual((lines['copied_objects'], lines['copied_bytes']), ('8', str(sum(range(1, 8)) + 34)))
        self.assertIn('copy_ms', lines)

    def test_a_bucket_that_is_there_already_is_refused(self):
        self.srv.buckets['dst'] = {}
        rc, lines, err = self.copy()
        self.assertEqual((rc, lines), (1, {}))
        self.assertIn('making the bucket dst answered 409', err)

    def test_a_copy_that_failed_ends_1(self):
        self.srv.fail = 'm39-src/seg/0005'
        rc, lines, err = self.copy()
        self.assertEqual((rc, lines), (1, {}))
        self.assertIn('copying m39-src/seg/0005 answered 500', err)

    def test_a_copy_answered_200_with_an_error_ends_1(self):
        self.srv.fail200 = 'm39-src/seg/0003'
        rc, lines, err = self.copy()
        self.assertEqual((rc, lines), (1, {}))
        self.assertIn('copying m39-src/seg/0003 answered 200', err)

    def test_a_bucket_that_differs_after_the_copy_ends_1(self):
        self.srv.drop = 'm39-src/seg/0002'
        rc, lines, err = self.copy()
        self.assertEqual(rc, 1)
        self.assertEqual((lines['source_objects'], lines['copied_objects']), ('8', '7'))
        self.assertIn('dst holds 7 objects, src 8', err)


if __name__ == '__main__':
    unittest.main()
