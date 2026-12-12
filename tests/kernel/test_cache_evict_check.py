#!/usr/bin/env python3
"""Tests of the course cevict's check and its control's
(cache_evict_check.py): a course directory made here as
cache-evict-record.sh leaves it, from a daemon that evicts as the M3.8
design note and #248 say, passes every line (the keys of status v25, #254,
read WAITING only while absent); each pin is then shown to catch a
fault planted in what a daemon did (a poll past the bound, the
fallback entered, the since-cut regions over the share, a hold for
free space with room, a fall to 90 % with no pass counted or nothing
evicted, no fall at all, a file that reads back changed, a scrub with
errors, a writer held), a file the course did not leave reads ERROR,
and the control reads CAUGHT, missed, ERROR (a rig that failed under
the plant) or WAITING as it should. Every share is bound.txt's: a poll
or status that reports a larger bound relaxes no pin. The pins
moved to chold (held_by_bound, the held write's age, the hold of the
bound's length, the plant no-wake) are shown not to be judged here.
No kernel, no daemon.

Run: python3 tests/kernel/test_cache_evict_check.py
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
import cache_evict_check as ec  # noqa: E402
import cache_under_check as uc  # noqa: E402

MIB = 1 << 20
SIZE = 512 * MIB
D = 16 * MIB
F = uc.floor_of(D)
STATE = 3 * MIB
LEAST = F + uc.copies_bound(SIZE) + STATE + MIB
BOUND = LEAST + 16 * MIB
SHARE = BOUND - uc.copies_bound(SIZE) - STATE
T0 = 1_765_000_000_000
COLS = ['ms'] + ('state cache_bound cache_used_image cache_used_copies cache_used_state cache_overshoot '
                 'cache_overshoot_max cache_past_bound cache_hold cache_writes_held cache_writes_held_max '
                 'cache_held_oldest_ms cache_since_cut cache_evictable cache_evicted cache_passes cache_fs_free '
                 'cache_reserve upload_eviction upload_state').split()
DIGEST = 'ab' * 32


def digest(n):
    return f'{n:064x}'


class Course:
    """A course's DIR as cache-evict-record.sh leaves it after a daemon that evicts as #248 does. With
    EVICT_KEYS, its statuses have cache_evicted and cache_passes."""

    def __init__(self, name='cevict', evict_keys=False, plant=None):
        self.name, self.kind = name, ec.COURSES[name]
        self.evict_keys = evict_keys
        self.rdir = tempfile.mkdtemp()
        self.e = os.path.join(self.rdir, 'e')
        os.makedirs(self.e)
        self.held_max = 0
        self.evicted = 0
        self.passes = 0
        w = self.w
        w('kind.txt', self.kind + '\n')
        w('plant.txt', (plant if plant is not None else ('none' if self.kind == 'plain' else self.kind)) + '\n')
        w('size.txt', f'{SIZE}\n')
        w('dirty.txt', f'{D}\n')
        w('least.txt', f'{LEAST}\n')
        w('bound.txt', f'{BOUND}\n')
        w('verdicts.tsv', '')
        w('fs.txt', f'{40 << 30}\n')
        self.status('s0', image=0)
        # A poll before the writer: a new state names every region (kept apart from the rows the tests edit).
        self.pre = self.row(T0, image=0, since=SIZE)
        self.rows = []
        t = T0
        # The image fills to 95 % of the share; a pass takes it to 88 %; a write held by the bound for 300 ms
        # and 1300 ms in two polls, then gone; it fills again and a pass takes it down; the read-back.
        plan = [(10, {}), (40, {}), (80, {}), (96, {'passes': 1}), (88, {'evicted': 40}),
                (95, {'hold': 'bound', 'held': 3, 'age': 300}), (94, {'hold': 'bound', 'held': 2, 'age': 1300}),
                (89, {'evicted': 20}), (70, {}), (85, {}), (89, {})]
        for p, ex in plan:
            t += 1000
            self.passes += ex.get('passes', 0)
            self.evicted += ex.get('evicted', 0)
            self.held_max = max(self.held_max, ex.get('held', 0))
            self.rows.append(self.row(t, image=SHARE * p // 100, hold=ex.get('hold', 'none'), held=ex.get('held', 0),
                                      age=ex.get('age', 0)))
        self.write_poll()
        w('work.tsv', f'want\t{3 * BOUND}\nwritten\t{3 * BOUND + 3 * MIB}\nrc\t0\nended\tyes\nseconds\t40\n'
                      f'stall\tnone\nrescued\tno\nfirst\t4\nstart_ms\t{T0 + 500}\n')
        w('writer.err', '')
        w('files.tsv', ''.join(f'e{k % 4}\t{digest(k)}\t{k}\n' for k in range(1, 13)))
        w('digests.tsv', ''.join(f'e{k % 4}\t{digest(k)}\t{digest(k)}\n' for k in range(9, 13)))
        sums = ''.join(f'{digest(100 + k)}  f{k}\n' for k in range(1, 5))
        w('seed-want.sha256', sums)
        w('seed-read.sha256', sums)
        w('seed-snap.txt', 's2\n')
        w('scrub.rc', '0\n')
        w('scrub.out', '')
        w('pool-status.txt', pool_status())
        w('scrub-status.txt', pool_status(scan='  scan: scrub repaired 0B in 00:00:03 with 0 errors on Fri Dec 11\n'))
        self.status('work', image=SHARE * 89 // 100)
        self.status('end', image=SHARE * 89 // 100, first='seconds 1\n')
        self.status('rest', image=SHARE * 89 // 100)

    def w(self, fn, text):
        with open(os.path.join(self.e, fn), 'w') as fh:
            fh.write(text)

    def fields(self, image, hold='none', held=0, age=0, past=0, since=None, state='serving', bound=BOUND):
        f = {'state': state, 'cache_bound': bound, 'cache_used_image': image, 'cache_used_copies': 0,
             'cache_used_state': STATE, 'cache_overshoot': max(image + STATE - bound, 0),
             'cache_overshoot_max': 0, 'cache_past_bound': past, 'cache_hold': hold, 'cache_writes_held': held,
             'cache_writes_held_max': self.held_max, 'cache_held_oldest_ms': age,
             'cache_since_cut': SHARE // 3 if since is None else since, 'cache_evictable': 8 * MIB,
             'cache_fs_free': 40 << 30, 'cache_reserve': F, 'upload_eviction': 'allowed', 'upload_state': 'idle'}
        if self.evict_keys:
            f['cache_evicted'] = self.evicted
            f['cache_passes'] = self.passes
        return f

    def row(self, t, **kw):
        f = self.fields(**kw)
        f['ms'] = t
        return f

    def write_poll(self):
        text = '\t'.join(COLS) + '\n'
        for r in [self.pre] + self.rows:
            text += '\t'.join(str(r.get(c, '')) for c in COLS) + '\n'
        # A read that found no status: every column empty but the time.
        text += f'{self.rows[-1]["ms"] + 500}' + '\t' * (len(COLS) - 1) + '\n'
        self.w('poll.tsv', text)

    def status(self, label, first='', **kw):
        f = self.fields(**kw)
        f.update(cache_volume=1, cache_under_floor=0, cuts_held=0)
        fn = 'end-status.txt' if label == 'end' else f'status-{label}.txt'
        self.w(fn, first + ''.join(f'{k} {v}\n' for k, v in f.items()))

    def edit_rows(self, i, **kw):
        self.rows[i].update(kw)
        self.write_poll()

    def lines(self, waiting=None):
        rep = cc.Report(self.name)
        with redirect_stdout(io.StringIO()):
            try:
                ec.judge(self.name, self.rdir, rep, waiting)
            except cc.RigError as e:
                rep.put('rig_error', 'ERROR', str(e))
        return {ln.split('\t')[0]: ln.split('\t')[1] for ln in rep.lines}, rep

    def done(self):
        shutil.rmtree(self.rdir)


def pool_status(scan='', cksum='0', errors='No known data errors'):
    return (f'  pool: skzcut\n state: ONLINE\n{scan}config:\n\n\tNAME        STATE     READ WRITE CKSUM\n'
            f'\tskzcut      ONLINE       0     0     {cksum}\n\t  ublkb0   ONLINE       0     0     {cksum}\n\n'
            f'errors: {errors}\n')


class Good(unittest.TestCase):
    def test_every_line_ok_and_the_keys_to_come_waiting(self):
        c = Course()
        got, rep = c.lines()
        bad = {k: v for k, v in got.items() if v not in ('ok', 'INFO')}
        self.assertEqual(bad, {'evicted': 'WAITING', 'passes': 'WAITING', 'pass_90': 'WAITING'})
        self.assertEqual(rep.rc, 0)
        c.done()

    def test_with_the_keys_and_the_table_flipped_every_line_ok(self):
        c = Course(evict_keys=True)
        got, rep = c.lines(waiting={})
        self.assertEqual({k: v for k, v in got.items() if v not in ('ok', 'INFO')}, {})
        self.assertEqual(rep.rc, 0)
        c.done()

    def test_with_the_keys_every_line_ok_under_the_table(self):
        # #254 built them: met, they read ok, and the course exits 0.
        c = Course(evict_keys=True)
        got, rep = c.lines()
        self.assertEqual((got['evicted'], got['passes'], got['pass_90']), ('ok', 'ok', 'ok'))
        self.assertEqual({k: v for k, v in got.items() if v not in ('ok', 'INFO')}, {})
        self.assertEqual(rep.rc, 0)
        c.done()

    def with_version(self, c, version, keys):
        """Every status of the course given status_version VERSION and KEYS."""
        n = 0
        for fn in os.listdir(c.e):
            if fn.startswith('status-') or fn == 'end-status.txt':
                with open(os.path.join(c.e, fn), 'a') as fh:
                    fh.write(f'status_version {version}\n' + ''.join(f'{k} {v}\n' for k, v in keys.items()))
                n += 1
        self.assertGreater(n, 2)

    def test_statuses_of_v26_read_as_v25s(self):
        # #264's status adds cache_scrub, cache_passed and cache_scrub_expired after cache_passes, nothing moved.
        for version, keys in ((26, {'cache_scrub': 1, 'cache_passed': 7, 'cache_scrub_expired': 1}), (25, {})):
            c = Course(evict_keys=True)
            self.with_version(c, version, keys)
            got, rep = c.lines()
            self.assertEqual({k: v for k, v in got.items() if v not in ('ok', 'INFO')}, {}, version)
            self.assertEqual(rep.rc, 0, version)
            c.done()

    def test_a_key_missing_from_one_serves_status_only_waits_where_no_status_has_it(self):
        # The keys in the poll but not at rest (a rest status from a daemon that lacks them): read from the poll.
        c = Course(evict_keys=True)
        for label in ('rest', 'end'):
            fn = 'end-status.txt' if label == 'end' else f'status-{label}.txt'
            with open(os.path.join(c.e, fn)) as fh:
                t = ''.join(ln for ln in fh if not ln.startswith(('cache_evicted ', 'cache_passes ')))
            c.w(fn, t)
        got, _ = c.lines()
        self.assertEqual((got['evicted'], got['passes']), ('ok', 'ok'))
        c.done()

    def test_the_pins_moved_to_chold_are_not_judged_here(self):
        c = Course(evict_keys=True)
        got, _ = c.lines(waiting={})
        for key in ('held_by_bound', 'held_age', 'bound_brief', 'bound_seen', 'ctl_no_wake'):
            self.assertNotIn(key, got)
        self.assertNotIn('cevictnw', ec.COURSES)
        self.assertNotIn('no-wake', ec.CTL)
        c.done()

    def test_the_summary_states_the_bound_the_copies_term_and_the_share(self):
        c = Course()
        _, rep = c.lines()
        line = [ln for ln in rep.lines if ln.startswith('bound_terms\t')]
        self.assertEqual(len(line), 1)
        for v in (BOUND, LEAST, uc.copies_bound(SIZE), STATE, SHARE):
            self.assertIn(str(v), line[0])
        c.done()

    def test_the_share_is_the_bound_less_the_copies_bound_and_the_state(self):
        self.assertEqual(ec.share_of(BOUND, STATE, SIZE), F + MIB + 16 * MIB)
        self.assertEqual(ec.pct(1000, 95), 950)
        self.assertEqual(ec.pct(1099, 90), 989)


class Planted(unittest.TestCase):
    def setUp(self):
        self.c = Course()

    def tearDown(self):
        self.c.done()

    def verdict(self, key, waiting=None):
        return self.c.lines(waiting)[0].get(key)

    def test_start_under_the_floor(self):
        self.c.status('s0', image=0)
        with open(os.path.join(self.c.e, 'status-s0.txt')) as fh:
            t = fh.read().replace('cache_under_floor 0', 'cache_under_floor 1')
        self.c.w('status-s0.txt', t)
        self.assertEqual(self.verdict('start'), 'FAILED')

    def test_start_another_bound(self):
        self.c.w('bound.txt', f'{BOUND + 4096}\n')
        self.assertEqual(self.verdict('start'), 'FAILED')

    def test_the_writer_held_and_rescued(self):
        self.c.w('work.tsv', f'want\t{3 * BOUND}\nwritten\t{3 * BOUND}\nrc\t0\nended\tyes\nseconds\t200\n'
                             'stall\t95\nrescued\tyes\n')
        self.assertEqual(self.verdict('workload'), 'FAILED')

    def test_the_writer_never_ended(self):
        self.c.w('work.tsv', f'want\t{3 * BOUND}\nwritten\t{BOUND}\nrc\tnone\nended\tlimit\nseconds\t1200\n'
                             'stall\t60\nrescued\tyes\n')
        self.c.w('lost.txt', 'the writer had not ended 1200 s on\n')
        got, _ = self.c.lines()
        self.assertEqual((got['workload'], got['not_failed']), ('FAILED', 'FAILED'))
        self.assertNotIn('digests', got)

    def test_the_writer_failed(self):
        self.c.w('work.tsv', f'want\t{3 * BOUND}\nwritten\t{BOUND}\nrc\t3\nended\tyes\nseconds\t20\n'
                             'stall\tnone\nrescued\tno\n')
        self.assertEqual(self.verdict('workload'), 'FAILED')

    def test_the_writer_could_not_make_its_file_is_the_rigs(self):
        # Exit 5: `head -c ... /dev/urandom > tmp` failed, the rig's, never a verdict on the daemon.
        self.c.w('work.tsv', f'want\t{3 * BOUND}\nwritten\t0\nrc\t5\nended\tyes\nseconds\t1\n'
                             f'stall\tnone\nrescued\tno\nfirst\t4\nstart_ms\t{T0 + 500}\n')
        got, rep = self.c.lines()
        self.assertEqual(got['workload'], 'ERROR')
        self.assertEqual(rep.rc, 2)
        # Exit 4 (zpool sync failed) stays a verdict.
        self.c.w('work.tsv', f'want\t{3 * BOUND}\nwritten\t{BOUND}\nrc\t4\nended\tyes\nseconds\t1\n'
                             f'stall\tnone\nrescued\tno\nfirst\t4\nstart_ms\t{T0 + 500}\n')
        self.assertEqual(self.verdict('workload'), 'FAILED')

    def test_the_writer_wrote_less(self):
        self.c.w('work.tsv', f'want\t{3 * BOUND}\nwritten\t{BOUND}\nrc\t0\nended\tyes\nseconds\t20\n'
                             'stall\tnone\nrescued\tno\n')
        self.assertEqual(self.verdict('workload'), 'ERROR')

    def test_the_writer_said_something(self):
        self.c.w('writer.err', 'cp: error writing: Input/output error\n')
        self.assertEqual(self.verdict('writer_err'), 'FAILED')

    def test_a_file_reads_back_changed(self):
        self.c.w('digests.tsv', ''.join(f'e{k % 4}\t{digest(k)}\t{digest(k + (k == 10))}\n' for k in range(9, 13)))
        self.assertEqual(self.verdict('digests'), 'FAILED')

    def test_a_file_reads_back_as_an_earlier_write(self):
        # e1's last write is k=9; one that reads back as k=5 (an evicted chunk filled from an older base).
        rows = [(f'e{k % 4}', digest(k), digest(5 if k == 9 else k)) for k in range(9, 13)]
        self.c.w('digests.tsv', ''.join('\t'.join(r) + '\n' for r in rows))
        self.assertEqual(self.verdict('digests'), 'FAILED')

    def test_a_file_not_read_back(self):
        self.c.w('digests.tsv', ''.join(f'e{k % 4}\t{digest(k)}\t{digest(k)}\n' for k in range(10, 13)))
        self.assertEqual(self.verdict('digests'), 'FAILED')

    def test_a_seed_file_changed(self):
        self.c.w('seed-read.sha256', ''.join(f'{digest(100 + k + (k == 2))}  f{k}\n' for k in range(1, 5)))
        self.assertEqual(self.verdict('seed_digests'), 'FAILED')

    def test_the_scrub_failed_or_found_errors(self):
        self.c.w('scrub.rc', '1\n')
        self.assertEqual(self.verdict('scrub'), 'FAILED')
        self.c.w('scrub.rc', '0\n')
        self.c.w('scrub-status.txt', pool_status(scan='  scan: scrub repaired 4K in 00:00:03 with 2 errors on x\n',
                                                 cksum='2', errors='2 data errors, use -v for a list'))
        got, _ = self.c.lines()
        self.assertEqual((got['scrub'], got['pool_clean_read']), ('FAILED', 'FAILED'))

    def test_the_pool_after_the_work_not_clean(self):
        self.c.w('pool-status.txt', pool_status(cksum='1'))
        self.assertEqual(self.verdict('pool_clean'), 'FAILED')

    def test_a_poll_past_the_bound(self):
        self.c.edit_rows(4, cache_used_copies=BOUND)
        self.assertEqual(self.verdict('used_bound'), 'FAILED')

    def test_a_poll_past_the_bound_that_reports_a_larger_bound(self):
        # The daemon reports twice the bound at one poll, and used there is 10 MiB over bound.txt: the poll's own
        # cache_bound must not relax the pin.
        self.c.edit_rows(4, cache_bound=2 * BOUND, cache_used_image=BOUND + 10 * MIB - STATE)
        got, rep = self.c.lines()
        self.assertEqual(got['used_bound'], 'FAILED')
        line = [ln for ln in rep.lines if ln.startswith('used_bound\t')][0]
        self.assertIn(f'used {BOUND + 10 * MIB}, {10 * MIB} over', line)

    def test_a_poll_that_reports_another_bound(self):
        self.c.edit_rows(2, cache_bound=BOUND + 4096)
        got, rep = self.c.lines()
        self.assertEqual(got['used_bound'], 'FAILED')
        self.assertIn(f'cache_bound not {BOUND}', [ln for ln in rep.lines if ln.startswith('used_bound\t')][0])

    def test_the_overshoot_at_rest(self):
        self.c.status('rest', image=SHARE * 89 // 100)
        with open(os.path.join(self.c.e, 'status-rest.txt')) as fh:
            t = fh.read().replace('cache_overshoot 0\n', 'cache_overshoot 4096\n')
        self.c.w('status-rest.txt', t)
        self.assertEqual(self.verdict('overshoot_rest'), 'FAILED')

    def test_the_fallback_entered(self):
        self.c.edit_rows(6, cache_past_bound=1)
        self.assertEqual(self.verdict('past_bound'), 'FAILED')

    def test_the_fallback_entered_seen_only_at_rest(self):
        # cache_past_bound counts from serve's start: a fallback after the poll's last read shows only at rest.
        for label in ('rest', 'end'):
            c = Course()
            c.status(label, image=SHARE * 89 // 100, past=1)
            self.assertEqual(c.lines()[0]['past_bound'], 'FAILED', label)
            c.done()

    def test_the_since_cut_regions_over_the_share(self):
        self.c.edit_rows(3, cache_since_cut=SHARE + 4 * MIB)
        self.assertEqual(self.verdict('since_cut'), 'FAILED')

    def test_the_since_cut_regions_over_the_share_with_a_larger_bound_reported(self):
        # Over the share of bound.txt, under the share of the doubled bound the poll reports.
        self.c.edit_rows(3, cache_bound=2 * BOUND, cache_since_cut=SHARE + 4 * MIB)
        self.assertEqual(self.verdict('since_cut'), 'FAILED')

    def test_the_since_cut_regions_over_the_share_before_the_writer_are_not_judged(self):
        self.assertEqual(self.c.pre['cache_since_cut'], SIZE)
        got, rep = self.c.lines()
        self.assertEqual(got['since_cut'], 'ok')
        # The most it gives is of the polls it judged, not the pre-writer poll's SIZE.
        line = [ln for ln in rep.lines if ln.startswith('since_cut\t')][0]
        self.assertIn(f'at most {SHARE // 3}', line)
        self.assertNotIn(str(SIZE), line)

    def test_no_first_commit(self):
        with open(os.path.join(self.c.e, 'work.tsv')) as fh:
            t = fh.read().replace('first\t4', 'first\tnone')
        self.c.w('work.tsv', t)
        self.assertEqual(self.verdict('first_commit'), 'FAILED')
        self.c.w('work.tsv', t.replace('first\tnone\n', ''))
        self.assertEqual(self.verdict('first_commit'), 'ERROR')

    def test_the_since_cut_regions_never_said(self):
        for i in range(len(self.c.rows)):
            self.c.rows[i].pop('cache_since_cut')
        self.c.write_poll()
        self.assertEqual(self.verdict('since_cut'), 'FAILED')

    def test_a_hold_for_free_space_with_room(self):
        self.c.edit_rows(5, cache_hold='free_space')
        self.assertEqual(self.verdict('hold_words'), 'FAILED')

    def test_enospc_with_room(self):
        self.c.edit_rows(5, cache_hold='enospc')
        self.assertEqual(self.verdict('hold_words'), 'FAILED')

    def test_a_hold_for_free_space_with_the_file_system_short_is_the_rigs(self):
        self.c.edit_rows(5, cache_hold='free_space', cache_fs_free=F - MIB)
        self.assertEqual(self.verdict('hold_words'), 'ERROR')

    def test_a_word_that_is_not_one(self):
        self.c.edit_rows(5, cache_hold='1')
        self.assertEqual(self.verdict('hold_words'), 'FAILED')

    def test_the_word_and_the_count_disagree(self):
        self.c.edit_rows(5, cache_hold='none')
        self.assertEqual(self.verdict('hold_held'), 'FAILED')
        self.c.edit_rows(5, cache_hold='bound')
        self.c.edit_rows(2, cache_hold='bound')
        self.assertEqual(self.verdict('hold_held'), 'FAILED')

    def test_the_counters_seen_only_in_the_works_or_s0s_status_are_built(self):
        # Zeroes in status-work.txt (or s0) and the keys nowhere else: built and wrong, not WAITING.
        for label in ('work', 's0'):
            c = Course()
            with open(os.path.join(c.e, f'status-{label}.txt')) as fh:
                t = fh.read()
            c.w(f'status-{label}.txt', t + 'cache_evicted 0\ncache_passes 0\n')
            got, rep = c.lines()
            self.assertEqual((got['evicted'], got['passes']), ('FAILED', 'FAILED'), label)
            self.assertEqual(rep.rc, 1)
            c.done()

    def test_evicted_and_passes_built_and_wrong(self):
        c = Course(evict_keys=True)
        c.evicted, c.passes = 0, 0
        c.status('rest', image=SHARE * 89 // 100)
        got, _ = c.lines()
        self.assertEqual((got['evicted'], got['passes']), ('FAILED', 'FAILED'))
        _, rep = c.lines()
        self.assertTrue(any('built, and wrong' in ln for ln in rep.lines if ln.startswith('evicted')))
        c.done()

    def keyed(self):
        self.c.done()
        self.c = Course(evict_keys=True)
        self.assertEqual(self.verdict('pass_90', {}), 'ok')

    def test_a_fall_to_90_with_a_pass_counted_and_chunks_evicted(self):
        self.keyed()
        got, rep = self.c.lines({})
        line = [ln for ln in rep.lines if ln.startswith('pass_90\t')][0]
        self.assertIn('cache_passes 0', line)

    def test_no_fall_to_90(self):
        self.keyed()
        for i in range(4, len(self.c.rows)):
            self.c.rows[i]['cache_used_image'] = SHARE * 96 // 100
        self.c.write_poll()
        self.assertEqual(self.verdict('pass_90', {}), 'FAILED')

    def test_a_fall_with_no_pass_counted(self):
        self.keyed()
        for r in self.c.rows:
            r['cache_passes'] = 0
        self.c.write_poll()
        self.assertEqual(self.verdict('pass_90', {}), 'FAILED')

    def test_a_fall_with_the_pass_counted_before_the_rise(self):
        # The count rose while the image was low (rows 0 to 2), not over the window of the fall.
        self.keyed()
        for r in self.c.rows:
            r['cache_passes'] = 1 if r['ms'] > self.c.rows[1]['ms'] else 0
        self.c.write_poll()
        self.assertEqual(self.verdict('pass_90', {}), 'FAILED')

    def test_a_fall_with_nothing_evicted(self):
        self.keyed()
        for r in self.c.rows:
            r['cache_evicted'] = 0
        self.c.write_poll()
        self.assertEqual(self.verdict('pass_90', {}), 'FAILED')

    def test_a_fall_that_is_not_one_from_above_90(self):
        # From 90 % exactly to 88 %: nothing was above 90 %.
        self.keyed()
        for r in self.c.rows:
            r['cache_used_image'] = min(r['cache_used_image'], ec.pct(SHARE, 90))
        self.c.write_poll()
        self.assertEqual(self.verdict('pass_90', {}), 'ERROR')

    def test_the_image_never_above_90_is_the_rigs(self):
        self.keyed()
        for r in self.c.rows:
            r['cache_used_image'] = SHARE // 2
        self.c.write_poll()
        self.assertEqual(self.verdict('pass_90', {}), 'ERROR')

    def test_a_fall_read_against_a_larger_bound_reported(self):
        # From row 3 on the image stays at 96 % of bound.txt's share; row 4 reports twice the bound, under whose
        # share 96 % would read as a fall with the pass counted. Against bound.txt there is no fall.
        self.keyed()
        for i in range(4, len(self.c.rows)):
            self.c.rows[i]['cache_used_image'] = SHARE * 96 // 100
        self.c.rows[4]['cache_bound'] = 2 * BOUND
        self.c.write_poll()
        self.assertEqual(self.verdict('pass_90', {}), 'FAILED')

    def test_without_the_counters_pass_90_waits_and_is_never_a_pass(self):
        self.assertEqual(self.verdict('pass_90'), 'WAITING')
        self.assertEqual(self.verdict('pass_90', {}), 'FAILED')

    def test_without_the_counters_the_image_never_above_90_is_the_rigs(self):
        # The ERROR comes before the wait: a run that never took the image near the share cannot read WAITING.
        for r in self.c.rows:
            r['cache_used_image'] = SHARE // 2
        self.c.write_poll()
        got, rep = self.c.lines()
        self.assertEqual(got['pass_90'], 'ERROR')
        self.assertEqual(rep.rc, 2)

    def test_two_polls_with_one_time(self):
        # Row 3 (the first above 90 %) carries row 2's time: fell_90 reads the poll in its order, and the check
        # goes on (it raised TypeError, and the course was lost to rig_error).
        self.c.edit_rows(3, ms=self.c.rows[2]['ms'])
        got, rep = self.c.lines()
        self.assertNotIn('rig_error', got)
        self.assertIn(f'fell from {SHARE * 96 // 100}', [ln for ln in rep.lines if ln.startswith('fell_90\t')][0])
        self.assertEqual(rep.rc, 0)

    def test_the_counters_in_the_statuses_and_not_in_the_poll_is_the_rigs(self):
        # A v25 daemon (its statuses have both counters) and a poll that kept neither column: not WAITING.
        self.keyed()
        for r in [self.c.pre] + self.c.rows:
            r.pop('cache_passes')
            r.pop('cache_evicted')
        self.c.write_poll()
        got, rep = self.c.lines()
        self.assertEqual((got['pass_90'], rep.rc), ('ERROR', 2))
        # With the keys in no status either (a daemon from before v25), it waits.
        for label in ('s0', 'work', 'end', 'rest'):
            fn = 'end-status.txt' if label == 'end' else f'status-{label}.txt'
            with open(os.path.join(self.c.e, fn)) as fh:
                t = ''.join(ln for ln in fh if not ln.startswith(('cache_evicted ', 'cache_passes ')))
            self.c.w(fn, t)
        self.assertEqual(self.verdict('pass_90'), 'WAITING')

    def test_the_fall_from_above_90_is_said_with_no_counter(self):
        got, rep = self.c.lines()
        line = [ln for ln in rep.lines if ln.startswith('fell_90\t')][0]
        self.assertEqual(got['fell_90'], 'INFO')
        # Row 3 is at 96 %, row 4 at 88 %.
        self.assertIn(f'fell from {SHARE * 96 // 100} at {self.c.rows[3]["ms"]}', line)
        self.assertIn(f'to {SHARE * 88 // 100} at {self.c.rows[4]["ms"]}', line)
        for i in range(4, len(self.c.rows)):
            self.c.rows[i]['cache_used_image'] = SHARE * 96 // 100
        self.c.write_poll()
        _, rep = self.c.lines()
        self.assertIn('no later poll saw it at or under 90 %',
                      [ln for ln in rep.lines if ln.startswith('fell_90\t')][0])
        for r in self.c.rows:
            r['cache_used_image'] = SHARE // 2
        self.c.write_poll()
        _, rep = self.c.lines()
        self.assertIn('never above 90 %', [ln for ln in rep.lines if ln.startswith('fell_90\t')][0])

    def test_at_rest_over_95(self):
        self.c.status('rest', image=SHARE * 97 // 100)
        self.assertEqual(self.verdict('pass_end_95'), 'FAILED')

    def test_at_rest_over_95_with_a_larger_bound_reported(self):
        # 97 % of bound.txt's share is under 95 % of the share of the doubled bound the status reports.
        self.c.status('rest', image=SHARE * 97 // 100, bound=2 * BOUND)
        self.assertEqual(self.verdict('pass_end_95'), 'FAILED')

    def test_at_rest_another_bound_reported(self):
        self.c.status('rest', image=SHARE * 89 // 100, bound=BOUND + 4096)
        self.assertEqual(self.verdict('pass_end_95'), 'FAILED')

    def test_a_poll_that_says_failed(self):
        self.c.edit_rows(7, state='failed')
        self.assertEqual(self.verdict('not_failed'), 'FAILED')

    def test_a_verdict_of_the_course(self):
        self.c.w('verdicts.tsv', 'daemon_ready\tserve 2 ended\n')
        self.assertEqual(self.verdict('course_daemon_ready'), 'FAILED')

    def test_a_file_the_course_did_not_leave_is_the_rigs(self):
        for fn, key in (('digests.tsv', 'digests'), ('scrub.rc', 'scrub'), ('status-rest.txt', 'pass_end_95'),
                        ('seed-read.sha256', 'seed_digests')):
            c = Course()
            os.remove(os.path.join(c.e, fn))
            self.assertEqual(c.lines()[0].get(key), 'ERROR', fn)
            c.done()
        c = Course()
        os.remove(os.path.join(c.e, 'poll.tsv'))
        got, rep = c.lines()
        self.assertEqual((got.get('rig_error'), rep.rc), ('ERROR', 2))
        c.done()


class Controls(unittest.TestCase):
    def test_a_plant_the_daemon_does_not_offer_waits(self):
        for name in ('cevictne',):
            c = Course(name, plant=f'missing {ec.COURSES[name]}')
            got, rep = c.lines()
            self.assertEqual(got, {ec.CTL[ec.COURSES[name]]: 'WAITING'})
            self.assertEqual(rep.rc, 0)
            c.done()

    def no_evict(self):
        """A daemon that evicts nothing: the image stays over 95 %, the held write never goes on, the writer is
        rescued. Serve 2 (no plant) takes over at the bound and lifts the hold as #257 has it: its writes go past
        the bound into the reserve with no check to come (cache_past_bound 1, counted from serve 2's start), and
        none is held from then on."""
        c = Course('cevictne', evict_keys=True)
        c.evicted = 0
        t = c.rows[3]['ms']
        c.rows = c.rows[:4]
        for k in range(1, 70):
            c.rows.append(c.row(t + 1000 * k, image=SHARE * 99 // 100, hold='bound', held=5, age=1000 * k))
        self.rescue_ms = t + 70_500
        for k in range(1, 20):
            c.rows.append(c.row(t + 70_000 + 1000 * k, image=SHARE * 99 // 100, past=1))
        c.write_poll()
        c.w('work.tsv', f'want\t{3 * BOUND}\nwritten\t{BOUND}\nrc\t0\nended\tyes\nseconds\t300\nstall\t60\n'
                        f'rescued\tyes\nfirst\t4\nstart_ms\t{T0 + 500}\nrescue_ms\t{self.rescue_ms}\n')
        c.status('rest', image=SHARE * 99 // 100, past=1)
        return c

    def kept(self, c, past=0, held=2):
        """Serve 2 as before #257: at the bound with no check to come, its writes stay held by the bound
        (upload_eviction not_told), and nothing goes past the bound."""
        for r in c.rows:
            if r['ms'] >= self.rescue_ms:
                r.update(cache_past_bound=past, cache_hold='bound' if held else 'none', cache_writes_held=held,
                         upload_eviction='not_told')
        c.write_poll()

    def test_no_evict_caught(self):
        c = self.no_evict()
        for waiting in (None, {}):
            got, rep = c.lines(waiting=waiting)
            self.assertEqual(got['ctl_no_evict'], 'ok')
            self.assertEqual(got['takeover_lifts'], 'ok')
            self.assertEqual(rep.rc, 0)
            self.assertTrue(all(v == 'INFO' for k, v in got.items() if k not in ('ctl_no_evict', 'takeover_lifts')))
        _, rep = c.lines()
        line = [ln for ln in rep.lines if ln.startswith('ctl_no_evict\t')][0]
        for k in ('workload', 'evicted', 'pass_end_95'):
            self.assertIn(k, line)
        c.done()

    # The take-over at the bound (M3.8 step 5, #257): serve 2 lifts the hold.

    def test_the_takeover_lifts_the_hold(self):
        c = self.no_evict()
        _, rep = c.lines()
        line = [ln for ln in rep.lines if ln.startswith('takeover_lifts\t')][0]
        self.assertIn('cache_past_bound 1', line)
        self.assertIn('cache_writes_held 0', line)
        c.done()

    def test_the_takeover_says_how_serve_2_was_served_against_the_start_check(self):
        # #267: serve 2's restart at the bound with no cut, under --plant no-start-check where offered.
        for text, want in (('no-start-check\n', 'under --plant no-start-check'),
                           ('not offered\n', 'offers none (from before #267'), (None, 'start-plant.txt missing')):
            c = self.no_evict()
            if text is not None:
                c.w('start-plant.txt', text)
            got, rep = c.lines()
            self.assertEqual(got['takeover_lifts'], 'ok', text)
            line = [ln for ln in rep.lines if ln.startswith('takeover_lifts\t')][0]
            self.assertIn(want, line, text)
            c.done()

    def test_planted_serve_2_that_keeps_the_hold(self):
        # The fault: serve 2's status keeps the hold (2 writes held, nothing past the bound, not_told) to the end.
        c = self.no_evict()
        self.kept(c)
        c.status('rest', image=SHARE * 99 // 100, hold='bound', held=2)
        for waiting in (None, {}):
            got, rep = c.lines(waiting=waiting)
            self.assertEqual(got['takeover_lifts'], 'FAILED')
            self.assertEqual(got['ctl_no_evict'], 'ok')
            self.assertEqual(rep.rc, 1)
        line = [ln for ln in rep.lines if ln.startswith('takeover_lifts\t')][0]
        # Serve 2's poll lines are said, the last among them.
        self.assertIn('not_told', line)
        self.assertIn(f'+{c.rows[-1]["ms"] - self.rescue_ms}ms', line)
        c.done()

    def test_planted_the_old_stay_as_the_rig_leaves_it(self):
        # Before #257, as the course ended: the writer at its limit (evict_lost: lost.txt, work.tsv ended limit and
        # rc none, no status work, end or rest), serve 2's polls with 2 writes held, nothing past the bound and
        # upload_eviction not_told to the last.
        c = self.no_evict()
        self.kept(c)
        for fn in ('status-work.txt', 'end-status.txt', 'status-rest.txt'):
            os.remove(os.path.join(c.e, fn))
        c.w('work.tsv', f'want\t{3 * BOUND}\nwritten\t{BOUND}\nrc\tnone\nended\tlimit\nseconds\t1200\nstall\t60\n'
                        f'rescued\tyes\nfirst\t4\nstart_ms\t{T0 + 500}\nrescue_ms\t{self.rescue_ms}\n')
        c.w('lost.txt', 'the writer had not ended 1200 s on (held at 60 s, rescued yes)\n')
        got, rep = c.lines()
        self.assertEqual((got['takeover_lifts'], rep.rc), ('FAILED', 1))
        line = [ln for ln in rep.lines if ln.startswith('takeover_lifts\t')][0]
        self.assertIn(f'poll +{c.rows[-1]["ms"] - self.rescue_ms}ms: cache_writes_held 2', line)
        self.assertIn('upload_eviction not_told', line)
        self.assertIn('the writer did not end', line)
        c.done()

    def test_serve_1_not_at_the_bound_is_the_rigs(self):
        # The writer stalled for another reason: serve 1's last poll before rescue_ms held nothing by the bound.
        # Serve 2 then starts within the bound and nothing goes past it; that is no verdict on the lift.
        for hold, held in (('none', 0), ('bound', 0), ('free_space', 3)):
            c = self.no_evict()
            for r in c.rows:
                if r['ms'] < self.rescue_ms:
                    r.update(cache_hold=hold, cache_writes_held=held)
            self.kept(c, past=0, held=0)
            c.status('rest', image=SHARE * 99 // 100)
            got, rep = c.lines()
            self.assertEqual((got['takeover_lifts'], rep.rc), ('ERROR', 2), (hold, held))
            line = [ln for ln in rep.lines if ln.startswith('takeover_lifts\t')][0]
            self.assertIn(f'cache_hold {hold}, cache_writes_held {held}', line)
            c.done()
        # Only serve 1's last poll is read: held earlier and not at the end is not the case.
        c = self.no_evict()
        last1 = [r for r in c.rows if r['ms'] < self.rescue_ms][-1]
        last1.update(cache_hold='none', cache_writes_held=0)
        c.write_poll()
        self.assertEqual(c.lines()[0]['takeover_lifts'], 'ERROR')
        # No poll of serve 1 at all.
        c.rows = [r for r in c.rows if r['ms'] >= self.rescue_ms]
        c.pre['ms'] = self.rescue_ms + 1
        c.write_poll()
        self.assertEqual(c.lines()[0]['takeover_lifts'], 'ERROR')
        c.done()

    def test_planted_held_only_at_the_end(self):
        # Past the bound once, and a write held at the last read: the hold came back and stayed.
        c = self.no_evict()
        c.rows[-1].update(cache_hold='bound', cache_writes_held=2)
        c.write_poll()
        os.remove(os.path.join(c.e, 'status-rest.txt'))
        os.remove(os.path.join(c.e, 'end-status.txt'))
        c.w('lost.txt', 'the writer had not ended 1200 s on (held at 60 s, rescued yes)\n')
        self.assertEqual(c.lines()[0]['takeover_lifts'], 'FAILED')
        c.done()

    def test_planted_nothing_past_the_bound(self):
        # Nothing held at the end, but cache_past_bound 0 in every read of serve 2: not the lift #257 made.
        c = self.no_evict()
        self.kept(c, past=0, held=0)
        c.status('rest', image=SHARE * 99 // 100)
        self.assertEqual(c.lines()[0]['takeover_lifts'], 'FAILED')
        c.done()

    def test_the_writer_never_ended_after_the_takeover(self):
        # The hold lifted by the poll, the writer still at its limit: serve 2 has no plant, the writer must end.
        c = self.no_evict()
        c.w('lost.txt', 'the writer had not ended 1200 s on (held at 60 s, rescued yes)\n')
        self.assertEqual(c.lines()[0]['takeover_lifts'], 'FAILED')
        c.done()

    def test_serve_1s_reads_are_not_serve_2s(self):
        # Serve 1's reads (held 5, past 0) before rescue_ms do not count, its past_bound neither: one 7 in serve 1
        # and 0 in serve 2 is FAILED.
        c = self.no_evict()
        self.kept(c, past=0, held=0)
        c.rows[10]['cache_past_bound'] = 7
        c.write_poll()
        c.status('rest', image=SHARE * 99 // 100)
        self.assertEqual(c.lines()[0]['takeover_lifts'], 'FAILED')
        c.done()

    def test_the_key_missing_waits(self):
        c = self.no_evict()
        for r in c.rows:
            r.pop('cache_past_bound')
        c.write_poll()
        for label in ('rest', 'end', 'work'):
            fn = 'end-status.txt' if label == 'end' else f'status-{label}.txt'
            with open(os.path.join(c.e, fn)) as fh:
                t = ''.join(ln for ln in fh if not ln.startswith('cache_past_bound '))
            c.w(fn, t)
        self.assertEqual(c.lines()[0]['takeover_lifts'], 'WAITING')
        self.assertEqual(c.lines({})[0]['takeover_lifts'], 'FAILED')
        c.done()

    def test_no_takeover_or_no_time_is_the_rigs(self):
        c = self.no_evict()
        with open(os.path.join(c.e, 'work.tsv')) as fh:
            t = fh.read()
        c.w('work.tsv', t.replace(f'rescue_ms\t{self.rescue_ms}\n', ''))
        self.assertEqual(c.lines()[0]['takeover_lifts'], 'ERROR')
        c.w('work.tsv', t.replace(f'rescue_ms\t{self.rescue_ms}\n', 'rescue_ms\tnone\n').replace(
            'rescued\tyes', 'rescued\tno').replace('stall\t60', 'stall\tnone'))
        got, rep = c.lines()
        self.assertEqual((got['takeover_lifts'], rep.rc), ('ERROR', 2))
        # No read of serve 2 at all.
        c.w('work.tsv', t)
        c.rows = [r for r in c.rows if r['ms'] < self.rescue_ms]
        c.write_poll()
        for fn in ('status-rest.txt', 'end-status.txt', 'status-work.txt'):
            os.remove(os.path.join(c.e, fn))
        self.assertEqual(c.lines()[0]['takeover_lifts'], 'ERROR')
        c.done()

    def test_the_takeover_is_not_judged_on_the_plain_course(self):
        c = Course(evict_keys=True)
        self.assertNotIn('takeover_lifts', c.lines()[0])
        c.done()

    def test_no_evict_with_the_writer_never_held_caught_by_the_count(self):
        # The plant as #254 builds it, with the uploads committing: no pass, the image past the share and used
        # past the bound by the fallback, cache_passes and cache_evicted 0; the writer ends by itself.
        c = Course('cevictne', evict_keys=True)
        c.evicted, c.passes = 0, 0
        t = c.rows[2]['ms']
        c.rows = c.rows[:3]
        for k in range(1, 30):
            c.rows.append(c.row(t + 1000 * k, image=SHARE + 2 * MIB * k, past=1 if k > 20 else 0))
        c.write_poll()
        c.status('rest', image=SHARE + 60 * MIB, past=1)
        c.status('end', image=SHARE + 60 * MIB, past=1)
        got, rep = c.lines()
        # The control is caught; the take-over at the bound never came (no rescue), so takeover_lifts has nothing
        # to judge: the rig's, exit 2, and the control's catch stands beside it.
        self.assertEqual((got['ctl_no_evict'], got['takeover_lifts'], rep.rc), ('ok', 'ERROR', 2))
        line = [ln for ln in rep.lines if ln.startswith('ctl_no_evict\t')][0]
        for k in ('evicted', 'pass_end_95'):
            self.assertIn(k, line)
        c.done()

    def test_the_rigs_writer_failing_is_no_catch(self):
        # A planted run whose writer could not make its file (exit 5): nothing written, so nothing evicted, no
        # pass, the image low in every poll and status. evicted and passes are FAILED and evicted is in
        # EXPECTED, but the plant was never exercised: the control is the rig's error, exit 2, and the pin's
        # ERROR stays ERROR under the plant.
        c = Course('cevictne', evict_keys=True)
        c.evicted = c.passes = 0
        for i in range(len(c.rows)):
            c.rows[i] = c.row(c.rows[i]['ms'], image=SHARE * 5 // 100)
        c.write_poll()
        for label in ('work', 'end', 'rest'):
            c.status(label, image=SHARE * 5 // 100)
        c.w('work.tsv', f'want\t{3 * BOUND}\nwritten\t0\nrc\t5\nended\tyes\nseconds\t1\nstall\tnone\n'
                        f'rescued\tno\nfirst\t4\nstart_ms\t{T0 + 500}\n')
        got, rep = c.lines(waiting={})
        self.assertEqual((got['ctl_no_evict'], got['workload'], rep.rc), ('ERROR', 'ERROR', 2))
        # evicted is FAILED under the plant (a catch, were the rig's error not first).
        self.assertIn('(under --plant no-evict) FAILED', [ln for ln in rep.lines if ln.startswith('evicted\t')][0])
        got, rep = c.lines()
        self.assertEqual((got['ctl_no_evict'], rep.rc), ('ERROR', 2))
        c.done()

    def test_a_plant_caught_only_by_a_pin_outside_expected_is_not_caught(self):
        c = Course('cevictne', evict_keys=True)
        c.w('scrub.rc', '1\n')
        c.w('writer.err', 'cp: error writing: Input/output error\n')
        got, rep = c.lines(waiting={})
        for k in ('scrub', 'writer_err'):
            self.assertNotIn(k, ec.EXPECTED['no-evict'])
        self.assertEqual((got['ctl_no_evict'], rep.rc), ('FAILED', 1))
        c.done()

    def test_a_plant_not_caught(self):
        # A daemon that evicts under the plant as without it: the control is FAILED, under the table as without.
        c = Course('cevictne', evict_keys=True)
        for waiting in (None, {}):
            got, rep = c.lines(waiting=waiting)
            self.assertEqual(got['ctl_no_evict'], 'FAILED')
            self.assertEqual(rep.rc, 1)
        c.done()

    def test_the_tables_name_known_pins(self):
        c = Course(evict_keys=True)
        got, _ = c.lines(waiting={})
        for kind, pins in ec.EXPECTED.items():
            for p in pins:
                self.assertTrue(p in got or p.startswith('course_'), (kind, p))
        self.assertEqual(set(ec.CTL), set(ec.EXPECTED))
        c.done()


if __name__ == '__main__':
    unittest.main()
