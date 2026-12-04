#!/usr/bin/env python3
"""Tests of agent_bound_check.py: a bound course whose every line holds,
built in a temporary directory with a fake node B, and each line made to
fail by one change."""
import contextlib
import inspect
import io
import os
import re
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
NO_MISMATCH = 'upload_mismatches 0\nupload_abandoned_at_mismatch 0\n'


def keys_line(**kw):
    base = {'upload_state': '7', 'upload_cut': '0', 'uploaded': '0', 'uploaded_whole': '0', 'upload_rule': 'none',
            'upload_blocks': '0', 'upload_zero_blocks': '0', 'upload_mismatches': '0',
            'upload_abandoned_at_mismatch': '0', 'cuts': '12', 'cuts_held': '2', 'cuts_abandoned': '1', 'cut_copied_bytes': '1000',
            'publish_last': '', 'publish_last_cut': '0'}
    base.update({k: str(v) for k, v in kw.items()})
    return '\t'.join(f'{k}={base[k]}' for k in abc_keys())


def abc_keys():
    return ('upload_state', 'upload_cut', 'uploaded', 'uploaded_whole', 'upload_rule', 'upload_blocks',
            'upload_zero_blocks', 'upload_mismatches', 'upload_abandoned_at_mismatch', 'cuts', 'cuts_held',
            'cuts_abandoned', 'cut_copied_bytes', 'publish_last', 'publish_last_cut')


class FakeNodeB:
    """Node B over a bucket whose snap/T holds TRUTH's files."""
    truth = dict(SUMS)
    broken = None
    calls = []
    raises = None
    ctl_stage = 'files'
    hangs = None
    userland = []

    def __init__(self, rdir, logdev):
        self.rdir, self.logdev = rdir, logdev

    def verify(self, volume, ref, snap, want, damaged, userland_first=False):
        FakeNodeB.calls.append((volume, ref, snap, damaged))
        FakeNodeB.userland.append(userland_first)
        if FakeNodeB.raises:
            raise RigError(FakeNodeB.raises)
        s = nodeb_check.Seen()
        for st in nodeb_check.STAGES:
            if st == FakeNodeB.hangs:
                s.put(st, False, f'the {st} did not end')
                s.hung = st
                return s
            if st == FakeNodeB.broken:
                s.put(st, False, 'broken')
                return s
            if st == FakeNodeB.ctl_stage and want != FakeNodeB.truth:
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
            'status-leased.txt': 'lease held\ncuts 0\nuploaded 0\n' + NO_MISMATCH,
            'status-frozen.txt': 'lease unsure\ncuts 12\ncuts_abandoned 1\nuploaded 0\n' + NO_MISMATCH,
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
        FakeNodeB.raises = None
        FakeNodeB.ctl_stage = 'files'
        FakeNodeB.hangs = None
        FakeNodeB.userland = []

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
                  'pin_held', 'pin_no_mismatch', 'pin_whole', 'pin_nodeb', 'ctl_digest'):
            self.assertEqual(self.verdict(lines, k), 'ok', (k, lines[k]))
        self.assertNotIn('pin_carried', lines)
        self.assertEqual(self.verdict(lines, 'obs_bound'), 'INFO')
        self.assertEqual(self.verdict(lines, 'obs_read_whole'), 'INFO')
        self.assertIn('every block', lines['obs_read_whole'][1])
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
        # D5 of #201's review: no commit after the thaw is the daemon's
        # verdict, not the rig's error.
        self.assertEqual(rc, 1)
        self.assertEqual(self.verdict(lines, 'premise_seen'), 'INFO')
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

    def test_a_whole_commit_that_read_part_of_the_volume_is_only_seen(self):
        """B3 of #201's review: a whole cut reads every block whatever its
        maps, so the blocks are an observation and not a pin of the map."""
        self.c.files['after-thaw.tsv'] = self.c.files['after-thaw.tsv'].replace(
            f'upload_blocks={VOLUME_BLOCKS - 10}', f'upload_blocks={VOLUME_BLOCKS // 2}')
        rc, lines = self.run_check()
        self.assertEqual(rc, 0, lines)
        self.assertEqual(self.verdict(lines, 'obs_read_whole'), 'INFO')
        self.assertIn('not every block', lines['obs_read_whole'][1])

    def test_a_first_commit_of_a_cut_made_after_the_thaw_fails(self):
        """The heir of a dropped map: the uploader gives its cuts up at a
        mismatch and commits a later cut whole (#201's review, B3)."""
        self.c.files['status-frozen.txt'] = self.c.files['status-frozen.txt'].replace('cuts 12', f'cuts {U - 1}')
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(self.verdict(lines, 'pin_held'), 'FAILED')
        self.assertIn(f'newer than the {U - 1} cuts', lines['pin_held'][1])

    def test_u_as_the_newest_cut_before_the_thaw_holds(self):
        self.c.files['status-frozen.txt'] = self.c.files['status-frozen.txt'].replace('cuts 12', f'cuts {U}')
        rc, lines = self.run_check()
        self.assertEqual(rc, 0, lines)

    def test_a_mismatch_before_the_first_commit_fails(self):
        orig = self.c.files['after-thaw.tsv']
        for k in ('upload_mismatches', 'upload_abandoned_at_mismatch'):
            with self.subTest(key=k):
                rows = orig.split('\n')
                rows[1] = rows[1].replace(f'{k}=0', f'{k}=1')
                self.c.files['after-thaw.tsv'] = '\n'.join(rows)
                rc, lines = self.run_check()
                self.assertEqual(rc, 1)
                self.assertEqual(self.verdict(lines, 'pin_no_mismatch'), 'FAILED')
                self.assertIn(f'{k} 1 in the read 61 s', lines['pin_no_mismatch'][1])
                os.unlink(os.path.join(self.c.d, 'results.tsv'))

    def test_a_mismatch_with_the_store_frozen_fails(self):
        self.c.files['status-frozen.txt'] = self.c.files['status-frozen.txt'].replace(
            'upload_mismatches 0', 'upload_mismatches 2')
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertIn('status-frozen.txt', lines['pin_no_mismatch'][1])

    def test_a_mismatch_after_the_first_commit_is_not_judged(self):
        self.c.files['after-thaw.tsv'] += '70\t' + keys_line(upload_state=3, uploaded=1, uploaded_whole=1,
                                                              upload_rule='whole', upload_mismatches=1,
                                                              publish_last=T, publish_last_cut=U) + '\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 0, lines)

    def test_a_status_without_the_mismatch_counts_is_the_rigs_error(self):
        self.c.files['status-leased.txt'] = 'lease held\ncuts 0\nuploaded 0\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)
        self.assertEqual(self.verdict(lines, 'rig_error'), 'ERROR')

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

        def blind(self, volume, ref, snap, want, damaged, userland_first=False):
            return orig(self, volume, ref, snap, FakeNodeB.truth, damaged, userland_first)
        FakeNodeB.verify = blind
        try:
            rc, lines = self.run_check()
        finally:
            FakeNodeB.verify = orig
        self.assertEqual(rc, 1)
        self.assertEqual(self.verdict(lines, 'pin_nodeb'), 'ok')
        self.assertEqual(self.verdict(lines, 'ctl_digest'), 'FAILED')
        self.assertIn('missed', lines['ctl_digest'][1])


class Precedence(Base):
    def test_a_control_caught_at_another_stage_fails(self):
        """A plant of #201's review: ctl_digest counted as caught anywhere."""
        FakeNodeB.ctl_stage = 'import'
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(self.verdict(lines, 'pin_nodeb'), 'ok')
        self.assertEqual(self.verdict(lines, 'ctl_digest'), 'FAILED')
        self.assertIn('caught at import', lines['ctl_digest'][1])

    def test_node_b_failing_beside_a_failed_premise_is_a_verdict(self):
        """pin_nodeb judges the published cut whatever the set-up was
        (second look at #201, D11): exit 1 beside a failed premise."""
        self.c.files['status-leased.txt'] = self.c.files['status-leased.txt'].replace('cuts 0', 'cuts 3')
        FakeNodeB.broken = 'copies'
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(self.verdict(lines, 'premise_first_cut'), 'ERROR')
        self.assertEqual(self.verdict(lines, 'pin_nodeb'), 'FAILED')

    def test_a_gated_pin_beside_a_failed_premise_is_still_the_rigs_error(self):
        self.c.files['status-leased.txt'] = self.c.files['status-leased.txt'].replace('cuts 0', 'cuts 3')
        self.c.files['after-thaw.tsv'] = self.c.files['after-thaw.tsv'].replace(
            'upload_rule=whole', 'upload_rule=delta')
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)

    def test_node_b_judges_in_userland_first(self):
        self.run_check()
        self.assertEqual(FakeNodeB.userland, [True, True])

    def test_a_node_b_step_that_does_not_end_fails_and_tries_no_control(self):
        FakeNodeB.hangs = 'import'
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(self.verdict(lines, 'pin_nodeb'), 'FAILED')
        self.assertEqual(self.verdict(lines, 'ctl_digest'), 'ERROR')
        self.assertIn('did not end', lines['ctl_digest'][1])
        self.assertEqual(len(FakeNodeB.calls), 1)

    def test_a_verdict_beside_the_rigs_error_is_a_verdict(self):
        """B4 and D5 of #201's review: a FAILED line is exit 1 even when the
        rig fails later (node B's tool here)."""
        self.c.files['snaprow.txt'] = self.c.files['snaprow.txt'].replace(f'st\t{U}\t', f'st\t{U + 1}\t')
        FakeNodeB.raises = 'skyzfs-nodeb refs: did not return in 600 s'
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(self.verdict(lines, 'pin_first_after'), 'FAILED')
        self.assertEqual(self.verdict(lines, 'rig_error'), 'ERROR')

    def test_the_rigs_error_alone_is_2(self):
        FakeNodeB.raises = 'skyzfs-nodeb refs: did not return in 600 s'
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)

    def test_a_premise_that_fails_makes_the_verdicts_rest_on_nothing(self):
        self.c.files['status-leased.txt'] = self.c.files['status-leased.txt'].replace('cuts 0', 'cuts 3')
        self.c.files['snaprow.txt'] = self.c.files['snaprow.txt'].replace(f'st\t{U}\t', f'st\t{U + 1}\t')
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)
        self.assertEqual(self.verdict(lines, 'pin_first_after'), 'FAILED')

    def test_a_course_verdict_beside_a_failed_premise_is_a_verdict(self):
        self.c.files['status-leased.txt'] = self.c.files['status-leased.txt'].replace('cuts 0', 'cuts 3')
        self.c.files['verdicts.tsv'] = 'publish_exit\tthe agent\'s publish ended 4\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(self.verdict(lines, 'premise_first_cut'), 'ERROR')

    def test_u_from_the_frozen_status_when_the_first_read_counts_the_commit(self):
        """Gemini on #201: the cut under way named before the thaw."""
        self.c.files['after-thaw.tsv'] = '0\t' + keys_line(
            upload_state=3, uploaded=1, uploaded_whole=1, upload_rule='whole', publish_last=T,
            upload_blocks=VOLUME_BLOCKS) + '\n'
        self.c.files['status-frozen.txt'] += f'upload_cut {U}\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 0, lines)
        self.assertIn(f'cut {U} under way', lines['premise_seen'][1])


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


PID = '4242'
DDEV = 64 * 4096                    # the delta course's volume, 64 blocks
K0, U_D = 1, 3                      # the base and the first commit; cut 2 is abandoned
ONLY_C1 = {10, 11, 26, 27, 28, 29}  # cut 2's blocks no later write changes
UPTO_U = {10, 11, 40} | set(range(20, 30))


def wr(ns, tag, first, n):
    """A write of N blocks from FIRST: its recv and applied lines."""
    return (f'{ns}\t{PID}\trecv\t{tag}\twrite\t{first * 8}\t{n * 8}\t-\n'
            f'{ns + 1}\t{PID}\tapplied\t{tag}\twrite\t-\t-\t-\n')


def cut(ns, number, group):
    return (f'{ns}\t{PID}\trecv\t1\tflush\t0\t0\t-\n{ns + 1}\t{PID}\tbarrier\t1\tflush\t-\t-\t-\n'
            f'{ns + 2}\t{PID}\tcut\t1\tflush\titself\t{number}\t{group}\n')


def delta_log(c1_split=False):
    """The base (blocks 0-3, cut 1); after the freeze the kept files
    (10-11) and A (20-29), cut 2 (or, c1_split, A after cut 2 in cut 2b);
    after the read that follows, A's blocks 20-25 again and block 40,
    cut 3 (U)."""
    text = f'1\t{PID}\tstart\t0\t-\t-\t-\t64\n' + wr(2, 2, 0, 4) + cut(4, K0, 10)
    if c1_split:
        text += wr(120, 3, 10, 2) + cut(122, 2, 11) + wr(130, 4, 20, 10) + cut(132, 9, 12)
    else:
        text += wr(120, 3, 10, 2) + wr(122, 4, 20, 10) + cut(124, 2, 11)
    return text + wr(210, 5, 20, 6) + wr(212, 6, 40, 1) + cut(214, U_D, TXG + 5)


class DeltaNodeB(FakeNodeB):
    """FakeNodeB with get (snap/T's image: blocks UPTO_U hold b'U', the
    rest zeros) and the stand-in's put, which records the blocks the
    image it is given holds other than snap/T's."""
    put_diff = None
    caught = True
    caught_at = 'copies'

    def tool_run(self, args, timeout=600):
        out = args[args.index('--out') + 1]
        with open(out, 'wb') as f:
            for b in range(DDEV // 4096):
                f.write((b'U' if b in UPTO_U else b'\0') * 4096)
        return 0, 'got'

    def put(self, volume, image, snapshot, holes=()):
        with open(image, 'rb') as f:
            data = f.read()
        DeltaNodeB.put_diff = {b for b in range(DDEV // 4096)
                               if data[b * 4096:(b + 1) * 4096] != (b'U' if b in UPTO_U else b'\0') * 4096}
        return 'put'

    def verify(self, volume, ref, snap, want, damaged, userland_first=False):
        if volume.endswith('-handover'):
            FakeNodeB.calls.append((volume, ref, snap, damaged, userland_first))
            s = nodeb_check.Seen()
            for st in nodeb_check.STAGES:
                if st == DeltaNodeB.caught_at and DeltaNodeB.caught:
                    s.put(st, False, 'checksum errors')
                    return s
                s.put(st, True, 'fine')
            return s
        return super().verify(volume, ref, snap, want, damaged, userland_first)


class DeltaCourse(Course):
    def __init__(self, d):
        super().__init__(d)
        self.image = os.path.join(d, 'base.img')
        with open(self.image, 'wb') as f:
            f.write(b'\0' * DDEV)
        st = 'lease held\nupload_state idle\ncuts_held 0\nuploaded 1\nuploaded_whole 1\nupload_blocks 64\n' \
             'upload_zero_blocks 0\ncuts_abandoned 0\n' + NO_MISMATCH
        row = f'head\t{"e" * 32}\t1\nrow\tcommitted\t{K0}\t10\nrow_commit\t{"f" * 64}\nlease\th\t1\t5\n'

        def kl(**kw):
            kw.setdefault('uploaded', 1)
            kw.setdefault('uploaded_whole', 1)
            kw.setdefault('upload_blocks', 64)
            return keys_line(**kw)
        self.files.update({
            'status-base.txt': st,
            'row-base.txt': row,
            'row-base2.txt': row,
            'base-image.txt': self.image + '\n',
            'fill.txt': '1000000 10 0\n',
            'txg-turn.txt': '10 11\n',
            'status-frozen.txt': f'lease unsure\ncuts {U_D}\ncuts_abandoned 1\nuploaded 1\nuploaded_whole 1\n'
                                 + NO_MISMATCH,
            'after-thaw.tsv': '\n'.join([
                '0\t' + kl(upload_state=8),
                '61\t' + kl(upload_state=5, upload_cut=U_D),
                '66\t' + kl(upload_state=3, uploaded=2, upload_rule='delta', upload_blocks=64 + len(UPTO_U),
                            publish_last=T, publish_last_cut=U_D),
            ]) + '\n',
            'snaprow.txt': f'ref\t{COMMIT}\t1\nsnaprow\tst\t{U_D}\t{TXG + 5}\t{COMMIT}\t{T}\t100\t{"d" * 64}\n'
                           f'manifest\t100\t{"d" * 64}\tmatches\n',
            '../requests.tsv': delta_log(),
            '../marks.tsv': '100\tboundd-base\n110\tfreeze-b\n200\tboundd-held\n',
        })


class Delta(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.c = DeltaCourse(self.tmp.name)
        self.saved = nodeb_check.NodeB
        abc.nodeb_check.NodeB = DeltaNodeB
        FakeNodeB.truth = dict(SUMS)
        FakeNodeB.broken = None
        FakeNodeB.calls = []
        FakeNodeB.raises = None
        FakeNodeB.ctl_stage = 'files'
        FakeNodeB.hangs = None
        FakeNodeB.userland = []
        DeltaNodeB.put_diff = None
        DeltaNodeB.caught = True
        DeltaNodeB.caught_at = 'copies'

    def tearDown(self):
        abc.nodeb_check.NodeB = self.saved
        self.tmp.cleanup()

    def run_check(self):
        self.c.write()
        if os.path.exists(os.path.join(self.c.d, 'results.tsv')):
            os.unlink(os.path.join(self.c.d, 'results.tsv'))
        with contextlib.redirect_stdout(io.StringIO()):
            rc = abc.main(['aboundd', self.c.d, str(DDEV)])
        with open(os.path.join(self.c.d, 'results.tsv')) as f:
            lines = {ln.split('\t')[0]: ln.split('\t')[1:] for ln in f.read().splitlines()}
        return rc, lines

    def test_a_course_that_holds_passes_every_line(self):
        rc, lines = self.run_check()
        self.assertEqual(rc, 0, lines)
        for k in ('premise_base', 'premise_one_group', 'premise_abandoned', 'premise_seen', 'pin_published',
                  'pin_first_after', 'pin_held', 'pin_no_mismatch', 'pin_delta', 'pin_carried', 'pin_nodeb',
                  'ctl_digest', 'ctl_handover'):
            self.assertEqual(lines[k][0], 'ok', (k, lines[k]))
        self.assertIn(f'{len(UPTO_U)} changed from cut {K0} to cut {U_D}, {len(ONLY_C1)} of them only',
                      lines['pin_carried'][1])
        self.assertIn('in 6 that differ', lines['obs_handover'][1])

    def test_the_control_puts_back_only_the_blocks_only_the_abandoned_map_names(self):
        self.run_check()
        self.assertEqual(DeltaNodeB.put_diff, ONLY_C1)
        self.assertIn(('cut-aboundd-handover', f'snap/{T}', T, True, True), FakeNodeB.calls)
        self.assertFalse(os.path.exists(os.path.join(self.c.d, 'aboundd-handover.img')))

    def test_a_missed_handover_control_fails(self):
        DeltaNodeB.caught = False
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(lines['ctl_handover'][0], 'FAILED')

    def test_a_snapshot_with_the_base_in_every_block_only_c1_named_fails(self):
        """What a dropped map leaves: the published image holds the base's
        content where only the abandoned cut's map named a block. That is a
        verdict on the daemon (pin_handover), and the control, which would
        make the same image, is not built."""
        with open(self.c.image, 'wb') as f:
            for b in range(DDEV // 4096):
                f.write((b'U' if b in UPTO_U else b'\0') * 4096)
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(lines['pin_handover'][0], 'FAILED')
        self.assertIn('every one of the 6 blocks', lines['pin_handover'][1])
        # The sizes of the writes of cut 2 (the review of #206, S1).
        self.assertTrue(lines['pin_handover'][1].endswith(
            'the first equal: 10 (8192 B write), 11 (8192 B write), 26 (40960 B write), 27 (40960 B write), '
            '28 (40960 B write), ...'), lines['pin_handover'][1])
        self.assertEqual(lines['ctl_handover'][0], 'INFO')
        self.assertIsNone(DeltaNodeB.put_diff)

    def test_the_handover_pin_holds_when_the_snapshot_differs_from_the_base(self):
        rc, lines = self.run_check()
        self.assertEqual(lines['pin_handover'][0], 'ok', lines)
        self.assertIn('differs from the base in 6 of the 6 blocks', lines['pin_handover'][1])

    def test_a_map_handed_over_in_part_fails(self):
        """Third look at #201, N4: snap/T with the base's content in one of
        the blocks only cut 2's map named fails; the control is still built
        over the others."""
        with open(self.c.image, 'wb') as f:
            for b in range(DDEV // 4096):
                f.write((b'U' if b == 10 else b'\0') * 4096)
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(lines['pin_handover'][0], 'FAILED')
        self.assertIn("base's content in 1 of the 6 blocks", lines['pin_handover'][1])
        self.assertIn('part of that map', lines['pin_handover'][1])
        # Review of #205, R2: the equal block is named, with the size of
        # the write of cut 2 that last wrote it.
        self.assertIn('the first equal: 10 (', lines['pin_handover'][1])
        self.assertTrue(lines['pin_handover'][1].endswith('the first equal: 10 (8192 B write)'),
                        lines['pin_handover'][1])
        self.assertEqual(DeltaNodeB.put_diff, ONLY_C1 - {10})

    def test_a_c1_map_wholly_overwritten_later_builds_no_control(self):
        """Every block of cut 2's map is written again before U: no block
        tells a dropped map from a handed one, so the control is not built
        and the run is the rig's error."""
        log = delta_log().replace(wr(210, 5, 20, 6), wr(210, 5, 20, 10) + wr(216, 7, 10, 2))
        self.c.files['../requests.tsv'] = log.replace(cut(214, U_D, TXG + 5), cut(218, U_D, TXG + 5))
        rc, lines = self.run_check()
        self.assertEqual(rc, 2, lines)
        self.assertEqual(lines['ctl_handover'][0], 'ERROR')
        self.assertIn("no block of cut 2's map was left unchanged", lines['ctl_handover'][1])
        self.assertEqual(lines['pin_carried'][0], 'ok', lines)
        self.assertIsNone(DeltaNodeB.put_diff)

    def test_a_handover_control_caught_before_the_image_is_the_rigs_error(self):
        for stage in ('refs', 'content'):
            with self.subTest(stage=stage):
                DeltaNodeB.caught_at = stage
                rc, lines = self.run_check()
                self.assertEqual(rc, 2)
                self.assertEqual(lines['rig_error'][0], 'ERROR')
                self.assertIn(f'failed at {stage}', lines['rig_error'][1])

    def test_a_node_b_hang_on_snap_t_tries_no_control(self):
        FakeNodeB.hangs = 'files'
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(lines['pin_nodeb'][0], 'FAILED')
        self.assertEqual(lines['ctl_handover'][0], 'ERROR')
        self.assertIn('not tried', lines['ctl_handover'][1])
        self.assertIsNone(DeltaNodeB.put_diff)

    def test_two_commits_in_the_first_read_say_both_went_up_by_delta(self):
        """Review of #205, R3: with uploaded_whole unchanged across a read
        that counts two commits, the note says each went up as a delta."""
        base = {'uploaded': '5', 'uploaded_whole': '1'}
        bad, note = abc.judge_delta({'uploaded': '7', 'uploaded_whole': '1', 'upload_rule': 'delta'}, base)
        self.assertEqual(bad, [])
        self.assertIn('2 commits in the first read', note)
        self.assertIn('each went up as a delta', note)
        bad, _ = abc.judge_delta({'uploaded': '7', 'uploaded_whole': '2', 'upload_rule': 'delta'}, base)
        self.assertEqual(bad, ['1 cut(s) went up whole between the base and the first commit'])
        # The review of #206, S3: the last commit's rule is read too.
        for rule in ('whole', None):
            keys = {'uploaded': '7', 'uploaded_whole': '1'}
            if rule:
                keys['upload_rule'] = rule
            bad, _ = abc.judge_delta(keys, base)
            self.assertEqual(bad, [f"the last commit went up by rule {rule or 'not said'}, not delta"])
        bad, _ = abc.judge_delta({'uploaded': '6', 'uploaded_whole': '1', 'upload_rule': 'whole'}, base)
        self.assertEqual(bad, ['the first commit went up by rule whole, not delta'])

    def test_last_writes_gives_the_size_of_the_last_write(self):
        """The review of #206, S1: the size of the last record in (LO, HI]
        that changed each block, a write or a write-zeroes (a discard,
        trim, changes nothing); not its first, not its offset; records
        outside the range and flushes count for nothing."""
        def r(offset, size, flags=()):
            return {'offset': offset, 'bytes': size, 'flags': list(flags)}
        recs = [r(0, 4096 * 64),                  # 0: before the range
                r(4096 * 3, 4096),                # 1: block 3, 4096 B
                r(4096 * 2, 4096 * 4),            # 2: blocks 2-5, 16384 B
                r(0, 0, ['flush']),               # 3: a flush
                r(4096 * 5, 4096 * 2, ['discard']),  # 4: blocks 5-6, 8192 B
                r(4096 * 7, 4096, ['fua']),       # 5: a write that is not plain
                r(4096 * 9, 4096 * 3)]            # 6: after the range
        self.assertEqual(abc.last_writes(recs, 0, 5, [2, 3, 5, 6, 7, 9, 40]), {2: 16384, 3: 16384, 5: 8192, 6: 8192})
        self.assertEqual(abc.equal_said([3, 40], recs, 0, 5), '; the first equal: 3 (16384 B write), '
                                                              '40 (no write of C1 found)')
        self.assertEqual(abc.equal_said([2, 3, 5], recs, 0, 5, most=2),
                         '; the first equal: 2 (16384 B write), 3 (16384 B write), ...')
        # More than five asked: each said block is one that was looked up.
        wide = [r(0, 4096 * 8)]
        self.assertEqual(abc.equal_said(list(range(7)), [r(0, 0)] + wide, 0, 1, most=6),
                         '; the first equal: ' + ', '.join(f'{b} (32768 B write)' for b in range(6)) + ', ...')

    def test_the_rule_alone_fails_the_delta_pin(self):
        self.c.files['after-thaw.tsv'] = self.c.files['after-thaw.tsv'].replace(
            'upload_rule=delta', 'upload_rule=whole')
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(lines['pin_delta'][0], 'FAILED')
        self.assertIn('by rule whole', lines['pin_delta'][1])

    def test_the_whole_count_alone_fails_the_delta_pin(self):
        self.c.files['after-thaw.tsv'] = self.c.files['after-thaw.tsv'].replace(
            'uploaded=2\tuploaded_whole=1', 'uploaded=2\tuploaded_whole=2')
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(lines['pin_delta'][0], 'FAILED')
        self.assertIn('went up whole', lines['pin_delta'][1])

    def test_a_mismatch_in_a_read_after_the_thaw_fails(self):
        rows = self.c.files['after-thaw.tsv'].split('\n')
        rows[1] = rows[1].replace('upload_mismatches=0', 'upload_mismatches=1')
        self.c.files['after-thaw.tsv'] = '\n'.join(rows)
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(lines['pin_no_mismatch'][0], 'FAILED')

    def test_the_dmu_tx_counters_are_read_into_the_premise_and_a_line(self):
        hdr = '12 1 0x01 13 3536 1 1\nname type data\n'
        self.c.files['dmu_tx-before.txt'] = hdr + 'dmu_tx_assigned 4 100\ndmu_tx_quota 4 0\n'
        self.c.files['dmu_tx-after.txt'] = hdr + 'dmu_tx_assigned 4 180\ndmu_tx_quota 4 3\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 0, lines)
        self.assertEqual(lines['obs_dmu_tx'][0], 'INFO')
        self.assertIn('80 transactions assigned; dmu_tx_quota +3', lines['obs_dmu_tx'][1])
        self.c.files['../requests.tsv'] = delta_log(c1_split=True)
        self.c.files['fill.txt'] = '1000000 10 1\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)
        self.assertIn('dmu_tx during A: 80 transactions assigned; dmu_tx_quota +3', lines['premise_one_group'][1])

    def test_no_dmu_tx_counters_are_not_recorded(self):
        rc, lines = self.run_check()
        self.assertIn('not recorded', lines['obs_dmu_tx'][1])

    def test_fewer_blocks_put_than_the_log_changes_fails(self):
        """The heir without the abandoned map: a delta of the later blocks only."""
        self.c.files['after-thaw.tsv'] = self.c.files['after-thaw.tsv'].replace(
            f'upload_blocks={64 + len(UPTO_U)}', f'upload_blocks={64 + len(UPTO_U) - len(ONLY_C1)}')
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(lines['pin_carried'][0], 'FAILED')

    def test_a_whole_commit_after_the_base_fails(self):
        self.c.files['after-thaw.tsv'] = self.c.files['after-thaw.tsv'].replace(
            'uploaded=2\tuploaded_whole=1\tupload_rule=delta', 'uploaded=2\tuploaded_whole=2\tupload_rule=whole')
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(lines['pin_delta'][0], 'FAILED')

    def test_the_abandoned_cut_committed_fails(self):
        self.c.files['snaprow.txt'] = self.c.files['snaprow.txt'].replace(f'st\t{U_D}\t', 'st\t2\t')
        self.c.files['after-thaw.tsv'] = self.c.files['after-thaw.tsv'].replace(f'upload_cut={U_D}', 'upload_cut=2')
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertIn('not after 2, the cut abandoned', lines['pin_first_after'][1])

    def test_a_split_a_is_the_rigs_error(self):
        self.c.files['../requests.tsv'] = delta_log(c1_split=True)
        self.c.files['fill.txt'] = '1000000 10 1\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)
        self.assertEqual(lines['premise_one_group'][0], 'ERROR')
        self.assertIn('more than one group', lines['premise_one_group'][1])

    def test_c1_not_of_the_group_the_sync_left_open_is_the_rigs_error(self):
        """Review of #215, S2: A goes in the group open after the sync."""
        self.c.files['txg-turn.txt'] = '11 12\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)
        self.assertEqual(lines['premise_one_group'][0], 'ERROR')
        self.assertIn('cut 2 is of group 11, not 12, the one the sync left open for A (open before the sync: 11)',
                      lines['premise_one_group'][1])

    def test_c1_above_the_group_the_sync_left_open_is_the_rigs_error(self):
        """Review of #216, S2: a C1 one group above g1 (a group turned
        after g1 was read) is the rig's error too, not only one below."""
        self.c.files['txg-turn.txt'] = '9 10\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)
        self.assertEqual(lines['premise_one_group'][0], 'ERROR')
        self.assertIn('cut 2 is of group 11, not 10, the one the sync left open for A (open before the sync: 9)',
                      lines['premise_one_group'][1])

    def test_the_turn_is_in_the_premises_text(self):
        rc, lines = self.run_check()
        self.assertEqual(rc, 0, lines)
        self.assertIn('of group 11 (the sync after the raise turned group 10 to 11)', lines['premise_one_group'][1])

    def test_a_turn_that_does_not_read_is_the_rigs_error(self):
        for bad in ('', '10\n', '11 10\n', '10 10\n', '10 x\n', '10 11 3\n'):
            self.c.files['txg-turn.txt'] = bad
            rc, lines = self.run_check()
            self.assertEqual(rc, 2, bad)
            self.assertNotIn('premise_one_group', lines, bad)

    def test_an_empty_c1_is_the_rigs_error(self):
        """Review of #215, S2: a cut with nothing written in it between the
        freeze and A, A in the next: the premise fails and says so."""
        log = delta_log().replace(wr(120, 3, 10, 2) + wr(122, 4, 20, 10) + cut(124, 2, 11),
                                  cut(118, 2, 11) + wr(120, 3, 10, 2) + wr(122, 4, 20, 10) + cut(126, 9, 12))
        self.c.files['../requests.tsv'] = log
        self.c.files['fill.txt'] = '1000000 10 1\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)
        self.assertEqual(lines['premise_one_group'][0], 'ERROR')
        self.assertIn('cut 2 names no block', lines['premise_one_group'][1])

    def test_a_base_not_the_last_cut_before_the_freeze_is_the_rigs_error(self):
        row = self.c.files['row-base.txt'].replace(f'committed\t{K0}\t', 'committed\t0\t')
        self.c.files['row-base.txt'] = self.c.files['row-base2.txt'] = row
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)
        self.assertEqual(lines['premise_base'][0], 'ERROR')

    def test_a_row_that_moved_during_the_get_is_the_rigs_error(self):
        self.c.files['row-base2.txt'] = self.c.files['row-base.txt'].replace('\t10\n', '\t11\n')
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)
        self.assertIn('moved during', lines['premise_base'][1])

    def test_an_uploader_busy_at_the_base_is_the_rigs_error(self):
        self.c.files['status-base.txt'] = self.c.files['status-base.txt'].replace('cuts_held 0', 'cuts_held 1')
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)
        self.assertEqual(lines['premise_base'][0], 'ERROR')

    def test_a_short_base_image_is_the_rigs_error(self):
        with open(self.c.image, 'wb') as f:
            f.write(b'\0' * 4096)
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)
        self.assertEqual(lines['premise_base'][0], 'ERROR')

    def test_no_abandonment_after_the_base_is_the_rigs_error(self):
        st = self.c.files['status-base.txt']
        self.c.files['status-base.txt'] = st.replace('cuts_abandoned 0', 'cuts_abandoned 1')
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)
        self.assertEqual(lines['premise_abandoned'][0], 'ERROR')

    def test_a_mismatch_fails(self):
        self.c.files['status-frozen.txt'] = self.c.files['status-frozen.txt'].replace(
            'upload_abandoned_at_mismatch 0', 'upload_abandoned_at_mismatch 1')
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(lines['pin_no_mismatch'][0], 'FAILED')

    def test_no_commit_after_the_thaw_fails_without_the_control(self):
        self.c.files['after-thaw.tsv'] = '0\t' + keys_line(upload_state=8, uploaded=1, uploaded_whole=1) + '\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 1)
        self.assertEqual(lines['pin_published'][0], 'FAILED')
        self.assertNotIn('ctl_handover', lines)

    def test_two_instances_in_the_log_are_the_rigs_error(self):
        self.c.files['../requests.tsv'] = delta_log() + '300\t999\tstart\t0\t-\t-\t-\t64\n'
        rc, lines = self.run_check()
        self.assertEqual(rc, 2)
        self.assertEqual(lines['rig_error'][0], 'ERROR')

    def test_changed_counts_write_zeroes_and_not_discards(self):
        text = (f'1\t{PID}\tstart\t0\t-\t-\t-\t64\n' + cut(2, 1, 5)
                + f'10\t{PID}\trecv\t7\twrite_zeroes\t8\t16\t-\n11\t{PID}\tcommit\t7\twrite_zeroes\t8\t16\t0\n'
                + f'12\t{PID}\trecv\t8\tdiscard\t80\t8\t-\n' + cut(13, 2, 6))
        with open(os.path.join(self.c.d, 'requests.tsv'), 'w') as f:
            f.write(text)
        with open(os.path.join(self.c.d, 'marks.tsv'), 'w') as f:
            f.write('')
        records, cuts, _at = abc.read_log(self.c.d)
        self.assertEqual(abc.changed(records, cuts[1]['prefix'], cuts[2]['prefix']), {1, 2})


class FreePins(unittest.TestCase):
    """Third look at #201, N1: which lines a failed premise leaves a
    verdict (exit 1) and which rest on it (exit 2), pin by pin."""
    FREE = {'pin_published', 'pin_nodeb', 'pin_no_mismatch'}
    GATED = {'pin_first_after', 'pin_held', 'pin_whole', 'pin_delta', 'pin_carried', 'pin_handover',
             'ctl_digest', 'ctl_handover'}

    def test_each_pin_beside_a_failed_premise(self):
        for pin in sorted(self.FREE | self.GATED):
            with self.subTest(pin=pin), contextlib.redirect_stdout(io.StringIO()):
                j = abc.Judge('t')
                j.premise('premise_x', ['not set up'], '')
                j.holds(pin, ['wrong'], 'server', '')
                self.assertEqual(j.rc, 1 if pin in self.FREE else 2)

    def test_each_pin_alone_is_a_verdict(self):
        for pin in sorted(self.FREE | self.GATED):
            with self.subTest(pin=pin), contextlib.redirect_stdout(io.StringIO()):
                j = abc.Judge('t')
                j.holds(pin, ['wrong'], 'server', '')
                self.assertEqual(j.rc, 1)

    def test_the_table_names_every_pin_and_control_the_judge_gives(self):
        with open(abc.__file__) as f:
            src = f.read()
        # Either quote, digits too (review of #205, R1).
        named = set(re.findall(r"""['"]((?:pin|ctl)_[A-Za-z0-9_]+)['"]""", src))
        self.assertEqual(named, self.FREE | self.GATED)
        self.assertEqual(set(abc.FREE_PINS), self.FREE)
        self.assertEqual(set(abc.GATED_PINS), self.GATED)
        self.assertFalse(set(abc.FREE_PINS) & set(abc.GATED_PINS))
        # No key built at run time, which the names above would not see:
        # an f-string of any prefix, or a bare fragment that is joined,
        # formatted or %-ed (the review of #206, S2).
        self.assertEqual(re.findall(r"""\b[rRbBuU]?[fF][rR]?['"](?:pin|ctl)_""", src), [])
        self.assertEqual(re.findall(r"""['"](?:pin|ctl)_(?=['"{%])""", src), [])
        # FAILED is written in one place, holds(), which keeps the tables,
        # and so is the flag a FAILED line sets.
        holds = inspect.getsource(abc.Judge.holds)
        self.assertEqual(src.count("'FAILED'") + src.count('"FAILED"'), 1)
        self.assertEqual(holds.count("'FAILED'") + holds.count('"FAILED"'), 1)
        self.assertEqual(len(re.findall(r'\.failed\s*=\s*True', src)), 1)
        self.assertEqual(len(re.findall(r'\.failed\s*=\s*True', holds)), 1)

    def test_a_key_in_neither_table_is_refused(self):
        for key in ('pin_extra', 'pin_w2', 'ctl_new'):
            with self.subTest(key=key), contextlib.redirect_stdout(io.StringIO()):
                with self.assertRaises(ValueError):
                    abc.Judge('t').holds(key, [], 'server', '')
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertTrue(abc.Judge('t').holds('course_x', [], 'server', ''))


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

    def test_dmu_tx_delta(self):
        hdr = '12 1 0x01 13 3536 1 1\nname type data\n'
        b = hdr + 'dmu_tx_assigned 4 10\ndmu_tx_dirty_delay 4 2\ndmu_tx_quota 4 0\n'
        self.assertEqual(abc.dmu_tx_delta(b, b), '0 transactions assigned; no wait counted')
        a = hdr + 'dmu_tx_assigned 4 15\ndmu_tx_dirty_delay 4 7\ndmu_tx_quota 4 1\n'
        self.assertEqual(abc.dmu_tx_delta(b, a),
                         '5 transactions assigned; dmu_tx_dirty_delay +5, dmu_tx_quota +1')
        self.assertEqual(abc.dmu_tx_delta('', a), 'not recorded')
        self.assertEqual(abc.dmu_tx_delta(b, ''), 'not recorded')

    def test_changed_digest_changes_one_file_only(self):
        got = abc.changed_digest(SUMS)
        self.assertNotEqual(got['t1'], SUMS['t1'])
        self.assertEqual(got['t2'], SUMS['t2'])
        self.assertEqual(len(got['t1']), 64)
        with self.assertRaises(RigError):
            abc.changed_digest({})

    def test_the_agent_check_hands_abound_on(self):
        import agent_check
        for c in ('abound', 'aboundd'):
            self.assertIn(c, agent_check.agent_bound_check.COURSES)
            self.assertNotIn(c, agent_check.COURSES)


if __name__ == '__main__':
    unittest.main()
