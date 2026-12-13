#!/usr/bin/env python3
"""Tests of cache_tags_check.py (the courses chtags and chtagsc): a run
that passes, and for each pin a fault planted in what the course left
that the pin must catch, as FAILED where it is the daemon's and ERROR
where it is the rig's; the control caught and not; the depth's sizing;
the queue's header; the reader. No kernel, no daemon.

Run: python3 tests/kernel/test_cache_tags_check.py -v
"""
import os
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import cache_tags_check as ct  # noqa: E402

# The poll's columns: ms, then cache-tags-record.sh's CT_KEYS (its test
# holds them equal).
COLS = ['ms', 'state', 'age_ms', 'depth', 'cache_bound', 'cache_used_image', 'cache_used_copies',
        'cache_used_state', 'cache_hold', 'cache_writes_held', 'cache_writes_held_max', 'cache_held_oldest_ms',
        'cache_since_cut', 'cache_past_bound', 'cache_overshoot', 'cache_fetches', 'cache_reads_waiting',
        'upload_state', 'upload_eviction', 'lease', 'uploaded']
SIZE = 3 << 30
BOUND = 1200 << 20
STATE = 2 << 20
DOWN, HELD, UP = 100_000, 110_000, 170_000
HEAD = (
    '              capacity     operations     bandwidth    syncq_read    syncq_write   asyncq_read  asyncq_write'
    '   scrubq_read   trimq_write  rebuildq_write\n'
    'pool        alloc   free   read  write   read  write   pend  activ   pend  activ   pend  activ   pend  activ'
    '   pend  activ   pend  activ   pend  activ\n'
    '----------  -----  -----  -----  -----  -----  -----  -----  -----  -----  -----  -----  -----  -----  -----'
    '  -----  -----  -----  -----  -----  -----\n')
POOL_OK = ('  pool: skzcut\n state: ONLINE\n  scan: scrub repaired 0B in 00:00:03 with 0 errors on Sat\nconfig:\n\n'
           '\tNAME          STATE     READ WRITE CKSUM\n\tskzcut        ONLINE       0     0     0\n'
           '\t  ublkb1      ONLINE       0     0     0\n\nerrors: No known data errors\n')
D1, D2 = 'a' * 64, 'b' * 64


def iostat_row(sw_activ, aw_activ, aw_pend=0):
    # name, 6 of capacity, operations, bandwidth, then pend/activ for seven queues.
    q = [0, 0, 0, sw_activ, 0, 0, aw_pend, aw_activ, 0, 0, 0, 0, 0, 0]
    return ' '.join(['skzcut', '1', '2', '3', '4', '5', '6'] + [str(x) for x in q])


def poll_row(ms, **kw):
    v = {'state': 'serving', 'age_ms': '0', 'depth': '256', 'cache_bound': str(BOUND),
         'cache_used_image': str(800 << 20), 'cache_used_copies': '0', 'cache_used_state': str(STATE),
         'cache_hold': 'none', 'cache_writes_held': '0', 'cache_writes_held_max': '0',
         'cache_held_oldest_ms': '0', 'cache_since_cut': str(64 << 20), 'cache_past_bound': '0',
         'cache_overshoot': '0', 'cache_fetches': '10', 'cache_reads_waiting': '0', 'upload_state': 'idle',
         'upload_eviction': 'not_told', 'lease': 'held', 'uploaded': '3'}
    v.update(kw)
    return '\t'.join([str(ms)] + [v[c] for c in COLS[1:]])


def held_rows(n_held=256, **kw):
    """Polls: before the outage, the outage with the hold from HELD, the store back, the hold let go."""
    rows = [poll_row(DOWN - 5000)]
    for ms in range(DOWN, UP + 1, 2000):
        if ms >= HELD:
            rows.append(poll_row(ms, cache_hold='bound', cache_writes_held=str(n_held),
                                 cache_writes_held_max=str(n_held), **kw))
        else:
            rows.append(poll_row(ms, **kw))
    rows.append(poll_row(UP + 3000, cache_hold='bound', cache_writes_held=str(n_held),
                         cache_writes_held_max=str(n_held), upload_eviction='allowed'))
    rows.append(poll_row(UP + 5000, cache_writes_held_max=str(n_held), upload_eviction='allowed'))
    return rows


def steady_reads(start, end, every=50, lat=2):
    return [(t, t + lat) for t in range(start, end, every)]


class Run:
    """DIR/t of a run that passes, to be changed by a test."""

    def __init__(self, kind='sized'):
        self.root = tempfile.mkdtemp()
        self.cdir = os.path.join(self.root, 't')
        os.mkdir(self.cdir)
        status = {'state': 'serving', 'depth': '256' if kind == 'sized' else '1', 'cache_volume': '1',
                  'cache_bound': str(BOUND), 'cache_used_image': str(800 << 20), 'cache_used_state': str(STATE),
                  'cache_since_cut': str(64 << 20)}
        self.files = {
            'kind.txt': kind + '\n', 'size.txt': f'{SIZE}\n', 'bound.txt': f'{BOUND}\n',
            'status-s2.txt': ''.join(f'{k} {v}\n' for k, v in status.items()),
            'status-work.txt': 'state serving\n',
            'vdev.txt': 'dev\tublkb1\nnr_requests\t256\nmax_active\t1000\n',
            'premise.tsv': 'lease\theld\nupload_state\tidle\nupload_eviction\tnot_told\nseconds\t1\n',
            'start-plant.txt': 'no-start-check\n',
            'store.tsv': f'down\t{DOWN}\nup\t{UP}\n',
            'hold.tsv': f'held_ms\t{HELD}\nwait_s\t10\n',
            'poll.tsv': '\t'.join(COLS) + '\n' + ''.join(r + '\n' for r in held_rows()),
            'iostat-head.txt': HEAD + iostat_row(0, 0) + '\n',
            'queue.tsv': 'ms\tinflight\tiostat\n' + ''.join(
                f'{ms}\t1 {256 if ms >= HELD else 3}\t{iostat_row(2, 700 if ms >= HELD else 5)}\n'
                for ms in range(DOWN, UP, 1000)),
            'reads.tsv': ''.join(f'{b}\t{e}\n' for b, e in steady_reads(DOWN - 1000, UP + 10000)),
            'reader.rc': '0\n', 'reader.err': '', 'reader-stop.tsv': f'stop_ms\t{UP + 8000}\n',
            'work.tsv': 'rc\t0 0 0 0\nended\tyes\nseconds\t4\nwritten\t1073741824\n',
            'sync.tsv': 'rc\t0\nseconds\t1\nlimit\t300\n',
            'pool-status.txt': POOL_OK, 'scrub-status.txt': POOL_OK, 'scrub.rc': '0\n', 'scrub.out': '',
            'files.tsv': f'cold/cold.bin\t{D1}\n', 'writers-files.tsv': f'w/w1-1\t{D2}\n',
            'digests.tsv': f'cold/cold.bin\t{D1}\t{D1}\nw/w1-1\t{D2}\t{D2}\n',
            'verdicts.tsv': '',
        }

    def set(self, fn, text):
        self.files[fn] = text
        return self

    def drop(self, fn):
        self.files.pop(fn, None)
        return self

    def reads(self, pairs):
        return self.set('reads.tsv', ''.join(f'{b}\t{e}\n' for b, e in pairs))

    def polls(self, rows):
        return self.set('poll.tsv', '\t'.join(COLS) + '\n' + ''.join(r + '\n' for r in rows))

    def judge(self, name='chtags'):
        for fn, t in self.files.items():
            with open(os.path.join(self.cdir, fn), 'w') as fh:
                fh.write(t)

        class Rep:
            def __init__(self):
                self.got = {}

            def put(self, k, v, d):
                self.got[k] = (v, d)

        rep = Rep()
        ct.judge(name, self.root, rep)
        shutil.rmtree(self.root)
        return rep.got

    def main(self, name='chtags'):
        """The check's exit for this run, as the rig calls it."""
        for fn, t in self.files.items():
            with open(os.path.join(self.cdir, fn), 'w') as fh:
                fh.write(t)
        p = subprocess.run([sys.executable, '-I', os.path.join(HERE, 'cache_tags_check.py'), name, self.root, '-',
                            '-', str(SIZE)], capture_output=True, text=True)
        shutil.rmtree(self.root)
        return p.returncode


def verdict(got, key):
    return got[key][0]


class TestDepth(unittest.TestCase):
    def test_the_sizing_of_259(self):
        self.assertEqual(ct.depth_for('1000'), 256)
        self.assertEqual(ct.depth_for('5000'), 256)
        self.assertEqual(ct.depth_for('257'), 256)
        self.assertEqual(ct.depth_for('100'), 128)
        self.assertEqual(ct.depth_for('128'), 128)
        self.assertEqual(ct.depth_for('64'), 64)
        self.assertEqual(ct.depth_for('10'), 64)
        self.assertEqual(ct.depth_for('0'), 64)
        self.assertEqual(ct.depth_for(None), 256)
        self.assertEqual(ct.depth_for('none'), 256)


class TestIostat(unittest.TestCase):
    def test_the_columns_by_the_header(self):
        c = ct.iostat_columns(HEAD)
        row = iostat_row(7, 300, 11).split()
        self.assertEqual((int(row[c['sw_activ']]), int(row[c['aw_activ']]), int(row[c['aw_pend']])), (7, 300, 11))

    def test_a_header_with_a_queue_more_is_read_by_its_names(self):
        head = HEAD.replace('scrubq_read', 'initq_write   scrubq_read').replace(
            'pend  activ\n', 'pend  activ   pend  activ\n', 1)
        c = ct.iostat_columns(head)
        self.assertEqual((c['sw_activ'], c['aw_activ']), (10, 14))

    def test_a_header_with_no_write_queue_is_the_rigs(self):
        with self.assertRaises(ct.RigError):
            ct.iostat_columns(HEAD.replace('asyncq_write', 'asyncq_other'))
        with self.assertRaises(ct.RigError):
            ct.iostat_columns('')


class TestPass(unittest.TestCase):
    def test_a_run_that_passes(self):
        got = Run().judge()
        bad = {k: v for k, v in got.items() if v[0] not in ('ok', 'INFO')}
        self.assertEqual(bad, {})
        for k in ('start', 'depth', 'premise', 'eviction_off', 'hold_bound', 'reads_local', 'reached',
                  'reads_go_on', 'workload', 'sync', 'not_failed', 'pool_clean', 'digests', 'scrub',
                  'pool_clean_read'):
            self.assertEqual(verdict(got, k), 'ok', k)
        self.assertIn('ZFS\'s writes active 702', got['figures'][1])


class TestPins(unittest.TestCase):
    """One planted fault a pin."""

    def test_reads_that_stall_in_the_hold_fail_the_pin(self):
        reads = [r for r in steady_reads(DOWN - 1000, UP + 10000) if not HELD + 5000 <= r[0] < UP + 2000]
        reads.append((HELD + 5000, UP + 2100))
        got = Run().reads(sorted(reads)).judge()
        self.assertEqual(verdict(got, 'reads_go_on'), 'FAILED')
        self.assertIn('the longest 57100 ms', got['reads_go_on'][1])

    def test_a_gap_with_no_read_ending_fails_the_pin(self):
        # Each read is quick, but none ends for 2.5 s (the reader stuck before its read is not seen).
        reads = [r for r in steady_reads(DOWN - 1000, UP + 10000) if not HELD + 5000 <= r[0] < HELD + 7500]
        got = Run().reads(reads).judge()
        self.assertEqual(verdict(got, 'reads_go_on'), 'FAILED')

    def test_a_read_of_just_under_the_limit_passes(self):
        # Begun as the read before it ended: the time with no read ending is its own, just under too.
        reads = [r for r in steady_reads(DOWN - 1000, UP + 10000) if not HELD + 4950 <= r[0] < HELD + 7000]
        reads.append((HELD + 4902, HELD + 4902 + ct.READ_LIMIT_MS - 1))
        got = Run().reads(sorted(reads)).judge()
        self.assertEqual(verdict(got, 'reads_go_on'), 'ok')

    def test_a_stall_after_the_store_came_back_while_writes_are_held_counts(self):
        reads = [r for r in steady_reads(DOWN - 1000, UP + 10000) if not UP <= r[0] < UP + 4000]
        got = Run().reads(reads).judge()
        self.assertEqual(verdict(got, 'reads_go_on'), 'FAILED')

    def test_a_stall_outside_the_hold_is_not_judged(self):
        reads = [r for r in steady_reads(DOWN - 1000, UP + 10000) if not DOWN <= r[0] < DOWN + 5000]
        self.assertEqual(verdict(Run().reads(reads).judge(), 'reads_go_on'), 'ok')

    def test_a_reader_that_failed_is_the_rigs(self):
        got = Run().set('reader.rc', '1\n').set('reader.err', 'Traceback\n').judge()
        self.assertEqual(verdict(got, 'reads_go_on'), 'ERROR')
        self.assertEqual(verdict(Run().drop('reads.tsv').judge(), 'reads_go_on'), 'ERROR')

    def test_a_reader_left_in_a_read_is_judged_by_its_reads(self):
        reads = [r for r in steady_reads(DOWN - 1000, HELD + 3000)]
        got = Run().set('reader.rc', 'limit\n').reads(reads).judge()
        self.assertEqual(verdict(got, 'reads_go_on'), 'FAILED')

    def test_no_hold_is_the_rigs(self):
        rows = [poll_row(ms) for ms in range(DOWN, UP + 6000, 2000)]
        got = Run().set('hold.tsv', 'held_ms\tnone\nwait_s\t300\n').polls(rows).judge()
        for k in ('hold_bound', 'reached', 'reads_go_on'):
            self.assertEqual(verdict(got, k), 'ERROR', k)
        self.assertIn('cache_since_cut', got['hold_bound'][1])

    def test_a_hold_word_with_no_write_held_is_no_hold(self):
        rows = [poll_row(ms, cache_hold='bound') for ms in range(DOWN, UP + 6000, 2000)]
        self.assertEqual(verdict(Run().polls(rows).judge(), 'hold_bound'), 'ERROR')

    def test_the_fallback_instead_of_the_hold_is_said(self):
        rows = [poll_row(ms, cache_past_bound='2') for ms in range(DOWN, UP + 6000, 2000)]
        got = Run().set('hold.tsv', 'held_ms\tnone\nwait_s\t300\n').polls(rows).judge()
        self.assertIn('cache_past_bound 2 to 2', got['hold_bound'][1])

    def test_not_more_outstanding_than_the_depth_is_said_not_judged(self):
        r = Run().polls(held_rows(n_held=40)).set('queue.tsv', 'ms\tinflight\tiostat\n' + ''.join(
            f'{ms}\t1 40\t{iostat_row(2, 38)}\n' for ms in range(DOWN, UP, 1000)))
        got = r.judge()
        self.assertEqual(verdict(got, 'reached'), 'INFO')
        self.assertIn('most active writes in the hold 40', got['reached'][1])
        self.assertIn('the most writes held in the hold 40', got['reached'][1])
        self.assertEqual(verdict(got, 'reads_go_on'), 'ok')

    def test_the_case_not_reached_is_no_error_of_the_run(self):
        r = Run().polls(held_rows(n_held=40)).set('queue.tsv', 'ms\tinflight\tiostat\n' + ''.join(
            f'{ms}\t1 40\t{iostat_row(2, 38)}\n' for ms in range(DOWN, UP, 1000)))
        self.assertEqual(r.main(), 0)

    def test_no_depth_is_the_rigs(self):
        r = Run()
        r.set('status-s2.txt', r.files['status-s2.txt'].replace('depth 256\n', ''))
        self.assertEqual(verdict(r.judge(), 'reached'), 'ERROR')

    def test_every_tag_held_is_the_case_reached_without_the_queues(self):
        got = Run().set('queue.tsv', 'ms\tinflight\tiostat\n').judge()
        self.assertEqual(verdict(got, 'reached'), 'ok')

    def test_zfss_writes_above_the_depth_are_the_case_reached(self):
        got = Run().polls(held_rows(n_held=200)).judge()
        self.assertEqual(verdict(got, 'reached'), 'ok')

    def test_queue_samples_outside_the_hold_do_not_count(self):
        r = Run().polls(held_rows(n_held=40)).set('queue.tsv', 'ms\tinflight\tiostat\n' + ''.join(
            f'{ms}\t1 40\t{iostat_row(2, 900 if ms < HELD else 30)}\n' for ms in range(DOWN, UP, 1000)))
        self.assertEqual(verdict(r.judge(), 'reached'), 'INFO')

    def test_a_reader_stopped_before_the_release_is_the_rigs_not_a_stall(self):
        # Review B2 and Codex r4897840749.
        def run():
            r = Run().reads(steady_reads(DOWN - 1000, UP + 1000))
            return r.set('reader-stop.tsv', f'stop_ms\t{UP + 1000}\n')
        got = run().judge()
        self.assertEqual(verdict(got, 'reads_go_on'), 'ERROR')
        self.assertIn('do not cover the hold', got['reads_go_on'][1])
        self.assertEqual(run().main(), 2)

    def test_no_release_poll_is_the_rigs_not_the_last_poll(self):
        rows = [r for r in held_rows() if '\tbound\t' in r or int(r.split('\t')[0]) < HELD]
        rows.append(poll_row(UP + 300_000, cache_writes_held='1', cache_hold='bound', cache_writes_held_max='256'))
        got = Run().polls(rows).judge()
        self.assertEqual(verdict(got, 'reads_go_on'), 'ERROR')
        self.assertIn('end was not seen', got['reads_go_on'][1])

    def test_a_most_held_after_the_release_does_not_reach(self):
        # Codex r4897840927: four held in the hold, 256 seven seconds after the release.
        r = Run().polls(held_rows(n_held=4) + [poll_row(UP + 12000, cache_writes_held_max='256')])
        r.set('queue.tsv', 'ms\tinflight\tiostat\n')
        self.assertEqual(verdict(r.judge(), 'reached'), 'INFO')

    def test_no_reader_stop_is_the_rigs(self):
        got = Run().drop('reader-stop.tsv').judge()
        self.assertEqual(verdict(got, 'reads_go_on'), 'ERROR')

    def test_a_read_waiting_for_a_fetch_is_the_rigs(self):
        rows = held_rows()
        rows[3] = rows[3].replace('\tnot_told', '\tnot_told')  # unchanged row, the next is the fault
        r = Run().polls(rows[:4] + [poll_row(HELD + 1000, cache_reads_waiting='1', cache_hold='bound',
                                             cache_writes_held='256', cache_writes_held_max='256')] + rows[4:])
        self.assertEqual(verdict(r.judge(), 'reads_local'), 'ERROR')

    def test_eviction_allowed_in_the_outage_is_the_rigs(self):
        rows = held_rows()
        rows.insert(3, poll_row(DOWN + 3000, upload_eviction='allowed'))
        self.assertEqual(verdict(Run().polls(rows).judge(), 'eviction_off'), 'ERROR')

    def test_the_premise_not_held_is_the_rigs(self):
        got = Run().set('premise.tsv', 'lease\theld\nupload_state\tchecking\nupload_eviction\tallowed\n').judge()
        self.assertEqual(verdict(got, 'premise'), 'ERROR')
        self.assertEqual(verdict(Run().drop('premise.tsv').judge(), 'premise'), 'ERROR')

    def test_the_premise_says_how_serve_2_was_served_against_the_start_check(self):
        # #267: serve 2 restarts at the bound with no cut under --plant no-start-check where offered.
        for text, want in (('no-start-check\n', 'under --plant no-start-check'),
                           ('not offered\n', 'offers none (from before #267'),
                           (None, 'start-plant.txt missing')):
            run = Run()
            if text is None:
                run.drop('start-plant.txt')
            else:
                run.set('start-plant.txt', text)
            got = run.judge()
            self.assertEqual(verdict(got, 'premise'), 'ok', text)
            self.assertIn(want, got['premise'][1], text)

    def test_a_depth_not_the_sized_one_fails(self):
        r = Run()
        r.set('status-s2.txt', r.files['status-s2.txt'].replace('depth 256', 'depth 1024'))
        self.assertEqual(verdict(r.judge(), 'depth'), 'FAILED')
        r = Run().set('vdev.txt', 'dev\tublkb1\nnr_requests\t128\nmax_active\t100\n')
        self.assertEqual(verdict(r.judge(), 'depth'), 'FAILED')

    def test_a_depth_missing_is_the_rigs(self):
        r = Run()
        r.set('status-s2.txt', r.files['status-s2.txt'].replace('depth 256\n', ''))
        self.assertEqual(verdict(r.judge(), 'depth'), 'ERROR')

    def test_the_start_names_the_volume_and_the_bound(self):
        r = Run()
        r.set('status-s2.txt', r.files['status-s2.txt'].replace('cache_volume 1', 'cache_volume 0'))
        self.assertEqual(verdict(r.judge(), 'start'), 'FAILED')

    def test_writers_held_with_the_store_back_fail(self):
        got = Run().set('work.tsv', 'rc\t\nended\tlimit\nseconds\t600\nwritten\t1\n').judge()
        self.assertEqual(verdict(got, 'workload'), 'FAILED')
        got = Run().set('work.tsv', 'rc\t0 3 0 0\nended\tyes\nseconds\t4\nwritten\t1\n').judge()
        self.assertEqual(verdict(got, 'workload'), 'FAILED')
        got = Run().set('work.tsv', 'rc\t0 5 0 0\nended\tyes\nseconds\t4\nwritten\t1\n').judge()
        self.assertEqual(verdict(got, 'workload'), 'ERROR')

    def test_a_sync_that_did_not_end_fails(self):
        self.assertEqual(verdict(Run().set('sync.tsv', 'rc\t124\nseconds\t300\nlimit\t300\n').judge(), 'sync'),
                         'FAILED')

    def test_a_volume_not_serving_fails(self):
        rows = held_rows()
        rows.append(poll_row(UP + 8000, state='failed'))
        self.assertEqual(verdict(Run().polls(rows).judge(), 'not_failed'), 'FAILED')

    def test_the_polls_between_the_serves_are_not_judged(self):
        rows = [poll_row(DOWN - 9000, state='dead'), poll_row(DOWN - 8000, state='waiting for a server')]
        self.assertEqual(verdict(Run().polls(rows + held_rows()).judge(), 'not_failed'), 'ok')
        rows = held_rows()
        rows.insert(4, poll_row(HELD + 500, state='waiting for a server'))
        self.assertEqual(verdict(Run().polls(rows).judge(), 'not_failed'), 'FAILED')

    def test_a_lost_course_fails_and_judges_nothing_after_it(self):
        got = Run().set('lost.txt', 'the writers had not ended\n').set('rescue.tsv', 'ready\tyes\nexport\t0\n') \
            .drop('sync.tsv').drop('digests.tsv').judge()
        self.assertEqual(verdict(got, 'not_failed'), 'FAILED')
        self.assertEqual(verdict(got, 'rescue'), 'INFO')
        self.assertNotIn('digests', got)

    def test_a_file_read_back_wrong_fails(self):
        got = Run().set('digests.tsv', f'cold/cold.bin\t{D1}\t{D1}\nw/w1-1\t{D2}\t{D1}\n').judge()
        self.assertEqual(verdict(got, 'digests'), 'FAILED')
        got = Run().set('digests.tsv', f'cold/cold.bin\t{D1}\t{D1}\n').judge()
        self.assertEqual(verdict(got, 'digests'), 'FAILED')

    def test_a_pool_with_errors_fails(self):
        bad = POOL_OK.replace('ublkb1      ONLINE       0     0     0', 'ublkb1      ONLINE       0     3     0')
        self.assertEqual(verdict(Run().set('pool-status.txt', bad).judge(), 'pool_clean'), 'FAILED')
        self.assertEqual(verdict(Run().set('scrub-status.txt', bad).judge(), 'pool_clean_read'), 'FAILED')

    def test_a_scrub_that_repaired_fails(self):
        bad = POOL_OK.replace('repaired 0B', 'repaired 4K')
        self.assertEqual(verdict(Run().set('scrub-status.txt', bad).judge(), 'scrub'), 'FAILED')
        self.assertEqual(verdict(Run().set('scrub.rc', '1\n').judge(), 'scrub'), 'FAILED')

    def test_a_verdict_of_the_course_fails(self):
        got = Run().set('verdicts.tsv', 'daemon_stopped\tserve 1 ended with 3\n').judge()
        self.assertEqual(verdict(got, 'course_daemon_stopped'), 'FAILED')

    def test_a_status_key_no_poll_has_waits(self):
        rows = [r.split('\t') for r in held_rows()]
        i = COLS.index('cache_reads_waiting')
        r = Run().polls(['\t'.join(x[:i] + [''] + x[i + 1:]) for x in rows])
        self.assertEqual(verdict(r.judge(), 'reads_local'), 'WAITING')

    def test_a_kind_that_is_not_the_courses_is_the_rigs(self):
        with self.assertRaises(ct.RigError):
            Run('forced').judge('chtags')


class TestControl(unittest.TestCase):
    def ctl_run(self):
        r = Run('forced')
        r.polls(held_rows(n_held=1, depth='1'))
        reads = [x for x in steady_reads(DOWN - 1000, UP + 10000) if not HELD <= x[0] < UP + 4000]
        reads.append((HELD + 100, UP + 4100))
        return r.reads(sorted(reads))

    def test_the_control_caught(self):
        got = self.ctl_run().judge('chtagsc')
        self.assertEqual(verdict(got, 'ctl_small_depth'), 'ok')
        self.assertEqual(verdict(got, 'reads_go_on'), 'INFO')
        self.assertEqual(verdict(got, 'depth'), 'INFO')
        self.assertIn('(under --depth 1) ok: depth 1', got['depth'][1])

    def test_the_control_not_caught_fails(self):
        got = Run('forced').polls(held_rows(n_held=1, depth='1')).judge('chtagsc')
        self.assertEqual(verdict(got, 'ctl_small_depth'), 'FAILED')

    def test_the_control_with_the_rigs_error_shows_nothing(self):
        got = Run('forced').polls(held_rows(n_held=1, depth='1')).set('reader.rc', '1\n').judge('chtagsc')
        self.assertEqual(verdict(got, 'ctl_small_depth'), 'ERROR')
        self.assertEqual(verdict(got, 'reads_go_on'), 'ERROR')

    def stalled(self, rows):
        """The control's run with the stall of ctl_run and the polls ROWS."""
        return self.ctl_run().polls(rows).set('queue.tsv', 'ms\tinflight\tiostat\n')

    def at4(self, r):
        """R served at depth 4: the rule for a control deeper than one tag (CTL_DEPTH patched to 4)."""
        return r.set('status-s2.txt', r.files['status-s2.txt'].replace('depth 1', 'depth 4'))

    @mock.patch.object(ct, 'CTL_DEPTH', 4)
    def test_a_stall_with_the_tags_not_all_held_is_no_catch(self):
        # Review B1: held 2 at depth 4, a 3.5 s stall (runs 48977096125, 48992858259 held 2 at 4).
        got = self.at4(self.stalled(held_rows(n_held=2, depth='4'))).judge('chtagsc')
        self.assertEqual(verdict(got, 'depth'), 'INFO')
        self.assertIn('ok: depth 4', got['depth'][1])
        self.assertEqual(verdict(got, 'reached'), 'INFO')
        self.assertEqual(verdict(got, 'ctl_small_depth'), 'ERROR')
        self.assertIn('never took every tag', got['ctl_small_depth'][1])

    def test_a_hold_with_no_write_held_in_it_is_no_catch(self):
        # At depth 1: the hold's own polls hold none, a stall.
        def run():
            return self.stalled(held_rows(n_held=0, depth='1'))
        got = run().judge('chtagsc')
        self.assertEqual(verdict(got, 'ctl_small_depth'), 'ERROR')
        self.assertEqual(run().main('chtagsc'), 2)

    def test_a_stall_at_a_depth_the_daemon_chose_is_no_catch(self):
        # Review B1 and Codex r4897840846: the daemon ignored --depth, served at 256.
        def run():
            r = self.stalled(held_rows(n_held=256, depth='256'))
            return r.set('status-s2.txt', r.files['status-s2.txt'].replace('depth 1', 'depth 256'))
        got = run().judge('chtagsc')
        self.assertIn('FAILED', got['depth'][1])
        self.assertEqual(verdict(got, 'ctl_small_depth'), 'ERROR')
        self.assertIn('served at depth 256', got['ctl_small_depth'][1])
        self.assertEqual(run().main('chtagsc'), 2)

    def test_a_stall_from_a_fetch_wait_is_no_catch(self):
        # Review B1: the reads waited for the store, not for a tag.
        rows = held_rows(n_held=1, depth='1')
        rows.insert(4, poll_row(HELD + 1000, depth='1', cache_reads_waiting='1', cache_hold='bound',
                                cache_writes_held='1', cache_writes_held_max='1'))
        got = self.stalled(rows).judge('chtagsc')
        self.assertEqual(verdict(got, 'reads_local'), 'ERROR')
        self.assertEqual(verdict(got, 'ctl_small_depth'), 'ERROR')

    @mock.patch.object(ct, 'CTL_DEPTH', 4)
    def test_a_most_held_from_before_the_hold_is_not_the_holds(self):
        # Codex r4897840927: serve 1's or an earlier maximum at the depth, 2 held in the hold.
        rows = held_rows(n_held=2, depth='4')
        rows[0] = poll_row(DOWN - 5000, depth='4', cache_writes_held_max='4')
        got = self.at4(self.stalled(rows)).judge('chtagsc')
        self.assertEqual(verdict(got, 'ctl_small_depth'), 'ERROR')

    @mock.patch.object(ct, 'CTL_DEPTH', 4)
    def test_a_most_held_after_the_release_is_not_the_holds(self):
        # Codex r4897840927: a maximum at the depth seven seconds after the release.
        rows = held_rows(n_held=2, depth='4') + [poll_row(UP + 12000, depth='4', cache_writes_held_max='4')]
        got = self.at4(self.stalled(rows)).judge('chtagsc')
        self.assertEqual(verdict(got, 'ctl_small_depth'), 'ERROR')

    def test_a_reader_stopped_before_the_release_is_no_catch(self):
        # Review B2 and Codex r4897840749: the reads end at UP + 1 s, the release poll is at UP + 5 s.
        def run():
            r = Run('forced').polls(held_rows(n_held=1, depth='1'))
            return r.reads(steady_reads(DOWN - 1000, UP + 1000)).set('reader-stop.tsv', f'stop_ms\t{UP + 1000}\n')
        got = run().judge('chtagsc')
        self.assertEqual(verdict(got, 'reads_go_on'), 'ERROR')
        self.assertEqual(verdict(got, 'ctl_small_depth'), 'ERROR')
        self.assertEqual(run().main('chtagsc'), 2)

    def test_integrity_stays_failed_under_the_control(self):
        r = self.ctl_run()
        r.set('digests.tsv', f'cold/cold.bin\t{D1}\t{D2}\nw/w1-1\t{D2}\t{D2}\n')
        got = r.judge('chtagsc')
        self.assertEqual(verdict(got, 'digests'), 'FAILED')
        self.assertEqual(verdict(got, 'ctl_small_depth'), 'ok')
        r = self.ctl_run()
        r.set('digests.tsv', f'cold/cold.bin\t{D1}\t{D2}\nw/w1-1\t{D2}\t{D2}\n')
        self.assertEqual(r.main('chtagsc'), 1)

    def test_the_reads_and_the_writers_time_are_info_under_the_control(self):
        r = self.ctl_run().set('work.tsv', 'rc\t0 0 0 0\nended\tlimit\nseconds\t600\nwritten\t1\n')
        got = r.judge('chtagsc')
        self.assertEqual(verdict(got, 'workload'), 'INFO')
        self.assertEqual(verdict(got, 'reads_go_on'), 'INFO')

    @mock.patch.object(ct, 'CTL_DEPTH', 4)
    def test_the_controls_case_not_reached_and_no_stall_is_the_rigs(self):
        r = Run('forced').polls(held_rows(n_held=2, depth='4')).set('queue.tsv', 'ms\tinflight\tiostat\n')
        got = self.at4(r).judge('chtagsc')
        self.assertEqual(verdict(got, 'ctl_small_depth'), 'ERROR')
        self.assertIn('never took every tag', got['ctl_small_depth'][1])

    def test_the_controls_case_reached_and_no_stall_fails(self):
        r = Run('forced').polls(held_rows(n_held=1, depth='1')).set('queue.tsv', 'ms\tinflight\tiostat\n')
        got = r.judge('chtagsc')
        self.assertEqual(verdict(got, 'ctl_small_depth'), 'FAILED')

    def test_the_controls_depth_is_1(self):
        r = self.ctl_run()
        r.set('status-s2.txt', r.files['status-s2.txt'].replace('depth 1', 'depth 256'))
        got = r.judge('chtagsc')
        self.assertIn('FAILED', got['depth'][1])


class TestMain(unittest.TestCase):
    def test_results_and_exit(self):
        r = Run()
        for fn, t in r.files.items():
            with open(os.path.join(r.cdir, fn), 'w') as fh:
                fh.write(t)
        p = subprocess.run([sys.executable, '-I', os.path.join(HERE, 'cache_check.py'), 'chtags', r.root, '-',
                            '-', str(SIZE)], capture_output=True, text=True)
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        with open(os.path.join(r.root, 'results.tsv')) as fh:
            self.assertIn('reads_go_on\tok\t', fh.read())
        shutil.rmtree(r.root)

    def test_a_stall_exits_1(self):
        r = Run().reads([(DOWN, DOWN + 1), (HELD + 100, UP + 4000)])
        for fn, t in r.files.items():
            with open(os.path.join(r.cdir, fn), 'w') as fh:
                fh.write(t)
        p = subprocess.run([sys.executable, '-I', os.path.join(HERE, 'cache_tags_check.py'), 'chtags', r.root, '-',
                            '-', str(SIZE)], capture_output=True, text=True)
        self.assertEqual(p.returncode, 1, p.stdout + p.stderr)
        shutil.rmtree(r.root)


class TestReader(unittest.TestCase):
    def test_the_reader_reads_until_asked_to_stop(self):
        d = tempfile.mkdtemp()
        f, out, stop, stack = (os.path.join(d, x) for x in ('cold.bin', 'reads.tsv', 'stop', 'stack'))
        with open(f, 'wb') as fh:
            fh.write(os.urandom(4 * ct.READ_BYTES))
        p = subprocess.Popen([sys.executable, '-I', os.path.join(HERE, 'cache_tags_check.py'), 'reader', f, out,
                              stop, stack])
        time.sleep(0.5)
        open(stop, 'w').close()
        self.assertEqual(p.wait(10), 0)
        with open(out) as fh:
            rows = [ln.split('\t') for ln in fh.read().splitlines()]
        self.assertGreater(len(rows), 5)
        self.assertTrue(all(len(r) == 2 and int(r[0]) <= int(r[1]) for r in rows))
        self.assertFalse(os.path.exists(stack))
        shutil.rmtree(d)

    def test_a_file_under_a_read_is_refused(self):
        d = tempfile.mkdtemp()
        f = os.path.join(d, 'small')
        with open(f, 'wb') as fh:
            fh.write(b'x')
        p = subprocess.run([sys.executable, '-I', os.path.join(HERE, 'cache_tags_check.py'), 'reader', f,
                            os.path.join(d, 'o'), os.path.join(d, 's'), os.path.join(d, 'k')],
                           capture_output=True, text=True)
        self.assertNotEqual(p.returncode, 0)
        shutil.rmtree(d)


if __name__ == '__main__':
    unittest.main()
