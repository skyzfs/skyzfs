#!/usr/bin/env python3
"""Tests of agent_bound_check.py: a bound course whose every line holds,
built in a temporary directory with a fake node B, and each line made to
fail by one change."""
import contextlib
import io
import os
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import agent_bound_check as abc  # noqa: E402
import nodeb_check  # noqa: E402
from cut_check import RigError  # noqa: E402

T = 'skz-20261203-0001'
TXG = 40
U = 7
COMMIT = 'c' * 64
SUMS = {'t1': 'a' * 64, 't2': 'b' * 64}
DEV = 512 << 20
VOLUME_BLOCKS = DEV // 4096


def keys_line(**kw):
    base = {'upload_state': '7', 'upload_cut': '0', 'uploaded': '0', 'uploaded_whole': '0', 'upload_rule': 'none',
            'upload_blocks': '0', 'upload_zero_blocks': '0',
            'cuts': '12', 'cuts_held': '2', 'cuts_abandoned': '1', 'cut_copied_bytes': '1000',
            'publish_last': '', 'publish_last_cut': '0'}
    base.update({k: str(v) for k, v in kw.items()})
    return '\t'.join(f'{k}={base[k]}' for k in abc_keys())


def abc_keys():
    return ('upload_state', 'upload_cut', 'uploaded', 'uploaded_whole', 'upload_rule', 'upload_blocks',
            'upload_zero_blocks', 'cuts', 'cuts_held',
            'cuts_abandoned', 'cut_copied_bytes', 'publish_last', 'publish_last_cut')


class FakeNodeB:
    """Node B over a bucket whose snap/T holds TRUTH's files."""
    truth = dict(SUMS)
    broken = None
    calls = []

    def __init__(self, rdir, logdev):
        self.rdir, self.logdev = rdir, logdev

    def verify(self, volume, ref, snap, want, damaged):
        FakeNodeB.calls.append((volume, ref, snap, damaged))
        s = nodeb_check.Seen()
        for st in nodeb_check.STAGES:
            if st == FakeNodeB.broken:
                s.put(st, False, 'broken')
                return s
            if st == 'files' and want != FakeNodeB.truth:
                s.put(st, False, 'a digest differs')
                continue
            s.put(st, True, 'fine')
        return s


class Course:
    """A course directory that holds, written by write()."""

    def __init__(self, d):
        self.d = d
        self.b = os.path.join(d, 'b')
        os.makedirs(self.b)
        self.files = {
            'name.txt': T + '\n',
            '../published.tsv': f'b\t{T}\t{TXG}\t123\t-\n',
            f'../snap-{T}.sha256': ''.join(f'{v}  {k}\n' for k, v in sorted(SUMS.items())),
            'status-leased.txt': 'lease held\ncuts 0\nuploaded 0\n',
            'status-frozen.txt': 'lease unsure\ncuts 12\ncuts_abandoned 1\nuploaded 0\n',
            'writes.txt': '9\n',
            'status-write-9.txt': 'cut_copied_bytes 270000000\ncut_bound_bytes 268435456\ncuts_abandoned 1\n',
            'after-thaw.tsv': '\n'.join([
                '0\t' + keys_line(upload_state=10),
                '61\t' + keys_line(upload_state=5, upload_cut=U),
                '64\t' + keys_line(upload_state=7, upload_cut=U),
                '66\t' + keys_line(upload_state=3, uploaded=1, uploaded_whole=1, upload_rule='whole', upload_blocks=VOLUME_BLOCKS - 10,
                                    upload_zero_blocks=10,
                                     publish_last=T, publish_last_cut=U),
            ]) + '\n',
            'publish.rc': '0\n',
            'snaprow.txt': f'ref\t{COMMIT}\t1\nsnaprow\tst\t{U}\t{TXG + 5}\t{COMMIT}\t{T}\t100\t{"d" * 64}\n'
                           f'manifest\t100\t{"d" * 64}\tmatches\n',
        }

    def write(self):
        for k, v in self.files.items():
            p = os.path.normpath(os.path.join(self.b, k))
            if v is None:
                if os.path.exists(p):
                    os.unlink(p)
                continue
            with open(p, 'w') as f:
                f.write(v)


class Base(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.c = Course(self.tmp.name)
        self.saved = nodeb_check.NodeB
        abc.nodeb_check.NodeB = FakeNodeB
        FakeNodeB.truth = dict(SUMS)
        FakeNodeB.broken = None
        FakeNodeB.calls = []

    def tearDown(self):
        abc.nodeb_check.NodeB = self.saved
        self.tmp.cleanup()

    def run_check(self):
        self.c.write()
        with contextlib.redirect_stdout(io.StringIO()):
            rc = abc.main(['abound', self.c.d, str(DEV)])
        with open(os.path.join(self.c.d, 'results.tsv')) as f:
            lines = {ln.split('\t')[0]: ln.split('\t')[1:] for ln in f.read().splitlines()}
        return rc, lines

    def verdict(self, lines, key):
        return lines[key][0]


class Holds(Base):
    def test_a_course_that_holds_passes_every_line(self):
        rc, lines = self.run_check()
        self.assertEqual(rc, 0, lines)
        for k in ('premise_first_cut', 'premise_abandoned', 'premise_seen', 'pin_published', 'pin_first_after',
                  'pin_whole', 'pin_carried', 'pin_nodeb', 'ctl_digest'):
            self.assertEqual(self.verdict(lines, k), 'ok', (k, lines[k]))
        self.assertEqual(self.verdict(lines, 'obs_bound'), 'INFO')
        self.assertIn('9 files of 32 MiB', lines['obs_bound'][1])
        self.assertIn('66 s after the thaw', lines['obs_bound'][1])

    def test_node_b_is_asked_for_snap_t_of_the_course_volume_twice(self):
        self.run_check()
        self.assertEqual(FakeNodeB.calls, [('cut-abound', f'snap/{T}', T, False)] * 2)


class Premises(Base):
    def test_a_cut_before_the_pool_is_the_rigs_error(self):
        self.c.files['status-leased.txt'] = 'lease held\ncuts 1\nuploaded 0\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)
        self.assertEqual(self.verdict(lines, 'premise_first_cut'), 'ERROR')

    def test_no_lease_before_the_freeze_is_the_rigs_error(self):
        self.c.files['status-leased.txt'] = 'lease none\ncuts 0\nuploaded 0\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)
        self.assertEqual(self.verdict(lines, 'premise_first_cut'), 'ERROR')

    def test_no_abandonment_is_the_rigs_error(self):
        self.c.files['status-frozen.txt'] = 'lease unsure\ncuts 12\ncuts_abandoned 0\nuploaded 0\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)
        self.assertEqual(self.verdict(lines, 'premise_abandoned'), 'ERROR')

    def test_an_upload_while_frozen_is_the_rigs_error(self):
        self.c.files['status-frozen.txt'] = 'lease unsure\ncuts 12\ncuts_abandoned 1\nuploaded 1\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)
        self.assertEqual(self.verdict(lines, 'premise_abandoned'), 'ERROR')

    def test_no_cut_seen_under_way_before_the_first_commit_is_the_rigs_error(self):
        self.c.files['after-thaw.tsv'] = '\n'.join([
            '0\t' + keys_line(upload_state=10),
            '66\t' + keys_line(upload_state=3, uploaded=1, uploaded_whole=1, upload_rule='whole', upload_blocks=VOLUME_BLOCKS - 10,
                                    upload_zero_blocks=10,
                                publish_last=T, publish_last_cut=U)]) + '\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)
        self.assertEqual(self.verdict(lines, 'premise_seen'), 'ERROR')
        self.assertNotIn('pin_first_after', lines)
        self.assertEqual(self.verdict(lines, 'pin_nodeb'), 'ok')

    def test_a_first_read_that_already_counts_a_commit_leaves_u_unknown(self):
        self.c.files['after-thaw.tsv'] = '0\t' + keys_line(upload_state=3, uploaded=1, uploaded_whole=1,
                                                             upload_rule='whole', publish_last=T) + '\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)
        self.assertEqual(self.verdict(lines, 'premise_seen'), 'ERROR')


class Pins(Base):
    def test_t_not_named_published_fails(self):
        self.c.files['after-thaw.tsv'] = '\n'.join([
            '0\t' + keys_line(upload_state=10),
            '61\t' + keys_line(upload_state=5, upload_cut=U),
            '900\t' + keys_line(upload_state=8, upload_cut=0)]) + '\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)  # the cut under way was never committed: premise_seen
        self.assertEqual(self.verdict(lines, 'pin_published'), 'FAILED')
        self.assertNotIn('pin_nodeb', lines)

    def test_a_publish_that_failed_fails(self):
        self.c.files['publish.rc'] = '4\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(self.verdict(lines, 'pin_published'), 'FAILED')

    def test_no_snap_t_on_node_b_fails(self):
        self.c.files['snaprow.txt'] = 'ref\tnone\nsnaprow\tnone\nmanifest\tnone\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(self.verdict(lines, 'pin_published'), 'FAILED')

    def test_a_course_verdict_fails(self):
        self.c.files['verdicts.tsv'] = 'daemon_stopped\tskyzfsd serve ended with 1 on SIGTERM\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(self.verdict(lines, 'course_daemon_stopped'), 'FAILED')

    def test_a_row_of_another_cut_fails(self):
        self.c.files['snaprow.txt'] = self.c.files['snaprow.txt'].replace(f'st\t{U}\t', f'st\t{U + 1}\t')
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(self.verdict(lines, 'pin_first_after'), 'FAILED')

    def test_a_row_below_t_fails(self):
        self.c.files['snaprow.txt'] = self.c.files['snaprow.txt'].replace(f'\t{TXG + 5}\t', f'\t{TXG - 1}\t')
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(self.verdict(lines, 'pin_first_after'), 'FAILED')

    def test_a_first_commit_by_delta_fails(self):
        self.c.files['after-thaw.tsv'] = self.c.files['after-thaw.tsv'].replace('upload_rule=whole', 'upload_rule=delta')
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(self.verdict(lines, 'pin_whole'), 'FAILED')

    def test_two_commits_in_one_read_judge_only_the_whole_count(self):
        self.c.files['after-thaw.tsv'] = self.c.files['after-thaw.tsv'].replace(
            'uploaded=1\tuploaded_whole=1\tupload_rule=whole', 'uploaded=2\tuploaded_whole=1\tupload_rule=delta')
        rc, lines = self.run_check()
        self.assertEqual(rc, 0, lines)
        self.assertIn('only uploaded_whole judged', lines['pin_whole'][1])

    def test_two_commits_in_one_read_and_none_whole_fail(self):
        self.c.files['after-thaw.tsv'] = self.c.files['after-thaw.tsv'].replace(
            'uploaded=1\tuploaded_whole=1\tupload_rule=whole', 'uploaded=2\tuploaded_whole=0\tupload_rule=delta')
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(self.verdict(lines, 'pin_whole'), 'FAILED')

    def test_a_first_commit_of_only_the_blocks_after_the_seed_fails(self):
        self.c.files['after-thaw.tsv'] = self.c.files['after-thaw.tsv'].replace(
            f'upload_blocks={VOLUME_BLOCKS - 10}', f'upload_blocks={VOLUME_BLOCKS // 2}')
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(self.verdict(lines, 'pin_carried'), 'FAILED')
        self.assertIn('not carried', lines['pin_carried'][1])

    def test_a_first_commit_of_more_blocks_than_the_volume_fails(self):
        self.c.files['after-thaw.tsv'] = self.c.files['after-thaw.tsv'].replace(
            f'upload_blocks={VOLUME_BLOCKS - 10}', f'upload_blocks={VOLUME_BLOCKS}')
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(self.verdict(lines, 'pin_carried'), 'FAILED')

    def test_two_commits_in_one_read_judge_at_least_the_volume(self):
        t = self.c.files['after-thaw.tsv'].replace('uploaded=1\tuploaded_whole=1\tupload_rule=whole',
                                                   'uploaded=2\tuploaded_whole=1\tupload_rule=delta')
        self.c.files['after-thaw.tsv'] = t.replace(f'upload_blocks={VOLUME_BLOCKS - 10}',
                                                   f'upload_blocks={VOLUME_BLOCKS + 50}')
        rc, lines = self.run_check()
        self.assertEqual(rc, 0, lines)
        self.assertIn('at least the volume judged', lines['pin_carried'][1])
        self.c.files['after-thaw.tsv'] = t.replace(f'upload_blocks={VOLUME_BLOCKS - 10}', 'upload_blocks=100')
        os.unlink(os.path.join(self.c.d, 'results.tsv'))
        rc, lines = self.run_check()
        self.assertEqual(self.verdict(lines, 'pin_carried'), 'FAILED')

    def test_a_read_without_the_block_counts_fails(self):
        self.c.files['after-thaw.tsv'] = self.c.files['after-thaw.tsv'].replace(
            f'upload_blocks={VOLUME_BLOCKS - 10}', 'upload_blocks=')
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(self.verdict(lines, 'pin_carried'), 'FAILED')

    def test_no_dev_bytes_is_a_usage_error(self):
        with self.assertRaises(SystemExit):
            abc.main(['abound', self.c.d])

    def test_node_b_failing_at_any_stage_fails(self):
        for st in nodeb_check.STAGES:
            with self.subTest(stage=st):
                FakeNodeB.broken = st
                rc, lines = self.run_check()
                self.assertEqual(rc, 1)
                self.assertEqual(self.verdict(lines, 'pin_nodeb'), 'FAILED')
                os.unlink(os.path.join(self.c.d, 'results.tsv'))

    def test_node_b_with_other_files_fails_and_the_control_is_caught(self):
        FakeNodeB.truth = {**SUMS, 't1': 'e' * 64}
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(self.verdict(lines, 'pin_nodeb'), 'FAILED')

    def test_a_control_that_is_missed_fails(self):
        orig = FakeNodeB.verify

        def blind(self, volume, ref, snap, want, damaged):
            return orig(self, volume, ref, snap, FakeNodeB.truth, damaged)
        FakeNodeB.verify = blind
        try:
            rc, lines = self.run_check()
        finally:
            FakeNodeB.verify = orig
        self.assertEqual(rc, 1)
        self.assertEqual(self.verdict(lines, 'pin_nodeb'), 'ok')
        self.assertEqual(self.verdict(lines, 'ctl_digest'), 'FAILED')
        self.assertIn('missed', lines['ctl_digest'][1])


class Rig(Base):
    def test_no_name_is_the_rigs_error(self):
        self.c.files['name.txt'] = None
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)
        self.assertEqual(self.verdict(lines, 'rig_error'), 'ERROR')

    def test_not_the_course_is_the_rigs_error(self):
        self.c.write()
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(abc.main(['aplain', self.c.d, str(DEV)]), 2)

    def test_a_verdicts_line_that_does_not_read_is_the_rigs_error(self):
        self.c.files['verdicts.tsv'] = 'Not A Pin\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)


class Parts(unittest.TestCase):
    def test_first_commit_finds_u_in_the_read_before(self):
        rows = abc.read_after_thaw('0\tuploaded=0\tupload_cut=0\n3\tuploaded=0\tupload_cut=5\n'
                                   '9\tuploaded=1\tupload_cut=0\n')
        u, keys, i = abc.first_commit(rows)
        self.assertEqual((u, keys['uploaded'], i), (5, '1', 2))

    def test_first_commit_with_none_uploaded(self):
        self.assertEqual(abc.first_commit(abc.read_after_thaw('0\tuploaded=0\tupload_cut=5\n')), (None, None, None))

    def test_after_thaw_lines_that_do_not_read(self):
        for text in ('x\tuploaded=0\n', '0\tuploaded\n'):
            with self.subTest(text=text), self.assertRaises(RigError):
                abc.read_after_thaw(text)

    def test_changed_digest_changes_one_file_only(self):
        got = abc.changed_digest(SUMS)
        self.assertNotEqual(got['t1'], SUMS['t1'])
        self.assertEqual(got['t2'], SUMS['t2'])
        self.assertEqual(len(got['t1']), 64)
        with self.assertRaises(RigError):
            abc.changed_digest({})

    def test_the_agent_check_hands_abound_on(self):
        import agent_check
        self.assertIn('abound', agent_check.agent_bound_check.COURSES)
        self.assertNotIn('abound', agent_check.COURSES)


if __name__ == '__main__':
    unittest.main()
