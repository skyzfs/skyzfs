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
