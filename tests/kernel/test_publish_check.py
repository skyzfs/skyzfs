#!/usr/bin/env python3
"""Tests of the channel rig's check (publish_check.py): no kernel, no object store."""
import hashlib
import os
import struct
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cut_daemon_check  # noqa: E402
import import_reads  # noqa: E402
import nodeb_check  # noqa: E402
import publish_check as pc  # noqa: E402
from cut_check import RigError  # noqa: E402

A = 'a' * 32
S = 'b' * 32
H = 'c' * 64
REQ = {'name': 't1', 'group': 50, 'attachment': A, 'state': S, 'after': 7, 'manifest': '/m', 'txg': 50}


def snap_row(commit=H, state=S, number=8, group=50, ref=H, manifest='matches'):
    lines = [f'ref\t{ref}\t3' if ref else 'ref\tnone',
             f'snaprow\t{state}\t{number}\t{group}\t{commit}\t01ARZ3NDEKTSV4RRFFQ69G5FAV\t12\t{"d" * 64}']
    if manifest:
        lines.append(f'manifest\t12\t{"d" * 64}\t{manifest}')
    return pc.read_snap_row('\n'.join(lines) + '\n')


class Tables(unittest.TestCase):
    def test_the_tables_are_exactly_these(self):
        """A change to what a course allows is a change to this copy too,
        on purpose (B4 of #139's review). Each entry says why."""
        self.assertEqual(pc.EXPECTED, {
            'pplain': {
                't1': ('done ',),
                't1-again': ('accepted',),            # the same request twice is one publish
                't1-again-end': ('done ',),
                't1-look': ('snap ',),                # the row node B reads (pin_t1_look)
                't1-other': ('accepted',),            # answered before any lookup in object storage
                't1-other-end': ('refused taken',),   # snap/t1 names another manifest
                't2': ('done ',),
                'att': ('refused attachment',),
                'state': ('refused state',),
                't4': ('done ',),
                't5': ('expired',),                   # G never reached in its limit
                't5-look': ('absent',),               # expired, so never made
                't3-look': ('absent',),               # never asked validly
                't7': ('pending after',),
                't7-other': ('refused asked',),
                't7-withdraw': ('withdrawn',),
                't7-again': ('accepted',),
                't7-end': ('done ',),
            },
            'prewind': {
                'r1': ('refused rewound',),       # rule (R): below the abandoned top every cut is a mark
                'r1-look': ('refused store', 'refused no-answer'),  # object storage down: never `absent`
                'r1-anew': ('accepted',),         # past the top, with a count read then
                'r1-end': ('done ',),
            },
            'prewindf': {
                'f1': ('pending after',),             # G far above: it waits
                'f1-end': ('refused rewound',),       # -FX's first cuts are marks, which end it
                'f1-look': ('absent',),               # ended, so never made
            },
            'prewindc': {                             # prewindf's control (#141's review, S1)
                'c1': ('pending after',),
                'c1-end': ('pending after',),         # a plain import marks no cut: it still waits
                'c1-withdraw': ('withdrawn',),
                'c1-look': ('absent',),               # withdrawn, so never made
            },
            'pkill': {
                'tw': ('pending after',),
                'tw-withdraw': ('withdrawn',),
                'tw-look': ('absent',),               # withdrawn, with a cut past its G committed
                'tk': ('pending after',),
                'tw-after': ('withdrawn', 'unknown'),  # the new instance may or may not know tw: never done
                'tk-after': ('unknown',),             # a pending publish lives in memory only
                'tk-again': ('refused rewound',),  # the count from before the take-over
                'tk-anew': ('accepted',),
                'tk-marked': ('none', 'refused rewound'),  # once, by the kill's timing
                'tk-end': ('done ',),
                'tw-last': ('withdrawn', 'unknown'),
            },
            'pkillman': {
                'm1': ('none ', 'unknown'),           # killed under the agent: no answer, or the next one's
                'm1-after': ('unknown',),
                'm1-again': ('refused rewound',),
                'm1-anew': ('accepted',),
                'm1-marked': ('none', 'refused rewound'),  # once, by the kill's timing
                'm1-end': ('done ',),
            },
            'pkillpub': {
                'p1': ('none ', 'unknown'),
                'p1-after': ('unknown',),
                'p1-again': ('refused rewound',),
                'p1-anew': ('accepted',),
                'p1-marked': ('none', 'refused rewound'),  # once, by the kill's timing
                'p1-end': ('refused taken',),     # landed on a cut counted before the new count
                'p1-look': ('snap ',),            # on the commit that landed (pin_p1_found)
            },
            'pchannel': {
                'nu': ('refused no-upload',),
                'version': ('refused version',),
                'malformed': ('refused malformed',),
                'name': ('refused name',),
                'peer': ('refused peer',),
                'hungup': ('hung up',),
                'cuts': ('cuts ',),
            },
            'passist': {                              # the agent's assist on an idle pool (#144)
                'a1': ('done ',),                     # carried by the groups the assist writes
                'a2': ('pending after',),             # G far above: never carried
                'a2-withdraw': ('withdrawn',),
                'a2-look': ('absent',),               # withdrawn: never made
            },
            'ptrim': {                                # a trim, then -T before it (M4.T0)
                'q1': ('done ',),                     # past the top, after phase a's rewind
                'q2': ('done ',),                     # and after phase b's
            },
            'ptrimnw': {'q1': ('done ',)},            # the plants change the cuts' content, not the answers
            'ptrimkd': {'q2': ('done ',)},
            # Back by one group (design §5.2): the publish that waits is
            # refused; on a control either answer, ctl_*_refused judges it.
            'plist': {'l1': ('pending after',), 'l1-end': ('refused rewound',), 'l2': ('done ',)},
            'plistnc': {'l1': ('pending after',), 'l1-end': ('pending after', 'refused rewound'), 'l2': ('done ',)},
            'pback': {'w1': ('pending after',), 'w1-end': ('refused rewound',), 'q1': ('done ',)},
            'pbacknc': {'w1': ('pending after',), 'w1-end': ('pending after', 'refused rewound'), 'q1': ('done ',)},
            'pretire': {                              # retire (M2.7b-1)
                'e1': ('done ',),
                'e2': ('done ',),
                'e1-other': ('refused other',),       # asked with e2's commit
                'e1-kept': ('snap ',),                # the refusal deleted nothing
                'e1-progress': ('done ',),
                'e1-retire': ('retired',),
                'e1-look': ('absent',),
                'e1-progress-after': ('unknown',),    # its outcome let go (#175's D4)
                'e2-progress': ('done ',),
                'e1-again': ('gone',),                # landed, asked again: not an error
                'e9': ('gone',),                      # never published
                'e3': ('pending after',),
                'e3-retire': ('refused asked',),      # its publish pends
                'e3-withdraw': ('withdrawn',),
            },
            'pkillret': {
                'k1': ('done ',),
                'k1-retire': ('none ',),              # killed once the transaction landed: no answer
                'k1-again': ('gone',),                # the next instance, the same retire
                'k1-look': ('absent',),
            },
        })
        self.assertEqual(pc.PUBLISHED, {
            'pplain': {'t1': 't1', 't2': 't2', 't4': 't4', 't7': 't7-end'},
            'prewind': {'r1': 'r1-end'},
            'prewindf': {},
            'prewindc': {},
            'pkill': {'tk': 'tk-end'},
            'pkillman': {'m1': 'm1-end'},
            'pkillpub': {'p1': 'p1-look'},
            'pchannel': {},
            'passist': {'a1': 'a1'},
            'ptrim': {'q1': 'q1', 'q2': 'q2'},
            'ptrimnw': {'q1': 'q1'},
            'ptrimkd': {'q2': 'q2'},
            'plist': {'l2': 'l2'},
            'plistnc': {'l2': 'l2'},
            'pback': {'q1': 'q1'},
            'pbacknc': {'q1': 'q1'},
            'pretire': {'e2': 'e2'},
            'pkillret': {},
        })
        # t5 expired, t3 never asked validly, f1 ended by the rewind's
        # mark, c1 withdrawn, tw withdrawn before the kill, a2 withdrawn,
        # e1 and k1 retired, e9 never published, l1 and w1 ended by an
        # import that went back (or, on a control, of a group far above).
        self.assertEqual(pc.ABSENT, {'pplain': ('t5', 't3'), 'prewindf': ('f1',), 'prewindc': ('c1',),
                                     'pkill': ('tw',), 'passist': ('a2',), 'plist': ('l1',), 'plistnc': ('l1',),
                                     'pback': ('w1',), 'pbacknc': ('w1',), 'pretire': ('e1', 'e9', 'e3'),
                                     'pkillret': ('k1',)})
        # A look at a name published must name its row.
        self.assertEqual(pc.LOOKS, {'pplain': {'t1': 't1-look'}, 'pkillpub': {'p1': 'p1-look'}})
        # manifest:1 kills before the transaction (no snap/m1 may show),
        # publish:1 after it (snap/p1 must).
        self.assertEqual(pc.BETWEEN, {'pkillman': ('m1', False), 'pkillpub': ('p1', True)})
        # Exact: the peer's request is never read, so not answered.
        self.assertEqual(pc.COUNTS, {'pchannel': {'control_answered': 4, 'control_peer': 1, 'control_malformed': 2,
                                                  'control_hung_up': 1}})
        self.assertEqual(pc.TW_STATUS, {'publish_withdrawn': 1, 'publish_pending': 0, 'publish_published': 0})
        self.assertEqual(pc.KILLED, {'pkillman': 'm1', 'pkillpub': 'p1', 'pkillret': 'k1'})
        self.assertEqual(set(pc.KILLED_BY), set(pc.KILLED))
        self.assertLessEqual(set(pc.BETWEEN), set(pc.KILLED))
        for course, (t, _) in pc.BETWEEN.items():
            self.assertEqual(pc.KILLED[course], t)
        # A retire's line is written after the uploader's answer: none
        # in the instance killed after the transaction landed.
        self.assertEqual(pc.RETIRES, {
            'pretire': [[('e1', 'refused other', 'e2', 'e1'), ('e1', 'retired', 'e1', None),
                         ('e1', 'gone', 'e1', None), ('e9', 'gone', 'e1', None),
                         ('e3', 'refused asked', 'e1', None)]],
            'pkillret': [[], [('k1', 'gone', 'k1', None)]]})
        # The trim courses (M4.T0): phase a commits the trim's holes before
        # the rewind, phase b holds its discards through it; each control
        # runs the phase its plant is caught on.
        self.assertEqual(pc.TRIM_PHASES, {'ptrim': {'a': 'q1', 'b': 'q2'}, 'ptrimnw': {'a': 'q1'},
                                          'ptrimkd': {'b': 'q2'}, 'pback': {'a': 'q1'}, 'pbacknc': {'a': 'q1'}})
        # rewind-not-whole leaves the holes and makes no whole cut;
        # rewind-keeps-d makes the whole cut, with the holes in it.
        self.assertEqual(pc.TRIM_CONTROLS, {
            'ptrimnw': ('rewind-not-whole', {'nodeb': 'CAUGHT', 'trimmed': 'CAUGHT', 'whole': 'CAUGHT'}),
            'ptrimkd': ('rewind-keeps-d', {'nodeb': 'CAUGHT', 'trimmed': 'CAUGHT', 'whole': 'SAME'}),
            # The numbers show the return after the trim: SAME, on purpose.
            'pbacknc': ('no-import-check', {'nodeb': 'SAME', 'trimmed': 'SAME', 'whole': 'SAME'})})
        self.assertEqual(pc.BACKS, {'plist': 'l1', 'plistnc': 'l1', 'pback': 'w1', 'pbacknc': 'w1'})
        self.assertEqual(pc.BACK_CONTROLS, ('plistnc', 'pbacknc'))
        self.assertEqual(pc.TRIM_CAUGHT_AT, ('import', 'mount', 'files', 'copies'))
        for course, phases in pc.TRIM_PHASES.items():
            self.assertEqual(set(phases.values()), set(pc.PUBLISHED[course]), course)

    def test_killed_by_is_in_the_hook_s_own_words(self):
        root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
        with open(os.path.join(root, 'bins', 'skyzfsd', 'src', 'kill.rs')) as f:
            src = f.read()
        self.assertIn('"after the framed manifest PUT {n} landed ({key}), before its ref was made"', src)
        self.assertIn('"after the transaction of publish {} ({}) landed, before the uploader knew it"', src)
        self.assertEqual(pc.KILLED_BY['pkillman'],
                         'after the framed manifest PUT {n} landed'.format(n=1))
        self.assertEqual(pc.KILLED_BY['pkillpub'], 'after the transaction of publish {} ({}) landed'.format(1, 'p1'))
        self.assertIn('"after the transaction of retire {} ({name}) landed, before the uploader knew it"', src)
        self.assertEqual(pc.KILLED_BY['pkillret'], 'after the transaction of retire {} ({name}) landed'.format(
            1, name='k1'))

    def test_each_published_name_ends_done_and_each_course_has_a_table(self):
        """Each published name ends `done`, but p1, which `look` reads
        after `refused taken` (rule (R), M2.6a)."""
        for course in pc.COURSES:
            self.assertIn(course, pc.EXPECTED)
            self.assertIn(course, pc.PUBLISHED)
            for t, label in pc.PUBLISHED[course].items():
                want = ('snap ',) if (course, t) == ('pkillpub', 'p1') else ('done ',)
                self.assertEqual(pc.EXPECTED[course][label], want, (course, t))
            for t, label in pc.LOOKS.get(course, {}).items():
                self.assertIn(t, pc.PUBLISHED[course])
                self.assertEqual(pc.EXPECTED[course][label], ('snap ',), (course, t))

    def test_a_snap_answer_names_its_commit_as_done_does(self):
        h = 'c' * 64
        self.assertEqual(pc.done_commit(f'done commit={h}'), h)
        self.assertEqual(pc.done_commit(f'snap commit={h} state={"b" * 32} number=8 group=50 manifest-len=1 '
                                        f'manifest-hash={"0" * 64}'), h)
        for other in (f'snap commit={h}', 'absent', f'unreadable commit={h} why=version', 'refused taken x'):
            self.assertIsNone(pc.done_commit(other), other)
        for course, (t, _) in pc.BETWEEN.items():
            self.assertIn(t, pc.PUBLISHED[course])

    def test_no_name_is_both_published_and_absent(self):
        for course, names in pc.ABSENT.items():
            self.assertFalse(set(names) & set(pc.PUBLISHED[course]))


class Ends(unittest.TestCase):
    def test_read(self):
        self.assertEqual(pc.read_ends('t1\tdone commit=x\nnu\trefused no-upload this daemon\n'),
                         {'t1': 'done commit=x', 'nu': 'refused no-upload this daemon'})
        for bad in ('t1\n', '\tdone\n', 't1\ta\nt1\tb\n'):
            with self.assertRaises(RigError, msg=bad):
                pc.read_ends(bad)

    def test_judged_by_the_table_and_a_missing_label_is_the_rigs_error(self):
        ends = {k: v[0] + 'x' for k, v in pc.EXPECTED['pchannel'].items()}
        self.assertTrue(all(ok for _, ok, _, _ in pc.judge_ends('pchannel', ends)))
        ends['peer'] = 'cuts attachment=...'
        self.assertEqual([k for k, ok, _, _ in pc.judge_ends('pchannel', ends) if not ok], ['peer'])
        del ends['peer']
        with self.assertRaises(RigError):
            pc.judge_ends('pchannel', ends)
        ends['peer'], ends['more'] = 'refused peer', 'x'
        with self.assertRaises(RigError):
            pc.judge_ends('pchannel', ends)

    def test_withdrawn_before_a_kill_may_not_end_done(self):
        ends = {k: v[0] for k, v in pc.EXPECTED['pkill'].items()}
        ends['tw-after'] = f'done commit={H}'
        self.assertEqual([k for k, ok, _, _ in pc.judge_ends('pkill', ends) if not ok], ['tw-after'])

    def test_done_commit(self):
        self.assertEqual(pc.done_commit(f'done commit={H}'), H)
        for a in ('done', 'withdrawn', f'done commit={H} x', 'pending after 3 s'):
            self.assertIsNone(pc.done_commit(a))


class Published(unittest.TestCase):
    def test_the_last_request_of_a_name_counts(self):
        got = pc.read_published(f't1\t50\t{A}\t{S}\t7\t/m\t50\nt1\t70\t{A}\t{S}\t9\t/m2\t50\n')
        self.assertEqual((got['t1']['group'], got['t1']['after'], got['t1']['txg']), (70, 9, 50))
        for bad in (f't1\t50\t{A}\t{S}\t7\t/m\n', f't1\tx\t{A}\t{S}\t7\t/m\t50\n', f't1\t50\t{A[1:]}\t{S}\t7\t/m\t50\n'):
            with self.assertRaises(RigError, msg=bad):
                pc.read_published(bad)


class Rows(unittest.TestCase):
    def test_read(self):
        got = snap_row()
        self.assertEqual(got['ref'], (H, '3'))
        self.assertEqual((got['row']['number'], got['row']['group'], got['row']['commit']), (8, 50, H))
        self.assertEqual(got['manifest'], (12, 'd' * 64, True))
        got = pc.read_snap_row('ref\tnone\nsnaprow\tnone\n')
        self.assertEqual((got['ref'], got['row']), (None, None))
        self.assertEqual(pc.read_snap_row('ref\tnone\nsnaprow\tunreadable\t0200\n')['row'], 'unreadable')
        self.assertIsNone(pc.read_snap_row(f'ref\t{H}\t1\nsnaprow\tnone\nmanifest\tnone\n')['manifest'])
        for bad in ('snaprow\tnone\n', 'ref\tnone\n', 'ref\tnone\nsnaprow\tx\t1\n', f'ref\t{H}\nsnaprow\tnone\n',
                    'ref\tnone\nsnaprow\tnone\nmanifest\t1\tx\tmaybe\n'):
            with self.assertRaises(RigError, msg=bad):
                pc.read_snap_row(bad)

    def test_a_row_that_holds(self):
        self.assertEqual(pc.judge_row(snap_row(), REQ, H), [])
        self.assertEqual(pc.judge_row(snap_row(group=900, number=40), REQ, H), [])

    def test_a_cut_below_g_is_never_what_snap_t_names(self):
        bad = pc.judge_row(snap_row(group=49), REQ, H)
        self.assertEqual(len(bad), 1)
        self.assertIn('below G = 50', bad[0])

    def test_each_way_it_can_be_wrong(self):
        o = 'e' * 64
        cases = {
            'no ref': snap_row(ref=None),
            'the ref is on': snap_row(ref=o, commit=o),
            'the row names commit': snap_row(commit=o),
            'cut state': snap_row(state='f' * 32),
            'not counted after C': snap_row(number=7),
        }
        for what, got in cases.items():
            bad = pc.judge_row(got, REQ, H)
            self.assertTrue(any(what in b for b in bad), (what, bad))
        self.assertEqual(pc.judge_row({'ref': (H, 1), 'row': None}, REQ, H), ['no row skyzfs/snap/T'])
        self.assertEqual(pc.judge_row({'ref': (H, 1), 'row': 'unreadable'}, REQ, H),
                         ['a row that is not of version 1'])

    def test_ctl_commits_commit_differs_in_the_short_id_the_line_shows(self):
        for c in (H, '0' + H[1:], 'a' * 63 + 'b'):
            o = pc.other_commit(c)
            self.assertEqual(len(o), len(c))
            self.assertNotEqual(o[:12], c[:12])
        o = pc.other_commit(H)
        self.assertIn(f'the ref is on {H[:12]}, done named {o[:12]}', pc.judge_row(snap_row(), REQ, o))

    def test_the_manifest(self):
        got = snap_row()
        got['fetched'] = b'x' * 12
        self.assertEqual(pc.judge_manifest(got, b'x' * 12), [])
        self.assertEqual(len(pc.judge_manifest(got, b'y' * 12)), 1)
        self.assertEqual(len(pc.judge_manifest(snap_row(manifest='differs'), b'')), 1)
        self.assertEqual(pc.judge_manifest(snap_row(manifest=None), b''), ['node B did not fetch the manifest'])
        self.assertEqual(pc.judge_manifest({'manifest': None}, b''), ['no manifest object where the row says'])


def log_line(event, sector, sectors, result, k, op='-'):
    return {'event': event, 'sector': sector, 'sectors': sectors, 'result': result, 'line': k, 'op': op,
            'ns': 1000 * k}


class Look(unittest.TestCase):
    ROW = {'state': S, 'number': 9, 'group': 15, 'commit': H, 'snap': 'x', 'manifest_len': 414,
           'manifest_hash': 'd' * 64}
    LOOK = f'snap commit={H} state={S} number=9 group=15 manifest-len=414 manifest-hash={"d" * 64}'

    def test_a_look_that_names_the_row(self):
        self.assertEqual(pc.judge_look(self.LOOK, self.ROW), [])

    def test_each_field_that_differs_is_said(self):
        self.assertEqual(pc.judge_look(self.LOOK.replace('number=9', 'number=8'), self.ROW),
                         ['the look says number 8, the row 9'])
        self.assertEqual(pc.judge_look(self.LOOK.replace(' group=15', ''), self.ROW),
                         ['the look says group nothing, the row 15'])
        self.assertEqual(len(pc.judge_look(f'snap commit={H}', self.ROW)), 5)
        self.assertEqual(pc.judge_look(self.LOOK, dict(self.ROW, commit='e' * 64)),
                         [f'the look says commit {H}, the row {"e" * 64}'])
        self.assertEqual(pc.judge_look(self.LOOK, None), ['node B read no row to compare the look with'])


class Cuts(unittest.TestCase):
    def test_cut_lines_and_the_row_s_cut(self):
        inst = [{'pid': '11', 'lines': [log_line('applied', '0', '8', '0', 1), log_line('cut', 'itself', '8', '50', 2),
                                        log_line('cut', 'rewind', '9', '51', 3)]},
                {'pid': '12', 'lines': [log_line('cut', 'itself', '10', '60', 4)]}]
        cuts = pc.cut_lines(inst)
        self.assertEqual(cuts, [(8, 50, True, '11', 2), (9, 51, False, '11', 3), (10, 60, True, '12', 4)])
        self.assertEqual(pc.judge_cut(cuts, {'number': 8, 'group': 50}), [])
        self.assertIn('only with a rewind', pc.judge_cut(cuts, {'number': 9, 'group': 51})[0])
        self.assertIn('is of group 50', pc.judge_cut(cuts, {'number': 8, 'group': 52})[0])
        self.assertIn('no cut line', pc.judge_cut(cuts, {'number': 11, 'group': 60})[0])
        self.assertEqual(pc.counted_between(cuts, 7, 50, 60), [(8, 50, True, '11', 2), (9, 51, False, '11', 3)])
        self.assertEqual(pc.counted_between(cuts, 8, 50, 60), [(9, 51, False, '11', 3)])
        with self.assertRaises(RigError):
            pc.cut_lines([{'pid': '1', 'lines': [log_line('cut', 'maybe', '8', '50', 1)]}])


R1 = dict(REQ, name='r1', after=7, group=50)


class Premises(unittest.TestCase):
    """The premises that make prewind and pkill test what they are for."""
    CUTS = [(8, 50, False, '1', 5), (9, 51, False, '1', 6), (10, 52, True, '1', 7), (11, 49, False, '1', 8)]

    def test_a_committed_rewind_cut_past_c_and_g_then_a_later_one_made_r1(self):
        self.assertEqual(pc.rewind_committed(self.CUTS, (S, 9, 51), R1, 10), [])

    def test_each_way_the_rewind_premise_fails(self):
        cases = [
            (None, 10, "named no cut"),
            (('e' * 32, 9, 51), 10, 'not the one asked'),
            ((S, 7, 50), 10, 'not counted after C = 7'),
            ((S, 11, 49), 12, 'below G = 50'),
            ((S, 10, 52), 11, 'opens as itself'),
            ((S, 12, 53), 13, 'no cut line of number 12'),
            ((S, 10, 52), 9, 'opens as itself'),
        ]
        for cut, named, why in cases:
            bad = pc.rewind_committed(self.CUTS, cut, R1, named)
            self.assertTrue(any(why in b for b in bad), (cut, named, bad))

    def test_r1_made_by_the_rewind_cut_itself_is_left_to_the_verdict(self):
        self.assertEqual(pc.rewind_committed(self.CUTS, (S, 9, 51), R1, 9), [])
        # An earlier cut that opens only as a rewind: the verdict too (D1).
        self.assertEqual(pc.rewind_committed(self.CUTS, (S, 9, 51), R1, 8), [])

    def test_r1_made_by_an_earlier_cut_that_opens_as_itself_is_no_case(self):
        cuts = [(8, 50, True, '1', 5), (9, 51, False, '1', 6)]
        self.assertEqual(pc.rewind_committed(cuts, (S, 9, 51), R1, 8),
                         ['r1 was made by cut 8, which opens as itself, before cut 9 was committed'])
        self.assertIn('opens only with a rewind', pc.judge_cut(self.CUTS, {'number': 9, 'group': 51})[0])

    def test_a_cut_number_seen_twice_counts_as_itself_if_either_line_says_so(self):
        cuts = self.CUTS + [(9, 51, True, '2', 9)]
        self.assertTrue(any('opens as itself' in b for b in pc.rewind_committed(cuts, (S, 9, 51), R1, 10)))

    def withdraw_log(self):
        return [
            {'pid': '21', 'lines': [log_line('cut', 'itself', '8', '50', 1),
                                    log_line('publish', '-', '-', 'tw withdrawn', 2, op='withdraw'),
                                    log_line('cut', 'itself', '9', '49', 3),
                                    log_line('cut', 'itself', '10', '50', 4),
                                    log_line('cut', 'rewind', '11', '51', 5),
                                    log_line('cut', 'itself', '12', '52', 6)]},
            {'pid': '22', 'lines': [log_line('cut', 'itself', '13', '60', 7)]},
        ]

    def test_cuts_after_the_withdrawal_line_on_its_instance_only(self):
        pid, past = pc.withdrawn_past(self.withdraw_log(), 'tw', 50)
        self.assertEqual(pid, '21')
        # Not cut 8 (before the line), 9 (below G), 11 (a rewind) or 13
        # (another instance).
        self.assertEqual(past, [(10, 50), (12, 52)])

    def test_no_withdrawal_line_no_instance(self):
        log = self.withdraw_log()
        log[0]['lines'][1] = log_line('publish', '-', '-', 'tw withdrawn', 2, op='asked')
        self.assertEqual(pc.withdrawn_past(log, 'tw', 50), (None, []))
        log[0]['lines'][1] = log_line('publish', '-', '-', 'tw2 withdrawn', 2, op='withdraw')
        self.assertEqual(pc.withdrawn_past(log, 'tw', 50), (None, []))

    def test_the_withdrawal_line_whatever_it_answered(self):
        """B2 of #141's review: a daemon that answers the withdrawal
        `pending` fails pin_answer_tw-withdraw, and the premise holds."""
        log = self.withdraw_log()
        log[0]['lines'][1] = log_line('publish', '-', '-', 'tw pending', 2, op='withdraw')
        self.assertEqual(pc.withdrawn_past(log, 'tw', 50), ('21', [(10, 50), (12, 52)]))

    @staticmethod
    def rewound_log(refusal='r1 refused rewound', op='asked'):
        # The run at #140's 7d1152a (45551498087): the pool reached group
        # 43; r1 asked with C = 19 was refused after cuts 20 and 21.
        return [{'pid': '31', 'lines': [log_line('cut', 'itself', '17', '43', 1),
                                        log_line('cut', 'rewind', '18', '27', 2),
                                        log_line('cut', 'rewind', '19', '29', 3),
                                        log_line('cut', 'rewind', '20', '31', 4),
                                        log_line('cut', 'rewind', '21', '32', 5),
                                        log_line('publish', '30', '19', refusal, 6, op=op),
                                        log_line('cut', 'rewind', '22', '33', 7),
                                        log_line('cut', 'itself', '26', '48', 8)]}]

    def test_the_cuts_rule_r_refused_on(self):
        ask = pc.asked_line('r1', 19)
        self.assertEqual(pc.rewind_cuts(self.rewound_log(), 19, ask), (True, [(20, 31, 43, 4000), (21, 32, 43, 5000)]))
        # Cuts after the ask (22) are no ground, nor those at or before C.
        self.assertEqual(pc.rewind_cuts(self.rewound_log(), 21, ask), (True, []))

    def test_a_cut_above_the_groups_before_it_is_no_ground(self):
        log = self.rewound_log()
        log[0]['lines'][3:5] = [log_line('cut', 'itself', '20', '44', 4), log_line('cut', 'itself', '21', '45', 5)]
        self.assertEqual(pc.rewind_cuts(log, 19, pc.asked_line('r1', 19)), (True, []))
        # The equal group (the first cut of an -FX import) is a ground.
        log[0]['lines'][3:5] = [log_line('cut', 'itself', '20', '43', 4)]
        self.assertEqual(pc.rewind_cuts(log, 19, pc.asked_line('r1', 19)), (True, [(20, 43, 43, 4000)]))

    def test_the_ask_is_the_anchor_whatever_it_was_answered(self):
        """B2 of #141's review: a daemon without rule (R) at the ask, which
        answers r1 `accepted`, fails pin_answer_r1 (exit 1); the premise
        rests on the cut lines and the ask's place only."""
        for answer in ('r1 accepted', 'r1 refused rewound', 'r1 refused store'):
            self.assertEqual(pc.rewind_cuts(self.rewound_log(answer), 19, pc.asked_line('r1', 19)),
                             (True, [(20, 31, 43, 4000), (21, 32, 43, 5000)]), answer)
        for answer, op in (('r12 accepted', 'asked'), ('r1 refused rewound', 'ended'),
                           ('r1 withdrawn', 'withdraw')):
            self.assertEqual(pc.rewind_cuts(self.rewound_log(answer, op), 19, pc.asked_line('r1', 19))[0], False,
                             (answer, op))
        # Review of #141, N3: the line of an ask with another C (an ask
        # anew) is not the first ask's.
        self.assertEqual(pc.rewind_cuts(self.rewound_log(), 19, pc.asked_line('r1', 27)), (False, []))
        log = self.rewound_log()
        log[0]['lines'][5] = log_line('publish', '30', '27', 'r1 accepted', 6, op='asked')
        self.assertEqual(pc.rewind_cuts(log, 19, pc.asked_line('r1', 19))[0], False)

    def test_with_no_stop_every_ground_of_the_first_instance_that_has_one(self):
        """prewindf: the ground needs no end line."""
        log = self.rewound_log('f1 accepted')
        self.assertEqual(pc.rewind_cuts(log, 19), (False, [(20, 31, 43, 4000), (21, 32, 43, 5000), (22, 33, 43, 7000)]))
        self.assertEqual(pc.rewind_cuts([{'pid': '1', 'lines': []}] + log, 19)[1][0], (20, 31, 43, 4000))
        self.assertEqual(pc.rewind_cuts(log, 26), (False, []))

    def test_the_cuts_since_the_import_up_to_the_withdrawal(self):
        """prewindc's premise (#141's review, S1): cuts counted after C,
        on lines after the import's mark, before the withdrawal's line."""
        log = [{'pid': '31', 'lines': [log_line('cut', 'itself', '17', '43', 1),
                                       log_line('cut', 'itself', '18', '44', 2),
                                       log_line('cut', 'itself', '19', '45', 3),
                                       log_line('cut', 'itself', '20', '46', 4),
                                       log_line('publish', '-', '-', 'c1 withdrawn', 5, op='withdraw'),
                                       log_line('cut', 'itself', '21', '47', 6)]}]
        stop = pc.withdraw_line('c1')
        self.assertEqual(pc.cuts_since(log, 17, 2500, stop), [(19, 45), (20, 46)])
        # counted at or before C, though after the mark: not one
        self.assertEqual(pc.cuts_since(log, 19, 2500, stop), [(20, 46)])
        self.assertEqual(pc.cuts_since(log, 20, 0, stop), [])
        # whatever the withdrawal answered; another name's is not c1's
        log[0]['lines'][4] = log_line('publish', '-', '-', 'c1 unknown', 5, op='withdraw')
        self.assertEqual(pc.cuts_since(log, 17, 2500, stop), [(19, 45), (20, 46)])
        for result, op in (('c12 withdrawn', 'withdraw'), ('c1 withdrawn', 'ended')):
            log[0]['lines'][4] = log_line('publish', '-', '-', result, 5, op=op)
            self.assertEqual(pc.cuts_since(log, 17, 2500, stop), [], (result, op))

    def test_an_end_after_the_ground(self):
        log = self.rewound_log('f1 accepted')
        log[0]['lines'].append(log_line('publish', '-', '-', 'f1 refused rewound', 9, op='ended'))
        self.assertEqual(pc.judge_ended(log, 'f1', 4000), [])
        self.assertEqual(len(pc.judge_ended(log, 'f1', 9000)), 1)
        log[0]['lines'].insert(7, log_line('publish', '-', '-', 'f1 expired', 7, op='ended'))
        self.assertEqual(pc.judge_ended(log, 'f1', 4000), ["f1's first end is 'f1 expired' (line 7)"])
        self.assertEqual(pc.judge_ended(self.rewound_log('f1 accepted'), 'f1', 4000),
                         ['the request log never ends f1'])

    def test_the_ask_s_deadline_from_the_agent_s_record(self):
        text = ('100\t200\tcuts\t0\tcuts attachment=a\n'
                '5000000000\t5000000100\tpublish --name f1 --attachment a --after 3 --expiry-s 900\t0\taccepted\n'
                '7000000000\t7000000100\tpublish --name f1 --attachment a --after 4\t0\taccepted\n')
        self.assertEqual(pc.ask_deadline(text, 'f1'), 905_000_000_000)
        self.assertEqual(pc.ask_deadline(text.split('\n', 2)[2], 'f1'), 607_000_000_000)
        self.assertIsNone(pc.ask_deadline(text, 'f12'))
        with self.assertRaises(RigError):
            pc.ask_deadline('1\t2\tpublish --name f1 --expiry-s x\t0\t\n', 'f1')

    def test_exact_counts(self):
        st = {'publish_withdrawn': '1', 'publish_pending': '0', 'publish_published': '0'}
        self.assertEqual(pc.exact_counts(st, pc.TW_STATUS), [])
        self.assertEqual(pc.exact_counts(dict(st, publish_pending='1'), pc.TW_STATUS),
                         ['publish_pending is 1, not 0'])
        self.assertEqual(pc.exact_counts({}, {'control_peer': 1}), ['control_peer is missing, not 1'])
        self.assertEqual(pc.exact_counts({'control_answered': '5'}, {'control_answered': 4}),
                         ['control_answered is 5, not 4'])



KSTAT_HEAD = 'txg      birth            state ndirty       nread        nwritten     reads    writes\n'


class Assist(unittest.TestCase):
    """passist (#144's assist, M2.T5's stage 0): its file, and the pace's
    figures."""

    def test_assist_tsv_reads_and_a_line_that_does_not_is_the_rig_s_error(self):
        rows = pc.read_assists('a1\t100\t200\t5000\t60\t61\t61\na2\t300\t400\t5001\t61\t61\t62\n')
        self.assertEqual(rows, [{'name': 'a1', 't0': 100, 't1': 200, 'value': 5000, 'before': 60, 'mid': 61,
                                 'after': 61},
                                {'name': 'a2', 't0': 300, 't1': 400, 'value': 5001, 'before': 61, 'mid': 61,
                                 'after': 62}])
        self.assertEqual(pc.read_assists(''), [])
        for bad in ('a1\t100\t200\t5000\t60\t61\n', 'a1\t100\t200\t5000\t60\t61\tx\n',
                    '\t100\t200\t5000\t60\t61\t61\n', 'a1\t100\t200\t5000\t60\t61\t61\t9\n'):
            with self.assertRaises(pc.RigError, msg=bad):
                pc.read_assists(bad)

    def test_the_span_of_a_name_s_requests(self):
        text = ('1000000000\t1100000000\tpublish --name a2 --after 7\t0\taccepted\n'
                '1200000000\t1300000000\tpublish-progress --name a1\t0\tpending\n'
                '5000000000\t6000000000\tpublish-progress --name a2\t0\tpending\n'
                '7000000000\t7100000000\tcuts\t0\tcuts x\n')
        self.assertEqual(pc.requests_span(text, 'a2'), 5.0)
        self.assertIsNone(pc.requests_span(text, 'a3'))

    def test_the_cut_lines_times(self):
        log = [{'pid': '31', 'lines': [log_line('cut', 'itself', '17', '43', 1),
                                       log_line('publish', '-', '-', 'c1 withdrawn', 2, op='withdraw'),
                                       log_line('cut', 'rewind', '18', '44', 3)]}]
        self.assertEqual(pc.cut_times(log), [(1000, 17, 43), (3000, 18, 44)])

    def test_the_pace(self):
        rows = [{'t0': 10 * 10**9, 't1': 11 * 10**9, 'before': 60, 'mid': 61, 'after': 61},
                {'t0': 25 * 10**9, 't1': 26 * 10**9, 'before': 61, 'mid': 61, 'after': 62},
                {'t0': 39 * 10**9, 't1': 40 * 10**9, 'before': 62, 'mid': 63, 'after': 64}]
        cuts = [(9 * 10**9, 1, 60), (10 * 10**9, 2, 61), (30 * 10**9, 3, 62), (40 * 10**9, 4, 64),
                (41 * 10**9, 5, 65)]
        # Groups 61 to 64 that wrote, and two between them that wrote nothing.
        txgs = KSTAT_HEAD + ''.join(f'{g} 1 C 0 0 {w} 0 0\n' for g, w in
                                    ((59, 4096), (60, 4096), (61, 4096), (62, 0), (63, 8192), (64, 4096), (65, 0)))
        p = pc.assist_pace(rows, cuts, {'uploaded': '3', 'upload_blocks': '100'},
                           {'uploaded': '9', 'upload_blocks': '160'}, 60.0, txgs)
        self.assertEqual(p, {'lacks': [], 'assists': 3, 'seconds': 30.0, 'assists_per_min': 6.0,
                             'groups': 3, 'groups_per_min': 6.0, 'empty': 1, 'cuts': 3, 'cuts_per_min': 6.0,
                             'set_wrote': 2, 'sync_wrote': 2,
                             'flow_s': 60.0, 'uploaded': 6, 'uploads_per_min': 6.0,
                             'blocks': 60, 'blocks_per_min': 60.0})
        # A status without a count is said, with no upload figures (F2).
        for before, after, lacks in (({}, {'uploaded': '9', 'upload_blocks': '1'},
                                      ['upload_blocks (before)', 'uploaded (before)']),
                                     ({'uploaded': '3', 'upload_blocks': '1'}, {'uploaded': 'x', 'upload_blocks': '1'},
                                      ['uploaded (after)'])):
            p = pc.assist_pace(rows, cuts, before, after, 60.0, txgs)
            self.assertEqual((p['lacks'], p['uploaded'], p['uploads_per_min'], p['blocks'], p['blocks_per_min']),
                             (lacks, None, None, None, None))
            self.assertEqual(p['groups'], 3)
        # No span of requests is the rig's.
        with self.assertRaises(pc.RigError):
            pc.assist_pace(rows, cuts, {'uploaded': '3', 'upload_blocks': '1'},
                           {'uploaded': '4', 'upload_blocks': '1'}, None, txgs)

    def test_accepted_tsv_reads_and_a_line_that_does_not_is_the_rig_s_error(self):
        m = pc.read_marks('a1\taccepted\t100\t50\t10.0\na1\tend\t900\t56\tdone\na2\taccepted\t950\t56\t10\n')
        self.assertEqual(m, {'a1': {'accepted': (100, 50, 10.0), 'end': (900, 56, 'done')},
                             'a2': {'accepted': (950, 56, 10.0)}})
        for bad in ('a1\taccepted\t100\t50\n', 'a1\tstarted\t100\t50\t10\n', 'a1\taccepted\tx\t50\t10\n',
                    'a1\taccepted\t100\t50\tten\n', 'a1\taccepted\t100\t50\t0\n', 'a1\tend\t100\t50\t\n',
                    '\taccepted\t100\t50\t10\n', 'a1\tend\t1\t5\tdone\na1\tend\t2\t5\tdone\n'):
            with self.assertRaises(pc.RigError, msg=bad):
                pc.read_marks(bad)

    def a1(self, g, marks, rows, wrote=range(40, 70)):
        txgs = KSTAT_HEAD + ''.join(f'{x} 1 C 0 0 {4096 if x in wrote else 0} 0 0\n' for x in range(40, 70))
        return pc.a1_premise(g, marks, [dict(zip(('before', 'mid', 'after'), r)) for r in rows], txgs)

    def test_a1_s_premise_rests_on_the_marks_the_assists_and_the_kstat(self):
        acc = (0, 50, 10.0)
        ok, why = self.a1(55, {'accepted': acc, 'end': (9, 56, 'done')}, [(50, 51, 52), (52, 53, 54), (54, 55, 56)])
        self.assertTrue(ok, why)
        self.assertIn('assist 3 took it across G', why)
        # The pool below G at the end: a `done` is the daemon's alone (the
        # pins judge it), a `pending` means the assists did not get there.
        ok, why = self.a1(55, {'accepted': acc, 'end': (9, 52, 'done')}, [(50, 51, 52)])
        self.assertTrue(ok, why)
        ok, why = self.a1(55, {'accepted': acc, 'end': (9, 50, 'refused')}, [])
        self.assertTrue(ok, why)
        for g, marks, rows, wrote, said in (
                (55, {'accepted': acc, 'end': (9, 54, 'pending')}, [(50, 51, 52), (52, 53, 54)], range(40, 70),
                 'never took the pool to G'),
                (50, {'accepted': acc, 'end': (9, 52, 'done')}, [(50, 51, 52)], range(40, 70),
                 'G was written before any assist'),
                (55, {'accepted': acc, 'end': (9, 56, 'done')}, [], range(40, 70), 'no assist took the pool across G'),
                # Assists that wrote and a group from G on that none wrote.
                (55, {'accepted': acc, 'end': (9, 58, 'done')}, [(50, 51, 52), (52, 54, 55), (56, 57, 58)],
                 range(40, 70), 'groups no assist wrote: 56'),
                # The end read past the last assist: a group after it.
                (55, {'accepted': acc, 'end': (9, 57, 'done')}, [(50, 51, 52), (52, 54, 56)], range(40, 70),
                 'groups no assist wrote: 57'),
                (55, {'accepted': acc}, [(50, 51, 56)], range(40, 70), 'no end mark')):
            with self.subTest(said=said):
                ok, why = self.a1(g, marks, rows, wrote)
                self.assertFalse(ok)
                self.assertIn(said, why)
        # A group the kstat says wrote nothing is no stray, however it lies.
        ok, why = self.a1(55, {'accepted': acc, 'end': (9, 58, 'done')}, [(50, 51, 52), (52, 54, 55), (56, 57, 58)],
                          [x for x in range(40, 70) if x != 56])
        self.assertTrue(ok, why)
        # Below G a group no assist wrote carries nothing (the hold's
        # history, which the txg timeout writes after the acceptance: the
        # first run at 9bac3dd, group 17 for G 20, accepted at 16; here
        # 30 groups on).
        ok, why = self.a1(50, {'accepted': (0, 46, 10.0), 'end': (9, 53, 'done')}, [(47, 48, 49), (49, 52, 53)])
        self.assertTrue(ok, why)
        ok, why = self.a1(55, {'accepted': acc, 'end': (9, 56, 'done')}, [(50, 51, 52), (53, 54, 56)])
        self.assertTrue(ok, why)
        # A kstat that does not reach back over a1's groups is the rig's.
        with self.assertRaises(pc.RigError):
            self.a1(55, {'accepted': (0, 30, 10.0), 'end': (9, 56, 'done')}, [(30, 51, 56)])

    def test_a1_s_premise_at_its_boundaries(self):
        """#145's next look, T2 (plants N13, N16, N19)."""
        acc = (0, 50, 10.0)
        # The pool's top is the newest of the end mark and the assists'
        # reads: an end mark below G after an assist that reached it.
        ok, why = self.a1(55, {'accepted': acc, 'end': (9, 54, 'pending')}, [(50, 52, 54), (54, 55, 56)])
        self.assertTrue(ok, why)
        self.assertIn('assist 2 took it across G', why)
        # A top at G itself is G reached: a `pending` there is no error.
        ok, why = self.a1(55, {'accepted': acc, 'end': (9, 55, 'pending')}, [(50, 52, 54), (54, 55, 55)])
        self.assertTrue(ok, why)
        # An assist that starts at G did not take the pool across it.
        ok, why = self.a1(55, {'accepted': acc, 'end': (9, 57, 'done')}, [(50, 52, 54), (55, 56, 57)])
        self.assertFalse(ok, why)
        self.assertIn('no assist took the pool across G', why)

    def test_the_decided_pace(self):
        """Floors are the premise's verdict; a gap over 3 times its decided
        value is only observed (the lead's answer to #145's next look, S1),
        and the burst's pause runs from the end of the one before (S2)."""
        s = 10**9

        def rows(*t0, took=0.02):
            return [{'name': 'a2', 't0': int(t * s), 't1': int((t + took) * s)} for t in t0]
        ok = rows(10.0, 11.1, 12.2, 22.3, 32.4)
        self.assertEqual(pc.pace_faults(ok, 0, 10.0), ([], []))
        self.assertEqual(pc.pace_faults(ok, 0, 10.0, (int(47.0 * s), 60, 'pending')), ([], []))
        self.assertEqual(pc.pace_faults(rows(), 0, 10.0), ([], []))
        # The floors: before A; a pause under 1 s in the burst; a round
        # past it under 0.95 A; and for a shorter A, the same rules.
        for t0, said in (((9.9, 11.0), 'first assist 9.9 s'),
                         ((10.0, 10.9), 'assist 2 0.88 s after the end of the one before, in the burst'),
                         ((10.0, 11.1, 12.2, 13.3), 'assist 4 1.1 s'), ((10.0, 11.1, 12.2, 21.6), 'assist 4 9.4 s')):
            with self.subTest(t0=t0):
                bad, slow = pc.pace_faults(rows(*t0), 0, 10.0)
                self.assertEqual((len(bad), slow), (1, []), bad)
                self.assertIn(said, bad[0])
        self.assertEqual(pc.pace_faults(rows(4.0, 5.0, 6.0, 10.0, 14.0, took=0.5), 0, 4.0), ([], []))
        self.assertTrue(pc.pace_faults(rows(4.0, 5.0, 6.0, 7.0), 0, 4.0)[0])
        # The burst's pause from the end of the one before: a sync of
        # 4.5 s and a pause of 1 s keep it.
        self.assertEqual(pc.pace_faults(rows(10.0, 15.5, 21.0, took=4.5), 0, 10.0), ([], []))
        # Slow, observed and no fault: each gap over 3 times its value,
        # and a publish pending long after its last assist, or after its
        # acceptance with none.
        for t0, end, said in (((30.1, 31.2), None, 'first assist 30.10 s after its acceptance'),
                              ((10.0, 13.1), None, 'assist 2 3.08 s after the end of the one before, in the burst'),
                              ((10.0, 11.1, 12.2, 42.3), None, 'assist 4 30.10 s after the one before'),
                              ((10.0, 11.1, 12.2), (int(42.4 * s), 60, 'pending'), 'ended pending 30.18 s after its last'),
                              ((), (int(30.1 * s), 60, 'pending'), 'ended pending 30.10 s after its acceptance, with no')):
            with self.subTest(t0=t0, end=end):
                bad, slow = pc.pace_faults(rows(*t0), 0, 10.0, end)
                self.assertEqual((bad, len(slow)), ([], 1), slow)
                self.assertIn(said, slow[0])
        # Edges: 3 times exactly is not over; an end other than pending is
        # not read.
        self.assertEqual(pc.pace_faults(rows(30.0, 33.02, 36.04, 66.04), 0, 10.0,
                                        (int(96.06 * s), 60, 'pending')), ([], []))
        self.assertEqual(pc.pace_faults(rows(10.0), 0, 10.0, (int(99 * s), 60, 'done')), ([], []))
        # Just over 3 times prints as over it (#145's third look, N1).
        bad, slow = pc.pace_faults(rows(10.0, 11.1, 12.2, 42.22), 0, 10.0)
        self.assertEqual(bad, [])
        self.assertIn('assist 4 30.02 s after the one before', slow[0])

    def test_a_spaced_gap_between_0_95_a_and_a(self):
        """#145's third look, T3: the spaced floor is 0.95 A, not A (plant
        F9). A spaced gap of 9.6 s at A = 10 s, as replay F4 has, keeps the
        pace; one of 9.4 s does not."""
        s = 10**9

        def rows(*t0):
            return [{'name': 'a2', 't0': int(t * s), 't1': int((t + 0.02) * s)} for t in t0]
        self.assertEqual(pc.pace_faults(rows(10.0, 11.1, 12.2, 21.8), 0, 10.0), ([], []))
        self.assertTrue(pc.pace_faults(rows(10.0, 11.1, 12.2, 21.6), 0, 10.0)[0])

    def test_the_burst_s_pause_does_not_grow_past_one_second(self):
        """#145's third look, S5: neither agent's pause grows with A, so at
        A over ASSIST_AFTER the burst's floor stays 1 s (replay V8b: the
        stand-in's pace at A = 20 s, a pause of 1.1 s); a shorter A still
        scales it down, for the fixtures' clock."""
        s = 10**9

        def rows(*t0, took=0.02):
            return [{'name': 'a2', 't0': int(t * s), 't1': int((t + took) * s)} for t in t0]
        self.assertEqual(pc.pace_faults(rows(20.0, 21.12, 22.24, 42.3), 0, 20.0), ([], []))
        bad, _ = pc.pace_faults(rows(20.0, 20.9), 0, 20.0)
        self.assertIn('before the pause of 1 s', bad[0])
        bad, _ = pc.pace_faults(rows(5.0, 5.4), 0, 5.0)
        self.assertIn('before the pause of 0.5 s', bad[0])
        self.assertEqual(pc.pace_faults(rows(5.0, 5.6), 0, 5.0), ([], []))

    def test_no_assist_names_its_publish(self):
        """#145's third look, N1: a publish with no assist that ended
        pending is named."""
        s = 10**9
        _, slow = pc.pace_faults([], 0, 10.0, (int(31 * s), 60, 'pending'), 'a1')
        self.assertIn('a1 ended pending 31.00 s after its acceptance', slow[0])

    def test_a1_s_slow_gaps_are_kept_beside_a2_s(self):
        """#145's third look, T5 (plant F19: a2's slow gaps replaced
        a1's)."""
        s = 10**9
        rows = [{'name': 'a1', 't0': int(40 * s), 't1': int(40.1 * s)},
                {'name': 'a2', 't0': int(110 * s), 't1': int(110.1 * s)}]
        marks = {'a1': {'accepted': (0, 50, 10.0)}, 'a2': {'accepted': (int(100 * s), 60, 10.0)}}
        faults, slow = pc.assists_paced(rows, marks)
        self.assertEqual(faults, [('a1', []), ('a2', [])])
        self.assertEqual(len(slow), 1)
        self.assertIn("a1's first assist 40.00 s", slow[0])
        rows[1]['t0'], rows[1]['t1'] = int(150 * s), int(150.1 * s)
        faults, slow = pc.assists_paced(rows, marks)
        self.assertEqual([x[:9] for x in slow], ["a1's firs", "a2's firs"])
        # A publish never accepted is not judged.
        self.assertEqual(pc.assists_paced(rows, {'a2': marks['a2']})[0], [('a2', [])])

    def test_the_kstat_s_groups_that_wrote_and_those_that_did_not(self):
        txgs = KSTAT_HEAD + '41 1 C 0 0 4096 0 0\n42 1 C 0 0 0 0 0\n43 1 C 0 0 512 0 0\n44 1 S 0 0 0 0 0\n'
        self.assertEqual(pc.kstat_groups(txgs, 40, 43), (2, 1))
        self.assertEqual(pc.kstat_groups(txgs, 41, 42), (0, 1))
        # A history that does not reach back, or forward, over the range,
        # or a group still syncing, or an nwritten that is no number.
        for lo, hi, text in ((39, 43, txgs), (41, 44, txgs), (40, 43, txgs.replace('42 1 C 0 0 0', '42 1 C 0 0 x'))):
            with self.assertRaises(pc.RigError, msg=(lo, hi)):
                pc.kstat_groups(text, lo, hi)


def data_of(k):
    """Block K's 4 KiB as a trim course's fixture writes it."""
    return hashlib.sha256(f'block {k}'.encode()).digest() * 128


def hash_of(k):
    """Its hash, as the request log's `applied` line gives it."""
    return hashlib.sha256(data_of(k)).digest()[:8].hex()


def root_at(group):
    """The byte of ub_of(GROUP)'s root block."""
    return (4 << 20) + group * 4096


def ub_of(group):
    """The uberblock of GROUP, 4 KiB, its root one block at root_at(GROUP)."""
    rootbp = [8, (root_at(group) - (4 << 20)) // 512] + [0] * 4 + [7 << 16] + [0] * 9
    b = struct.pack('<5Q16Q', 0x00bab10c, 5000, group, 1, 1000 + group, *rootbp)
    return b + bytes(4096 - len(b))


# The four rings of the 1 MiB device that the fixtures are of, as an
# import reads them.
RINGS = [('r', (k * 256 + 128) << 10, 128 << 10) for k in range(4)]


def import_of(group):
    """The reads of an import that opens GROUP's state (events)."""
    return RINGS + [('r', root_at(group), 4096)]


def trim_log(events, pid='100'):
    """A trim course's request log and marks -> (requests.tsv, marks.tsv).

    events, in order: ('w', BLOCK, N) N blocks of data_of written from
    BLOCK; ('z', BLOCK, N) a write-zeroes; ('t', BYTE, BYTES) a discard;
    ('c', NUMBER, GROUP[, False]) a flush and the cut counted at its
    barrier (False: it opens only as a rewind); ('m', NAME) the rig's
    mark; ('u', GROUP) an uberblock written (ub_of) to its slot of the
    first label's ring; ('r', BYTE, BYTES) a read."""
    log, marks, ns, tag = [f'1000\t{pid}\tstart\t0\t-\t-\t-\t64'], [], 1000, 0

    def line(*f):
        nonlocal ns
        ns += 10
        log.append('\t'.join([str(ns), pid] + [str(x) for x in f]))
    for ev in events:
        tag = (tag + 1) % 64
        if ev[0] == 'm':
            ns += 10
            marks.append(f'{ns}\t{ev[1]}')
        elif ev[0] == 'w':
            sec, n = ev[1] * 8, ev[2] * 8
            line('recv', tag, 'write', sec, n, '-')
            line('applied', tag, 'write', sec, n, n * 512, ','.join(hash_of(k) for k in range(ev[1], ev[1] + ev[2])))
        elif ev[0] == 'z':
            line('recv', tag, 'write_zeroes', ev[1] * 8, ev[2] * 8, '-')
            line('commit', tag, 'write_zeroes', ev[1] * 8, ev[2] * 8, ev[2] * 4096)
        elif ev[0] == 't':
            line('recv', tag, 'discard', ev[1] // 512, ev[2] // 512, '-')
        elif ev[0] == 'u':
            sec, b = ((128 << 10) + ev[1] % 32 * 4096) // 512, ub_of(ev[1])
            line('recv', tag, 'write', sec, 8, '-')
            line('label', tag, 'write', sec, 8, b.hex())
            line('applied', tag, 'write', sec, 8, 4096, hashlib.sha256(b).digest()[:8].hex())
        elif ev[0] == 'r':
            line('recv', tag, 'read', ev[1] // 512, ev[2] // 512, '-')
        elif ev[0] == 'c':
            line('recv', tag, 'flush', 0, 0, '-')
            line('barrier', tag, 'flush', '-', '-', '-')
            line('cut', tag, 'flush', 'itself' if len(ev) < 4 or ev[3] else 'rewind', ev[1], ev[2])
    return ''.join(ln + '\n' for ln in log), ''.join(ln + '\n' for ln in marks)


def trim_records(events):
    log, marks = trim_log(events)
    return cut_daemon_check.records_of(cut_daemon_check.log_lines(cut_daemon_check.parse_log(log)),
                                       cut_daemon_check.read_marks(marks))


# Phase a as the daemon as built leaves it: blocks 100 to 103 written
# with the files, cut 2; freed and trimmed, cut 4 after the trim; the
# rewind, whose import writes cut 5, which opens only as one, and cut 6,
# past the top; cut 7 is q1's.
PHASE_A = [('c', 1, 10), ('m', 'a-begin'), ('w', 100, 4), ('c', 2, 11), ('m', 'a-end'), ('m', 'a-freed'),
           ('c', 3, 12), ('t', 100 * 4096, 4 * 4096), ('m', 'a-trimmed'), ('c', 4, 13), ('m', 'a-rewind'),
           ('c', 5, 11, False), ('c', 6, 14), ('m', 'session-2-ready'), ('c', 7, 15)]


class Trim(unittest.TestCase):
    """The trim courses' judges (M4.T0): each pin and premise, and a
    planted fault that each must catch."""

    def test_the_case_is_the_files_blocks_trimmed_and_left_alone(self):
        records, dcuts = trim_records(PHASE_A)
        blocks, trims, cut = pc.trim_case(records, dcuts, 'a', 7)
        self.assertEqual(blocks, {k: hash_of(k) for k in range(100, 104)})
        self.assertEqual(set(trims), set(blocks))
        self.assertEqual(cut['number'], '7')

    def test_a_block_written_again_is_not_the_case_s(self):
        """Plant: a case that kept a block written after the files (its
        content is then not the files')."""
        ev = PHASE_A[:9] + [('w', 101, 1)] + PHASE_A[9:]
        blocks, _, _ = pc.trim_case(*trim_records(ev), 'a', 7)
        self.assertEqual(sorted(blocks), [100, 102, 103])
        # Written after the rewind, before the published cut, as well.
        ev = PHASE_A[:12] + [('w', 102, 1)] + PHASE_A[12:]
        self.assertEqual(sorted(pc.trim_case(*trim_records(ev), 'a', 7)[0]), [100, 101, 103])
        # After the published cut it changes nothing node B reads.
        ev = PHASE_A + [('w', 102, 1)]
        self.assertEqual(sorted(pc.trim_case(*trim_records(ev), 'a', 7)[0]), [100, 101, 102, 103])

    def test_a_discard_after_the_rewind_is_not_the_case_s(self):
        """A block the rewound pool discards may read as a hole."""
        ev = PHASE_A[:12] + [('t', 103 * 4096, 4096)] + PHASE_A[12:]
        self.assertEqual(sorted(pc.trim_case(*trim_records(ev), 'a', 7)[0]), [100, 101, 102])
        # Part of a block too.
        ev = PHASE_A[:12] + [('t', 103 * 4096 + 512, 512)] + PHASE_A[12:]
        self.assertEqual(sorted(pc.trim_case(*trim_records(ev), 'a', 7)[0]), [100, 101, 102])

    def test_only_whole_blocks_trimmed_before_the_rewind(self):
        ev = [e if e[0] != 't' else ('t', 100 * 4096 + 512, 4 * 4096 - 512) for e in PHASE_A]
        self.assertEqual(sorted(pc.trim_case(*trim_records(ev), 'a', 7)[0]), [101, 102, 103])
        # A trim of the files' blocks before they were written, or not at all.
        ev = [e for e in PHASE_A if e[0] != 't']
        self.assertEqual(pc.trim_case(*trim_records(ev), 'a', 7)[0], {})

    def test_zeros_and_write_zeroes_are_not_the_case_s(self):
        """A block of zeros reads alike as a hole: no case."""
        ev = PHASE_A[:3] + [('z', 102, 1)] + PHASE_A[3:]
        self.assertEqual(sorted(pc.trim_case(*trim_records(ev), 'a', 7)[0]), [100, 101, 103])
        records, dcuts = trim_records(PHASE_A)
        for r in records:
            if r.get('hashes'):
                r['hashes'][1] = pc.ZERO_BLOCK
                r['hashes'][2] = None       # covered in part
        self.assertEqual(sorted(pc.trim_case(records, dcuts, 'a', 7)[0]), [100, 103])

    def test_a_cut_not_counted_after_the_rewind_is_none(self):
        records, dcuts = trim_records(PHASE_A)
        blocks, _, cut = pc.trim_case(records, dcuts, 'a', 3)
        self.assertIsNone(cut)
        self.assertEqual(len(blocks), 4)
        self.assertEqual(pc.judge_trimmed(blocks, {k: hash_of(k) for k in blocks}, cut),
                         ['the published cut was not counted after the rewind'])

    def test_marks_missing_or_out_of_order_are_the_rig_s_error(self):
        with self.assertRaises(RigError):
            pc.trim_case(*trim_records([e for e in PHASE_A if e != ('m', 'a-end')]), 'a', 7)
        with self.assertRaises(RigError):
            pc.trim_case(*trim_records(PHASE_A), 'b', 7)
        ev = [('m', 'a-end') if e == ('m', 'a-begin') else ('m', 'a-begin') if e == ('m', 'a-end') else e
              for e in PHASE_A]
        with self.assertRaises(RigError):
            pc.trim_case(*trim_records(ev), 'a', 7)

    def test_trimmed_as_written(self):
        """Plant: the image's block a hole (rewind-keeps-d,
        rewind-not-whole)."""
        want = {k: hash_of(k) for k in range(100, 104)}
        self.assertEqual(pc.judge_trimmed(want, dict(want), {'number': '7'}), [])
        got = {**want, 101: pc.ZERO_BLOCK}
        bad = pc.judge_trimmed(want, got, {'number': '7'})
        self.assertEqual(len(bad), 1)
        self.assertIn('1 of 4 blocks are not as written (1 of them zeros, a hole)', bad[0])
        self.assertIn('block 101 (byte 413696)', bad[0])
        got = {**want, 103: hash_of(9)}
        self.assertIn('(0 of them zeros, a hole)', pc.judge_trimmed(want, got, {'number': '7'})[0])
        self.assertEqual(pc.judge_trimmed(want, None, {'number': '7'}), ['node B fetched no image of the snapshot'])

    def test_the_image_s_hashes(self):
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, 'img')
            with open(p, 'wb') as f:
                f.seek(3 * 4096)
                f.write(data_of(3))
            self.assertEqual(pc.image_hashes(p, [3, 1, 9]), {3: hash_of(3), 1: pc.ZERO_BLOCK, 9: pc.ZERO_BLOCK})
            self.assertIsNone(pc.image_hashes(os.path.join(d, 'none'), [3]))

    def test_the_hole_committed_before_the_rewind(self):
        """Plant: node B's row before the export still on a cut before
        the trim's."""
        records, dcuts = trim_records(PHASE_A)
        _, trims, _ = pc.trim_case(records, dcuts, 'a', 7)
        rewind = next(r['i'] for r in records if r.get('mark') == 'a-rewind')
        last = max(trims.values())
        self.assertEqual(pc.hole_committed(dcuts, last, rewind, (S, 4, 13)), [])
        self.assertEqual(pc.hole_committed(dcuts, last, rewind, (S, 5, 11)), [])
        self.assertIn('not the trim\'s cut 4', pc.hole_committed(dcuts, last, rewind, (S, 3, 12))[0])
        self.assertEqual(pc.hole_committed(dcuts, last, rewind, None), ["node B's row named no cut before the export"])
        # The trim's first cut after the rewind: nothing before it held the hole.
        ev = [e for e in PHASE_A if e != ('c', 4, 13)]
        records, dcuts = trim_records(ev)
        _, trims, _ = pc.trim_case(records, dcuts, 'a', 7)
        rewind = next(r['i'] for r in records if r.get('mark') == 'a-rewind')
        self.assertIn('was counted after the rewind', pc.hole_committed(dcuts, max(trims.values()), rewind,
                                                                         (S, 5, 11))[0])
        self.assertEqual(pc.hole_committed(dcuts[:3], max(trims.values()), rewind, (S, 3, 12)),
                         ['no cut was counted after the trim'])

    def test_no_abandoned_group_passed_over(self):
        """Plant: the new history steps over a group the rewind
        abandoned, once the import returned: its cut is whole again."""
        def over(*groups, t=9, number=None):
            ev = PHASE_A[:11] + [('c', 5, 11, False), ('c', 6, 13, False), ('m', 'session-2-ready')]
            ev += [('c', 7 + k, g, g > 13) for k, g in enumerate(groups)]
            records, dcuts = trim_records(ev)
            at = {r['mark']: r['i'] for r in records if 'mark' in r['flags']}
            return pc.passed_over(dcuts, t, at['a-rewind'], at['session-2-ready'], number or 6 + len(groups))
        # The import went over 12 itself; then 14 and on, above the top 13.
        self.assertEqual(over(14, 17, 20), [])
        # A `-T` back below the top, as phase b's second: each group in turn.
        self.assertEqual(over(10, 11, 12, 13, 14), [])
        self.assertEqual(over(10, 12, 13, 14), ['cut 8 of group 12, after group 10, passed over 11 of the abandoned '
                                                'history: it is whole again'])
        self.assertIn('passed over 12, 13', over(11, 14)[0])
        # Not above T: no group of the abandoned history.
        self.assertEqual(over(10, 12, 13, 14, t=11), [])
        # After the published cut it changes nothing node B reads.
        self.assertEqual(over(10, 11, 14, number=8), [])
        self.assertEqual(len(over(10, 11, 14, number=9)), 1)

    def test_a_block_discarded_again_keeps_its_first_discard(self):
        """autotrim can discard a block twice: the hole committed after the
        first discard stays in the chain (plant: the last discard taken,
        which a later trim of the same blocks moves past the row)."""
        ev = PHASE_A[:10] + [('t', 100 * 4096, 4 * 4096)] + PHASE_A[10:]
        records, dcuts = trim_records(ev)
        blocks, trims, _ = pc.trim_case(records, dcuts, 'a', 7)
        self.assertEqual(sorted(blocks), [100, 101, 102, 103])
        rewind = next(r['i'] for r in records if r.get('mark') == 'a-rewind')
        self.assertEqual(pc.hole_committed(dcuts, max(trims.values()), rewind, (S, 4, 13)), [])

    def test_the_discards_held_through_the_rewind(self):
        """Plants: a commit during the stall; no cut held; the trim
        before the store stopped."""
        st = {'uploaded': '5', 'cuts_held': '3'}
        self.assertEqual(pc.stall_held(st, st, st, 10, 20), [])
        self.assertIn('uploaded at the stop, the export and the abandoned top: 5, 5, 6',
                      pc.stall_held(st, st, dict(st, uploaded='6'), 10, 20)[0])
        self.assertIn('none', pc.stall_held({}, st, st, 10, 20)[0])
        self.assertEqual(pc.stall_held(st, dict(st, cuts_held='0'), st, 10, 20), ['cuts held at the export: 0'])
        self.assertEqual(pc.stall_held(st, st, st, 30, 20), ['a discard of the case before the store stopped'])
        self.assertEqual(pc.stall_held(st, st, st, None, 20), ['a discard of the case before the store stopped'])

    def test_a_whole_cut_after_the_rewind(self):
        """Plant: no whole cut uploaded after the rewind
        (rewind-not-whole)."""
        self.assertEqual(pc.judge_whole({'uploaded_whole': '1'}, {'uploaded_whole': '2'}), [])
        self.assertIn('no whole cut', pc.judge_whole({'uploaded_whole': '1'}, {'uploaded_whole': '1'})[0])
        with self.assertRaises(RigError):
            pc.judge_whole({}, {'uploaded_whole': '2'})

    def test_node_b_s_catch_of_a_control(self):
        seen = nodeb_check.Seen()
        for st in nodeb_check.STAGES:
            seen.put(st, True, '')
        self.assertEqual(pc.nodeb_control(seen), 'SAME')
        seen.put('copies', False, 'checksum errors')
        self.assertEqual(pc.nodeb_control(seen), 'CAUGHT')
        seen.put('snapshot', False, 'no snapshot')
        self.assertEqual(pc.nodeb_control(seen), 'CAUGHT_AT_SNAPSHOT')

    def test_planted_is_the_daemon_s_own_line(self):
        root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
        with open(os.path.join(root, 'bins', 'skyzfsd', 'src', 'serve.rs')) as f:
            src = f.read()
        self.assertIn('"skyzfsd: test hook --plant {name}: planted, the store breaks this rule on purpose\\n"', src)
        with open(os.path.join(root, 'bins', 'skyzfsd', 'src', 'cli.rs')) as f:
            cli = f.read()
        for plant, _ in pc.TRIM_CONTROLS.values():
            self.assertIn(f'=> "{plant}",', cli)
        text = ('skyzfsd: test hook --plant rewind-keeps-d: planted, the store breaks this rule on purpose\n'
                'skyzfsd: test hook --plant x: not planted\n')
        self.assertEqual(pc.PLANTED.findall(text), ['rewind-keeps-d'])

    def test_the_labels_uberblock_groups(self):
        """zdb -lu's `txg = N` of each uberblock (dump_uberblock, the same
        in zdb 2.2.2 and 2.4.1), not the label's config `txg: N`."""
        self.assertEqual(pc.label_txgs(zdb_labels(9, 12, 40, config=41)), [9, 12, 40])
        self.assertEqual(pc.label_txgs('failed to unpack label 0\n'), [])

    def test_the_import_at_t_needs_t_s_uberblock(self):
        """-T T loads the best uberblock at or below T, whatever is there
        (vdev_uberblock_load_done skips ub_txg > spa_load_max_txg): T's
        own only while its slot holds it."""
        self.assertEqual(pc.landed_at(zdb_labels(8, 9, 12, 40), 9), [])
        self.assertEqual(pc.landed_at(zdb_labels(8, 12, 41, config=9), 9),
                         ['no uberblock of group 9 among the 3 in the labels before the import (groups 8 to 41): '
                          '-T 9 loads the best one below it'])
        self.assertEqual(pc.landed_at('', 9), ['zdb -lu read nothing before the import'])
        self.assertEqual(pc.landed_at('no label\n', 9), ['no uberblock in the labels before the import: no label'])


class ImportReads(unittest.TestCase):
    """import_reads.py: what each import read, from the request log."""

    def kinds(self, *events, dev=1 << 20):
        log, _ = trim_log([e for ev in events for e in (ev if isinstance(ev, list) else [ev])])
        lines = [ln for inst in cut_daemon_check.parse_log(log) for ln in inst['lines']]
        return [(kind, group) for _, kind, group, _, _ in import_reads.passes(lines, dev)]

    def test_what_the_first_read_after_a_pass_says(self):
        u = [('u', 10), ('u', 11)]
        self.assertEqual(self.kinds(u, import_of(11)), [('newest', 11)])
        self.assertEqual(self.kinds(u, import_of(10)), [('older', 10)])
        self.assertEqual(self.kinds(u, import_of(9)), [('other', None)])
        # Each pass by itself: a listing, then an import that goes back.
        self.assertEqual(self.kinds(u, import_of(11), import_of(10)), [('newest', 11), ('older', 10)])
        # Only the first read counts, and a state written later is the newest.
        self.assertEqual(self.kinds(u, import_of(10), ('r', root_at(11), 4096), ('u', 12), import_of(12),
                                    import_of(11)), [('older', 10), ('newest', 12), ('older', 11)])

    def test_what_is_no_import(self):
        u = [('u', 10), ('u', 11)]
        self.assertEqual(self.kinds(u, RINGS), [])
        self.assertEqual(self.kinds(u, RINGS[:3], ('r', root_at(10), 4096)), [])
        self.assertEqual(self.kinds(u, RINGS, ('w', 2000, 1), ('r', root_at(10), 4096)), [])
        self.assertEqual(self.kinds(u, RINGS, ('z', 2000, 1), ('r', root_at(10), 4096)), [])
        # A read or a write of a label is not outside one, and a discard says nothing.
        self.assertEqual(self.kinds(u, RINGS, ('r', 0, 4096), ('u', 12), ('t', 2000 * 4096, 4096),
                                    ('r', root_at(11), 4096)), [('older', 11)])

    def test_only_a_whole_copy_is_a_root(self):
        u = [('u', 10), ('u', 11)]
        for off, n in ((root_at(11), 8192), (root_at(11) + 512, 512), (root_at(10), 8192)):
            self.assertEqual(self.kinds(u, RINGS, ('r', off, n)), [('other', None)], (off, n))
        # A gang block's copy, and one with no address, are none.
        self.assertEqual(import_reads.root_copies([8, 5 | 1 << 63, 0, 5, 8, 7] + [15 << 16] + [0] * 9),
                         {((4 << 20) + 7 * 512, 8192)})

    def test_between_the_pairs_of_labels_is_outside(self):
        """On a larger device, whose last labels lie at its end."""
        dev, u = 64 << 20, [('u', 10)]
        rings = [('r', lo + (128 << 10), 128 << 10) for lo in (0, 256 << 10, dev - (512 << 10), dev - (256 << 10))]
        self.assertEqual(self.kinds(u, rings, ('r', root_at(10), 4096), dev=dev), [('newest', 10)])
        self.assertEqual(self.kinds(u, rings, ('r', 512 << 10, 4096), dev=dev), [('other', None)])
        self.assertEqual(self.kinds(u, rings, ('r', dev - (512 << 10), 4096), dev=dev), [])


class Back(unittest.TestCase):
    """The courses that go back by one group: their judges."""

    def test_the_count_must_grow(self):
        key = pc.BACK_KEY
        self.assertEqual(pc.counted_back({key: '1'}, {key: '2'}), [])
        self.assertIn('1 before the import and 1 after', pc.counted_back({key: '1'}, {key: '1'})[0])
        for b, a in (({}, {key: '1'}), ({key: '1'}, {})):
            with self.assertRaises(RigError):
                pc.counted_back(b, a)

    def test_the_first_cut_after_the_import(self):
        log, marks = trim_log([('c', 1, 10), ('c', 2, 12), ('m', 'x'), ('c', 3, 11), ('c', 4, 13)])
        since = cut_daemon_check.read_marks(marks)[0][0]
        inst = cut_daemon_check.parse_log(log)
        self.assertEqual(pc.first_cut_after(inst, since), (3, 11, 12))
        self.assertEqual(pc.first_cut_after(inst, 0), (1, 10, None))
        self.assertIsNone(pc.first_cut_after(inst, 10 ** 9))


def zdb_labels(*txgs, config=50):
    """zdb -lu's output for one label with an uberblock of each group."""
    out = ['-' * 36, 'LABEL 0', '-' * 36, '    version: 5000', "    name: 'skzcut'", f'    txg: {config}']
    for k, t in enumerate(txgs):
        out += [f'    Uberblock[{t % 32}]', '\tmagic = 0000000000bab10c', '\tversion = 5000', f'\ttxg = {t}',
                '\tguid_sum = 1', '        labels = 0 1 2 3 ']
    return '\n'.join(out) + '\n'


if __name__ == '__main__':
    unittest.main()
