#!/usr/bin/env python3
"""The sweep rig's judge (sweep_check.py), with no kernel and no store:
its rules one by one, and its `judge` end to end on a recording made of
files as a right daemon's S0 course leaves them, each test changing one
thing. A right recording ends 0; a pin that fails ends 1, and so does a
control that misses; a premise that does not hold, or anything the rig
cannot read, ends 2. Each rule is shown to fail on the wrong behaviour,
and each control to catch a judge with that rule broken.
"""
import contextlib
import io
import os
import shutil
import sys
import tempfile
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import sweep_check as sc  # noqa: E402

P = f"skynbd/v1/{'a' * 32}/"
REFS = f'{P}refs'
S = 10**9
SERVE2 = 1000 * S
ASK = SERVE2 + 60 * S
REF_MS = 1_800_000_000_000
HEAD = f"{'c' * 64}\t9"


def req(seq, begin, end, method, key, outcome='ok', status='200'):
    return f'{seq}\t{begin}\t{end}\t{method}\t{key}\t10\t10\t10\t{status}\t{outcome}\t-\t-'


def e1_lines():
    """Instance 1: the superblock, four cuts (segment, node, commit each),
    refs; instance 2: refs alone before the ask; the sweep's DELETEs."""
    ls, n, t = [], 0, 100 * S
    for key in (f'{P}sb/0', REFS):
        n += 1
        ls.append(req(n, t, t + 1, 'PUT', key))
    for c in range(1, 5):
        for kind in ('seg', 'node', 'commit'):
            n += 1
            t += S
            ls.append(req(n, t, t + 1000, 'PUT', f'{P}{kind}/{kind}{c}'))
        n += 1
        ls.append(req(n, t + 2000, t + 3000, 'PUT', REFS))
    for t2 in range(SERVE2 + S, ASK, 10 * S):
        n += 1
        ls.append(req(n, t2, t2 + 1, 'PUT', REFS))
        n += 1
        ls.append(req(n, t2 + 2, t2 + 3, 'GET', REFS))
    for c in (1, 2):
        for kind in ('commit', 'node', 'seg'):
            n += 1
            ls.append(req(n, ASK + 2 * S, ASK + 2 * S + 5, 'DELETE', f'{P}{kind}/{kind}{c}', status='204'))
    return ls


def objects(keys, ref_ms=REF_MS, age_ms=600_000):
    return ''.join(f'obj\t{k}\t10\t{ref_ms - age_ms}\n' for k in keys)


LEFT = [f'{P}sb/0'] + [f'{P}{kind}/{kind}{c}' for c in (3, 4) for kind in ('commit', 'node', 'seg')]


def status(**kw):
    st = {'sweep_sweeping': '1', 'sweeps': '1', 'sweeps_done': '1', 'sweeps_given_up': '0', 'sweeps_refused': '0',
          'sweeps_failed': '0', 'sweep_last_why': 'forced', 'sweep_last_ended': 'done',
          'sweep_last_reference_ms': str(REF_MS), 'sweep_last_deleted_manifest': '0',
          'sweep_last_deleted_commit': '2', 'sweep_last_deleted_node': '2', 'sweep_last_deleted_seg': '2',
          'publish_pending': '0'}
    st.update(kw)
    return ''.join(f'{k} {v}\n' for k, v in st.items())


def right_run(d):
    """The files of a right S0 run in D."""
    files = {
        'prefix.txt': P + '\n',
        'proxy/put-log.tsv': '\n'.join(e1_lines()) + '\ntotal\t1\t2\t3\t4\n',
        'serve2-begin-ns.txt': f'{SERVE2}\n',
        'sweep-tries.tsv': f'1\t{ASK}\taccepted\tyes\n',
        'sweep-1-before.txt': status(sweeps='0', sweeps_done='0', sweep_last_why='none', sweep_last_ended='none'),
        'sweep-1-status.txt': status(),
        'sweep-1-objects.tsv': objects([REFS] + LEFT),
        'sweep-1-readers.txt': '',
        'objects-rest.tsv': objects([REFS] + LEFT),
        'fsck-exact.txt': 'fsck\tclean\n', 'fsck-exact.rc': '0\n',
        'fsck.txt': 'fsck\tclean\n', 'fsck.rc': '0\n',
        'rows-reader-rest.txt': '',
        'row-after-sweep.txt': f'head\t{HEAD}\nrow\tcut\t4\t40\n',
        'row-rest.txt': f'head\t{HEAD}\nrow\tcut\t4\t40\n',
        'stop-1.txt': '0\n', 'stop-2.txt': '0\n',
        'planted-key.txt': f'{P}rig/planted-extra\n', 'planted-put.rc': '0\n', 'planted-put.txt': '',
        'fsck-exact-planted.txt': f'extra\t{P}rig/planted-extra\nfsck\tmissing\t0\textra\t1\n',
        'fsck-exact-planted.rc': '1\n',
    }
    for fn, text in files.items():
        p = os.path.join(d, fn)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, 'w') as f:
            f.write(text)


class Run(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.mkdtemp()
        right_run(self.d)

    def tearDown(self):
        shutil.rmtree(self.d)

    def write(self, fn, text):
        with open(os.path.join(self.d, fn), 'w') as f:
            f.write(text)

    def append(self, fn, text):
        with open(os.path.join(self.d, fn), 'a') as f:
            f.write(text)

    def judge(self):
        with contextlib.redirect_stdout(io.StringIO()):
            lines, rc = sc.judge('srestart', self.d)
        return {ln.split('\t')[0]: ln.split('\t', 2)[1:] for ln in lines}, rc

    def verdict(self, got, key):
        return got[key][0]


class TheRightRun(Run):
    def test_a_right_run_ends_0_every_line_holding(self):
        got, rc = self.judge()
        self.assertEqual(rc, 0, got)
        for k, (v, _) in got.items():
            self.assertIn(v, ('ok', 'INFO'), (k, v))
        for c in sc.CONTROLS:
            self.assertEqual(got[c][0], 'ok', c)
            self.assertIn('caught', got[c][1])
        self.assertTrue(got['s0_answer'][1].startswith('[server] exact:'), got['s0_answer'])

    def test_the_info_lines_say_the_counts(self):
        got, _ = self.judge()
        self.assertIn('commit 2/2', got['s0_deleted'][1])
        self.assertIn('seg 2/2', got['s0_deleted'][1])
        self.assertIn('committed 0 cut(s)', got['s0_cut_came'][1])
        self.assertIn("in E2 only: []; in E1 only: []", got['s0_e1_e2'][1])

    def test_main_writes_results_and_exits_with_the_judges_code(self):
        with contextlib.redirect_stdout(io.StringIO()):
            rc = sc.main(['srestart', self.d, '-', '-', '1024'])
        self.assertEqual(rc, 0)
        with open(os.path.join(self.d, 'results.tsv')) as f:
            text = f.read()
        self.assertIn('pin_exact\tok\t', text)
        self.assertIn('\ntime\tINFO\t', text)


class ThePins(Run):
    def test_an_extra_key_at_rest_fails_the_exact_pin_and_says_what_it_means(self):
        self.write('fsck-exact.txt', f'extra\t{P}commit/commit2\nfsck\tmissing\t0\textra\t1\n')
        self.write('fsck-exact.rc', '1\n')
        self.write('fsck-exact-planted.txt', f'extra\t{P}commit/commit2\nextra\t{P}rig/planted-extra\n'
                                             'fsck\tmissing\t0\textra\t2\n')
        got, rc = self.judge()
        self.assertEqual(rc, 1)
        self.assertEqual(got['pin_exact'][0], 'FAILED')
        self.assertIn('1 extra', got['pin_exact'][1])
        self.assertIn('not exact: 1 extra', got['s0_answer'][1])
        self.assertIn('reopened with the lead', got['s0_answer'][1])

    def test_an_extra_line_with_exit_0_still_fails(self):
        self.write('fsck-exact.txt', f'extra\t{P}x\nfsck\tclean\n')
        got, rc = self.judge()
        self.assertEqual(rc, 1)
        self.assertEqual(got['pin_exact'][0], 'FAILED')

    def test_a_missing_key_fails_and_is_the_worse_answer(self):
        self.write('fsck-exact.txt', f'missing\t{P}seg/seg3\nfsck\tmissing\t1\textra\t0\n')
        self.write('fsck-exact.rc', '1\n')
        self.write('fsck-exact-planted.txt', f'missing\t{P}seg/seg3\nextra\t{P}rig/planted-extra\n'
                                             'fsck\tmissing\t1\textra\t1\n')
        got, rc = self.judge()
        self.assertEqual(rc, 1)
        self.assertIn('1 missing', got['s0_answer'][1])
        self.assertIn('a loss', got['s0_answer'][1])

    def test_a_refusal_of_fsck_exact_fails(self):
        self.write('fsck-exact.txt', 'refused\ta row that does not read\nfsck\trefused\n')
        self.write('fsck-exact.rc', '1\n')
        got, rc = self.judge()
        self.assertEqual(rc, 1)
        self.assertEqual(got['pin_exact'][0], 'FAILED')

    def test_plain_fsck_missing_fails(self):
        self.write('fsck.txt', f'missing\t{P}seg/seg4\nfsck\tmissing\t1\tbad\t0\n')
        self.write('fsck.rc', '1\n')
        got, rc = self.judge()
        self.assertEqual(rc, 1)
        self.assertEqual(got['pin_fsck'][0], 'FAILED')

    def test_a_stop_that_did_not_end_0_fails(self):
        self.write('stop-2.txt', '1\n')
        got, rc = self.judge()
        self.assertEqual(rc, 1)
        self.assertEqual(got['pin_stops'][0], 'FAILED')

    def test_a_refused_ask_fails(self):
        self.write('sweep-tries.tsv', f'1\t{ASK}\trefused no-upload\t-\n')
        got, rc = self.judge()
        self.assertEqual(rc, 1)
        self.assertEqual(got['pin_sweep_accepted'][0], 'FAILED')
        self.assertEqual(got['pin_sweep_done'][0], 'FAILED')

    def test_a_sweep_given_up_fails(self):
        self.write('sweep-1-status.txt', status(sweep_last_ended='given-up', sweeps_done='0', sweeps_given_up='1'))
        got, rc = self.judge()
        self.assertEqual(rc, 1)
        self.assertEqual(got['pin_sweep_done'][0], 'FAILED')

    def test_a_sweep_not_forced_fails(self):
        self.write('sweep-1-status.txt', status(sweep_last_why='first'))
        got, rc = self.judge()
        self.assertEqual(rc, 1)
        self.assertEqual(got['pin_sweep_done'][0], 'FAILED')

    def test_the_last_try_is_judged(self):
        self.write('sweep-tries.tsv', f'1\t{ASK - 50 * S}\taccepted\tno\n2\t{ASK}\taccepted\tyes\n')
        for fn in ('before.txt', 'status.txt', 'objects.tsv', 'readers.txt'):
            shutil.copy(os.path.join(self.d, f'sweep-1-{fn}'), os.path.join(self.d, f'sweep-2-{fn}'))
        self.write('sweep-1-status.txt', status(sweep_last_ended='given-up'))
        got, rc = self.judge()
        self.assertEqual(rc, 0, got)
        self.assertIn('try 2', got['pin_sweep_accepted'][1])


class ThePremises(Run):
    def assert_premise(self, key):
        got, rc = self.judge()
        self.assertEqual(rc, 2, got)
        self.assertEqual(got[key][0], 'ERROR')
        self.assertEqual(got['pin_exact'][0], 'NOT JUDGED')
        self.assertIn('not answered', got['s0_answer'][1])
        self.assertIn(key, got['s0_answer'][1])
        for c in sc.CONTROLS:
            self.assertEqual(got[c][0], 'ok', c)
        return got

    def test_too_few_cuts_in_instance_1(self):
        lines = [ln for ln in e1_lines() if '/commit/commit4' not in ln and '/commit/commit3' not in ln]
        self.write('proxy/put-log.tsv', '\n'.join(lines) + '\n')
        self.assert_premise('premise_garbage')

    def test_a_second_instance_that_does_not_sweep(self):
        self.write('sweep-1-before.txt', status(sweep_sweeping='0'))
        self.assert_premise('premise_sweep_on')

    def test_a_segment_put_10_s_before_the_ask(self):
        self.append('proxy/put-log.tsv', req(900, ASK - 11 * S, ASK - 10 * S, 'PUT', f'{P}seg/late') + '\n')
        self.write('sweep-1-objects.tsv', objects([REFS] + LEFT))
        got = self.assert_premise('premise_quiet_before')
        self.assertIn('seg/late', got['premise_quiet_before'][1])

    def test_a_put_under_way_at_the_ask(self):
        self.append('proxy/put-log.tsv', req(900, ASK - 50 * S, ASK + S, 'POST', f'{P}seg/long') + '\n')
        self.assert_premise('premise_quiet_before')

    def test_a_key_younger_than_the_reference_less_16_s(self):
        self.append('sweep-1-objects.tsv', f'obj\t{P}seg/young\t10\t{REF_MS - 15_000}\n')
        self.assert_premise('premise_quiet_after')

    def test_three_commits_of_the_second_instance(self):
        self.append('proxy/put-log.tsv', ''.join(
            req(900 + i, SERVE2 + i * S, SERVE2 + i * S + 1, 'PUT', f'{P}commit/new{i}') + '\n' for i in range(3)))
        self.assert_premise('premise_window')

    def test_a_reader_row_before_the_sweep(self):
        self.write('sweep-1-readers.txt', f"meta\tskyzfs/reader/nodeb-01\t48\t{'0' * 64}\n")
        self.assert_premise('premise_no_reader')

    def test_a_reader_row_at_rest(self):
        self.write('rows-reader-rest.txt', f"meta\tskyzfs/reader/nodeb-01\t48\t{'0' * 64}\n")
        self.assert_premise('premise_no_reader')

    def test_a_publish_pending(self):
        self.write('sweep-1-status.txt', status(publish_pending='1'))
        self.assert_premise('premise_no_publish')

    def test_a_commit_after_the_ask(self):
        self.append('proxy/put-log.tsv', req(900, ASK + 30 * S, ASK + 31 * S, 'PUT', f'{P}commit/after') + '\n')
        self.assert_premise('premise_no_cut_after')

    def test_head_moved_between_the_sweep_and_rest(self):
        self.write('row-rest.txt', f"head\t{'d' * 64}\t10\n")
        self.assert_premise('premise_no_cut_after')


class TheRigsErrors(Run):
    def test_a_planted_key_not_put_is_the_rigs_error(self):
        self.write('planted-put.rc', '22\n')
        got, rc = self.judge()
        self.assertEqual(rc, 2)
        self.assertEqual(got['rig_error'][0], 'ERROR')

    def test_a_file_missing_is_the_rigs_error(self):
        os.remove(os.path.join(self.d, 'fsck-exact.txt'))
        got, rc = self.judge()
        self.assertEqual(rc, 2)
        self.assertIn('no fsck-exact.txt', got['rig_error'][1])

    def test_a_put_log_line_that_does_not_read(self):
        self.append('proxy/put-log.tsv', '12\tx\n')
        _, rc = self.judge()
        self.assertEqual(rc, 2)

    def test_not_a_sweep_course(self):
        with contextlib.redirect_stdout(io.StringIO()):
            _, rc = sc.judge('pplain', self.d)
        self.assertEqual(rc, 2)


class TheControls(Run):
    """Each control catches a judge whose rule is broken."""

    def assert_missed(self, control):
        got, rc = self.judge()
        self.assertEqual(rc, 1, got)
        self.assertEqual(got[control][0], 'FAILED', got[control])
        self.assertIn('same', got[control][1])

    def test_store_extra_not_seen(self):
        self.write('fsck-exact-planted.txt', 'fsck\tclean\n')
        self.write('fsck-exact-planted.rc', '0\n')
        self.assert_missed('ctl_store_extra')

    def test_store_extra_seen_as_another_key(self):
        self.write('fsck-exact-planted.txt', f'extra\t{P}seg/other\nfsck\tmissing\t0\textra\t1\n')
        self.assert_missed('ctl_store_extra')

    def test_an_exact_rule_that_reads_the_exit_code_alone(self):
        with mock.patch.object(sc, 'judge_exact', lambda text, rc: [] if rc == 0 else [f'exit {rc}']):
            self.assert_missed('ctl_extra')

    def test_an_exact_rule_that_reads_extras_alone(self):
        with mock.patch.object(sc, 'judge_exact',
                               lambda text, rc: [ln for ln in text.splitlines() if ln.startswith('extra\t')]):
            self.assert_missed('ctl_missing')

    def test_a_margin_after_shorter_than_the_sweeps(self):
        with mock.patch.object(sc, 'QUIET_AFTER_MS', 5000):
            self.assert_missed('ctl_young')

    def test_a_quiet_before_shorter_than_10_s(self):
        with mock.patch.object(sc, 'QUIET_BEFORE_NS', 5 * S):
            self.assert_missed('ctl_busy')

    def test_a_window_of_three(self):
        with mock.patch.object(sc, 'WINDOW_MAX', 3):
            self.assert_missed('ctl_window')

    def test_a_cut_after_rule_that_reads_head_alone(self):
        with mock.patch.object(sc, 'commits', lambda e1, since=None, until=None: []), \
                mock.patch.object(sc, 'GARBAGE_MIN', 0):
            self.assert_missed('ctl_cut_after')

    def test_a_reader_rule_that_reads_the_rows_at_rest_alone(self):
        real = sc.readers
        with mock.patch.object(sc, 'readers', lambda *texts: real(texts[-1])):
            self.assert_missed('ctl_reader')

    def test_a_publish_rule_that_reads_nothing(self):
        with mock.patch.object(sc, 'publish_pending', lambda st: []):
            self.assert_missed('ctl_pending')

    def test_a_control_that_differs_from_expected_fails_even_when_caught(self):
        with mock.patch.dict(sc.EXPECTED, {'ctl_reader': {'srestart': 'same'}}):
            self.assert_missed_wording('ctl_reader')

    def assert_missed_wording(self, control):
        got, rc = self.judge()
        self.assertEqual(rc, 1)
        self.assertEqual(got[control][0], 'FAILED')
        self.assertIn('caught; EXPECTED same', got[control][1])


class TheRules(unittest.TestCase):
    def e1(self, *extra):
        return sc.read_put_log('\n'.join(list(e1_lines()) + list(extra)))

    def test_quiet_before_edges(self):
        self.assertEqual(sc.quiet_before(self.e1(req(900, ASK - 40 * S, ASK - 35 * S, 'PUT', f'{P}seg/x')),
                                         REFS, ASK), [])
        self.assertEqual(len(sc.quiet_before(self.e1(req(900, ASK - 40 * S, ASK - 35 * S + 1, 'PUT', f'{P}seg/x')),
                                             REFS, ASK)), 1)
        # refs, GETs and DELETEs are not writes that make a key young.
        self.assertEqual(sc.quiet_before(self.e1(req(900, ASK - S, ASK - 1, 'PUT', REFS),
                                                 req(901, ASK - S, ASK - 1, 'GET', f'{P}seg/x'),
                                                 req(902, ASK - S, ASK - 1, 'DELETE', f'{P}seg/x')), REFS, ASK), [])
        # A write begun after the ask is not before it.
        self.assertEqual(sc.quiet_before(self.e1(req(900, ASK + 1, ASK + 2, 'PUT', f'{P}seg/x')), REFS, ASK), [])

    def test_quiet_after_edges(self):
        ok = {f'{P}seg/a': (1, REF_MS - 16_001), REFS: (1, REF_MS + 5)}
        self.assertEqual(sc.quiet_after(ok, REF_MS, REFS), [])
        self.assertEqual(len(sc.quiet_after({f'{P}seg/a': (1, REF_MS - 16_000)}, REF_MS, REFS)), 1)
        self.assertEqual(len(sc.quiet_after({f'{P}seg/a': (1, None)}, REF_MS, REFS)), 1)
        self.assertEqual(len(sc.quiet_after(ok, '', REFS)), 1)
        self.assertEqual(len(sc.quiet_after(ok, 0, REFS)), 1)

    def test_window_counts_answered_commits_of_the_second_instance_before_the_ask(self):
        two = [req(900 + i, SERVE2 + i, SERVE2 + i, 'PUT', f'{P}commit/n{i}') for i in range(2)]
        self.assertEqual(sc.window(self.e1(*two), SERVE2, ASK), [])
        self.assertEqual(len(sc.window(self.e1(*two, req(903, SERVE2 + 5, SERVE2 + 5, 'PUT', f'{P}commit/n3')),
                                       SERVE2, ASK)), 1)
        refused = req(903, SERVE2 + 5, SERVE2 + 5, 'PUT', f'{P}commit/n3', outcome='refused', status='503')
        self.assertEqual(sc.window(self.e1(*two, refused), SERVE2, ASK), [])
        after = req(903, ASK + 5, ASK + 5, 'PUT', f'{P}commit/n3')
        self.assertEqual(sc.window(self.e1(*two, after), SERVE2, ASK), [])
        again = req(903, SERVE2 + 5, SERVE2 + 5, 'PUT', f'{P}commit/n1')
        self.assertEqual(sc.window(self.e1(*two, again), SERVE2, ASK), [])

    def test_phase_of(self):
        self.assertEqual(sc.phase_of(f'{P}skyzfs/manifest/01'), 'manifest')
        self.assertEqual(sc.phase_of(f'{P}commit/ab'), 'commit')
        self.assertEqual(sc.phase_of(f'{P}node/ab'), 'node')
        self.assertEqual(sc.phase_of(f'{P}seg/ab'), 'seg')
        self.assertIsNone(sc.phase_of(REFS))
        # The phase `manifest` deletes both keys of a snapshot (sweep.rs,
        # Phase::Manifests): its engine object snap/<SnapId> and the
        # ZFS manifest skyzfs/manifest/<SnapId>.
        self.assertEqual(sc.phase_of(f'{P}snap/01JABCDEFGHJKMNPQRSTVWXYZ0'), 'manifest')
        # A name is read under the volume's prefix only, not anywhere in
        # the key.
        self.assertIsNone(sc.phase_of(f'{P}rig/seg/x'))
        self.assertIsNone(sc.phase_of(f'{P}sb/0'))
        self.assertIsNone(sc.phase_of('-'))

    def test_judge_exact(self):
        self.assertEqual(sc.judge_exact('fsck\tclean\n', 0), [])
        self.assertTrue(sc.judge_exact('fsck\tclean\n', 1))
        self.assertTrue(sc.judge_exact('', 0))
        self.assertTrue(sc.judge_exact('extra\tk\nfsck\tclean\n', 0))
        self.assertTrue(sc.judge_exact('fsck\tmissing\t0\textra\t1\n', 0))

    def test_plant_seen(self):
        rest = f'extra\t{P}e\nfsck\tmissing\t0\textra\t1\n'
        self.assertEqual(sc.plant_seen(rest, f'extra\t{P}e\nextra\t{P}k\nfsck\tmissing\t0\textra\t2\n', 1, f'{P}k'),
                         [])
        self.assertTrue(sc.plant_seen(rest, rest, 1, f'{P}k'))
        self.assertTrue(sc.plant_seen(rest, f'extra\t{P}k\nfsck\tmissing\t0\textra\t1\n', 1, f'{P}k'))
        self.assertTrue(sc.plant_seen(rest, f'extra\t{P}e\nextra\t{P}k\nfsck\tclean\n', 0, f'{P}k'))

    def test_readers_and_head(self):
        self.assertEqual(sc.reader_rows(f"meta\tskyzfs/reader/nodeb-1\t48\t{'0' * 64}\nmeta\tskyzfs/cut\t3\tx\n"),
                         ['skyzfs/reader/nodeb-1'])
        self.assertEqual(sc.head_of(f'head\t{HEAD}\nrow\tnone\n'), HEAD.replace('\t', ' '))
        self.assertIsNone(sc.head_of('row\tnone\n'))


# ---------------------------------------------------------------- splain
# A right splain run: one serve with --sweep, four cuts (C1 to C4, head
# C4), t1 published on C2 and t2 on C3, t1 retired, the uploader at rest,
# then one forced sweep that deletes t1's two keys (the phase `manifest`)
# and one node no root reaches (the phase `node`), and nothing else.
ID1, ID2 = '01JF00000000000000000000T1', '01JF00000000000000000000T2'
C = {i: f'{i}' * 64 for i in range(1, 5)}
T1_KEYS = [f'{P}snap/{ID1}', f'{P}skyzfs/manifest/{ID1}']
T2_KEYS = [f'{P}snap/{ID2}', f'{P}skyzfs/manifest/{ID2}']
ORPHAN = f'{P}node/orphan'
SUMS = {'t1': f"{'a' * 64}  ./f1\n", 't2': f"{'b' * 64}  ./f1\n{'c' * 64}  ./f2\n"}


def splain_e1():
    ls, n, t = [], 0, 100 * S

    def put(key, method='PUT'):
        nonlocal n, t
        n += 1
        t += S
        ls.append(req(n, t, t + 1000, method, key))
    put(f'{P}sb/0')
    put(REFS)
    put(ORPHAN)
    for c in range(1, 5):
        for kind in ('seg', 'node'):
            put(f'{P}{kind}/{kind}{c}')
        put(f'{P}commit/{C[c]}')
        put(REFS)
        if c in (2, 3):
            for k in (T1_KEYS if c == 2 else T2_KEYS):
                put(k)
            put(REFS)
    put(REFS)  # t1's retire
    for t2 in range(t + 10 * S, ASK, 10 * S):
        n += 1
        ls.append(req(n, t2, t2 + 1, 'PUT', REFS))
    for i, k in enumerate(T1_KEYS + [ORPHAN]):
        n += 1
        ls.append(req(n, ASK + (2 + i) * S, ASK + (2 + i) * S + 5, 'DELETE', k, status='204'))
    return ls


def splain_listing(keys, ref_ms=REF_MS, age_ms=600_000):
    return objects(keys, ref_ms, age_ms)


SPLAIN_BEFORE = [REFS, f'{P}sb/0', ORPHAN] + [f'{P}{kind}/{kind}{c}' for c in range(1, 5) for kind in ('seg', 'node')] \
    + [f'{P}commit/{C[c]}' for c in range(1, 5)] + T1_KEYS + T2_KEYS
SPLAIN_AFTER = [k for k in SPLAIN_BEFORE if k not in T1_KEYS and k != ORPHAN]


def snap_row(c, snap):
    return f"ref\t{c}\t5\nsnaprow\t{'e' * 32}\t3\t40\t{c}\t{snap}\t120\t{'f' * 64}\n"


def splain_status(**kw):
    kw = {'sweep_last_deleted_manifest': '2', 'sweep_last_deleted_commit': '0', 'sweep_last_deleted_node': '1',
          'sweep_last_deleted_seg': '0', 'sweep_last_given_up': '0', **kw}
    return status(**kw)


def right_splain(d):
    files = {
        'prefix.txt': P + '\n',
        'proxy/put-log.tsv': '\n'.join(splain_e1()) + '\ntotal\t1\t2\t3\t4\n',
        'ends.tsv': f't1\tdone commit={C[2]}\nt2\tdone commit={C[3]}\nt1-retire\tretired\n',
        'published.tsv': ''.join(f"{t}\t40\t{'a' * 32}\t{'e' * 32}\t3\t{os.path.join(d, 'manifest-' + t)}\t30\n"
                                 for t in ('t1', 't2')),
        'manifest-t1': SUMS['t1'], 'manifest-t2': SUMS['t2'],
        't1-row.txt': snap_row(C[2], ID1), 't2-row.txt': snap_row(C[3], ID2),
        'sweep-tries.tsv': f'1\t{ASK}\taccepted\tyes\n',
        'sweep-1-before.txt': status(sweeps='0', sweeps_done='0', sweep_last_why='none', sweep_last_ended='none'),
        'sweep-1-status.txt': splain_status(),
        'sweep-1-readers.txt': '',
        'sweep-1-objects-before.tsv': splain_listing(SPLAIN_BEFORE),
        'sweep-1-objects.tsv': splain_listing(SPLAIN_AFTER),
        'refs-after-sweep.txt': f'head\t{C[4]}\t9\nsnap/t2\t{C[3]}\t5\n',
        'refs-rest.txt': f'head\t{C[4]}\t9\nsnap/t2\t{C[3]}\t5\n',
        'objects-rest.tsv': splain_listing(SPLAIN_AFTER),
        'fsck.txt': 'fsck\tclean\n', 'fsck.rc': '0\n',
        # t1's commit, kept by the daemon's known window, is an extra of
        # fsck --exact (no in-process roots): not a finding of splain.
        'fsck-exact.txt': f'extra\t{P}commit/{C[2]}\nfsck\tmissing\t0\textra\t1\n', 'fsck-exact.rc': '1\n',
        'stop-1.txt': '0\n',
    }
    for fn, text in files.items():
        p = os.path.join(d, fn)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, 'w') as f:
            f.write(text)


class FakeNodeB:
    """nodeb_check.NodeB with no store and no kernel: each read passes every stage, but those FAIL names
    (ref -> stage)."""
    FAIL = {}
    calls = []

    def __init__(self, rdir, logdev):
        self.rdir, self.logdev = rdir, logdev

    def verify(self, volume, ref, snap, want, damaged, userland_first=False):
        FakeNodeB.calls.append((volume, ref, snap, dict(want), damaged))
        seen = sc.nodeb_check.Seen()
        for st in sc.nodeb_check.STAGES:
            bad = FakeNodeB.FAIL.get(ref) == st
            seen.put(st, not bad, f'{st} of {ref}')
            if bad:
                break
        return seen


class Splain(Run):
    def setUp(self):
        self.d = tempfile.mkdtemp()
        right_splain(self.d)
        FakeNodeB.FAIL = {}
        FakeNodeB.calls = []
        p = mock.patch.object(sc.nodeb_check, 'NodeB', FakeNodeB)
        p.start()
        self.addCleanup(p.stop)

    def judge(self):
        with contextlib.redirect_stdout(io.StringIO()):
            lines, rc = sc.judge('splain', self.d)
        return {ln.split('\t')[0]: ln.split('\t', 2)[1:] for ln in lines}, rc

    def e1(self, lines):
        self.write('proxy/put-log.tsv', '\n'.join(lines) + '\n')

    def assert_failed(self, pin):
        got, rc = self.judge()
        self.assertEqual(rc, 1, got)
        self.assertEqual(got[pin][0], 'FAILED', got[pin])
        for c in sc.SPLAIN_CONTROLS:
            self.assertEqual(got[c][0], 'ok', (c, got[c]))
        return got

    def assert_premise(self, key):
        got, rc = self.judge()
        self.assertEqual(rc, 2, got)
        self.assertEqual(got[key][0], 'ERROR', got[key])
        for pin in ('pin_t1_collected', 'pin_t2_kept', 'pin_counts', 'pin_closure', 'pin_not_put_again', 'pin_fsck'):
            self.assertEqual(got[pin][0], 'NOT JUDGED', (pin, got[pin]))
        return got


class TheRightSplain(Splain):
    def test_a_right_run_ends_0_every_line_holding(self):
        got, rc = self.judge()
        self.assertEqual(rc, 0, got)
        for k, (v, _) in got.items():
            self.assertIn(v, ('ok', 'INFO'), (k, v))
        for c in sc.SPLAIN_CONTROLS:
            self.assertIn('caught', got[c][1])
        for k in ('pin_stops', 'pin_sweep_accepted', 'pin_sweep_done', 'pin_t1_collected', 'pin_t2_kept',
                  'pin_counts', 'pin_closure', 'pin_not_put_again', 'pin_fsck', 'pin_nodeb_snap_t2', 'pin_nodeb_head',
                  'premise_published', 'premise_sweep_on', 'premise_one_sweep', 'premise_listed_before',
                  'premise_t1_old'):
            self.assertEqual(got[k][0], 'ok', k)

    def test_node_b_reads_snap_t2_and_head_at_t2_against_t2s_manifest(self):
        self.judge()
        self.assertEqual([(v, r, s, d) for v, r, s, _, d in FakeNodeB.calls],
                         [('cut-splain', 'snap/t2', 't2', False), ('cut-splain', 'head', 't2', False)])
        for call in FakeNodeB.calls:
            self.assertEqual(call[3], {'./f1': 'b' * 64, './f2': 'c' * 64})

    def test_the_info_lines(self):
        got, _ = self.judge()
        self.assertIn('manifest 2/2', got['splain_deleted'][1])
        self.assertIn('node 1/1', got['splain_deleted'][1])
        # The plan's S1 has a segment phase too, which splain's garbage
        # lacks: the line names skillput's pins of it (the review of #343).
        self.assertIn('seg 0/0', got['splain_deleted'][1])
        self.assertIn('the segment phase is pinned by skillput (pin_seg_collected, and pin_counts',
                      got['splain_deleted'][1])
        self.assertIn('1 extra', got['splain_exact'][1])

    def test_a_delete_retried_after_a_refusal_or_answered_twice_counts_once(self):
        lines = splain_e1()
        k = T1_KEYS[1]
        lines.append(req(900, ASK + 20 * S, ASK + 20 * S + 5, 'DELETE', k, outcome='refused', status='503'))
        lines.append(req(901, ASK + 21 * S, ASK + 21 * S + 5, 'DELETE', k, status='204'))
        self.e1(lines)
        got, rc = self.judge()
        self.assertEqual(rc, 0, got)

    def test_main_judges_splain(self):
        with contextlib.redirect_stdout(io.StringIO()):
            rc = sc.main(['splain', self.d, '-', '-', '1024'])
        self.assertEqual(rc, 0)
        with open(os.path.join(self.d, 'results.tsv')) as f:
            self.assertIn('pin_t1_collected\tok\t', f.read())


class TheSplainPins(Splain):
    def test_t1s_manifest_still_listed_after_the_sweep(self):
        self.write('sweep-1-objects.tsv', splain_listing(SPLAIN_AFTER + [T1_KEYS[1]]))
        got = self.assert_failed('pin_t1_collected')
        self.assertIn(T1_KEYS[1], got['pin_t1_collected'][1])

    def test_t1s_snapshot_object_listed_at_rest(self):
        self.write('objects-rest.tsv', splain_listing(SPLAIN_AFTER + [T1_KEYS[0]]))
        self.assert_failed('pin_t1_collected')

    def test_t1s_key_gone_with_no_delete_in_e1(self):
        self.e1([ln for ln in splain_e1() if not (ln.split('\t')[3] == 'DELETE' and ln.split('\t')[4] == T1_KEYS[0])])
        self.write('sweep-1-status.txt', splain_status(sweep_last_deleted_manifest='1'))
        self.assert_failed('pin_t1_collected')

    def test_t1s_delete_refused_only(self):
        self.e1([ln.replace('\t204\tok\t', '\t503\trefused\t') if T1_KEYS[0] in ln and '\tDELETE\t' in ln else ln
                 for ln in splain_e1()])
        self.write('sweep-1-status.txt', splain_status(sweep_last_deleted_manifest='1'))
        self.assert_failed('pin_t1_collected')

    def test_t2s_manifest_not_listed_after_the_sweep(self):
        self.write('sweep-1-objects.tsv', splain_listing([k for k in SPLAIN_AFTER if k != T2_KEYS[1]]))
        got = self.assert_failed('pin_t2_kept')
        self.assertIn(T2_KEYS[1], got['pin_t2_kept'][1])

    def test_t2s_snapshot_object_deleted_even_refused(self):
        self.append('proxy/put-log.tsv', req(900, ASK + 9 * S, ASK + 9 * S + 1, 'DELETE', T2_KEYS[0],
                                             outcome='refused', status='503') + '\n')
        self.assert_failed('pin_t2_kept')

    def test_e5s_count_not_e1s(self):
        self.write('sweep-1-status.txt', splain_status(sweep_last_deleted_node='2'))
        got = self.assert_failed('pin_counts')
        self.assertIn('node: E5 2, E1 1', got['pin_counts'][1])

    def test_e5_without_a_count(self):
        self.write('sweep-1-status.txt', splain_status().replace('sweep_last_deleted_seg 0\n', ''))
        self.assert_failed('pin_counts')

    def test_a_delete_outside_the_four_phases(self):
        self.append('proxy/put-log.tsv', req(900, ASK + 9 * S, ASK + 9 * S + 1, 'DELETE', f'{P}sb/0',
                                             status='204') + '\n')
        got = self.assert_failed('pin_counts')
        self.assertIn('sb/0', got['pin_counts'][1])

    def test_heads_commit_deleted(self):
        self.append('proxy/put-log.tsv', req(900, ASK + 9 * S, ASK + 9 * S + 1, 'DELETE', f'{P}commit/{C[4]}',
                                             outcome='refused', status='503') + '\n')
        got = self.assert_failed('pin_closure')
        self.assertIn("head's commit", got['pin_closure'][1])

    def test_snap_t2s_commit_not_listed_at_rest(self):
        self.write('objects-rest.tsv', splain_listing([k for k in SPLAIN_AFTER if k != f'{P}commit/{C[3]}']))
        got = self.assert_failed('pin_closure')
        self.assertIn("snap/t2's commit", got['pin_closure'][1])

    def test_a_ref_only_at_rest_is_held_too(self):
        self.write('refs-rest.txt', f'head\t{C[4]}\t9\nsnap/t2\t{C[3]}\t5\nsnap/x\t{C[1]}\t2\n')
        self.append('proxy/put-log.tsv', req(900, ASK + 9 * S, ASK + 9 * S + 1, 'DELETE', f'{P}commit/{C[1]}',
                                             status='204') + '\n')
        self.write('sweep-1-status.txt', splain_status(sweep_last_deleted_commit='1'))
        self.assert_failed('pin_closure')

    def test_a_deleted_key_put_again_after_its_delete(self):
        # S2 (the review of #343): a key the sweep DELETEd that the daemon
        # PUTs again afterwards was a key a root still wanted.
        self.append('proxy/put-log.tsv', req(900, ASK + 30 * S, ASK + 30 * S + 9, 'PUT', T1_KEYS[1]) + '\n')
        got = self.assert_failed('pin_not_put_again')
        self.assertIn(T1_KEYS[1], got['pin_not_put_again'][1])

    def test_a_deleted_key_posted_again_refused_or_not(self):
        self.append('proxy/put-log.tsv', req(900, ASK + 30 * S, ASK + 30 * S + 9, 'POST', ORPHAN,
                                             outcome='refused', status='503') + '\n')
        self.assert_failed('pin_not_put_again')

    def test_plain_fsck_missing(self):
        self.write('fsck.txt', f'missing\t{P}seg/seg4\nfsck\tmissing\t1\tbad\t0\n')
        self.write('fsck.rc', '1\n')
        self.assert_failed('pin_fsck')

    def test_fsck_exact_missing(self):
        self.write('fsck-exact.txt', f'missing\t{P}seg/seg3\nfsck\tmissing\t1\textra\t0\n')
        self.assert_failed('pin_fsck')

    def test_fsck_exact_refused(self):
        self.write('fsck-exact.txt', 'refused\ta row that does not read\nfsck\trefused\n')
        self.assert_failed('pin_fsck')

    def test_node_b_cannot_read_snap_t2(self):
        FakeNodeB.FAIL = {'snap/t2': 'content'}
        got = self.assert_failed('pin_nodeb_snap_t2')
        self.assertIn('content', got['pin_nodeb_snap_t2'][1])

    def test_node_b_finds_a_copy_of_head_bad(self):
        FakeNodeB.FAIL = {'head': 'copies'}
        self.assert_failed('pin_nodeb_head')

    def test_a_stop_that_did_not_end_0(self):
        self.write('stop-1.txt', 'did not end 60 s after SIGTERM\n')
        self.assert_failed('pin_stops')

    def test_a_refused_ask(self):
        self.write('sweep-tries.tsv', f'1\t{ASK}\trefused stopped\t-\n')
        got, rc = self.judge()
        self.assertEqual(rc, 1, got)
        self.assertEqual(got['pin_sweep_accepted'][0], 'FAILED')
        self.assertEqual(got['pin_sweep_done'][0], 'FAILED')

    def test_a_sweep_given_up(self):
        self.write('sweep-1-status.txt', splain_status(sweep_last_ended='given-up', sweep_last_given_up='1'))
        self.assert_failed('pin_sweep_done')

    def test_a_sweep_done_with_a_delete_given_up(self):
        self.write('sweep-1-status.txt', splain_status(sweep_last_given_up='1'))
        self.assert_failed('pin_sweep_done')

    def test_a_sweep_not_forced(self):
        self.write('sweep-1-status.txt', splain_status(sweep_last_why='first'))
        self.assert_failed('pin_sweep_done')


class TheSplainPremises(Splain):
    def test_t1_not_published(self):
        self.write('ends.tsv', f't1\trefused store\nt2\tdone commit={C[3]}\nt1-retire\tretired\n')
        got = self.assert_premise('premise_published')
        self.assertEqual(got['pin_nodeb_snap_t2'][0], 'NOT JUDGED')
        self.assertEqual(FakeNodeB.calls, [])

    def test_t1_not_retired(self):
        self.write('ends.tsv', f't1\tdone commit={C[2]}\nt2\tdone commit={C[3]}\nt1-retire\trefused other\n')
        self.assert_premise('premise_published')

    def test_a_row_of_another_commit(self):
        self.write('t2-row.txt', snap_row(C[4], ID2))
        self.assert_premise('premise_published')

    def test_a_row_with_no_snapshot_id(self):
        self.write('t1-row.txt', f'ref\t{C[2]}\t5\nsnaprow\tnone\n')
        self.assert_premise('premise_published')

    def test_a_serve_that_does_not_sweep(self):
        self.write('sweep-1-before.txt', status(sweep_sweeping='0'))
        self.assert_premise('premise_sweep_on')

    def test_a_delete_before_the_ask(self):
        self.append('proxy/put-log.tsv', req(900, ASK - 5 * S, ASK - 5 * S + 1, 'DELETE', ORPHAN, status='204')
                    + '\n')
        self.assert_premise('premise_one_sweep')

    def test_a_sweep_ended_before_the_ask(self):
        self.write('sweep-1-before.txt', status(sweeps_done='1'))
        self.assert_premise('premise_one_sweep')

    def test_t2_not_listed_before(self):
        self.write('sweep-1-objects-before.tsv', splain_listing([k for k in SPLAIN_BEFORE if k != T2_KEYS[0]]))
        self.assert_premise('premise_listed_before')

    def test_t1_young_at_the_reference(self):
        young = splain_listing([k for k in SPLAIN_BEFORE if k != T1_KEYS[1]]) \
            + f'obj\t{T1_KEYS[1]}\t10\t{REF_MS - 16_000}\n'
        self.write('sweep-1-objects-before.tsv', young)
        got = self.assert_premise('premise_t1_old')
        self.assertIn(T1_KEYS[1], got['premise_t1_old'][1])

    def test_a_file_missing_is_the_rigs_error(self):
        os.remove(os.path.join(self.d, 'refs-rest.txt'))
        got, rc = self.judge()
        self.assertEqual(rc, 2)
        self.assertIn('no refs-rest.txt', got['rig_error'][1])


class TheSplainControls(Splain):
    """Each control catches a judge whose rule is broken."""

    def assert_missed(self, control):
        got, rc = self.judge()
        self.assertEqual(rc, 1, got)
        self.assertEqual(got[control][0], 'FAILED', got[control])
        self.assertIn('same', got[control][1])

    def test_a_collected_rule_that_reads_e1_alone(self):
        real = sc.collected
        with mock.patch.object(sc, 'collected', lambda keys, listings, e1, ask: real(keys, [], e1, ask)):
            self.assert_missed('ctl_keep_all')

    def test_a_collected_rule_that_asks_only_that_something_was_deleted(self):
        def some_deleted(keys, listings, e1, ask):
            return [] if any(r['method'] == 'DELETE' and r['begin'] >= ask for r in e1) else ['nothing deleted']
        with mock.patch.object(sc, 'collected', some_deleted):
            self.assert_missed('ctl_manifest_by_name')

    def test_a_closure_rule_that_reads_the_snapshots_alone(self):
        real = sc.closure_touched
        with mock.patch.object(sc, 'closure_touched', lambda prefix, maps, rest, e1: real(
                prefix, [(lb, {n: c for n, c in m.items() if n.startswith('snap/')}) for lb, m in maps], rest, e1)):
            self.assert_missed('ctl_missing')

    def test_a_control_that_differs_from_expected_fails_even_when_caught(self):
        with mock.patch.dict(sc.EXPECTED, {'ctl_keep_all': {'splain': 'same'}}):
            got, rc = self.judge()
        self.assertEqual(rc, 1)
        self.assertEqual(got['ctl_keep_all'][0], 'FAILED')
        self.assertIn('caught; EXPECTED same', got['ctl_keep_all'][1])


class TheSplainRules(unittest.TestCase):
    def test_deleted_by_phase(self):
        e1 = sc.read_put_log('\n'.join(splain_e1()))
        self.assertEqual(sc.deleted_by_phase(e1, ASK), ({'manifest': 2, 'commit': 0, 'node': 1, 'seg': 0}, []))
        # Before the ask: not this sweep's.
        self.assertEqual(sc.deleted_by_phase(e1, ASK + 10 * S)[0], {'manifest': 0, 'commit': 0, 'node': 0, 'seg': 0})
        odd = sc.read_put_log(req(1, ASK + 1, ASK + 2, 'DELETE', REFS, status='204'))
        self.assertEqual(sc.deleted_by_phase(odd, ASK)[1], [REFS])

    def test_put_again(self):
        e1 = sc.read_put_log('\n'.join(splain_e1()))
        # The PUTs of t1's keys before their DELETEs are not again.
        self.assertEqual(sc.put_again(e1, ASK), [])
        k = T1_KEYS[0]
        d = sc.deletes(e1, k, ASK, ok=True)[0]
        after = sc.read_put_log('\n'.join(splain_e1() + [req(900, d['begin'] + 1, d['begin'] + 9, 'PUT', k)]))
        self.assertEqual(len(sc.put_again(after, ASK)), 1)
        # A PUT of the key during the DELETE, begun after it was sent, is
        # again too.
        during = sc.read_put_log('\n'.join(splain_e1() + [req(900, d['begin'], d['end'] + 9, 'PUT', k)]))
        self.assertEqual(len(sc.put_again(during, ASK)), 1)
        # A DELETE not answered 2xx deleted nothing: a PUT after it is not
        # a key put again.
        refused = [ln.replace('\t204\tok\t', '\t503\trefused\t') if k in ln and '\tDELETE\t' in ln else ln
                   for ln in splain_e1()]
        self.assertEqual(sc.put_again(sc.read_put_log('\n'.join(
            refused + [req(900, d['begin'] + 1, d['begin'] + 9, 'PUT', k)])), ASK), [])
        # A GET of a deleted key is not a write.
        self.assertEqual(sc.put_again(sc.read_put_log('\n'.join(
            splain_e1() + [req(900, d['begin'] + 1, d['begin'] + 9, 'GET', k, outcome='refused', status='404')])),
            ASK), [])

    def test_read_refs(self):
        self.assertEqual(sc.read_refs(f'head\t{C[4]}\t9\nsnap/t2\t{C[3]}\t5\n'), {'head': C[4], 'snap/t2': C[3]})
        with self.assertRaises(sc.RigError):
            sc.read_refs('head\tnone\n')

    def test_snap_id_of(self):
        self.assertEqual(sc.snap_id_of(snap_row(C[2], ID1)), (C[2], ID1))
        self.assertEqual(sc.snap_id_of('ref\tnone\nsnaprow\tnone\n'), (None, None))
        self.assertEqual(sc.snap_id_of(snap_row(C[2], 'not-a-ulid')), (C[2], None))


# ---------------------------------------------------------------- skillput
# A right skillput run: instance 1 (no --sweep) commits C1 from three
# segments, then PUTs O1 and O2 (the fifth segment, which the hook names)
# and begins O3, which the kill aborts; instance 2 takes over, commits C2,
# publishes t2 on C2 and commits C3 (head); one forced sweep DELETEs O1
# and O2 and nothing else.
O = {i: f'{P}seg/O{i}' for i in (1, 2, 3)}
KP = {i: f'{i}' * 64 for i in range(1, 4)}


def skillput_e1():
    ls, n, t = [], 0, 100 * S

    def put(key, outcome='ok', status='200', at=None):
        nonlocal n, t
        n += 1
        t = t + S if at is None else at
        ls.append(req(n, t, t + 1000, 'PUT', key, outcome=outcome, status=status))
    put(f'{P}sb/0')
    put(REFS)
    for i in (1, 2, 3):
        put(f'{P}seg/S{i}')
    put(f'{P}node/n1')
    put(f'{P}commit/{KP[1]}')
    put(REFS)
    put(O[1])
    put(O[2])
    put(O[3], outcome='aborted', status='-')
    t = SERVE2
    for c, seg in ((2, 'S4'), (3, 'S5')):
        put(f'{P}seg/{seg}')
        put(f'{P}node/n{c}')
        put(f'{P}commit/{KP[c]}')
        put(REFS)
        if c == 2:
            for k in T2_KEYS:
                put(k)
            put(REFS)
    for t2 in range(t + 10 * S, ASK, 10 * S):
        n += 1
        ls.append(req(n, t2, t2 + 1, 'PUT', REFS))
    for i in (1, 2):
        n += 1
        ls.append(req(n, ASK + (2 + i) * S, ASK + (2 + i) * S + 5, 'DELETE', O[i], status='204'))
    return ls


SKILLPUT_AFTER = [REFS, f'{P}sb/0'] + [f'{P}seg/S{i}' for i in range(1, 6)] \
    + [f'{P}node/n{c}' for c in (1, 2, 3)] + [f'{P}commit/{KP[c]}' for c in (1, 2, 3)] + T2_KEYS
SKILLPUT_BEFORE = SKILLPUT_AFTER + [O[1], O[2]]
HOOK_LINE = f'skyzfsd: test hook --kill-at-upload: killed after segment PUT 5 landed ({O[2]})\n'


def skillput_status(**kw):
    kw = {'sweep_last_deleted_manifest': '0', 'sweep_last_deleted_commit': '0', 'sweep_last_deleted_node': '0',
          'sweep_last_deleted_seg': '2', 'sweep_last_given_up': '0', **kw}
    return status(**kw)


def right_skillput(d):
    files = {
        'prefix.txt': P + '\n',
        'proxy/put-log.tsv': '\n'.join(skillput_e1()) + '\ntotal\t1\t2\t3\t4\n',
        'serve2-begin-ns.txt': f'{SERVE2}\n',
        'kill.tsv': 'killed_rc\t137\n',
        'serve.log': 'skyzfsd: serving device 0 (added)\n' + HOOK_LINE,
        'instances.tsv': '111\tadded\n222\ttaken-over\n',
        'ends.tsv': f't2\tdone commit={KP[2]}\n',
        'published.tsv': f"t2\t40\t{'a' * 32}\t{'e' * 32}\t3\t{os.path.join(d, 'manifest-t2')}\t30\n",
        'manifest-t2': SUMS['t2'],
        'sweep-tries.tsv': f'1\t{ASK}\taccepted\tyes\n',
        'sweep-1-before.txt': status(sweeps='0', sweeps_done='0', sweep_last_why='none', sweep_last_ended='none'),
        'sweep-1-status.txt': skillput_status(),
        'sweep-1-readers.txt': '',
        'sweep-1-objects-before.tsv': objects(SKILLPUT_BEFORE),
        'sweep-1-objects.tsv': objects(SKILLPUT_AFTER),
        'refs-after-sweep.txt': f'head\t{KP[3]}\t9\nsnap/t2\t{KP[2]}\t5\n',
        'refs-rest.txt': f'head\t{KP[3]}\t9\nsnap/t2\t{KP[2]}\t5\n',
        'objects-rest.tsv': objects(SKILLPUT_AFTER),
        'fsck.txt': 'fsck\tclean\n', 'fsck.rc': '0\n',
        'fsck-exact.txt': 'fsck\tclean\n', 'fsck-exact.rc': '0\n',
        'stop-2.txt': '0\n',
    }
    for fn, text in files.items():
        p = os.path.join(d, fn)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, 'w') as f:
            f.write(text)


SKILLPUT_PINS = ('pin_stops', 'pin_sweep_accepted', 'pin_sweep_done', 'pin_seg_collected', 'pin_counts',
                 'pin_closure', 'pin_not_put_again', 'pin_fsck', 'pin_nodeb_snap_t2', 'pin_nodeb_head')
SKILLPUT_PREMISES = ('premise_restart', 'premise_orphans', 'premise_published', 'premise_sweep_on',
                     'premise_one_sweep', 'premise_listed_before', 'premise_orphans_old')


class Skillput(Splain):
    def setUp(self):
        super().setUp()
        shutil.rmtree(self.d)
        self.d = tempfile.mkdtemp()
        right_skillput(self.d)

    def judge(self):
        with contextlib.redirect_stdout(io.StringIO()):
            lines, rc = sc.judge('skillput', self.d)
        return {ln.split('\t')[0]: ln.split('\t', 2)[1:] for ln in lines}, rc

    def assert_failed(self, pin):
        got, rc = self.judge()
        self.assertEqual(rc, 1, got)
        self.assertEqual(got[pin][0], 'FAILED', got[pin])
        for c in sc.SKILLPUT_CONTROLS:
            self.assertEqual(got[c][0], 'ok', (c, got[c]))
        return got

    def assert_premise(self, key):
        got, rc = self.judge()
        self.assertEqual(rc, 2, got)
        self.assertEqual(got[key][0], 'ERROR', got[key])
        for pin in SKILLPUT_PINS[:8]:
            self.assertEqual(got[pin][0], 'NOT JUDGED', (pin, got[pin]))
        return got


class TheRightSkillput(Skillput):
    def test_a_right_run_ends_0_every_line_holding(self):
        got, rc = self.judge()
        self.assertEqual(rc, 0, got)
        for k, (v, _) in got.items():
            self.assertIn(v, ('ok', 'INFO'), (k, v))
        for c in sc.SKILLPUT_CONTROLS:
            self.assertIn('caught', got[c][1])
        for k in SKILLPUT_PINS + SKILLPUT_PREMISES:
            self.assertEqual(got[k][0], 'ok', k)
        # The segment phase's line, which splain's INFO only shows, is a pin
        # here.
        self.assertIn('seg 2/2', got['pin_counts'][1])
        self.assertIn('the segment phase\'s not 0', got['pin_counts'][1])

    def test_node_b_reads_snap_t2_and_head_at_t2_against_t2s_manifest(self):
        self.judge()
        self.assertEqual([(v, r, s, d) for v, r, s, _, d in FakeNodeB.calls],
                         [('cut-skillput', 'snap/t2', 't2', False), ('cut-skillput', 'head', 't2', False)])
        for call in FakeNodeB.calls:
            self.assertEqual(call[3], {'./f1': 'b' * 64, './f2': 'c' * 64})

    def test_the_info_lines(self):
        got, _ = self.judge()
        self.assertIn('2 orphan segment(s): seg/O1, seg/O2', got['skillput_orphans'][1])
        self.assertIn('the hook named seg/O2 (one of them)', got['skillput_orphans'][1])
        self.assertIn('0 extra', got['skillput_exact'][1])

    def test_main_judges_skillput(self):
        with contextlib.redirect_stdout(io.StringIO()):
            rc = sc.main(['skillput', self.d, '-', '-', '1024'])
        self.assertEqual(rc, 0)
        with open(os.path.join(self.d, 'results.tsv')) as f:
            self.assertIn('pin_seg_collected\tok\t', f.read())

    def test_an_orphan_the_store_had_when_its_put_was_aborted_may_be_deleted_too(self):
        # O3's PUT was cut by the kill; had it landed, the sweep deletes it
        # and both counts say so: not one of the pin's keys, and no fault.
        self.append('proxy/put-log.tsv', req(900, ASK + 9 * S, ASK + 9 * S + 5, 'DELETE', O[3], status='204') + '\n')
        self.write('sweep-1-status.txt', skillput_status(sweep_last_deleted_seg='3'))
        got, rc = self.judge()
        self.assertEqual(rc, 0, got)


class TheSkillputPins(Skillput):
    def test_an_orphan_still_listed_after_the_sweep(self):
        self.write('sweep-1-objects.tsv', objects(SKILLPUT_AFTER + [O[1]]))
        got = self.assert_failed('pin_seg_collected')
        self.assertIn(f'{O[1]} listed after the sweep', got['pin_seg_collected'][1])

    def test_an_orphan_listed_at_rest(self):
        self.write('objects-rest.tsv', objects(SKILLPUT_AFTER + [O[2]]))
        self.assert_failed('pin_seg_collected')

    def test_an_orphan_gone_with_no_delete_in_e1(self):
        self.e1([ln for ln in skillput_e1() if not (ln.split('\t')[3] == 'DELETE' and ln.split('\t')[4] == O[1])])
        self.write('sweep-1-status.txt', skillput_status(sweep_last_deleted_seg='1'))
        got = self.assert_failed('pin_seg_collected')
        self.assertIn('no DELETE answered 2xx', got['pin_seg_collected'][1])

    def test_an_orphans_delete_refused_only(self):
        self.e1([ln.replace('\t204\tok\t', '\t503\trefused\t') if O[2] in ln and '\tDELETE\t' in ln else ln
                 for ln in skillput_e1()])
        self.write('sweep-1-status.txt', skillput_status(sweep_last_deleted_seg='1'))
        self.assert_failed('pin_seg_collected')

    def test_e5s_segment_count_not_e1s(self):
        self.write('sweep-1-status.txt', skillput_status(sweep_last_deleted_seg='5'))
        got = self.assert_failed('pin_counts')
        self.assertIn('seg: E5 5, E1 2', got['pin_counts'][1])

    def test_e5_counts_a_phase_e1_has_none_of(self):
        self.write('sweep-1-status.txt', skillput_status(sweep_last_deleted_commit='1'))
        self.assert_failed('pin_counts')

    def test_a_segment_phase_that_deleted_nothing(self):
        # E5 and E1 agree on 0: the line splain only shows is a pin here.
        self.e1([ln for ln in skillput_e1() if ln.split('\t')[3] != 'DELETE'])
        self.write('sweep-1-status.txt', skillput_status(sweep_last_deleted_seg='0'))
        got, rc = self.judge()
        self.assertEqual(rc, 1, got)
        self.assertEqual(got['pin_counts'][0], 'FAILED')
        self.assertIn('the segment phase deleted nothing', got['pin_counts'][1])

    def test_heads_commit_deleted(self):
        self.append('proxy/put-log.tsv', req(900, ASK + 9 * S, ASK + 9 * S + 1, 'DELETE', f'{P}commit/{KP[3]}',
                                             outcome='refused', status='503') + '\n')
        got = self.assert_failed('pin_closure')
        self.assertIn("head's commit", got['pin_closure'][1])

    def test_snap_t2s_commit_not_listed_at_rest(self):
        self.write('objects-rest.tsv', objects([k for k in SKILLPUT_AFTER if k != f'{P}commit/{KP[2]}']))
        self.assert_failed('pin_closure')

    def test_an_orphan_put_again_after_its_delete(self):
        self.append('proxy/put-log.tsv', req(900, ASK + 30 * S, ASK + 30 * S + 9, 'PUT', O[1]) + '\n')
        got = self.assert_failed('pin_not_put_again')
        self.assertIn(O[1], got['pin_not_put_again'][1])

    def test_fsck_exact_missing(self):
        self.write('fsck-exact.txt', f'missing\t{P}seg/S5\nfsck\tmissing\t1\textra\t0\n')
        self.write('fsck-exact.rc', '1\n')
        self.assert_failed('pin_fsck')

    def test_plain_fsck_missing(self):
        self.write('fsck.txt', f'missing\t{P}seg/S4\nfsck\tmissing\t1\tbad\t0\n')
        self.write('fsck.rc', '1\n')
        self.assert_failed('pin_fsck')

    def test_node_b_cannot_read_snap_t2(self):
        FakeNodeB.FAIL = {'snap/t2': 'content'}
        self.assert_failed('pin_nodeb_snap_t2')

    def test_node_b_finds_a_copy_of_head_bad(self):
        FakeNodeB.FAIL = {'head': 'copies'}
        self.assert_failed('pin_nodeb_head')

    def test_instance_2_did_not_end_0(self):
        self.write('stop-2.txt', 'did not end 60 s after SIGTERM\n')
        got = self.assert_failed('pin_stops')
        self.assertIn('instance 2', got['pin_stops'][1])

    def test_a_refused_ask(self):
        self.write('sweep-tries.tsv', f'1\t{ASK}\trefused no-upload\t-\n')
        got, rc = self.judge()
        self.assertEqual(rc, 1, got)
        self.assertEqual(got['pin_sweep_accepted'][0], 'FAILED')
        self.assertEqual(got['pin_sweep_done'][0], 'FAILED')
        self.assertEqual(got['pin_counts'][0], 'FAILED')

    def test_a_sweep_given_up(self):
        self.write('sweep-1-status.txt', skillput_status(sweep_last_ended='given-up', sweep_last_given_up='1'))
        self.assert_failed('pin_sweep_done')

    def test_a_sweep_not_forced(self):
        self.write('sweep-1-status.txt', skillput_status(sweep_last_why='first'))
        self.assert_failed('pin_sweep_done')


class TheSkillputPremises(Skillput):
    def test_instance_1_not_killed_by_its_hook(self):
        self.write('kill.tsv', 'killed_rc\t0\n')
        got = self.assert_premise('premise_restart')
        self.assertIn('killed_rc 137', got['premise_restart'][1])

    def test_the_hooks_words_missing(self):
        self.write('serve.log', 'skyzfsd: serving device 0 (added)\n')
        self.assert_premise('premise_restart')

    def test_one_instance(self):
        self.write('instances.tsv', '111\tadded\n')
        self.assert_premise('premise_restart')

    def test_the_same_process_twice(self):
        self.write('instances.tsv', '111\tadded\n111\ttaken-over\n')
        self.assert_premise('premise_restart')

    def test_instance_2_added_a_device(self):
        self.write('instances.tsv', '111\tadded\n222\tadded\n')
        self.assert_premise('premise_restart')

    def test_no_segment_after_instance_1s_last_commit(self):
        lines = skillput_e1()
        lines.append(req(900, 200 * S, 200 * S + 9, 'PUT', f'{P}commit/{"9" * 64}', outcome='aborted', status='-'))
        self.e1(lines)
        got = self.assert_premise('premise_orphans')
        self.assertIn('the segment phase has no garbage', got['premise_orphans'][1])

    def test_t2_not_published(self):
        self.write('ends.tsv', 't2\trefused store\n')
        got = self.assert_premise('premise_published')
        self.assertEqual(got['pin_nodeb_snap_t2'][0], 'NOT JUDGED')
        self.assertEqual(FakeNodeB.calls, [])

    def test_instance_2_does_not_sweep(self):
        self.write('sweep-1-before.txt', status(sweep_sweeping='0', sweeps_done='0'))
        self.assert_premise('premise_sweep_on')

    def test_a_delete_before_the_ask(self):
        self.append('proxy/put-log.tsv', req(900, ASK - 5 * S, ASK - 5 * S + 1, 'DELETE', O[1], status='204') + '\n')
        self.assert_premise('premise_one_sweep')

    def test_a_sweep_ended_before_the_ask(self):
        self.write('sweep-1-before.txt', status(sweeps_done='1'))
        self.assert_premise('premise_one_sweep')

    def test_an_orphan_not_listed_before(self):
        self.write('sweep-1-objects-before.tsv', objects([k for k in SKILLPUT_BEFORE if k != O[1]]))
        got = self.assert_premise('premise_listed_before')
        self.assertIn(O[1], got['premise_listed_before'][1])

    def test_an_orphan_young_at_the_reference(self):
        young = objects([k for k in SKILLPUT_BEFORE if k != O[2]]) + f'obj\t{O[2]}\t10\t{REF_MS - 16_000}\n'
        self.write('sweep-1-objects-before.tsv', young)
        got = self.assert_premise('premise_orphans_old')
        self.assertIn(O[2], got['premise_orphans_old'][1])

    def test_a_sweep_asked_before_instance_2_is_the_rigs_error(self):
        self.write('serve2-begin-ns.txt', f'{ASK + 1}\n')
        got, rc = self.judge()
        self.assertEqual(rc, 2)
        self.assertIn('before instance 2 began', got['rig_error'][1])

    def test_a_file_missing_is_the_rigs_error(self):
        os.remove(os.path.join(self.d, 'kill.tsv'))
        got, rc = self.judge()
        self.assertEqual(rc, 2)
        self.assertIn('no kill.tsv', got['rig_error'][1])


class TheSkillputControls(Skillput):
    """Each control catches a judge whose rule is broken."""

    def assert_missed(self, control):
        got, rc = self.judge()
        self.assertEqual(rc, 1, got)
        self.assertEqual(got[control][0], 'FAILED', got[control])
        self.assertIn('same', got[control][1])

    def test_a_collected_rule_that_reads_e1_alone(self):
        real = sc.collected
        with mock.patch.object(sc, 'collected', lambda keys, listings, e1, ask: real(keys, [], e1, ask)):
            self.assert_missed('ctl_seg_kept')

    def test_a_closure_rule_that_reads_the_snapshots_alone(self):
        real = sc.closure_touched
        with mock.patch.object(sc, 'closure_touched', lambda prefix, maps, rest, e1: real(
                prefix, [(lb, {n: c for n, c in m.items() if n.startswith('snap/')}) for lb, m in maps], rest, e1)):
            self.assert_missed('ctl_missing')

    def test_ctl_seg_kept_is_expected_caught(self):
        self.assertEqual(sc.EXPECTED['ctl_seg_kept'], {'skillput': 'caught'})
        self.assertEqual(sc.EXPECTED['ctl_missing']['skillput'], 'caught')

    def test_a_control_that_differs_from_expected_fails_even_when_caught(self):
        with mock.patch.dict(sc.EXPECTED, {'ctl_seg_kept': {'skillput': 'same'}}):
            got, rc = self.judge()
        self.assertEqual(rc, 1)
        self.assertEqual(got['ctl_seg_kept'][0], 'FAILED')
        self.assertIn('caught; EXPECTED same', got['ctl_seg_kept'][1])


class TheSkillputRules(unittest.TestCase):
    def test_orphan_segments(self):
        e1 = sc.read_put_log('\n'.join(skillput_e1()))
        keys, last = sc.orphan_segments(e1, SERVE2)
        # O3's PUT was aborted; instance 2's S4 and S5 are not instance 1's;
        # S1 to S3 came before the commit.
        self.assertEqual(keys, [O[1], O[2]])
        self.assertEqual(last, next(r['begin'] for r in e1 if r['key'] == f'{P}commit/{KP[1]}'))
        # No commit begun by instance 1: every segment it PUT is garbage.
        none = [ln for ln in skillput_e1() if f'commit/{KP[1]}' not in ln]
        keys, last = sc.orphan_segments(sc.read_put_log('\n'.join(none)), SERVE2)
        self.assertEqual((keys, last), (sorted([f'{P}seg/S{i}' for i in (1, 2, 3)] + [O[1], O[2]]), None))
        # A commit begun after a segment, even refused, takes it out.
        # (O1 begun at 109 s, O2 at 110 s.)
        later = skillput_e1() + [req(900, 109 * S + 1, 109 * S + 9, 'PUT', f'{P}commit/{"9" * 64}', outcome='refused',
                                     status='503')]
        self.assertEqual(sc.orphan_segments(sc.read_put_log('\n'.join(later)), SERVE2)[0], [O[2]])
        # A segment POSTed or GOT is not a PUT of it.
        odd = [ln.replace('\tPUT\t', '\tGET\t') if O[1] in ln else ln for ln in skillput_e1()]
        self.assertEqual(sc.orphan_segments(sc.read_put_log('\n'.join(odd)), SERVE2)[0], [O[2]])

    def test_killed_by_the_hook(self):
        good = ('killed_rc\t137\n', HOOK_LINE, '1\tadded\n2\ttaken-over\n')
        self.assertEqual(sc.killed_by_the_hook(*good), [])
        self.assertEqual(len(sc.killed_by_the_hook('killed_rc\t9\n', *good[1:])), 1)
        self.assertEqual(len(sc.killed_by_the_hook(good[0], HOOK_LINE.replace('PUT 5', 'PUT 4'), good[2])), 1)
        self.assertEqual(len(sc.killed_by_the_hook(*good[:2], '1\tadded\n2\ttaken-over\n3\tadded\n')), 1)
        self.assertEqual(len(sc.killed_by_the_hook(*good[:2], '1\tadded\n2\n')), 1)

    def test_hook_key(self):
        self.assertEqual(sc.hook_key(HOOK_LINE), O[2])
        self.assertIsNone(sc.hook_key('skyzfsd: serving device 0 (added)\n'))


# ------------------------------------------------------------------ senc
# A right senc run: splain's on an encrypted volume. Each of its four
# commits introduced one segment of two frames, 128 KiB of plaintext, all
# but 4 KiB of it reached; its stored length has two tags more.
SEG_PLAIN = 128 << 10
SEG_STORED = SEG_PLAIN + 32
SEG_LIVE = SEG_PLAIN - 4096
WORDS = 'nodeb: sb/0: the volume is encrypted: --plain does not read it; give --passphrase-file'


def sized(lines):
    """E1's lines with each segment PUT offered at its stored length."""
    out = []
    for ln in lines:
        f = ln.split('\t')
        if f[3] == 'PUT' and '/seg/' in f[4]:
            f[5] = str(SEG_STORED)
        out.append('\t'.join(f))
    return out


def senc_listing(keys, sizes=None, ref_ms=REF_MS, age_ms=600_000):
    sizes = sizes or {}
    return ''.join(f"obj\t{k}\t{sizes.get(k, SEG_STORED if '/seg/' in k else 10)}\t{ref_ms - age_ms}\n" for k in keys)


def senc_map(c, stored=SEG_STORED, data=SEG_LIVE, label=True):
    return (f'extent\t{c << 20}\t{data}\tdata\nparent\t{C[c - 1] if c > 1 else "none"}\nsegment\tseg{c}\t{stored}\n'
            f'segments\t1\t{stored}\nmap_data_bytes\t{data}\n' + ('segment_bytes\tstored\n' if label else ''))


def senc_status(before=False, **kw):
    kw = {'encryption': '1', 'key_id': '1', 'put_bytes_crypto': '900', 'refs_seq_high': '20' if before else '22',
          'refs_seq_mark': '12' if before else '21', **{k: '0' for k in sc.SENC_ZERO}, **kw}
    if before:
        return status(sweeps='0', sweeps_done='0', sweep_last_why='none', sweep_last_ended='none', **kw)
    return splain_status(**{'sweep_last_unsized_segments': '0', 'sweep_last_segment_bytes': str(4 * SEG_STORED),
                            'sweep_last_live_slice_bytes': str(4 * SEG_LIVE),
                            'sweep_last_dead_slice_bytes': str(4 * 4096), **kw})


def right_senc(d):
    right_splain(d)
    files = {
        'proxy/put-log.tsv': '\n'.join(sized(splain_e1())) + '\n',
        'sweep-1-before.txt': senc_status(before=True), 'sweep-1-status.txt': senc_status(),
        'sweep-1-objects-before.tsv': senc_listing(SPLAIN_BEFORE),
        'sweep-1-objects.tsv': senc_listing(SPLAIN_AFTER), 'objects-rest.tsv': senc_listing(SPLAIN_AFTER),
        'maps-log.tsv': ''.join(f"commit\t{C[c]}\t{C[c - 1] if c > 1 else 'none'}\t{10 * c}\t1\n"
                                for c in (4, 3, 2, 1)),
        'maps-log.rc': '0\n', 'maps-log.err': '', 'refs-maps.txt': f'head\t{C[4]}\t9\n',
        'plain-read.txt': WORDS + '\n', 'plain-read.rc': '2\n',
    }
    for c in range(1, 5):
        files[f'maps/{C[c]}.tsv'] = senc_map(c)
        files[f'maps/{C[c]}.rc'], files[f'maps/{C[c]}.err'] = '0\n', ''
    for fn, text in files.items():
        p = os.path.join(d, fn)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, 'w') as f:
            f.write(text)


SENC_PINS = ('pin_encrypted', 'pin_auth', 'pin_mark', 'pin_maps', 'pin_stored_lengths', 'pin_slices', 'pin_uploaded')


class Senc(Splain):
    def setUp(self):
        super().setUp()
        right_senc(self.d)

    def judge(self):
        with contextlib.redirect_stdout(io.StringIO()):
            lines, rc = sc.judge('senc', self.d)
        return {ln.split('\t')[0]: ln.split('\t', 2)[1:] for ln in lines}, rc

    def assert_failed(self, pin, *others):
        """PIN failed, and of senc's own pins no other but OTHERS; every control still caught. With pin_maps failed there
        are no live bytes: pin_uploaded and its control are not judged."""
        got, rc = self.judge()
        self.assertEqual(rc, 1, got)
        off = ('pin_uploaded', 'ctl_uploaded') if pin == 'pin_maps' else ()
        for p in SENC_PINS + (pin,):
            self.assertEqual(got[p][0], 'NOT JUDGED' if p in off else 'FAILED' if p == pin or p in others else 'ok',
                             (p, got[p]))
        for c in sc.SENC_CONTROLS:
            self.assertEqual(got[c][0], 'NOT JUDGED' if c in off else 'ok', (c, got[c]))
        return got[pin][1]


class TheRightSenc(Senc):
    def test_a_right_run_ends_0_every_line_holding(self):
        got, rc = self.judge()
        self.assertEqual(rc, 0, got)
        for k, (v, _) in got.items():
            self.assertIn(v, ('ok', 'INFO'), (k, v))
        for k in SENC_PINS + ('pin_t1_collected', 'pin_t2_kept', 'pin_counts', 'pin_closure', 'pin_not_put_again',
                              'pin_fsck', 'pin_nodeb_snap_t2', 'pin_nodeb_head', 'premise_chain', 'premise_carried',
                              'premise_segments_old'):
            self.assertEqual(got[k][0], 'ok', k)
        self.assertEqual({c for c in got if c.startswith('ctl_')}, set(sc.SENC_CONTROLS))
        for c in sc.SENC_CONTROLS:
            self.assertIn('caught; EXPECTED caught', got[c][1])
        self.assertEqual([c[0] for c in FakeNodeB.calls], ['cut-senc', 'cut-senc'])

    def test_the_stored_figure_is_judged_and_the_plaintext_one_is_info(self):
        got, _ = self.judge()
        lines = [ln.split('\t') for ln in sized(splain_e1())]
        u = sum(int(f[5]) for f in lines if f[3] == 'PUT' and int(f[1]) < ASK)
        self.assertIn(f'{u} stored bytes uploaded', got['pin_uploaded'][1])
        self.assertIn(f'{u / (4 * SEG_LIVE):.3f} times the {4 * SEG_LIVE} bytes of plaintext data the commits carry',
                      got['pin_uploaded'][1])
        self.assertIn('not criterion 1', got['pin_uploaded'][1])
        self.assertEqual(got['senc_uploaded_plain'][0], 'INFO')
        # The fixture's other objects are of 10 bytes, all taken as envelope where one is sealed: the refs, t1's and
        # t2's two keys each.
        refs = sum(1 for f in lines if f[3] == 'PUT' and f[4] == REFS and int(f[1]) < ASK)
        crypto = 4 * 32 + 10 * (refs + 4)
        self.assertIn(f"{u - crypto} bytes less the encryption's {crypto},", got['senc_uploaded_plain'][1])

    def test_main_judges_senc(self):
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(sc.main(['senc', self.d, '-', '-', '1024']), 0)

    def test_splain_reads_none_of_sencs_files_and_judges_none_of_its_lines(self):
        shutil.rmtree(os.path.join(self.d, 'maps'))
        with contextlib.redirect_stdout(io.StringIO()):
            lines, rc = sc.judge('splain', self.d)
        self.assertEqual(rc, 0, lines)
        self.assertFalse([ln for ln in lines if ln.split('\t')[0] in SENC_PINS])


class TheSencPins(Senc):
    def test_a_status_that_says_plain(self):
        self.write('sweep-1-status.txt', senc_status(encryption='0', key_id='0'))
        self.assertIn('encryption 0', self.assert_failed('pin_encrypted'))

    def test_node_bs_plain_read_ended_otherwise_than_2_with_the_words(self):
        for rc in ('0', '1', '4'):
            self.write('plain-read.rc', rc + '\n')
            self.assertIn(f'clone-of --plain ended {rc}', self.assert_failed('pin_encrypted'))

    def test_a_status_that_says_plain_before_the_sweep_alone(self):
        self.write('sweep-1-before.txt', senc_status(before=True, encryption='0'))
        self.assert_failed('pin_encrypted')

    def test_node_b_reads_the_volume_as_plain(self):
        self.write('plain-read.rc', '0\n')
        self.write('plain-read.txt', f'head\t{C[4]}\t9\n')
        self.assertIn('clone-of --plain ended 0', self.assert_failed('pin_encrypted'))

    def test_node_b_refused_the_plain_read_for_another_reason(self):
        self.write('plain-read.txt', 'nodeb: connection refused\n')
        self.assert_failed('pin_encrypted')

    def test_each_failed_authentication_and_refused_version(self):
        for k in sc.SENC_ZERO:
            with self.subTest(k):
                self.write('sweep-1-status.txt', senc_status(**{k: '1'}))
                self.assertIn(f'{k} 1', self.assert_failed('pin_auth'))

    def test_the_counters_not_in_the_status(self):
        self.write('sweep-1-status.txt', ''.join(ln + '\n' for ln in senc_status().splitlines()
                                                 if not ln.startswith('auth_failures_object ')))
        self.assertIn('auth_failures_object absent', self.assert_failed('pin_auth'))

    def test_no_mark_on_disk_after_the_sweep(self):
        self.write('sweep-1-status.txt', senc_status(refs_seq_mark='0'))
        self.assert_failed('pin_mark')

    def test_a_mark_under_the_version_accepted_before_the_sweep(self):
        self.write('sweep-1-status.txt', senc_status(refs_seq_mark='19'))
        self.assertIn('refs_seq_mark 19', self.assert_failed('pin_mark'))

    def test_a_commit_node_b_cannot_map(self):
        for rc in ('3', '4'):
            self.write(f'maps/{C[2]}.rc', rc + '\n')
            self.assertIn(f'ended {rc}', self.assert_failed('pin_maps'))

    def test_no_commit_node_b_can_map(self):
        for c in range(1, 5):
            self.write(f'maps/{C[c]}.rc', '4\n')
        got, rc = self.judge()
        self.assertEqual((rc, got['pin_maps'][0]), (1, 'FAILED'), got)
        self.assertNotIn('rig_error', got)
        for k in ('pin_stored_lengths', 'pin_uploaded', 'ctl_map_short', 'ctl_stored_length', 'ctl_uploaded'):
            self.assertEqual(got[k][0], 'NOT JUDGED', (k, got[k]))
        for k in ('pin_encrypted', 'pin_auth', 'pin_mark', 'pin_slices', 'pin_t1_collected', 'ctl_plain', 'ctl_auth',
                  'ctl_mark', 'ctl_stored_sizes'):
            self.assertEqual(got[k][0], 'ok', (k, got[k]))

    def test_a_chain_node_b_cannot_read_to_its_end(self):
        # C2 is not there: the log stops at C3 and ends 4.
        self.write('maps-log.tsv', f'commit\t{C[4]}\t{C[3]}\t40\t1\ncommit\t{C[3]}\t{C[2]}\t30\t1\n')
        self.write('maps-log.rc', '4\n')
        self.write('maps-log.err', 'the commit is not there\n')
        self.assertIn('log ended 4: the commit is not there', self.assert_failed('pin_maps'))

    def test_heads_commit_not_there(self):
        self.write('maps-log.tsv', '')
        self.write('maps-log.rc', '4\n')
        got, rc = self.judge()
        self.assertEqual((rc, got['pin_maps'][0], got['pin_uploaded'][0]), (1, 'FAILED', 'NOT JUDGED'), got)

    def test_a_count_of_data_its_runs_do_not_bear_out(self):
        # A byte over 1.5 times the data carried, and a count of one commit's data that would take it under.
        lines = sized(splain_e1())
        u = sum(int(f[5]) for f in (ln.split('\t') for ln in lines) if f[3] == 'PUT' and int(f[1]) < ASK)
        lines.append(req(950, 100 * S, 100 * S + 1, 'PUT', f'{P}seg/lost', outcome='refused', status='503').replace(
            '\t10\t10\t10\t', f'\t{4 * SEG_LIVE * 3 // 2 - u + 1}\t0\t0\t'))
        self.e1(lines)
        self.assert_failed('pin_uploaded')
        self.write(f'maps/{C[2]}.tsv', senc_map(2).replace(f'map_data_bytes\t{SEG_LIVE}', f'map_data_bytes\t{SEG_PLAIN}'))
        self.assertIn(f'map_data_bytes {SEG_PLAIN}, its data runs {SEG_LIVE}', self.assert_failed('pin_maps'))

    def test_a_map_whose_segments_hold_less_than_its_data(self):
        self.write(f'maps/{C[2]}.tsv', senc_map(2, stored=SEG_LIVE - 1))
        self.assertIn('> segments', self.assert_failed('pin_maps', 'pin_stored_lengths'))

    def test_a_map_whose_data_is_past_its_segments_plaintext(self):
        self.write(f'maps/{C[2]}.tsv', senc_map(2, data=SEG_PLAIN + 1))
        self.assertIn('the plaintext', self.assert_failed('pin_maps'))

    def test_a_segment_put_without_its_tags(self):
        lines = sized(splain_e1())
        i = next(i for i, ln in enumerate(lines) if '/seg/seg3\t' in ln)
        lines[i] = lines[i].replace(f'\t{SEG_STORED}\t', f'\t{SEG_PLAIN}\t')
        self.e1(lines)
        self.assertIn('seg/seg3', self.assert_failed('pin_stored_lengths'))

    def test_a_segment_listed_before_the_sweep_in_another_size(self):
        self.write('sweep-1-objects-before.tsv', senc_listing(SPLAIN_BEFORE, {f'{P}seg/seg1': SEG_PLAIN}))
        self.assertIn('E2', self.assert_failed('pin_stored_lengths'))

    def test_the_dead_slices_taken_from_the_stored_sizes(self):
        self.write('sweep-1-status.txt', senc_status(sweep_last_dead_slice_bytes=str(4 * (4096 + 32))))
        self.assertIn('live', self.assert_failed('pin_slices'))

    def test_the_segment_bytes_not_the_stored_ones(self):
        self.write('sweep-1-status.txt', senc_status(sweep_last_segment_bytes=str(4 * SEG_PLAIN)))
        self.assertIn('sweep_last_segment_bytes', self.assert_failed('pin_slices'))

    def test_an_unsized_segment(self):
        self.write('sweep-1-status.txt', senc_status(sweep_last_unsized_segments='1'))
        self.assertIn('unsized', self.assert_failed('pin_slices'))

    def test_a_segment_left_in_a_length_no_seal_gives(self):
        # One frame and 16 bytes of the next.
        self.write('sweep-1-objects.tsv', senc_listing(SPLAIN_AFTER, {f'{P}seg/seg1': (64 << 10) + 32}))
        self.assertIn("no sealed segment's length", self.assert_failed('pin_slices'))

    def test_the_uploaded_bytes_over_1_5_times_the_data_carried(self):
        lines = sized(splain_e1())
        # A segment no commit names, of the bytes that take U over: its PUT refused counts as well.
        lines.append(req(950, 100 * S, 100 * S + 1, 'PUT', f'{P}seg/lost', outcome='refused', status='503').replace(
            '\t10\t10\t10\t', f'\t{2 * SEG_STORED}\t0\t0\t'))
        self.e1(lines)
        self.assertRegex(self.assert_failed('pin_uploaded'), 'over 1.5; not criterion 1')

    def test_the_encryptions_overhead_counts_against_the_1_5(self):
        live = 4 * SEG_LIVE
        self.assertEqual(sc.uploaded_over(live * 3 // 2, live), [])
        self.assertTrue(sc.uploaded_over(live * 3 // 2 + 1, live))
        # What the course offers at 1.5 times by its plaintext is over it by its stored bytes.
        lines = sized(splain_e1())
        u = sum(int(f[5]) for f in (ln.split('\t') for ln in lines) if f[3] == 'PUT' and int(f[1]) < ASK)
        lines.append(req(950, 100 * S, 100 * S + 1, 'PUT', f'{P}node/more').replace(
            '\t10\t10\t10\t', f'\t{live * 3 // 2 - u + 1}\t0\t0\t'))
        self.e1(lines)
        self.assert_failed('pin_uploaded')
        got, _ = self.judge()
        self.assertIn('1.498 times', got['senc_uploaded_plain'][1])

    def test_a_put_after_the_ask_is_not_counted(self):
        self.e1(sized(splain_e1()) + [req(950, ASK + S, ASK + S + 1, 'PUT', f'{P}node/more').replace(
            '\t10\t10\t10\t', f'\t{100 * SEG_STORED}\t0\t0\t')])
        self.assertEqual(self.judge()[1], 0)

    def test_splains_pins_are_sencs_too(self):
        self.write('sweep-1-objects.tsv', senc_listing(SPLAIN_AFTER + [T1_KEYS[1]]))
        self.assert_failed('pin_t1_collected')

    def test_node_b_cannot_read_head(self):
        FakeNodeB.FAIL = {'head': 'files'}
        self.assert_failed('pin_nodeb_head')


class TheSencPremises(Senc):
    def rows(self, *cs):
        return ''.join(f"commit\t{C[c]}\t{C[c - 1] if c > 1 else 'none'}\t{10 * c}\t1\n" for c in cs)

    def test_a_log_that_is_not_the_whole_chain(self):
        for rows, words in ((self.rows(4, 2, 1), 'the next row'), (self.rows(3, 2, 1), 'the log begins at'),
                            (self.rows(4, 3, 2), 'the next row none'), ('commit\tnone\n', 'no row'),
                            (self.rows(4, 3, 3, 2, 1), 'twice')):
            with self.subTest(words):
                self.write('maps-log.tsv', rows)
                self.assertIn(words, self.assert_premise('premise_chain')['premise_chain'][1])

    def test_a_log_that_stopped_early_still_begins_at_head_without_a_gap(self):
        self.write('maps-log.rc', '4\n')
        self.write('maps-log.tsv', self.rows(3))
        self.assertIn('begins at', self.assert_premise('premise_chain')['premise_chain'][1])

    def test_a_map_of_another_parent_than_the_logs(self):
        self.write(f'maps/{C[3]}.tsv', senc_map(3).replace(C[2], C[1]))
        self.assertIn('the map of', self.assert_premise('premise_chain')['premise_chain'][1])

    def test_no_data_carried(self):
        for c in range(1, 5):
            self.write(f'maps/{C[c]}.tsv', senc_map(c, data=0))
        got, rc = self.judge()
        self.assertEqual((rc, got['premise_carried'][0]), (2, 'ERROR'), got)

    def test_a_segment_kept_for_its_age(self):
        text = senc_listing([k for k in SPLAIN_AFTER if k != f'{P}seg/seg4']) \
            + senc_listing([f'{P}seg/seg4'], age_ms=16_000)
        self.write('sweep-1-objects.tsv', text)
        self.assertIn('seg4', self.assert_premise('premise_segments_old')['premise_segments_old'][1])

    def test_a_map_without_the_stored_line_is_the_rigs_error(self):
        self.write(f'maps/{C[2]}.tsv', senc_map(2, label=False))
        got, rc = self.judge()
        self.assertEqual(rc, 2)
        self.assertIn('lacks the line segment_bytes stored', got['rig_error'][1])

    def test_a_file_missing_is_the_rigs_error(self):
        for fn in ('maps-log.tsv', 'maps-log.rc', 'refs-maps.txt', f'maps/{C[3]}.rc', 'plain-read.txt'):
            right_senc(self.d)
            os.unlink(os.path.join(self.d, fn))
            got, rc = self.judge()
            self.assertEqual(rc, 2)
            self.assertIn(f'no {fn}', got['rig_error'][1])


class TheSencControls(Senc):
    """Each control catches a judge whose rule is broken."""

    def assert_missed(self, control, rule, broken):
        with mock.patch.object(sc, rule, broken):
            got, rc = self.judge()
        self.assertEqual(rc, 1, got)
        self.assertEqual(got[control][0], 'FAILED', got[control])
        self.assertIn('same', got[control][1])

    def test_a_rule_that_finds_nothing_misses_its_control(self):
        for control, rule in (('ctl_plain', 'not_encrypted'), ('ctl_auth', 'auth_failed'),
                              ('ctl_mark', 'mark_behind'), ('ctl_map_short', 'maps_wrong'),
                              ('ctl_stored_length', 'lengths_differ'), ('ctl_stored_sizes', 'slices_differ'),
                              ('ctl_uploaded', 'uploaded_over')):
            with self.subTest(control):
                self.assert_missed(control, rule, lambda *a: [])

    def test_an_auth_rule_that_reads_the_frames_alone(self):
        self.assert_missed('ctl_auth', 'auth_failed',
                           lambda st: [] if st.get('auth_failures_frame') == '0' else ['frame'])

    def test_a_length_rule_that_reads_the_listing_alone(self):
        real = sc.lengths_differ
        self.assert_missed('ctl_stored_length', 'lengths_differ', lambda maps, p, e1, listed: real(
            maps, p, [{'method': 'PUT', 'outcome': 'ok', 'key': k, 'offered': v[0]} for k, v in listed.items()],
            listed))

    def test_a_slices_rule_that_sums_the_stored_sizes(self):
        with mock.patch.object(sc.eff_check, 'plain_len', lambda n: n):
            got, rc = self.judge()
        self.assertEqual(rc, 1)
        self.assertEqual(got['ctl_stored_sizes'][0], 'FAILED')
        self.assertEqual(got['pin_slices'][0], 'FAILED')


class TheCourseCommands(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.mkdtemp()

    def tearDown(self):
        shutil.rmtree(self.d)

    def file(self, fn, text):
        p = os.path.join(self.d, fn)
        with open(p, 'w') as f:
            f.write(text)
        return p

    def run_main(self, *args):
        o = io.StringIO()
        with contextlib.redirect_stdout(o), contextlib.redirect_stderr(io.StringIO()):
            rc = sc.main(list(args))
        return rc, o.getvalue()

    def test_last_write(self):
        log = self.file('l.tsv', '\n'.join(e1_lines()) + '\n')
        rc, out = self.run_main('last-write', log, REFS)
        self.assertEqual(rc, 0)
        self.assertEqual(int(out), 112 * S + 1000)
        rc, out = self.run_main('last-write', self.file('e.tsv', ''), REFS)
        self.assertEqual((rc, out.strip()), (0, '0'))
        self.assertEqual(self.run_main('last-write', os.path.join(self.d, 'none'), REFS)[0], 2)

    def test_quiet_after(self):
        st = self.file('s.txt', status())
        rc, _ = self.run_main('quiet-after', self.file('o.tsv', objects([REFS] + LEFT)), st, REFS)
        self.assertEqual(rc, 0)
        rc, out = self.run_main('quiet-after', self.file('y.tsv', objects([REFS] + LEFT, age_ms=1000)), st, REFS)
        self.assertEqual(rc, 1)
        self.assertIn('seg/seg3', out)
        self.assertEqual(self.run_main('quiet-after', self.file('b.tsv', 'x\n'), st, REFS)[0], 2)


if __name__ == '__main__':
    unittest.main()
