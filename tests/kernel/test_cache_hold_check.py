#!/usr/bin/env python3
"""Tests of the courses chold and cfloor's check and their controls'
(cache_hold_check.py): a course directory made here as
cache-hold-record.sh leaves it, from a daemon that holds and falls back
as the M3.8 design note, #248, #254 and #257 say, passes every line;
each pin is then shown to catch a fault planted in what a daemon did (a
hold of the bound past the outage and the time to recover, an age that
runs ahead of the clock, a write still held once eviction is allowed,
none held and nothing failed, writes let past the bound instead of
held, the fallback never entered in the outage, an overshoot above its
most, the since-cut regions falling with nothing committed, no return to
the bound within the limit from the store's return, a hold for free
space with room, a file that reads back changed, a scrub with errors, a
writer held, a sync that failed), a premise the course did not set
(eviction allowed before or during the outage, the since-cut regions
and the writes past the share) reads ERROR, a file the course did not
leave reads ERROR (never a pass), a status key an older daemon lacks
reads WAITING, the racy hold word is INFO, and each control reads
CAUGHT (with the check's exit 0), missed, ERROR or WAITING as it should.
No kernel, no daemon.

Run: python3 tests/kernel/test_cache_hold_check.py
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
import cache_hold_check as hc  # noqa: E402
import cache_under_check as uc  # noqa: E402

MIB = 1 << 20
SIZE = 512 * MIB
D = 16 * MIB
F = uc.floor_of(D)
STATE = 3 * MIB
TERM = uc.copies_bound(SIZE)
LEAST = F + TERM + STATE + MIB
T0 = 1_765_000_000_000
COLS = ['ms'] + ('state age_ms cache_bound cache_floor cache_under_floor cache_used_image cache_used_copies '
                 'cache_used_state cache_overshoot cache_overshoot_max cache_past_bound cache_hold cache_writes_held '
                 'cache_writes_held_max cache_held_oldest_ms cache_since_cut cache_evictable cache_evicted '
                 'cache_passes cache_fs_free cache_reserve cache_reads_waiting uploaded upload_state '
                 'upload_wait_ms upload_errors upload_eviction cuts_held').split()


def digest(n):
    return f'{n:064x}'


def pool_status(scan=''):
    return ('  pool: skzcut\n state: ONLINE\n' + scan + 'config:\n\n\tNAME        STATE     READ WRITE CKSUM\n'
            '\tskzcut      ONLINE       0     0     0\n\t  ublkb0    ONLINE       0     0     0\n\n'
            'errors: No known data errors\n')


class Course:
    """A course's DIR as cache-hold-record.sh leaves it after a daemon that holds and falls back as #248 and
    #254 do."""

    def __init__(self, name='chold', plant=None):
        self.name, self.kind, self.family = name, hc.COURSES[name], hc.FAMILY[name]
        self.rdir = tempfile.mkdtemp()
        self.h = os.path.join(self.rdir, 'h')
        os.makedirs(self.h)
        self.bound = LEAST if self.family == 'floor' else LEAST + 2 * TERM
        self.copies = 2 * MIB
        self.share = self.bound - TERM - STATE
        self.under = '1' if self.kind == 'no-fallback' else '0'
        w = self.w
        w('kind.txt', self.kind + '\n')
        w('family.txt', self.family + '\n')
        w('arch.txt', 'x86_64\n')
        w('plant.txt', (plant if plant is not None else ('none' if self.kind == 'plain' else self.kind)) + '\n')
        w('size.txt', f'{SIZE}\n')
        w('dirty.txt', f'{D}\n')
        w('dirty-serve.txt', f'{D}\n')
        w('least.txt', f'{LEAST}\n')
        w('bound.txt', f'{self.bound}\n')
        w('verdicts.tsv', '')
        if self.family == 'hold':
            self.committed = self.share * 85 // 100
            want = self.bound - STATE - self.committed + 64 * MIB
            w('fill.tsv', f'image_before\t{8 * MIB}\nshare\t{self.share}\nfill\t{self.committed - 8 * MIB}\n'
                          f'image\t{self.committed}\nsince_cut\t{4 * MIB}\npasses\t0\n')
            w('start-check.txt', 'planted\n')
            w('hold.tsv', f'image\t{self.committed}\nsince_cut\t{4 * MIB}\nstate\t{STATE}\nshare\t{self.share}\n'
                          f'upload_state\tidle\nupload_eviction\tnot_told\nwant\t{want}\nimport_s\t2\n')
        w('sync.tsv', 'rc\t0\nseconds\t2\nlimit\t300\n')
        self.past = 0
        self.held_max = 0
        self.over_max = 0
        self.status('s0', image=0)
        self.rows = []
        self.t = T0
        if self.family == 'hold':
            self.plan_hold()
        else:
            self.plan_floor()
        self.write_poll()
        w('work.tsv', f'want\t{3 * self.bound}\nwritten\t{3 * self.bound + 3 * MIB}\nrc\t0\nended\tyes\n'
                      f'seconds\t40\nfirst\t4\nstart_ms\t{T0 + 500}\npast_before\t0\npast_ms\tnone\n')
        w('writer.err', '')
        w('files.tsv', ''.join(f'h{k % 4}\t{digest(k)}\t{k}\n' for k in range(1, 13)))
        w('digests.tsv', ''.join(f'h{k % 4}\t{digest(k)}\t{digest(k)}\n' for k in range(9, 13)))
        sums = ''.join(f'{digest(100 + k)}  f{k}\n' for k in range(1, 5))
        w('seed-want.sha256', sums)
        w('seed-read.sha256', sums)
        w('seed-snap.txt', 's2\n')
        w('scrub.rc', '0\n')
        w('scrub.out', '')
        w('pool-status.txt', pool_status())
        w('scrub-status.txt', pool_status(scan='  scan: scrub repaired 0B in 00:00:03 with 0 errors on Fri Dec 11\n'))
        w('zed.txt', 'zio_slow_io_ms\t30000\nvdev\tskzcut slow_io_n 10\nstate\tublkb0 ONLINE\n'
                     'event\tDec 12 2026 01:00:00.000 sysevent.fs.zfs.config_sync\n')
        self.status('work', image=self.share * 89 // 100)
        self.status('end', image=self.share * 89 // 100, first='seconds 1\n')
        self.status('rest', image=self.share * 89 // 100)
        w('back.tsv', f'seconds\t1\nms\t1200\nused\t{self.bound - MIB}\nlimit\t600\nup_ms\t{self.up}\n')
        w('prescrub.rc', '0\n')

    def plan_hold(self):
        # Serve 2 with the committed image, eviction not told; the store down at T0 + 250; new blocks raise the
        # image and the since-cut regions; from T0 + 500 two writes held by the bound, used over it, the hold
        # growing to 730 ms; the store back at T0 + 1150; at T0 + 1300 eviction allowed, none held, the image
        # evicted to 89 % of the share.
        # The return began at T0 + 1100 (up_begin), MinIO answered at T0 + 1150 (up); serve 1 stopped at
        # T0 + 20 and serve 2 ready at T0 + 60, before the first poll.
        self.down, self.up, self.up_begin = T0 + 250, T0 + 1150, T0 + 1100
        self.w('store.tsv', f'down\t{self.down}\nup_begin\t{self.up_begin}\nup\t{self.up}\n')
        self.w('restart.tsv', f'stop_ms\t{T0 + 20}\nready_ms\t{T0 + 60}\n')
        over = self.share + TERM
        plan = [(self.committed, 4, {}), (self.committed, 4, {}),
                (self.committed + 40 * MIB, 40, {'up': 'backoff'}), (self.committed + 120 * MIB, 120, {'up': 'backoff'})]
        plan += [(over, 200, {'up': 'backoff', 'hold': 'bound', 'held': 2, 'age': 30 + 100 * k}) for k in range(7)]
        plan += [(over, 200, {'up': 'checking', 'hold': 'bound', 'held': 2, 'age': 730}),
                 (self.share * 89 // 100, 8, {'ev': 'allowed', 'up': 'idle'}),
                 (self.share * 89 // 100, 8, {'ev': 'allowed', 'up': 'idle'})]
        for image, since, ex in plan:
            self.t += 100
            self.held_max = max(self.held_max, ex.get('held', 0))
            self.rows.append(self.row(self.t, image=image, since=since * MIB, hold=ex.get('hold', 'none'),
                                      held=ex.get('held', 0), age=ex.get('age', 0), upload_state=ex.get('up', 'idle'),
                                      eviction=ex.get('ev', 'not_told'), cuts=2 if self.t > self.down else 0))

    def plan_floor(self):
        # Before the store goes: since-cut small; then rising past the share, the fallback entered, the
        # overshoot up to 30 MiB; the store back, commits, the image evicted back to the bound. AT is the
        # image at which used is the bound; each step is MiB from it.
        self.down, self.up = T0 + 250, T0 + 1850
        self.w('store.tsv', f'down\t{self.down}\nup\t{self.up}\n')
        at = self.share + TERM - self.copies
        plan = [(-60, 4, 0, 5), (-50, 8, 0, 5), (-20, 20, 0, 5), (2, 40, 1, 5), (10, 60, 1, 5),
                (30, 80, 1, 5), (30, 80, 1, 5), (30, 80, 1, 5), (30, 80, 1, 5), (30, 80, 1, 5),
                (20, 80, 1, 5), (5, 80, 1, 5),
                (-8, 8, 1, 6), (-10, 8, 1, 7)]
        for k, (off, since_mib, past, up) in enumerate(plan):
            self.t += 150
            self.past = past
            ws, wait = ('backoff', 1000 * (1 << min(k, 3))) if 1 <= k <= 11 else ('idle', 0)
            self.rows.append(self.row(self.t, image=at + off * MIB, since=since_mib * MIB, uploaded=up,
                                      upload_state=ws, upload_wait_ms=wait))

    def w(self, fn, text):
        with open(os.path.join(self.h, fn), 'w') as fh:
            fh.write(text)

    def fields(self, image, hold='none', held=0, age=0, since=None, state='serving', uploaded=5,
               upload_state='idle', upload_wait_ms=0, eviction='allowed', cuts=0):
        over = max(image + self.copies + STATE - self.bound, 0)
        self.over_max = max(self.over_max, over)
        return {'state': state, 'age_ms': 10, 'cache_bound': self.bound, 'cache_floor': F,
                'cache_under_floor': self.under, 'cache_used_image': image, 'cache_used_copies': self.copies,
                'cache_used_state': STATE, 'cache_overshoot': over, 'cache_overshoot_max': self.over_max,
                'cache_past_bound': self.past, 'cache_hold': hold, 'cache_writes_held': held,
                'cache_writes_held_max': self.held_max, 'cache_held_oldest_ms': age,
                'cache_since_cut': 4 * MIB if since is None else since, 'cache_evictable': 8 * MIB,
                'cache_evicted': 40, 'cache_passes': 3, 'cache_fs_free': 40 << 30, 'cache_reserve': F,
                'cache_reads_waiting': 0, 'uploaded': uploaded, 'upload_state': upload_state,
                'upload_wait_ms': upload_wait_ms, 'upload_errors': 0, 'upload_eviction': eviction,
                'cuts_held': cuts}

    def row(self, t, **kw):
        f = self.fields(**kw)
        f['ms'] = t
        return f

    def write_poll(self):
        text = '\t'.join(COLS) + '\n'
        for r in self.rows:
            text += '\t'.join(str(r.get(c, '')) for c in COLS) + '\n'
        # A read that found no status: every column empty but the time.
        text += f'{self.rows[-1]["ms"] + 50}' + '\t' * (len(COLS) - 1) + '\n'
        self.w('poll.tsv', text)

    def status(self, label, image, first='', **kw):
        f = self.fields(image=image, **kw)
        f['cache_writes_held_max'] = self.held_max
        f['cache_overshoot_max'] = self.over_max
        if label in ('end', 'rest'):
            f['cache_overshoot'] = 0
        fn = 'end-status.txt' if label == 'end' else f'status-{label}.txt'
        f['cache_volume'] = 1
        self.w(fn, first + ''.join(f'{k} {v}\n' for k, v in f.items()))

    def edit_status(self, label, key, value):
        fn = 'end-status.txt' if label == 'end' else f'status-{label}.txt'
        p = os.path.join(self.h, fn)
        with open(p) as fh:
            lines = fh.read().splitlines()
        lines = [f'{key} {value}' if ln.split(' ', 1)[0] == key else ln for ln in lines]
        with open(p, 'w') as fh:
            fh.write('\n'.join(lines) + '\n')

    def drop_status(self, *keys):
        """KEYS gone from every status file: a daemon whose status has none of them."""
        for fn in os.listdir(self.h):
            if fn.startswith('status-') or fn == 'end-status.txt':
                p = os.path.join(self.h, fn)
                with open(p) as fh:
                    lines = [ln for ln in fh.read().splitlines() if ln.split(' ', 1)[0] not in keys]
                with open(p, 'w') as fh:
                    fh.write('\n'.join(lines) + '\n')

    def gone(self, fn):
        os.remove(os.path.join(self.h, fn))

    def judge(self):
        rep = cc.Report(self.name)
        with redirect_stdout(io.StringIO()):
            try:
                hc.judge(self.name, self.rdir, rep)
            except cc.RigError as e:
                rep.put('rig_error', 'ERROR', str(e))
        self.rc = rep.rc
        return {ln.split('\t')[0]: tuple(ln.split('\t')[1:]) for ln in rep.lines}

    def close(self):
        shutil.rmtree(self.rdir)


class Base(unittest.TestCase):
    name = 'chold'

    def setUp(self):
        self.c = Course(self.name)

    def tearDown(self):
        self.c.close()

    def verdict(self, key):
        return self.c.judge()[key][0]

    def edit_rows(self, pick, **changes):
        for i, r in enumerate(self.c.rows):
            if pick(i, r):
                r.update(changes)
        self.c.write_poll()

    def drop(self, *keys, statuses=True):
        """A daemon whose status has none of KEYS: from every poll and (unless statuses is False, a poll that
        dropped them) from every status file."""
        for r in self.c.rows:
            for k in keys:
                r.pop(k, None)
        self.c.write_poll()
        if statuses:
            self.c.drop_status(*keys)


class TestHold(Base):
    # The fixture's rows: 0-1 before the down (T0 + 250); 2-3 the image rising with none held; 4-10 two writes
    # held by the bound; 11 still held after the store's return (T0 + 1150); 12-13 eviction allowed, none held.

    def test_a_daemon_that_holds_as_built_passes(self):
        got = self.c.judge()
        bad = {k: v for k, v in got.items() if v[0] not in ('ok', 'INFO')}
        self.assertEqual(bad, {})
        for k in ('start', 'premise', 'workload', 'sync', 'not_failed', 'first_commit', 'hold_words', 'hold_held',
                  'held_short', 'held_age', 'held_by_bound', 'wake', 'since_cut_rises', 'recovery', 'writer_err',
                  'pool_clean', 'digests', 'seed_digests', 'scrub', 'pool_clean_read', 'overshoot_rest'):
            self.assertEqual(got[k][0], 'ok', k)
        for k in ('bound_terms', 'figures', 'zed', 'past_bound', 'copies', 'held_seen', 'fill', 'outage', 'backoff'):
            self.assertEqual(got[k][0], 'INFO', k)
        self.assertIn('never at the term', got['copies'][1])
        self.assertIn('the limit 15900', got['held_short'][1])
        self.assertNotIn('uplink', got)
        self.assertEqual(self.c.rc, 0)

    def test_start_catches_a_bound_or_floor_other_than_made(self):
        self.c.edit_status('s0', 'cache_bound', self.c.bound + 4096)
        self.assertEqual(self.verdict('start'), 'FAILED')
        self.c.edit_status('s0', 'cache_bound', self.c.bound)
        self.c.edit_status('s0', 'cache_under_floor', 1)
        self.assertEqual(self.verdict('start'), 'FAILED')

    def test_premise_is_the_rigs_where_the_case_was_not_set(self):
        hold = 'image\t1\nsince_cut\t%d\nstate\t1\nshare\t%d\nupload_state\tidle\nupload_eviction\t%s\nwant\t%d\n'
        share = self.c.share
        self.c.w('hold.tsv', hold % (4 * MIB, share, 'allowed', 64 * MIB))
        self.assertEqual(self.verdict('premise'), 'ERROR')
        self.assertEqual(self.c.rc, 2)
        # The since-cut regions and the writes pass the share: the fallback's case, not the hold's.
        self.c.w('hold.tsv', hold % (share - 32 * MIB, share, 'not_told', 64 * MIB))
        self.assertEqual(self.verdict('premise'), 'ERROR')
        self.c.w('hold.tsv', hold % (share - 64 * MIB, share, 'not_told', 64 * MIB))
        self.assertEqual(self.verdict('premise'), 'ok')
        self.c.gone('hold.tsv')
        self.assertEqual(self.verdict('premise'), 'ERROR')

    def test_premise_names_the_start_check_where_serve_2_began_allowed(self):
        # Run 49018613924: a daemon with the start check, serve 2 with no cut held, eviction allowed at its start.
        self.assertEqual(self.c.judge()['start_check'], ('INFO', 'planted'))
        self.c.w('hold.tsv', (f'image\t1\nsince_cut\t{4 * MIB}\nstate\t1\nshare\t{self.c.share}\nupload_state\tidle\n'
                              f'upload_eviction\tallowed\nwant\t{64 * MIB}\n'))
        self.c.w('start-check.txt', 'not offered\n')
        got = self.c.judge()
        self.assertEqual(got['premise'][0], 'ERROR')
        self.assertIn("serve 2's start check: not offered", got['premise'][1])
        self.assertEqual(got['start_check'], ('INFO', 'not offered'))
        self.assertEqual(self.c.rc, 2)
        self.c.gone('start-check.txt')
        self.assertIn('start check: missing', self.c.judge()['premise'][1])

    def test_premise_is_the_rigs_where_eviction_was_allowed_in_the_outage(self):
        self.edit_rows(lambda i, r: i == 6, upload_eviction='allowed')
        self.assertEqual(self.verdict('premise'), 'ERROR')
        self.c.w('store.tsv', f'down\tnone\nup\t{self.c.up}\n')
        self.assertEqual(self.verdict('premise'), 'ERROR')

    def test_the_return_is_judged_from_its_start_less_the_margin(self):
        # Run 48975881820 (24.04 chold): MinIO answered before the up stamp (taken after its health check);
        # a status written then said allowed, with `uploaded` risen. Row 10 (t = T0 + 1090) is past the return's
        # start less the margin (T0 + 1000): not the outage.
        self.edit_rows(lambda i, r: i == 10, upload_eviction='allowed', uploaded=6)
        self.edit_rows(lambda i, r: i >= 11, uploaded=6)
        got = self.c.judge()
        self.assertEqual(got['premise'][0], 'ok')
        self.assertEqual(got['since_cut_rises'][0], 'ok')
        # With no up_begin (an older store.tsv) the window ends at up less the margin: an up stamped at
        # T0 + 1300 takes row 10 into the outage, and both are the rig's, as the old check read run 48975881820.
        self.c.w('store.tsv', f'down\t{self.c.down}\nup\t{T0 + 1300}\n')
        got = self.c.judge()
        self.assertEqual(got['premise'][0], 'ERROR')
        self.assertEqual(got['since_cut_rises'][0], 'ERROR')

    def test_the_margin_is_100_ms_and_no_more(self):
        # Row 9 (t = T0 + 990) is more than 100 ms before the return's start: still the outage.
        self.assertEqual(hc.RETURN_MARGIN_MS, 100)
        self.edit_rows(lambda i, r: i == 9, upload_eviction='allowed')
        self.assertEqual(self.verdict('premise'), 'ERROR')
        self.edit_rows(lambda i, r: i == 9, upload_eviction='not_told')
        self.edit_rows(lambda i, r: i >= 9, uploaded=6)
        self.assertEqual(self.verdict('since_cut_rises'), 'ERROR')

    def test_wake_counts_from_the_first_allow_after_the_returns_start(self):
        # Allowed from row 10 (before up), a write still held at row 12, 200 ms on: FAILED; the old check took
        # row 12 itself as the first allow and saw nothing late.
        self.edit_rows(lambda i, r: i == 10, upload_eviction='allowed')
        self.edit_rows(lambda i, r: i == 12, cache_writes_held=1, cache_held_oldest_ms=800)
        self.assertEqual(self.verdict('wake'), 'FAILED')

    def test_not_failed_skips_the_polls_between_the_serves_only(self):
        # Run 48975881820: polls between serve 1's stop and serve 2's ready say waiting for a server.
        self.edit_rows(lambda i, r: i <= 1, state='waiting for a server')
        self.assertEqual(self.verdict('not_failed'), 'FAILED')
        self.c.w('restart.tsv', f'stop_ms\t{T0 + 20}\nready_ms\t{T0 + 200}\n')
        got = self.c.judge()
        self.assertEqual(got['not_failed'][0], 'ok')
        self.assertIn('2 polls between the serves not judged', got['not_failed'][1])
        self.assertEqual(self.c.rc, 0)
        # A poll of serve 2 that is not serving still fails.
        self.edit_rows(lambda i, r: i == 5, state='failed')
        self.assertEqual(self.verdict('not_failed'), 'FAILED')
        # With no restart.tsv the polls between are unknown: the rig's.
        self.c.gone('restart.tsv')
        self.assertEqual(self.verdict('not_failed'), 'ERROR')

    def test_failed_seen_skips_the_polls_between_the_serves(self):
        # None held and the gap's polls not serving: still the rig's ERROR, not a failure's INFO.
        self.edit_rows(lambda i, r: True, cache_hold='none', cache_writes_held=0, cache_writes_held_max=0,
                       cache_held_oldest_ms=0)
        for label in ('work', 'end', 'rest'):
            self.c.edit_status(label, 'cache_writes_held_max', 0)
        self.edit_rows(lambda i, r: i <= 1, state='waiting for a server')
        self.c.w('restart.tsv', f'stop_ms\t{T0 + 20}\nready_ms\t{T0 + 200}\n')
        self.assertEqual(self.verdict('held_by_bound'), 'ERROR')

    def test_a_key_the_poll_dropped_and_the_statuses_have_is_the_rigs(self):
        # Astra on 8b99f252: a column gone from every poll while the statuses have it is not an older daemon.
        self.drop('cache_held_oldest_ms', statuses=False)
        got = self.c.judge()
        self.assertEqual(got['held_age'][0], 'ERROR')
        self.assertIn('the poll dropped', got['held_age'][1])
        self.assertEqual(self.c.rc, 2)

    def test_sync_catches_a_sync_that_failed_or_was_held(self):
        self.c.w('sync.tsv', 'rc\t1\nseconds\t3\nlimit\t300\n')
        self.assertEqual(self.verdict('sync'), 'FAILED')
        self.assertEqual(self.c.rc, 1)
        self.c.w('sync.tsv', 'rc\t124\nseconds\t300\nlimit\t300\n')
        self.assertEqual(self.verdict('sync'), 'FAILED')
        self.c.gone('sync.tsv')
        self.assertEqual(self.verdict('sync'), 'ERROR')
        self.c.w('lost.txt', 'the writer wrote nothing for 60 s with the store up\n')
        self.assertEqual(self.verdict('sync'), 'INFO')

    def test_a_key_the_daemons_status_lacks_waits(self):
        self.drop('cache_hold', 'cache_held_oldest_ms')
        got = self.c.judge()
        for k in ('hold_words', 'hold_held', 'held_short', 'held_age'):
            self.assertEqual(got[k][0], 'WAITING', k)
        self.assertEqual(self.c.rc, 0)
        self.drop('upload_eviction')
        self.assertEqual(self.verdict('wake'), 'WAITING')

    def test_copies_info_says_where_they_reached_the_term(self):
        self.edit_rows(lambda i, r: i >= 5, cache_used_copies=TERM)
        got = self.c.judge()
        self.assertEqual(got['copies'][0], 'INFO')
        self.assertIn('at the term from', got['copies'][1])

    def test_held_short_is_the_outage_and_the_recovery_limit(self):
        # The bound's hold from row 2 to row 12: 1000 ms, past an outage of 900 ms with no time to recover.
        self.edit_rows(lambda i, r: 2 <= i <= 12, cache_hold='bound', cache_writes_held=1, cache_held_oldest_ms=40)
        self.assertEqual(self.verdict('held_short'), 'ok')
        old = hc.RECOVER_DEFAULT_MS
        try:
            hc.RECOVER_DEFAULT_MS = 0
            self.assertEqual(self.verdict('held_short'), 'FAILED')
            self.c.w('arch.txt', 'aarch64\n')
            self.assertEqual(self.verdict('held_short'), 'ok')
        finally:
            hc.RECOVER_DEFAULT_MS = old

    def test_held_short_catches_an_oldest_held_write_past_the_limit(self):
        self.edit_rows(lambda i, r: i == 8, cache_held_oldest_ms=900 + hc.RECOVER_DEFAULT_MS + 1)
        self.assertEqual(self.verdict('held_short'), 'FAILED')
        self.edit_rows(lambda i, r: i == 8, cache_held_oldest_ms=900 + hc.RECOVER_DEFAULT_MS)
        self.assertEqual(self.verdict('held_short'), 'ok')

    def test_held_short_with_no_outage_is_the_rigs(self):
        self.c.w('store.tsv', f'down\t{self.c.down}\nup\tnone\n')
        self.assertEqual(self.verdict('held_short'), 'ERROR')

    def test_held_age_catches_an_age_older_than_the_hold(self):
        # 100 ms after a poll with none held, an age of 6 s.
        self.edit_rows(lambda i, r: i == 4, cache_held_oldest_ms=6000)
        self.assertEqual(self.verdict('held_age'), 'FAILED')

    def test_held_age_catches_an_age_that_runs_ahead_of_the_clock(self):
        # Two polls 100 ms apart, the age 5.3 s more: the second runs ahead (the first is within its slack).
        self.edit_rows(lambda i, r: i == 4, cache_held_oldest_ms=4000)
        self.edit_rows(lambda i, r: i == 5, cache_held_oldest_ms=9300)
        self.assertEqual(self.verdict('held_age'), 'FAILED')

    def test_held_age_takes_the_status_age_into_the_time(self):
        # The status written 4.1 s before the poll read it: its age is of then, and 4.2 s after the last poll
        # with none held reads as within the time held.
        self.edit_rows(lambda i, r: i == 4, age_ms=0)
        self.edit_rows(lambda i, r: i == 3, age_ms=4100)
        self.edit_rows(lambda i, r: i == 4, cache_held_oldest_ms=9200)
        self.assertEqual(self.verdict('held_age'), 'ok')
        self.edit_rows(lambda i, r: i == 4, cache_held_oldest_ms=9201)
        self.assertEqual(self.verdict('held_age'), 'FAILED')

    def none_held(self):
        self.edit_rows(lambda i, r: True, cache_hold='none', cache_writes_held=0, cache_writes_held_max=0,
                       cache_held_oldest_ms=0)
        for label in ('work', 'end', 'rest'):
            self.c.edit_status(label, 'cache_writes_held_max', 0)

    def test_held_by_bound_none_held_and_nothing_failed_is_the_rigs(self):
        self.none_held()
        got = self.c.judge()
        self.assertEqual(got['held_by_bound'][0], 'ERROR')
        self.assertNotIn('past the bound', got['held_by_bound'][1])
        self.assertEqual(self.c.rc, 2)

    def test_held_by_bound_names_writes_that_went_past_the_bound(self):
        # The case the hold is for, with the writes let past the bound instead: the rig says so, with the words.
        self.none_held()
        self.edit_rows(lambda i, r: i >= 5, cache_past_bound=3)
        got = self.c.judge()
        self.assertEqual(got['held_by_bound'][0], 'ERROR')
        self.assertIn('cache_past_bound rose from 0 to 3', got['held_by_bound'][1])
        self.assertIn('upload_eviction not_told, cuts_held 2', got['held_by_bound'][1])

    def test_held_by_bound_none_held_and_the_volume_failed_is_info(self):
        self.none_held()
        self.edit_rows(lambda i, r: i >= 5, state='failed')
        got = self.c.judge()
        self.assertEqual(got['held_by_bound'][0], 'INFO')
        self.assertEqual(got['not_failed'][0], 'FAILED')

    def test_held_by_bound_needs_a_hold_in_the_outage(self):
        # Review of 8b99f252: none held in any poll of the outage, one held after the return (row 11): the most
        # is 1, but no write was held while eviction was not allowed.
        self.edit_rows(lambda i, r: True, cache_hold='none', cache_writes_held=0, cache_writes_held_max=0,
                       cache_held_oldest_ms=0)
        self.edit_rows(lambda i, r: i == 11, cache_hold='bound', cache_writes_held=1, cache_held_oldest_ms=30)
        self.edit_rows(lambda i, r: i >= 11, cache_writes_held_max=1)
        for label in ('work', 'end', 'rest'):
            self.c.edit_status(label, 'cache_writes_held_max', 1)
        got = self.c.judge()
        self.assertEqual(got['held_by_bound'][0], 'ERROR')
        self.assertIn('no poll of the outage', got['held_by_bound'][1])
        self.assertEqual(self.c.rc, 2)
        # A most already 1 before the down, none held in the outage: the same.
        self.edit_rows(lambda i, r: True, cache_writes_held_max=1)
        self.assertEqual(self.verdict('held_by_bound'), 'ERROR')
        # The most rising inside the outage with no poll seeing the write: a hold the polls missed, ok.
        self.edit_rows(lambda i, r: i >= 6, cache_writes_held_max=2)
        self.assertEqual(self.verdict('held_by_bound'), 'ok')

    def test_hold_words_skip_a_poll_between_the_serves_with_no_cache_fields(self):
        self.c.rows.insert(0, {'ms': T0 + 40, 'state': 'waiting for a server'})
        self.c.write_poll()
        got = self.c.judge()
        for k in ('hold_words', 'hold_held', 'not_failed'):
            self.assertEqual(got[k][0], 'ok', k)
        self.assertEqual(self.c.rc, 0)

    def test_a_hold_no_poll_saw_is_info_not_error(self):
        # The word is racy: the running most pins the hold, a sighting is INFO either way.
        self.edit_rows(lambda i, r: True, cache_hold='none', cache_writes_held=0, cache_held_oldest_ms=0)
        got = self.c.judge()
        self.assertEqual(got['held_by_bound'][0], 'ok')
        self.assertEqual(got['held_seen'][0], 'INFO')
        self.assertEqual(got['held_short'][0], 'INFO')
        self.assertEqual(got['wake'][0], 'ok')
        self.assertEqual(self.c.rc, 0)

    def test_wake_catches_a_held_write_not_let_go_at_the_allow(self):
        # Eviction allowed from row 11 (T0 + 1200), a write still held at row 13, 200 ms on.
        self.edit_rows(lambda i, r: i == 11, upload_eviction='allowed')
        self.edit_rows(lambda i, r: i == 13, cache_writes_held=1, cache_held_oldest_ms=900)
        self.assertEqual(self.verdict('wake'), 'FAILED')
        # 100 ms on is within WAKE_MS.
        self.edit_rows(lambda i, r: i == 13, cache_writes_held=0, cache_held_oldest_ms=0)
        self.edit_rows(lambda i, r: i == 12, cache_writes_held=1, cache_held_oldest_ms=800)
        self.assertEqual(self.verdict('wake'), 'ok')

    def test_wake_is_the_rigs_where_eviction_was_never_allowed(self):
        self.edit_rows(lambda i, r: True, upload_eviction='not_told')
        got = self.c.judge()
        self.assertEqual(got['wake'][0], 'ERROR')
        self.c.w('store.tsv', f'down\t{self.c.down}\nup\tnone\n')
        self.assertEqual(self.verdict('wake'), 'ERROR')

    def test_recovery_waits_for_no_write_held(self):
        # Used back at the bound at row 12 but a write still held there and at row 13: no return, and back.tsv
        # (which waits for none held as well) says none came.
        self.edit_rows(lambda i, r: i >= 12, cache_writes_held=1, cache_held_oldest_ms=900)
        self.assertEqual(self.verdict('recovery'), 'ok')
        self.c.w('back.tsv', f'seconds\tnone\nlimit\t600\nup_ms\t{self.c.up}\n')
        self.assertEqual(self.verdict('recovery'), 'FAILED')
        self.edit_rows(lambda i, r: i == 13, cache_writes_held=0, cache_held_oldest_ms=0)
        self.assertEqual(self.verdict('recovery'), 'ok')

    def test_since_cut_rises_catches_a_fall_in_the_outage(self):
        self.edit_rows(lambda i, r: i == 7, cache_since_cut=8 * MIB)
        self.assertEqual(self.verdict('since_cut_rises'), 'FAILED')

    def test_hold_words_catches_a_free_space_hold_with_room(self):
        self.edit_rows(lambda i, r: i == 5, cache_hold='free_space')
        self.assertEqual(self.verdict('hold_words'), 'FAILED')
        self.edit_rows(lambda i, r: True, cache_fs_free=F - 1)
        self.assertEqual(self.verdict('hold_words'), 'ERROR')

    def test_hold_held_catches_a_word_without_a_write_or_an_age_with_none(self):
        self.edit_rows(lambda i, r: i == 0, cache_hold='bound')
        self.assertEqual(self.verdict('hold_held'), 'FAILED')
        self.edit_rows(lambda i, r: i == 0, cache_hold='none', cache_held_oldest_ms=5)
        self.assertEqual(self.verdict('hold_held'), 'FAILED')

    def test_workload_catches_a_writer_held_and_one_that_failed(self):
        self.c.w('work.tsv', f'want\t{3 * LEAST}\nwritten\t{MIB}\nrc\tnone\nended\tstall\nseconds\t60\nfirst\t4\n')
        self.assertEqual(self.verdict('workload'), 'FAILED')
        self.c.w('work.tsv', f'want\t{3 * LEAST}\nwritten\t{MIB}\nrc\t3\nended\tyes\nseconds\t60\nfirst\t4\n')
        self.assertEqual(self.verdict('workload'), 'FAILED')
        self.c.w('work.tsv', f'want\t{3 * LEAST}\nwritten\t{MIB}\nrc\t5\nended\tyes\nseconds\t60\nfirst\t4\n')
        self.assertEqual(self.verdict('workload'), 'ERROR')
        self.c.w('work.tsv', f'want\t{3 * LEAST}\nwritten\t{MIB}\nrc\t0\nended\tyes\nseconds\t60\nfirst\t4\n')
        self.assertEqual(self.verdict('workload'), 'ERROR')

    def test_first_commit_catches_none(self):
        self.c.w('work.tsv', f'want\t1\nwritten\t{MIB}\nrc\t0\nended\tyes\nseconds\t6\nfirst\tnone\n')
        self.assertEqual(self.verdict('first_commit'), 'FAILED')

    def test_the_read_back_pins_catch_their_faults(self):
        self.c.w('digests.tsv', ''.join(f'h{k % 4}\t{digest(k)}\t{digest(k + (k == 10))}\n' for k in range(9, 13)))
        self.assertEqual(self.verdict('digests'), 'FAILED')
        self.c.w('scrub-status.txt', pool_status(scan='  scan: scrub repaired 4K in 00:00:03 with 1 errors on X\n'))
        self.assertEqual(self.verdict('scrub'), 'FAILED')
        self.c.w('pool-status.txt', pool_status().replace('ublkb0    ONLINE       0     0     0',
                                                          'ublkb0    ONLINE       0     2     0'))
        self.assertEqual(self.verdict('pool_clean'), 'FAILED')
        self.c.w('seed-read.sha256', f'{digest(7)}  f1\n')
        self.assertEqual(self.verdict('seed_digests'), 'FAILED')
        self.c.w('writer.err', 'cp: error writing\n')
        self.assertEqual(self.verdict('writer_err'), 'FAILED')
        self.c.edit_status('rest', 'cache_overshoot', 4096)
        self.assertEqual(self.verdict('overshoot_rest'), 'FAILED')

    def test_a_file_the_course_did_not_leave_is_the_rigs(self):
        for fn, key in (('digests.tsv', 'digests'), ('scrub.rc', 'scrub'), ('pool-status.txt', 'pool_clean'),
                        ('status-rest.txt', 'overshoot_rest'), ('work.tsv', 'workload'), ('status-s0.txt', 'start'),
                        ('hold.tsv', 'premise')):
            c = Course('chold')
            try:
                c.gone(fn)
                self.assertEqual(c.judge()[key][0], 'ERROR', fn)
            finally:
                c.close()
        self.c.gone('poll.tsv')
        self.assertEqual(self.verdict('rig_error'), 'ERROR')

    def test_a_course_lost_judges_the_poll_and_not_the_read_back(self):
        self.c.w('lost.txt', 'the writer wrote nothing for 60 s with the store up\n')
        self.c.w('work.tsv', f'want\t{3 * LEAST}\nwritten\t{MIB}\nrc\tnone\nended\tstall\nseconds\t60\nfirst\t4\n')
        got = self.c.judge()
        self.assertEqual(got['workload'][0], 'FAILED')
        self.assertIn('held_by_bound', got)
        for k in ('wake', 'recovery', 'digests', 'scrub'):
            self.assertNotIn(k, got)
        self.assertEqual(got['rescue'][0], 'INFO')

    def test_a_course_verdict_is_failed(self):
        self.c.w('verdicts.tsv', 'workload\tthe writer was held\n')
        self.assertEqual(self.verdict('course_workload'), 'FAILED')


class TestFloor(Base):
    name = 'cfloor'

    def test_a_daemon_that_falls_back_as_built_passes(self):
        got = self.c.judge()
        bad = {k: v for k, v in got.items() if v[0] not in ('ok', 'INFO')}
        self.assertEqual(bad, {})
        for k in ('start', 'workload', 'sync', 'not_failed', 'first_commit', 'hold_words', 'hold_held', 'past_bound',
                  'overshoot', 'since_cut_rises', 'recovery', 'writer_err', 'pool_clean', 'digests',
                  'seed_digests', 'scrub', 'pool_clean_read', 'overshoot_rest'):
            self.assertEqual(got[k][0], 'ok', k)
        for k in ('held_short', 'held_age', 'since_most', 'backoff'):
            self.assertEqual(got[k][0], 'INFO', k)
        self.assertIn('the longest wait 8000 ms', got['backoff'][1])
        self.assertNotIn('uplink', got)
        self.assertNotIn('wake', got)
        self.assertEqual(self.c.rc, 0)

    def test_the_bound_must_be_the_least(self):
        self.c.w('bound.txt', f'{LEAST + 4096}\n')
        self.assertEqual(self.verdict('rig_error'), 'ERROR')

    def test_past_bound_catches_no_fallback_with_its_premise_and_is_the_rigs_without(self):
        self.edit_rows(lambda i, r: True, cache_past_bound=0)
        for label in ('s0', 'work', 'end', 'rest'):
            self.c.edit_status(label, 'cache_past_bound', 0)
        self.assertEqual(self.verdict('past_bound'), 'FAILED')
        self.edit_rows(lambda i, r: True, cache_since_cut=4 * MIB)
        self.assertEqual(self.verdict('past_bound'), 'ERROR')
        self.c.w('work.tsv', f'want\t1\nwritten\t{MIB}\nrc\tnone\nended\tstall\nseconds\t60\nfirst\t4\n')
        self.assertEqual(self.verdict('past_bound'), 'FAILED')

    def test_overshoot_catches_one_above_its_most_and_a_most_that_falls(self):
        self.edit_rows(lambda i, r: i == 5, cache_overshoot_max=1)
        self.assertEqual(self.verdict('overshoot'), 'FAILED')

    def test_overshoot_catches_the_fallback_with_no_overshoot(self):
        self.edit_rows(lambda i, r: True, cache_overshoot=0)
        self.assertEqual(self.verdict('overshoot'), 'FAILED')
        # No fallback and no overshoot with the since-cut regions above the share: no fallback, a verdict.
        self.edit_rows(lambda i, r: True, cache_past_bound=0)
        self.assertEqual(self.verdict('overshoot'), 'FAILED')
        # Neither: the rig's.
        self.edit_rows(lambda i, r: True, cache_since_cut=4 * MIB)
        self.assertEqual(self.verdict('overshoot'), 'ERROR')

    def test_past_bound_requires_the_fallback_in_the_outage(self):
        # The store back at T0 + 500, before the fallback's entry at T0 + 600: not the outage's.
        self.c.w('store.tsv', f'down\t{T0 + 250}\nup\t{T0 + 500}\n')
        self.c.w('back.tsv', f'seconds\t2\nlimit\t600\nup_ms\t{T0 + 500}\n')
        got = self.c.judge()
        self.assertNotEqual(got['past_bound'][0], 'ok')
        self.assertNotEqual(got['overshoot'][0], 'ok')
        self.assertNotEqual(self.c.rc, 0)

    def test_past_bound_a_count_already_up_before_the_outage_is_not_the_entry(self):
        self.c.w('work.tsv', f'want\t1\nwritten\t{MIB}\nrc\t0\nended\tyes\nseconds\t6\nfirst\t4\n'
                             'past_before\t1\npast_ms\tnone\n')
        self.assertEqual(self.verdict('past_bound'), 'FAILED')
        # Without past_before, the last poll before the down is the base.
        self.c.w('work.tsv', f'want\t1\nwritten\t{MIB}\nrc\t0\nended\tyes\nseconds\t6\nfirst\t4\n')
        self.edit_rows(lambda i, r: True, cache_past_bound=1)
        self.assertEqual(self.verdict('past_bound'), 'FAILED')

    def test_since_cut_rises_catches_a_fall_with_nothing_committed(self):
        self.edit_rows(lambda i, r: i == 6, cache_since_cut=8 * MIB)
        self.assertEqual(self.verdict('since_cut_rises'), 'FAILED')

    def test_since_cut_rises_reads_a_commit_while_down_as_the_rigs(self):
        self.edit_rows(lambda i, r: i == 6, uploaded=6)
        self.assertEqual(self.verdict('since_cut_rises'), 'ERROR')

    def test_since_cut_rises_judges_only_while_the_store_is_down(self):
        # The fall after the store's return is the commit's, not a fault.
        self.assertEqual(self.verdict('since_cut_rises'), 'ok')
        self.c.gone('store.tsv')
        self.assertEqual(self.verdict('since_cut_rises'), 'ERROR')

    def test_recovery_is_from_the_stores_return_within_the_limit(self):
        # The return 20 s after the store's: past 15 s on amd64, within 30 s on arm64.
        for r in self.c.rows[12:]:
            r['ms'] += 20000
        self.c.write_poll()
        self.assertEqual(self.verdict('recovery'), 'FAILED')
        self.c.w('arch.txt', 'aarch64\n')
        self.assertEqual(self.verdict('recovery'), 'ok')

    def test_recovery_catches_no_return_and_a_late_one_in_back_tsv(self):
        self.edit_rows(lambda i, r: i >= 12, cache_overshoot=4096)
        back = 'seconds\t%s\nms\t%s\nused\t%s\nlimit\t600\nup_ms\t' + str(self.c.up) + '\n'
        self.c.w('back.tsv', back % (730, 730000, LEAST))
        self.assertEqual(self.verdict('recovery'), 'FAILED')
        self.c.w('back.tsv', back % ('none', 'none', LEAST + MIB))
        self.assertEqual(self.verdict('recovery'), 'FAILED')
        self.c.w('back.tsv', back % (9, 9400, LEAST))
        self.assertEqual(self.verdict('recovery'), 'ok')
        # Astra on 8b99f252: no overshoot read with used over the bound (copies and state) is no return.
        self.c.w('back.tsv', back % (1, 1000, LEAST + MIB))
        self.assertEqual(self.verdict('recovery'), 'FAILED')
        # Nor is a back.tsv with no used (a rig from before), nor one past the limit by its ms.
        self.c.w('back.tsv', f'seconds\t1\nlimit\t600\nup_ms\t{self.c.up}\n')
        self.assertEqual(self.verdict('recovery'), 'FAILED')
        self.c.w('back.tsv', back % (15, 15001, LEAST))
        self.assertEqual(self.verdict('recovery'), 'FAILED')

    def test_recovery_skips_a_poll_without_the_whole_count(self):
        # Astra on 307aa4a6: the image alone over the bound after the return, row 12 without cache_used_copies:
        # not a recovery.
        for name in ('cfloor', 'chold'):
            c = Course(name)
            try:
                for r in c.rows[12:]:
                    r['cache_used_image'] = 2 * c.bound
                del c.rows[12]['cache_used_copies']
                c.write_poll()
                c.w('back.tsv', f'seconds\tnone\nms\tnone\nused\tnone\nlimit\t600\nup_ms\t{c.up}\n')
                self.assertEqual(c.judge()['recovery'][0], 'FAILED', name)
                # No poll after the return with the whole count: nothing to judge on, the rig's.
                for r in c.rows:
                    if r['ms'] >= c.up:
                        r.pop('cache_used_copies', None)
                c.write_poll()
                self.assertEqual(c.judge()['recovery'][0], 'ERROR', name)
                # Nor one with cache_writes_held.
                c = Course(name)
                for r in c.rows:
                    if r['ms'] >= c.up:
                        r.pop('cache_writes_held', None)
                c.write_poll()
                c.w('back.tsv', f'seconds\tnone\nms\tnone\nused\tnone\nlimit\t600\nup_ms\t{c.up}\n')
                self.assertEqual(c.judge()['recovery'][0], 'ERROR', name)
            finally:
                c.close()

    def test_recovery_reads_used_against_the_bound(self):
        self.edit_rows(lambda i, r: i >= 12, cache_used_image=LEAST)
        self.c.w('back.tsv', f'seconds\tnone\nlimit\t600\nup_ms\t{self.c.up}\n')
        self.assertEqual(self.verdict('recovery'), 'FAILED')

    def test_a_key_the_daemons_status_lacks_waits(self):
        self.drop('cache_past_bound', 'cache_overshoot', 'cache_since_cut')
        got = self.c.judge()
        for k in ('past_bound', 'overshoot', 'since_cut_rises', 'recovery'):
            self.assertEqual(got[k][0], 'WAITING', k)

    def test_held_short_catches_a_bound_hold_that_stays(self):
        self.edit_rows(lambda i, r: 3 <= i <= 12, cache_hold='bound', cache_writes_held=1, cache_held_oldest_ms=50)
        old = hc.HOLD_LIMIT_MS
        try:
            hc.HOLD_LIMIT_MS = 1000
            self.assertEqual(self.verdict('held_short'), 'FAILED')
        finally:
            hc.HOLD_LIMIT_MS = old

    def test_the_floor_under_it_is_cfloornfs(self):
        c = Course('cfloornf')
        try:
            got = c.judge()
            self.assertEqual(got['start'][0], 'INFO')
            self.assertIn('ok', got['start'][1])
        finally:
            c.close()


class TestControls(unittest.TestCase):
    def judged(self, c):
        try:
            return c.judge()
        finally:
            c.close()

    def none_held(self, c):
        for r in c.rows:
            r.update(cache_hold='none', cache_writes_held=0, cache_writes_held_max=0, cache_held_oldest_ms=0)
        for label in ('work', 'end', 'rest'):
            c.edit_status(label, 'cache_writes_held_max', 0)

    def failed_at(self, c, k):
        # The plant as it acts: the held write fails, the volume fails, the writer stalls, the course is lost.
        for r in c.rows[k:]:
            r['state'] = 'failed'
        c.write_poll()
        c.w('lost.txt', 'the writer wrote nothing for 60 s with the store up\n')
        c.w('work.tsv', f'want\t{3 * LEAST}\nwritten\t{MIB}\nrc\tnone\nended\tstall\nseconds\t60\nfirst\t4\n')

    def test_hold_error_caught_by_the_failure_before_anything_was_counted(self):
        # The write fails where the daemon would hold it: nothing counted held, the volume failed.
        c = Course('choldhe')
        self.none_held(c)
        self.failed_at(c, 4)
        got = self.judged(c)
        self.assertEqual(got['ctl_hold_error'][0], 'ok')
        self.assertIn('volume_failed', got['ctl_hold_error'][1])
        self.assertEqual(got['not_failed'][0], 'INFO')
        self.assertEqual(got['held_by_bound'][0], 'INFO')
        self.assertEqual(c.rc, 0)

    def test_hold_error_caught_by_the_writers_error_alone(self):
        c = Course('choldhe')
        self.none_held(c)
        c.write_poll()
        c.w('writer.err', 'dd: error writing \'n7\': No space left on device\n')
        got = self.judged(c)
        self.assertEqual(got['ctl_hold_error'][0], 'ok')
        self.assertIn('writer_err', got['ctl_hold_error'][1])
        # The control line and the exit agree: the writer's error makes none held INFO, not the rig's ERROR.
        self.assertEqual(got['held_by_bound'][0], 'INFO')
        self.assertEqual(c.rc, 0)

    def stalled(self, c):
        c.w('lost.txt', 'the writer wrote nothing for 60 s with the store up\n')
        c.w('work.tsv', f'want\t{3 * LEAST}\nwritten\t{MIB}\nrc\tnone\nended\tstall\nseconds\t60\nfirst\t4\n')

    def test_hold_error_a_stall_alone_does_not_catch(self):
        # Review of 8b99f252: the writer stalled, every poll serving, nothing held: the case is not reached.
        c = Course('choldhe')
        self.none_held(c)
        c.write_poll()
        self.stalled(c)
        got = self.judged(c)
        self.assertEqual(got['ctl_hold_error'][0], 'ERROR')
        self.assertEqual(got['held_by_bound'][0], 'ERROR')
        self.assertEqual(c.rc, 2)

    def test_hold_error_writes_held_for_good_with_a_stall_is_missed(self):
        # The writes held to the end, every poll serving, the writer stalled: held, nothing failed.
        c = Course('choldhe')
        for r in c.rows[4:]:
            r.update(cache_hold='bound', cache_writes_held=2, cache_held_oldest_ms=500)
        c.write_poll()
        self.stalled(c)
        got = self.judged(c)
        self.assertEqual(got['ctl_hold_error'][0], 'FAILED')
        self.assertEqual(c.rc, 1)

    def test_hold_error_caught_by_a_sync_that_failed_not_one_held(self):
        c = Course('choldhe')
        self.none_held(c)
        c.write_poll()
        c.w('sync.tsv', 'rc\t1\nseconds\t3\nlimit\t300\n')
        got = self.judged(c)
        self.assertEqual(got['ctl_hold_error'][0], 'ok')
        self.assertIn('volume_failed', got['ctl_hold_error'][1])
        c = Course('choldhe')
        self.none_held(c)
        c.write_poll()
        c.w('sync.tsv', 'rc\t124\nseconds\t300\nlimit\t300\n')
        self.assertEqual(self.judged(c)['ctl_hold_error'][0], 'ERROR')

    def test_hold_error_caught_on_a_pass_that_held_before_it_failed(self):
        c = Course('choldhe')
        self.failed_at(c, 6)
        got = self.judged(c)
        self.assertEqual(got['ctl_hold_error'][0], 'ok')

    def test_hold_error_with_none_held_and_nothing_failed_is_error(self):
        c = Course('choldhe')
        self.none_held(c)
        c.write_poll()
        got = self.judged(c)
        self.assertEqual(got['ctl_hold_error'][0], 'ERROR')
        self.assertEqual(got['held_by_bound'][0], 'ERROR')
        self.assertEqual(c.rc, 2)

    def test_hold_error_missed_where_a_write_was_held_and_nothing_failed(self):
        got = self.judged(Course('choldhe'))
        self.assertEqual(got['ctl_hold_error'][0], 'FAILED')
        self.assertIn('held by the bound and nothing failed', got['ctl_hold_error'][1])

    def test_hold_error_waits_on_a_daemon_without_the_key(self):
        c = Course('choldhe')
        for r in c.rows:
            r.pop('cache_writes_held_max', None)
        c.write_poll()
        c.drop_status('cache_writes_held_max')
        got = self.judged(c)
        self.assertEqual(got['ctl_hold_error'][0], 'WAITING')

    def late_wake(self, c):
        # Eviction allowed from row 11, a write still held at row 13, 200 ms on: the timer's, not the allow's.
        c.rows[11]['upload_eviction'] = 'allowed'
        c.rows[13].update(cache_writes_held=1, cache_held_oldest_ms=900)
        c.write_poll()

    def test_no_wake_caught_by_wake_and_missed_without(self):
        c = Course('choldnw')
        self.late_wake(c)
        got = self.judged(c)
        self.assertEqual(got['ctl_no_wake'][0], 'ok')
        self.assertIn('wake', got['ctl_no_wake'][1])
        self.assertEqual(c.rc, 0)
        self.assertEqual(self.judged(Course('choldnw'))['ctl_no_wake'][0], 'FAILED')

    def test_no_wake_waits_on_a_daemon_without_the_keys(self):
        c = Course('choldnw')
        for r in c.rows:
            r.pop('upload_eviction', None)
        c.write_poll()
        c.drop_status('upload_eviction')
        got = self.judged(c)
        self.assertEqual(got['ctl_no_wake'][0], 'WAITING')
        self.assertEqual(got['wake'][0], 'WAITING')

    def test_no_wake_is_caught_by_wake_alone(self):
        # Review of 8b99f252: held_short FAILED (the hold past the outage and no time to recover), wake ok: missed.
        c = Course('choldnw')
        for r in c.rows[2:13]:
            r.update(cache_hold='bound', cache_writes_held=1, cache_held_oldest_ms=40)
        c.rows[12]['upload_eviction'] = 'not_told'
        c.write_poll()
        old = hc.RECOVER_DEFAULT_MS
        try:
            hc.RECOVER_DEFAULT_MS = 0
            got = self.judged(c)
        finally:
            hc.RECOVER_DEFAULT_MS = old
        self.assertIn('FAILED', got['held_short'][1])
        self.assertIn('ok', got['wake'][1])
        self.assertEqual(got['ctl_no_wake'][0], 'FAILED')

    def test_a_failed_pin_outside_expected_does_not_catch(self):
        c = Course('choldnw')
        c.w('digests.tsv', '')
        got = self.judged(c)
        self.assertEqual(got['ctl_no_wake'][0], 'FAILED')

    def test_no_wake_on_a_pass_with_none_held_is_error_even_with_a_late_wake(self):
        c = Course('choldnw')
        self.late_wake(c)
        self.none_held(c)
        c.rows[13]['cache_writes_held'] = 1
        c.write_poll()
        got = self.judged(c)
        self.assertEqual(got['ctl_no_wake'][0], 'ERROR')
        self.assertEqual(got['held_by_bound'][0], 'ERROR')
        self.assertEqual(c.rc, 2)

    def test_no_wake_where_eviction_was_never_allowed_is_error(self):
        c = Course('choldnw')
        for r in c.rows:
            r['upload_eviction'] = 'not_told'
        c.write_poll()
        got = self.judged(c)
        self.assertEqual(got['ctl_no_wake'][0], 'ERROR')
        self.assertEqual(got['wake'][0], 'ERROR')
        self.assertEqual(c.rc, 2)

    def test_no_fallback_caught_by_past_bound(self):
        c = Course('cfloornf')
        for r in c.rows:
            r['cache_past_bound'] = 0
        c.write_poll()
        for label in ('s0', 'work', 'end', 'rest'):
            c.edit_status(label, 'cache_past_bound', 0)
        got = self.judged(c)
        self.assertEqual(got['ctl_no_fallback'][0], 'ok')
        self.assertIn('past_bound', got['ctl_no_fallback'][1])

    def test_no_fallback_caught_with_no_overshoot_exits_0(self):
        # The plant as it acts: no fallback and no overshoot, used under the bound, the since-cut regions above
        # the share; the writes held instead.
        c = Course('cfloornf')
        for r in c.rows:
            r.update(cache_past_bound=0, cache_overshoot=0, cache_overshoot_max=0)
            r['cache_used_image'] = min(r['cache_used_image'], c.bound - c.copies - STATE)
        c.write_poll()
        for label in ('s0', 'work', 'end', 'rest'):
            c.edit_status(label, 'cache_past_bound', 0)
            c.edit_status(label, 'cache_overshoot_max', 0)
        got = self.judged(c)
        self.assertEqual(got['ctl_no_fallback'][0], 'ok')
        self.assertEqual(got['overshoot'][0], 'INFO')
        self.assertIn('FAILED', got['overshoot'][1])
        self.assertEqual(c.rc, 0)

    def test_no_fallback_missed_where_the_fallback_entered(self):
        self.assertEqual(self.judged(Course('cfloornf'))['ctl_no_fallback'][0], 'FAILED')

    def test_a_plant_the_daemon_does_not_offer_waits(self):
        for name, kind in (('choldhe', 'hold-error'), ('choldnw', 'no-wake'), ('cfloornf', 'no-fallback')):
            c = Course(name, plant=f'missing {kind}')
            got = self.judged(c)
            self.assertEqual(got[hc.CTL[kind]][0], 'WAITING', name)
            self.assertEqual(len(got), 1, name)

    def test_a_plant_txt_that_is_not_the_kinds_is_the_rigs(self):
        got = self.judged(Course('choldnw', plant='hold-error'))
        self.assertEqual(got['rig_error'][0], 'ERROR')
        got = self.judged(Course('chold', plant='no-wake'))
        self.assertEqual(got['rig_error'][0], 'ERROR')

    def test_every_kind_has_its_line_and_its_expected_pins_are_judged(self):
        self.assertEqual(sorted(hc.CTL), sorted(k for k in set(hc.COURSES.values()) if k != 'plain'))
        for name, kind in hc.COURSES.items():
            if kind == 'plain':
                continue
            c = Course(name)
            judged = set(self.judged(c))
            for pin in hc.EXPECTED[kind]:
                if pin.startswith('course_'):
                    continue
                self.assertIn(pin, judged, f'{name}: {pin}')


class TestMain(unittest.TestCase):
    def test_main_writes_results_and_exits_as_the_lines_say(self):
        c = Course('chold')
        try:
            argv = sys.argv
            sys.argv = ['cache_hold_check.py', 'chold', c.rdir, '-', '-', str(SIZE)]
            try:
                with redirect_stdout(io.StringIO()):
                    rc = hc.main()
            finally:
                sys.argv = argv
            self.assertEqual(rc, 0)
            with open(os.path.join(c.rdir, 'results.tsv')) as fh:
                keys = [ln.split('\t')[0] for ln in fh.read().splitlines()]
            self.assertIn('held_by_bound', keys)
            self.assertEqual(keys[-1], 'time')
        finally:
            c.close()

    def test_cache_check_hands_the_five_over(self):
        self.assertEqual(cc.HOLD_COURSES, tuple(hc.COURSES))


if __name__ == '__main__':
    unittest.main()
