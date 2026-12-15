#!/usr/bin/env python3
"""Unit tests for the cut rig's check (cut_check.py): its pure parts. No kernel needed.

    python3 tests/kernel/test_cut_check.py
"""
import ast
import inspect
import os
import sys
import tempfile
import textwrap
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cut_check  # noqa: E402

KSTAT = """18 0 0x01 4 448 1234 5678
txg      birth            state ndirty       nread        nwritten     reads    writes   otime        qtime        wtime        stime
3        500              C     0            0            0            0        0        100          10           10           10
4        1000             C     0            0            16384        0        4        100          10           10           10
5        2000             C     0            0            311296       0        28       100          10           10           10
6        3000             S     0            0            4096         0        1        100          10           0            0
"""


def rec(i, flags=(), offset=0, nbytes=0, mark=None):
    r = {'i': i, 'flags': list(flags), 'offset': offset, 'bytes': nbytes}
    if mark is not None:
        r['mark'] = mark
        r['flags'] = ['mark']
    elif nbytes and 'discard' not in flags:
        r['pos'] = 1
    return r


def cut(n, txg, ub_record, prefix=None):
    return {'n': n, 'txg': txg, 'ub_record': ub_record, 'prefix': prefix if prefix is not None else ub_record + 1,
            'rootbp': (n,)}


class ExportAfterImport(unittest.TestCase):
    """A busy export after a check's import waits and tries again, as the
    replay rig's does (#33); anything else ends at once."""
    PS = '  41   3 zpool zpool import -d /dev/loop9 skzcut\n  42  9 bash bash x\n'

    def exporting(self, answers):
        calls, slept = [], []
        answers = iter(answers)

        def run(cmd, timeout=None):
            calls.append(cmd[:2])
            if cmd[0] == 'ps':
                return 0, self.PS, ''
            return next(answers)
        rc, out, refused = cut_check.export_after_import('skzcut', run=run, sleep=slept.append)
        return rc, out, refused, calls, slept

    def test_busy_twice_then_exported(self):
        busy = (1, "cannot export 'skzcut': pool is busy", '')
        rc, _, refused, calls, slept = self.exporting([busy, busy, (0, '', '')])
        self.assertEqual((rc, slept), (0, [1, 2]))
        self.assertEqual(len(refused), 2)
        self.assertIn('pid 41, 3 s: zpool import -d /dev/loop9 skzcut', refused[0])
        self.assertEqual(calls.count(['zpool', 'export']), 3)

    def test_busy_after_every_wait_is_returned(self):
        busy = (1, "cannot export 'skzcut': pool is busy", '')
        rc, out, refused, calls, slept = self.exporting([busy] * 5)
        waits = list(cut_check.replay_check.EXPORT_WAITS)
        self.assertEqual((rc, slept), (1, waits))
        self.assertEqual(len(refused), len(waits) + 1)
        self.assertIn('busy', out)

    def test_another_failure_is_not_tried_again(self):
        rc, _, refused, calls, slept = self.exporting([(1, "cannot export 'skzcut': no such pool", '')])
        self.assertEqual((rc, refused, slept, len(calls)), (1, [], [], 1))


class Kimport(unittest.TestCase):
    """A check's import exports through export_after_import (#145's next
    look, T1): a busy export is tried again, one still busy at the end and
    any other failure are the rig's error with what zpool said, and the
    loop device is detached whatever came of it."""
    BUSY = (1, "cannot export 'skzcut': pool is busy", '')

    def importing(self, imported, exports):
        calls, slept = [], []
        exports = iter(exports)

        def run(cmd, timeout=None):
            calls.append(' '.join(cmd[:2]))
            if cmd[:2] == ['zpool', 'list']:
                return 1, "cannot open 'skzcut': no such pool", ''
            if cmd[0] == 'losetup':
                return 0, '/dev/loop9\n' if '--find' in cmd else '', ''
            if cmd[:2] == ['zpool', 'import']:
                return imported
            if cmd[:2] == ['zpool', 'export']:
                return next(exports)
            if cmd[0] == 'ps':
                return 0, '  41   3 zpool zpool import -d /dev/loop9 skzcut\n', ''
            raise AssertionError(cmd)
        check = object.__new__(cut_check.Check)
        check.image, check.multihost, check.logdev, check.alt, check.work, check.dbgmsg_was = (
            '/w/image', False, None, '/w/alt', '/w', None)
        check.export_refusals = 3
        saved = (cut_check.run, cut_check.export_after_import.__defaults__)
        cut_check.run, cut_check.export_after_import.__defaults__ = run, (run, slept.append)
        try:
            try:
                got = check.kimport()
            except cut_check.RigError as e:
                got = e
            self.refusals = check.export_refusals - 3
            return got, calls, slept
        finally:
            cut_check.run, cut_check.export_after_import.__defaults__ = saved

    def test_busy_then_exported(self):
        got, calls, slept = self.importing((0, '', ''), [self.BUSY, (0, '', '')])
        self.assertEqual(got, (True, ''))
        self.assertEqual((calls.count('zpool export'), slept, self.refusals), (2, [1], 1))
        self.assertEqual(calls[-1], 'losetup -d')

    def test_busy_at_every_try_is_the_rig_s_with_the_refusals(self):
        tries = len(cut_check.replay_check.EXPORT_WAITS) + 1
        got, calls, _ = self.importing((0, '', ''), [self.BUSY] * tries)
        self.assertIsInstance(got, cut_check.RigError)
        self.assertIn('zpool export after the import: cannot export', str(got))
        self.assertIn(f'busy at {tries} tries', str(got))
        self.assertIn('zpool import -d /dev/loop9 skzcut', str(got))
        self.assertEqual(calls[-1], 'losetup -d')

    def test_another_export_failure_is_the_rig_s_at_once(self):
        got, calls, slept = self.importing((0, '', ''), [(1, "cannot export 'skzcut': no such pool", '')])
        self.assertIsInstance(got, cut_check.RigError)
        self.assertIn('no such pool', str(got))
        self.assertNotIn('busy at', str(got))
        self.assertEqual((calls.count('zpool export'), slept, calls[-1], self.refusals), (1, [], 'losetup -d', 0))

    def test_a_failed_import_is_not_exported(self):
        got, calls, _ = self.importing((1, "cannot import 'skzcut': I/O error", ''), [])
        self.assertEqual(got, (False, "cannot import 'skzcut': I/O error"))
        self.assertNotIn('zpool export', calls)
        self.assertEqual(calls[-1], 'losetup -d')


# Run 47311708750, slog on ubuntu-24.04, session 2: group 40's one write
# of 8192 bytes went to the log device, and it wrote no uberblock.
KSTAT_SLOG = """txg      birth            state ndirty       nread        nwritten     reads    writes   otime        qtime        wtime        stime
39       1162408940850    C     933888       0            507904       0        59       139224629    2313         14677        2875904
40       1162548165479    C     0            0            8192         0        1        2907690      1683         9454         119248
41       1162551073169    C     933888       0            471040       0        43       144255       1182         12885        2695594
"""


class Kstat(unittest.TestCase):
    def test_committed_groups_that_wrote_only(self):
        self.assertEqual(cut_check.committed_txgs(KSTAT), [4, 5])

    def test_a_group_with_fewer_writes_than_an_uberblocks_labels_is_excused(self):
        # The lead's terms on #226: 4 writes or more to count as committed,
        # and the groups left out named.
        self.assertEqual(cut_check.kstat_groups(KSTAT_SLOG), ([39, 41], [(40, 8192, 1)]))
        self.assertEqual(cut_check.kstat_groups(KSTAT), ([4, 5], []))
        three = KSTAT.replace('16384        0        4  ', '12288        0        3  ')
        self.assertEqual(cut_check.kstat_groups(three), ([5], [(4, 12288, 3)]))
        (key, verdict, words), ok = cut_check.excused_line({1: [], 2: [(40, 8192, 1)]}, 'slog')
        self.assertEqual((key, verdict, ok), ('sessions_excused', '1', True))
        self.assertEqual(words, '(expected: any) 1 committed group that wrote, with fewer than 4 writes '
                                '(no uberblock\'s four labels), not counted as committed: '
                                'session 2 group 40: 8192 bytes in 1 write')
        self.assertEqual(cut_check.excused_line({1: [], 2: []}, 'life'),
                         (('sessions_excused', '0', '(expected: none) none: every committed group that wrote made 4 '
                           'writes or more'), True))

    def test_an_excused_group_outside_slog_differs(self):
        # The lead's ruling on #229 (S3 of its review): a table like
        # EXPECTED_STALE, and anywhere else a verdict.
        self.assertEqual({r for r, w in cut_check.EXPECTED_EXCUSED.items() if w != 'none'}, {'slog'})
        self.assertEqual(set(cut_check.EXPECTED_EXCUSED), set(cut_check.RECS))
        for name in sorted(set(cut_check.RECS) - {'slog'}) + ['takeover']:
            (_, verdict, words), ok = cut_check.excused_line({1: [(7, 4096, 3)]}, name)
            self.assertEqual((verdict, ok), ('1', False), name)
            self.assertTrue(words.startswith('(expected: none; DIFFERS) 1 committed group'), (name, words))
            self.assertTrue(words.endswith(' 3 writes'), (name, words))
            self.assertTrue(cut_check.excused_line({1: []}, name)[1], name)
        # Eight groups: DIFFERS is still within the summary's 400 characters.
        (_, _, words), _ = cut_check.excused_line({1: [(g, 4096, 1) for g in range(100, 108)]}, 'life')
        self.assertIn('DIFFERS', words[:400])

    def test_a_committed_row_without_its_counts_is_the_rigs_error(self):
        # Codex on #229: a short row was dropped and a writes that is not
        # a number excused the group; missing evidence must not excuse one.
        rows = KSTAT_SLOG.splitlines()
        for bad in ('40       1162548165479    C     0            0            8192',
                    '40       1162548165479    C     0            0            8192         0        x  ',
                    '40       1162548165479    C     0            0            8k           0        1  ',
                    '40       1162548165479    C'):
            with self.assertRaises(cut_check.RigError, msg=bad) as e:
                cut_check.kstat_groups('\n'.join([rows[0], rows[1], bad, rows[3]]))
            self.assertIn("a committed group's row without a count of bytes and of writes", str(e.exception))
        # A row of a group not committed, or the kstat's own header, is
        # not read.
        open_row = '42       1162551073170    O     0            0            0'
        self.assertEqual(cut_check.kstat_groups(KSTAT_SLOG + open_row + '\n15 1 0x01 3 336 1162408 1162551\n'),
                         ([39, 41], [(40, 8192, 1)]))

    def test_read_kstats_reads_each_sessions_file(self):
        # S2 of #229's review: both mains read the kstats through it.
        d = tempfile.mkdtemp(prefix='kst-')
        try:
            with open(os.path.join(d, 'txgs-2.txt'), 'w') as f:
                f.write(KSTAT_SLOG)
            with open(os.path.join(d, 'txgs-1.txt'), 'w') as f:
                f.write(KSTAT)
            with open(os.path.join(d, 'txgs-1.txt.bak'), 'w') as f:
                f.write('not read')
            self.assertEqual(cut_check.read_kstats(d), ({1: [4, 5], 2: [39, 41]}, {1: [4, 5], 2: [39, 40, 41]},
                                                        {1: [], 2: [(40, 8192, 1)]}))
            with open(os.path.join(d, 'txgs-3.txt'), 'w') as f:
                f.write(''.join(' '.join(ln.split()[:6]) + '\n' if ln.startswith('40 ') else ln + '\n'
                                for ln in KSTAT_SLOG.splitlines()))
            with self.assertRaises(cut_check.RigError) as e:
                cut_check.read_kstats(d)
            self.assertTrue(str(e.exception).startswith("txgs-3.txt: a committed group's row"), str(e.exception))
        finally:
            for fn in os.listdir(d):
                os.unlink(os.path.join(d, fn))
            os.rmdir(d)


class Sessions(unittest.TestCase):
    def setUp(self):
        self.records = [rec(0, mark='session-1-begin'), rec(1), rec(2), rec(3), rec(4, mark='session-1-end'),
                        rec(5), rec(6, mark='session-2-begin'), rec(7), rec(8), rec(9, mark='session-2-end')]

    def test_marks_make_sessions(self):
        self.assertEqual(cut_check.sessions(self.records), {1: (0, 4), 2: (6, 9)})

    def test_cuts_as_committed_pass(self):
        cs = [cut(1, 4, 1), cut(2, 5, 2), cut(3, 6, 3), cut(4, 6, 5), cut(5, 9, 7)]
        v = cut_check.session_verdicts(cs, self.records, {1: [4, 5], 2: [9]})
        self.assertEqual([ok for _, ok, _ in v], [True, True])

    def test_a_group_counted_twice_fails(self):
        cs = [cut(1, 4, 1), cut(2, 4, 2), cut(3, 5, 3), cut(4, 9, 7)]
        v = cut_check.session_verdicts(cs, self.records, {1: [4, 5], 2: [9]})
        self.assertEqual([ok for _, ok, _ in v], [False, True])
        self.assertIn('first difference at 1', v[0][2])

    def test_the_excused_group_does_not_fail_the_session(self):
        # Run 47311708750's slog: cuts at 39 and 41 and none at 40, whose
        # one write went to the log device.
        cs = [cut(1, 4, 1), cut(2, 39, 7), cut(3, 41, 8)]
        every = [int(line.split()[0]) for line in KSTAT_SLOG.splitlines()[1:]]
        v = cut_check.session_verdicts(cs, self.records, {1: [4], 2: every})
        self.assertEqual([ok for _, ok, _ in v], [True, False])
        v = cut_check.session_verdicts(cs, self.records, {1: [4], 2: cut_check.committed_txgs(KSTAT_SLOG)})
        self.assertEqual([ok for _, ok, _ in v], [True, True])

    def test_a_cut_at_an_excused_group_fails_wherever_it_falls(self):
        # Codex on #229 and D1 of its review: with the window bounded by
        # the committed groups alone, a cut at an excused first or last
        # group fell outside it and passed; inside, it failed.
        cs = [cut(1, 4, 1), cut(2, 39, 7), cut(3, 40, 7), cut(4, 41, 8)]
        wrote = {1: [4], 2: [39, 40, 41]}
        for kept, excused in (([40, 41], 39), ([39, 40], 41), ([39, 41], 40)):
            v = cut_check.session_verdicts(cs, self.records, {1: [4], 2: kept}, wrote)
            self.assertEqual([ok for _, ok, _ in v], [True, False], excused)
        self.assertEqual([ok for _, ok, _ in cut_check.session_verdicts(cs, self.records, {1: [4], 2: [40, 41]})],
                         [True, True], 'the window of the committed groups alone')
        # The excused group with no cut passes wherever it falls.
        for kept in ([40, 41], [39, 40], [39, 41]):
            left = [c for c in cs if c['txg'] in kept + [4]]
            v = cut_check.session_verdicts(left, self.records, {1: [4], 2: kept}, wrote)
            self.assertEqual([ok for _, ok, _ in v], [True, True], kept)
        # outside_kstat counts the cuts inside the same window.
        self.assertEqual(cut_check.outside_kstat(cs, self.records, {1: [4], 2: [40, 41]}, wrote)[0], 4)
        self.assertEqual(cut_check.outside_kstat(cs, self.records, {1: [4], 2: [40, 41]})[0], 3)

    def test_a_session_whose_every_group_was_excused_fails(self):
        # Astra on 6ce14af: with no committed group but one that wrote, the
        # window is that group's. S5 of #229's review (the lead's ruling):
        # such a session fails with a cut in that window or with none, since
        # a create or import commits a group before it returns.
        cs = [cut(1, 4, 1), cut(2, 7, 7)]
        v = cut_check.session_verdicts(cs, self.records, {1: [4], 2: []}, {1: [4], 2: [7]})
        self.assertEqual(v[1], (2, False, 'session 2: no group counted as committed (groups 7..7 wrote), and 1 '
                                'cuts in their window; a create or import commits one'))
        v = cut_check.session_verdicts(cs[:1], self.records, {1: [4], 2: []}, {1: [4], 2: [7, 8]})
        self.assertEqual(v[1], (2, False, 'session 2: no group counted as committed (groups 7..8 wrote), and 0 '
                                'cuts in their window; a create or import commits one'))
        self.assertTrue(v[0][1])
        # Astra on a600cc1: where the committed groups were left out on
        # purpose (the daemon check's no-flush groups), the session is
        # judged by those ZFS counted, and its cuts against what is left.
        counted = {1: [4], 2: [7]}
        v = cut_check.session_verdicts(cs[:1], self.records, {1: [4], 2: []}, {1: [4], 2: [7]}, counted=counted)
        self.assertEqual(v[1], (2, True, 'session 2: no cut, as none of its committed groups 7..7 is to be cut '
                                '(each was left out)'))
        v = cut_check.session_verdicts(cs, self.records, {1: [4], 2: []}, {1: [4], 2: [7]}, counted=counted)
        self.assertFalse(v[1][1], v[1])
        self.assertIn('the cuts give 1 groups, the kstat 0 committed', v[1][2])
        v = cut_check.session_verdicts(cs[:1], self.records, {1: [4], 2: []}, {1: [4], 2: [7]},
                                       counted={1: [4], 2: []})
        self.assertFalse(v[1][1], v[1])
        # No group that wrote at all is still the rig's error.
        for kstats, wrote in (({1: [4], 2: []}, {1: [4], 2: []}), ({1: [4]}, None)):
            v = cut_check.session_verdicts(cs, self.records, kstats, wrote)
            self.assertEqual(v[1], (2, None, 'session 2: no committed group in its kstat'))

    def test_a_group_missed_fails(self):
        cs = [cut(1, 4, 1), cut(2, 9, 7)]
        v = cut_check.session_verdicts(cs, self.records, {1: [4, 5], 2: [9]})
        self.assertFalse(v[0][1])

    def test_a_stale_cut_is_left_out(self):
        cs = [cut(1, 4, 1), cut(2, 5, 2), cut(3, 9, 7), cut(4, 10, 8)]
        for c, root in zip(cs, (1, 2, 3, 1)):
            c['rootbp'] = (root,)
        cs[3]['txg'] = 9
        cs[2]['rootbp'] = (5,)
        cs[3]['rootbp'] = (5,)
        cs.insert(3, cut(9, 10, 7))
        cs[3]['rootbp'] = (6,)
        # cuts: 4/r1, 5/r2, 9/r5, 10/r6, 9/r5 (stale: the state of the third)
        for k, c in enumerate(cs):
            c['n'] = k + 1
        v = cut_check.session_verdicts(cs, self.records, {1: [4, 5], 2: [9, 10]})
        self.assertEqual([ok for _, ok, _ in v], [True, True])

    def test_a_cut_before_the_command_returned(self):
        records = [rec(0, mark='session-1-begin'), rec(1), rec(2), rec(3, mark='session-1-ready'), rec(4),
                   rec(5, mark='session-1-end'), rec(6, mark='session-2-begin'), rec(7, mark='session-2-ready')]
        c = cut(1, 4, 1)
        c['flush_record'] = 2
        late = cut(2, 5, 4)
        late['flush_record'] = 4
        v = cut_check.synced_before_ready([c, late], records)
        self.assertEqual([(k, n) for k, n, _ in v], [(1, 1), (2, 0)])
        c['flush_record'] = 3.5
        self.assertEqual(cut_check.synced_before_ready([c], records)[0][1], 0)

    def test_outside_the_kstat_groups_must_increase(self):
        # session 1: cuts at 4 (the create's first group, below the kstat),
        # 5, and 6 after the end mark (the export's); session 2: 9
        records = [rec(0, mark='session-1-begin'), rec(1), rec(2), rec(3), rec(4, mark='session-1-end'),
                   rec(5), rec(6, mark='session-2-begin'), rec(7), rec(8), rec(9, mark='session-2-end')]
        cs = [cut(1, 4, 1), cut(2, 5, 2), cut(3, 6, 5), cut(4, 9, 7)]
        for k, c in enumerate(cs):
            c['rootbp'] = (k,)
        covered, bad = cut_check.outside_kstat(cs, records, {1: [5], 2: [9]})
        self.assertEqual((covered, bad), (2, []))
        # the export's group counted twice (another cut of group 6) is caught
        dup = cs[:3] + [dict(cut(9, 6, 5), rootbp=(9,))] + cs[3:]
        dup[3]['ub_record'] = 5.5
        covered, bad = cut_check.outside_kstat(dup, records, {1: [5], 2: [9]})
        self.assertEqual(len(bad), 1)
        self.assertIn('(group 6) after cut 3 (group 6)', bad[0])
        # a new session may begin lower (a rewind import)
        cs2 = cs[:3] + [cut(4, 3, 7)]
        self.assertEqual(cut_check.outside_kstat(cs2, records, {1: [5], 2: [3]})[1], [])

    def test_no_kstat_is_the_rigs(self):
        v = cut_check.session_verdicts([], self.records, {1: [4]})
        self.assertIsNone(v[1][1])


class Loaded(unittest.TestCase):
    # Verbatim but for the thread's address, from rewindf's dbgmsg for
    # -FX in run 43647779663: the tryimport's load (its notes name the
    # pool too, not $import), then the import's: a load at 43 that
    # failed, and the rewind's at 34 (which failed too, further on).
    TEXT = """1794695322 ff36 spa_misc.c:431:spa_load_note(): spa_load(skzcut, config trusted): LOADING
1794695322 ff36 spa_misc.c:431:spa_load_note(): spa_load(skzcut, config untrusted): using uberblock with txg=43
1794695322 ff36 spa_misc.c:417:spa_load_failed(): spa_load(skzcut, config untrusted): FAILED: unable to open rootbp in dsl_pool_init [error=5]
1794695322 ff36 spa_misc.c:431:spa_load_note(): spa_load(skzcut, config untrusted): UNLOADING
1794695322 ff36 spa.c:7398:spa_import(): spa_import: importing skzcut, max_txg=-1 (RECOVERY MODE)
1794695322 ff36 spa_misc.c:431:spa_load_note(): spa_load(skzcut, config trusted): LOADING
1794695322 ff36 spa_misc.c:431:spa_load_note(): spa_load(skzcut, config untrusted): using uberblock with txg=43
1794695322 ff36 spa_misc.c:417:spa_load_failed(): spa_load(skzcut, config untrusted): FAILED: unable to open rootbp in dsl_pool_init [error=5]
1794695322 ff36 spa_misc.c:431:spa_load_note(): spa_load(skzcut, config untrusted): UNLOADING
1794695322 ff36 spa_misc.c:431:spa_load_note(): spa_load(skzcut, config untrusted): spa_load_retry: rewind, max txg: 42
1794695322 ff36 spa_misc.c:431:spa_load_note(): spa_load(skzcut, config untrusted): LOADING
1794695322 ff36 spa_misc.c:431:spa_load_note(): spa_load(skzcut, config untrusted): using uberblock with txg=34
"""

    def test_the_last_load_of_the_pool_counts(self):
        self.assertEqual(cut_check.loaded_txg(self.TEXT), 34)
        # cut before the rewind: the import's own load at 43 is the last
        self.assertEqual(cut_check.loaded_txg(self.TEXT.split('spa_load_retry')[0]), 43)
        self.assertIsNone(cut_check.loaded_txg('nothing here'))
        # another pool's load is not this one's
        self.assertIsNone(cut_check.loaded_txg(self.TEXT.replace('skzcut', 'other')))


class Root(unittest.TestCase):
    # zdb -uuuu after rewindf's export, verbatim, in run 43651302466:
    # 2.4.1 (ubuntu-26.04) prints `bp =` and `rootbp =`, 2.2.2
    # (ubuntu-24.04) `rootbp =` alone; and the uberblock's words as
    # cut_ref read them from the record (uberblocks.tsv).
    ZDB24 = """Uberblock:
\tmagic = 0000000000bab10c
\ttxg = 43
\ttimestamp = 1794700370 UTC = Sat Nov 14 23:52:50 2026
\tbp = DVA[0]=<0:6c64000:1000> DVA[1]=<0:215c000:1000> DVA[2]=<0:8041000:1000> [L0 DMU objset] fletcher4 uncompressed unencrypted LE contiguous unique triple size=1000L/1000P birth=43L/43P fill=68 cksum=00000002d6e930ab:00000ae9827480aa:0014fd6519cb3dd8:1af1e08127438f85
\tmmp_magic = 00000000a11cea11
\trootbp = DVA[0]=<0:6c64000:1000> DVA[1]=<0:215c000:1000> DVA[2]=<0:8041000:1000> [L0 DMU objset] fletcher4 uncompressed unencrypted LE contiguous unique triple size=1000L/1000P birth=43L/43P fill=68 cksum=00000002d6e930ab:00000ae9827480aa:0014fd6519cb3dd8:1af1e08127438f85
\tcheckpoint_txg = 0
"""
    WORDS24 = ('0000000000000008000000000003632000000000000000080000000000010ae000000000000000080000000000040208800b0702000700'
               '07000000000000000000000000000000000000000000000000000000000000002b000000000000004400000002d6e930ab00000ae98274'
               '80aa0014fd6519cb3dd81af1e08127438f85')
    ZDB22 = """Uberblock:
\tmagic = 0000000000bab10c
\ttxg = 43
\ttimestamp = 1794700449 UTC = Sat Nov 14 23:54:09 2026
\tmmp_magic = 00000000a11cea11
\trootbp = DVA[0]=<0:6c45000:1000> DVA[1]=<0:214d000:1000> DVA[2]=<0:8045000:1000> [L0 DMU objset] fletcher4 uncompressed unencrypted LE contiguous unique triple size=1000L/1000P birth=43L/43P fill=65 cksum=00000002e2f1669e:00000b190a37c925:00155b499534e141:1b6d8d3db839e4cb
\tcheckpoint_txg = 0
"""
    WORDS22 = ('0000000000000008000000000003622800000000000000080000000000010a6800000000000000080000000000040228800b0702000700'
               '07000000000000000000000000000000000000000000000000000000000000002b000000000000004100000002e2f1669e00000b190a37'
               'c92500155b499534e1411b6d8d3db839e4cb')

    @staticmethod
    def words(h):
        return tuple(int(h[k:k + 16], 16) for k in range(0, 256, 16))

    def test_zdb_and_the_record_name_the_same_root(self):
        for out, h in ((self.ZDB24, self.WORDS24), (self.ZDB22, self.WORDS22)):
            self.assertIsNotNone(cut_check.zdb_root(out))
            self.assertEqual(cut_check.zdb_root(out), cut_check.root_of(self.words(h)))

    def test_another_root_of_the_group_differs(self):
        self.assertNotEqual(cut_check.zdb_root(self.ZDB24), cut_check.root_of(self.words(self.WORDS22)))
        w = list(self.words(self.WORDS24))
        w[15] ^= 1
        self.assertNotEqual(cut_check.zdb_root(self.ZDB24), cut_check.root_of(tuple(w)))
        w = list(self.words(self.WORDS24))
        w[1] += 8
        self.assertNotEqual(cut_check.zdb_root(self.ZDB24), cut_check.root_of(tuple(w)))
        # Every copy counts, its size too, not the first alone (review of
        # #231, P2): DVA[1]'s offset, DVA[2]'s size, DVA[2] gone.
        for k, d in ((3, 8), (4, 1)):
            w = list(self.words(self.WORDS24))
            w[k] += d
            self.assertNotEqual(cut_check.zdb_root(self.ZDB24), cut_check.root_of(tuple(w)), k)
        w = list(self.words(self.WORDS24))
        w[4] = w[5] = 0
        self.assertNotEqual(cut_check.zdb_root(self.ZDB24), cut_check.root_of(tuple(w)))
        moved = self.ZDB24.replace('DVA[1]=<0:215c000:1000>', 'DVA[1]=<0:2180000:1000>')
        self.assertNotEqual(cut_check.zdb_root(moved), cut_check.root_of(self.words(self.WORDS24)))

    def test_no_root_line(self):
        self.assertIsNone(cut_check.zdb_root(self.ZDB22.replace('rootbp', 'other')))
        self.assertIsNone(cut_check.root_of(None))
        self.assertIsNone(cut_check.zdb_root(self.ZDB22.replace('cksum=', 'sum=')))

    def test_judge_refuses_a_tie_with_another_root(self):
        """The pool's group and timestamp, but zdb's root is not the
        rings' best: the judge says so and checks nothing."""
        ck = cut_check.Check.__new__(cut_check.Check)
        ck.group = lambda txg=None: ((43, 1794700370, cut_check.zdb_root(self.ZDB24)), '')
        cut = {'txg': 43, 'timestamp': 1794700370, 'rootbp': self.words(self.WORDS22)}
        pred = dict(cut, itself=True)
        failed, detail, _, seen = ck.judge(cut, pred, kernel=False)
        self.assertEqual(failed, 'opens')
        self.assertIn('another root block pointer', detail)
        self.assertFalse(seen['whole'])
        # not itself: zdb -t at the cut's group must find the cut's root
        pred = {'txg': 43, 'timestamp': 1794700370, 'rootbp': self.words(self.WORDS24), 'itself': False}
        failed, detail, _, _ = ck.judge(cut, pred, kernel=False)
        self.assertEqual(failed, 'group')

    def test_a_stale_cut_passes_on_an_older_copy_of_its_group_and_root(self):
        """O1 (run 47333123765, multihost on 24.04-arm): an MMP write of
        group 56 with a newer timestamp marked a stale cut, and group 57
        overwrote that slot before the flush; zdb -t 56 then selects an
        older copy of 56 with the same root. That is the state the cut
        names, for a stale cut alone, and never a newer copy or another
        root."""
        ck = cut_check.Check.__new__(cut_check.Check)
        r56, r57 = cut_check.zdb_root(self.ZDB24), cut_check.zdb_root(self.ZDB22)
        at56 = [(56, 1796387334, r56)]
        ck.group = lambda txg=None: ((57, 1796387500, r57) if txg is None else at56[0], '')
        ck.whole = lambda cut, txg, kernel: (None, f'whole at {txg}', [])
        cut = {'txg': 56, 'timestamp': 1796387400, 'rootbp': self.words(self.WORDS24)}
        pred = {'txg': 57, 'timestamp': 1796387500, 'rootbp': self.words(self.WORDS22), 'itself': False}
        failed, detail, _, _ = ck.judge(cut, pred, kernel=False, stale=True)
        self.assertIsNone(failed, detail)
        self.assertIn('an older copy of its group and root (timestamp 1796387334', detail)
        self.assertIn('whole at 56', detail)
        # not stale: the cut's own uberblock exactly
        self.assertEqual(ck.judge(cut, pred, kernel=False)[0], 'group')
        # stale, but a newer copy, another root or another group
        for g in ((56, 1796387401, r56), (56, 1796387334, r57), (55, 1796387334, r56)):
            at56[0] = g
            self.assertEqual(ck.judge(cut, pred, kernel=False, stale=True)[0], 'group', g)
        # the cut's own copy still passes, with no note of an older one
        at56[0] = (56, 1796387400, r56)
        failed, detail, _, _ = ck.judge(cut, pred, kernel=False, stale=True)
        self.assertIsNone(failed, detail)
        self.assertNotIn('older copy', detail)
        # an older copy of the same block in another place: not the cut's
        # root (review of #231, P2, Astra's case)
        at56[0] = (56, 1796387334, cut_check.zdb_root(self.ZDB24.replace('DVA[1]=<0:215c000:1000>',
                                                                       'DVA[1]=<0:2180000:1000>')))
        self.assertEqual(ck.judge(cut, pred, kernel=False, stale=True)[0], 'group')
        # a cut with no root block pointer names no root to match: an
        # older copy whose root zdb did not print is not the cut's state
        # (review of #231, G1)
        at56[0] = (56, 1796387334, None)
        rootless = dict(cut, rootbp=())
        self.assertEqual(ck.judge(rootless, pred, kernel=False, stale=True)[0], 'group')

    def test_main_tells_the_judge_which_cuts_are_stale(self):
        judged = [c for c in calls(tree(cut_check.main), 'judge')
                  if any(k.arg == 'stale' for k in c.keywords)]
        self.assertEqual([ast.unparse(c) for c in judged], ["ck.judge(c, op[c['n']], stale=c['n'] in stale)"])
        # The controls judge fresh cuts, with no stale= at all.
        self.assertEqual(len(calls(tree(cut_check.main), 'judge')), 4)


class Picks(unittest.TestCase):
    BPS = [{'dvas': [(0, 0x1000, 0x1000), (0, 0x9000, 0x1000)]}]
    OFF = cut_check.replay_check.DVA_OFFSET

    def test_overlap_of_any_copy(self):
        self.assertTrue(cut_check.overlaps(rec(0, (), self.OFF + 0x9800, 512), self.BPS))
        self.assertFalse(cut_check.overlaps(rec(0, (), self.OFF + 0x2000, 0x7000), self.BPS))
        self.assertTrue(cut_check.overlaps(rec(0, (), self.OFF + 0x1fff, 1), self.BPS))

    def test_withheld_is_the_last_write_before_the_uberblock(self):
        records = [rec(0, (), self.OFF + 0x1000, 4096), rec(1, (), self.OFF + 0x9000, 4096), rec(2, ('flush',)),
                   rec(3, (), 0, 4096), rec(4, ('flush',))]
        self.assertEqual(cut_check.pick_withheld(records, cut(1, 5, 3, 4), self.BPS), 1)
        self.assertIsNone(cut_check.pick_withheld(records[2:], cut(1, 5, 1), self.BPS))

    def test_withheld_passes_over_a_write_that_changes_nothing(self):
        """Run 44462542583 (24.04-arm, rewind): a sync pass rewrote 4096
        bytes in place with the bytes already there, and the control
        built without that write passed. Such a write is passed over."""
        o = self.OFF
        data = {0: b'A' * 4096, 1: b'B' * 4096, 2: b'B' * 4096, 4: b'C' * 4096}
        records = [rec(0, (), o + 0x1000, 4096), rec(1, (), o + 0x9000, 4096), rec(2, (), o + 0x9000, 4096),
                   rec(3, ('flush',)), rec(4, (), 0, 4096), rec(5, ('flush',))]
        read = lambda r: data[r['i']]
        base = lambda off, n: bytes(n)
        c = cut(1, 5, 4, 6)
        differs = cut_check.withholding_changes(records, read, base, c, self.BPS)
        # Without a reader the last write over a copy, as before.
        self.assertEqual(cut_check.pick_withheld(records, c, self.BPS), 2)
        same = []
        # 2 puts back 1's bytes, and 1 is covered by 2: neither changes a copy.
        self.assertEqual(cut_check.pick_withheld(records, c, self.BPS, differs, same), 0)
        self.assertEqual(same, [2, 1])
        # A write of what the base already held changes nothing either.
        data[0] = bytes(4096)
        same = []
        self.assertIsNone(cut_check.pick_withheld(records, c, self.BPS, differs, same))
        self.assertEqual(same, [2, 1, 0])
        # Different bytes are picked as before.
        data[2] = b'D' * 4096
        self.assertEqual(cut_check.pick_withheld(records, c, self.BPS, differs), 2)

    def test_the_rigs_pick_through_the_checkers_log_and_base(self):
        """The pick both rigs make (`withheld_pick`): with the checker's
        reader and its base image on disk, so that the wiring of
        `differs` and of `base_read` is reached without a kernel (the
        review of #132, R10 to R12)."""
        o = self.OFF
        data = {0: b'A' * 4096, 1: b'B' * 4096, 2: b'B' * 4096, 4: b'C' * 4096}
        records = [rec(0, (), o + 0x1000, 4096), rec(1, (), o + 0x9000, 4096), rec(2, (), o + 0x9000, 4096),
                   rec(3, ('flush',)), rec(4, (), 0, 4096), rec(5, ('flush',))]
        c = cut(1, 5, 4, 6)
        with tempfile.TemporaryDirectory() as d:
            base = os.path.join(d, 'base.img')
            with open(base, 'wb') as f:
                f.truncate(o + 0x10000)
            ck = cut_check.Check.__new__(cut_check.Check)
            ck.records, ck.read, ck.base = records, lambda r: data[r['i']], base
            # 2 puts back 1's bytes and covers them: both passed over.
            self.assertEqual(cut_check.withheld_pick(ck, c, self.BPS), (0, [2, 1]))
            # The base image already holds record 0's bytes: no write is left.
            with open(base, 'r+b') as f:
                f.seek(o + 0x1000)
                f.write(b'A' * 4096)
            self.assertEqual(cut_check.withheld_pick(ck, c, self.BPS), (None, [2, 1, 0]))
            # Bytes that differ from the base are picked.
            data[0] = b'E' * 4096
            self.assertEqual(cut_check.withheld_pick(ck, c, self.BPS), (0, [2, 1]))

    def test_base_read_reads_the_base_and_zeros_past_its_end(self):
        with tempfile.TemporaryDirectory() as d:
            ck = cut_check.Check.__new__(cut_check.Check)
            ck.base = os.path.join(d, 'base.img')
            with open(ck.base, 'wb') as f:
                f.write(b'xyz')
            self.assertEqual(ck.base_read(1, 4), b'yz\0\0')
            self.assertEqual(ck.base_read(5, 2), b'\0\0')

    def test_the_writes_passed_over_are_named(self):
        self.assertEqual(cut_check.passed_over([]), '')
        self.assertEqual(cut_check.passed_over([7]), ' (passed over, as withholding them changes no copy: record 7)')
        self.assertEqual(cut_check.passed_over(list(range(10, 0, -1))),
                         ' (passed over, as withholding them changes no copy: records 10, 9, 8, 7, 6, 5, 4, 3 ...)')

    def test_only_the_copies_bytes_count(self):
        """A write that differs only outside the copies it meets changes no copy."""
        o = self.OFF
        data = {0: b'X' * 0x1000 + b'Y' * 0x1000, 1: b'Q' * 0x1000 + b'Y' * 0x1000}
        records = [rec(0, (), o + 0x0, 0x2000), rec(1, (), o + 0x0, 0x2000), rec(2, ('flush',)), rec(3, (), 0, 512)]
        c = cut(1, 5, 3, 4)
        differs = cut_check.withholding_changes(records, lambda r: data[r['i']], lambda off, n: bytes(n), c, self.BPS)
        self.assertFalse(differs(1))
        data[1] = b'Q' * 0x1000 + b'Z' * 0x1000
        self.assertTrue(differs(1))

    def test_bytes_at_applies_writes_and_discards_in_order(self):
        records = [rec(0, (), 0x100, 0x100), rec(1, ('discard',), 0x180, 0x40), rec(2, (), 0x1c0, 0x10)]
        data = {0: b'a' * 0x100, 2: b'c' * 0x10}
        got = cut_check.bytes_at(records, lambda r: data[r['i']], lambda off, n: b'b' * n, 3, 0xf0, 0x210)
        self.assertEqual(got, b'b' * 0x10 + b'a' * 0x80 + bytes(0x40) + b'c' * 0x10 + b'a' * 0x30 + b'b' * 0x10)
        self.assertEqual(cut_check.bytes_at(records, lambda r: data[r['i']], lambda off, n: b'b' * n, 3, 0x1c0, 0x1d0,
                                            skip=2), b"a" * 0x10)

    def test_later_is_the_first_write_or_discard_after_the_instant(self):
        records = [rec(0, (), self.OFF + 0x1000, 4096), rec(1, ('flush',)), rec(2, (), self.OFF + 0x5000, 4096),
                   rec(3, ('discard',), self.OFF + 0x9000, 4096), rec(4, (), self.OFF + 0x1000, 4096)]
        self.assertEqual(cut_check.pick_later(records, cut(1, 5, 0, 2), self.BPS), 3)
        self.assertIsNone(cut_check.pick_later(records[:3], cut(1, 5, 0, 2), self.BPS))


# The wiring of a rig's main (review of #139, W5 to W7): read from its
# source, since main needs a kernel's recording to run.
def tree(func):
    return ast.parse(textwrap.dedent(inspect.getsource(func)))


def calls(t, name):
    """The calls of `name` (a plain name or an attribute) in t."""
    return [n for n in ast.walk(t) if isinstance(n, ast.Call)
            and name in (getattr(n.func, 'id', None), getattr(n.func, 'attr', None))]


def names(node):
    return [n.id for n in ast.walk(node) if isinstance(n, ast.Name)]


def control_lines(t, key):
    """The values assigned to got[key] in t."""
    return [n.value for n in ast.walk(t) if isinstance(n, ast.Assign) and len(n.targets) == 1
            and isinstance(n.targets[0], ast.Subscript) and isinstance(n.targets[0].value, ast.Name)
            and n.targets[0].value.id == 'got' and isinstance(n.targets[0].slice, ast.Constant)
            and n.targets[0].slice.value == key]


class ExcusedWiring(unittest.TestCase):
    def test_main_puts_the_excused_groups_from_the_kstats_it_judges(self):
        # The lead's terms on #226: each excused group is named in a line;
        # S2 of #229's review: the kstats come from read_kstats alone, and
        # every judgement against them takes the groups that wrote.
        assert_kstat_wiring(self, cut_check.main)


def assert_kstat_wiring(tc, func, counted=False):
    """COUNTED: whether func passes session_verdicts counted=counted (the
    daemon's check, whose kstats lose the no-flush groups first); no other
    keyword is passed, and none to outside_kstat (#229's third look, S6)."""
    t = tree(func)
    tc.assertEqual(calls(t, 'kstat_groups') + calls(t, 'committed_txgs'), [], 'a kstat read outside read_kstats')
    read = calls(t, 'read_kstats')
    tc.assertEqual([[ast.unparse(a) for a in c.args] for c in read], [['rdir']])
    assigned = [n for n in ast.walk(t) if isinstance(n, ast.Assign) and n.value is read[0]]
    tc.assertEqual([ast.unparse(n.targets[0]) for n in assigned], ['(kstats, wrote, excused)'])
    line = calls(t, 'excused_line')
    tc.assertEqual([[ast.unparse(a) for a in c.args] for c in line], [['excused', 'name']])
    assigned = [n for n in ast.walk(t) if isinstance(n, ast.Assign) and n.value is line[0]]
    tc.assertEqual([ast.unparse(n.targets[0]) for n in assigned], ['(line, excused_ok)'])
    tc.assertEqual([ast.unparse(c) for c in calls(t, 'put') if 'line' in names(c) and 'excused_line' not in names(c)],
                   ['put(*line)'])
    ifs = [n for n in ast.walk(t) if isinstance(n, ast.If) and ast.unparse(n.test) == 'not excused_ok']
    tc.assertEqual([ast.unparse(n.body[0]) for n in ifs], ['rc = 1'], 'a DIFFERS that does not fail the check')
    judged = calls(t, 'session_verdicts') + calls(t, 'outside_kstat')
    tc.assertTrue(judged)
    for c in judged:
        tc.assertEqual([ast.unparse(a) for a in c.args][2:], ['kstats', 'wrote'], ast.unparse(c))
        tc.assertEqual([(k.arg, ast.unparse(k.value)) for k in c.keywords],
                       [('counted', 'counted')] if counted and c in calls(t, 'session_verdicts') else [],
                       ast.unparse(c))


def assert_pick_wiring(tc, func, key, cut_name):
    """`func` picks its control's write through withheld_pick alone, with the
    checker, the control's cut and its blocks, and every line of the
    control names the writes passed over."""
    t = tree(func)
    tc.assertEqual(calls(t, 'pick_withheld'), [], 'the pick bypasses withheld_pick')
    pick = calls(t, 'withheld_pick')
    tc.assertEqual(len(pick), 1)
    tc.assertEqual([names(a) for a in pick[0].args], [['ck'], [cut_name], ['bps']])
    assign = [n for n in ast.walk(t) if isinstance(n, ast.Assign) and n.value is pick[0]]
    tc.assertEqual(len(assign), 1)
    tc.assertEqual(ast.unparse(assign[0].targets[0]).strip('()'), 'v, same')
    over = calls(t, 'passed_over')
    tc.assertEqual([[names(a) for a in c.args] for c in over], [[['same']]])
    tc.assertEqual(ast.unparse(next(n for n in ast.walk(t) if isinstance(n, ast.Assign) and n.value is over[0])
                               .targets[0]), 'passed')
    lines = control_lines(t, key)
    tc.assertEqual(len(lines), 2, f'got[{key!r}] is set in two places')
    for v in lines:
        tc.assertIn('passed', [n.id for s in ast.walk(v) if isinstance(s, ast.JoinedStr)
                               for n in ast.walk(s) if isinstance(n, ast.Name)], ast.unparse(v))


class PickWiring(unittest.TestCase):
    def test_the_withheld_control_picks_through_withheld_pick(self):
        assert_pick_wiring(self, cut_check.main, 'withheld', 'mid')


class ExportRefusalsLine(unittest.TestCase):
    """#145's third look, T4 (plants C4: no line; C5: the line says 0)."""

    def test_the_line_says_the_count(self):
        for n in (0, 1, 7):
            key, verdict, words = cut_check.export_refusals_line(n)
            self.assertEqual((key, verdict), ('obs_export_refusals', 'INFO'))
            self.assertTrue(words.startswith(f'{n} busy exports after an import'), words)

    def test_main_puts_the_line_with_the_check_s_count(self):
        t = tree(cut_check.main)
        line = calls(t, 'export_refusals_line')
        self.assertEqual(len(line), 1, 'main puts the line once')
        self.assertEqual(ast.unparse(line[0].args[0]), 'ck.export_refusals')
        put = [c for c in calls(t, 'put') if any(a.value is line[0] for a in c.args if isinstance(a, ast.Starred))]
        self.assertEqual(len(put), 1, 'the line goes to put')


class Later(unittest.TestCase):
    def test_the_middle_first_then_earlier(self):
        cs = [cut(n, n, n) for n in range(1, 33)]
        self.assertEqual([c['n'] for c in cut_check.later_candidates(cs, cs[16])], [17, 9, 5, 3, 1])
        self.assertEqual([c['n'] for c in cut_check.later_candidates(cs[:2], cs[1])], [2, 1])


class Dropped(unittest.TestCase):
    """A rule that drops a cut whose state the volume then holds (rewindf: -FX wrote group 43 again)."""

    def setUp(self):
        self.cs = [cut(1, 42, 10), cut(2, 43, 20), cut(3, 43, 30), cut(4, 46, 40)]
        self.cs[2]['rootbp'] = (9,)
        self.op = {c['n']: {'itself': True} for c in self.cs}

    def test_a_dropped_state_is_caught(self):
        rcs = [self.cs[0], self.cs[1], self.cs[3]]
        d = cut_check.dropped_states(self.cs, rcs, self.op)
        self.assertEqual(len(d), 1)
        self.assertIn("cut 3's instant", d[0])
        self.assertIn('another root block pointer', d[0])

    def test_the_same_list_drops_nothing(self):
        self.assertEqual(cut_check.dropped_states(self.cs, list(self.cs), self.op), [])

    def test_a_cut_that_does_not_open_as_itself_is_not_held_against_the_rule(self):
        self.op[3]['itself'] = False
        self.assertEqual(cut_check.dropped_states(self.cs, [self.cs[0], self.cs[1], self.cs[3]], self.op), [])

    def test_a_rule_with_no_cut_yet(self):
        d = cut_check.dropped_states(self.cs[:1], [], self.op)
        self.assertEqual(len(d), 1)
        self.assertIn('none', d[0])


class RuleSame(unittest.TestCase):
    def test_equal_lists_and_lists_but_for_stale_cuts(self):
        cs = [cut(1, 11, 10), cut(2, 12, 20), cut(3, 11, 30), cut(4, 13, 40)]
        self.assertIn('as the design rule', cut_check.rule_same(cs, list(cs), {}))
        dropped = [cs[0], cs[1], cs[3]]
        self.assertIsNone(cut_check.rule_same(cs, dropped, {}))
        self.assertIn('but for its 1 stale cuts', cut_check.rule_same(cs, dropped, {3: 1}))
        # a fresh cut dropped is not the same, stale cuts or not
        self.assertIsNone(cut_check.rule_same(cs, [cs[0], cs[3]], {3: 1}))
        # the same groups at other instants, or with other roots, are not the same list
        moved = [dict(c, prefix=c['prefix'] + 1) for c in cs]
        self.assertIsNone(cut_check.rule_same(cs, moved, {}))
        other = [dict(c, rootbp=(99,)) for c in cs]
        self.assertIsNone(cut_check.rule_same(cs, other, {}))


class Expected(unittest.TestCase):
    def test_a_set_takes_either(self):
        self.assertTrue(cut_check.as_expected('same', ('same', 'caught')))
        self.assertFalse(cut_check.as_expected('missed', ('same', 'caught')))
        self.assertTrue(cut_check.as_expected('caught', 'caught'))

    def test_stale_cuts_are_expected_of_multihost_alone(self):
        self.assertEqual(set(cut_check.EXPECTED_STALE), set(cut_check.RECS))
        self.assertEqual({r for r, v in cut_check.EXPECTED_STALE.items() if v != 'none'}, {'multihost'})

    def test_every_control_has_every_recording(self):
        with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'cut-record.sh')) as f:
            line = next(ln for ln in f if ln.startswith('ALL='))
        recs = set(line.split('"')[1].split())
        self.assertEqual(set(cut_check.RECS), recs)
        self.assertEqual(set(cut_check.EXPECTED_OPENS), recs)
        for ctl, table in cut_check.EXPECTED.items():
            self.assertEqual(set(table), recs, ctl)
            for v in table.values():
                # no control may be expected to be missed: that would be a
                # check that does not catch what it is there for
                self.assertTrue(set(v if isinstance(v, tuple) else (v,)) <= {'caught', 'same', 'not built'}, ctl)


if __name__ == '__main__':
    unittest.main()
