#!/usr/bin/env python3
"""Tests of cut_summary.py: the table, a recording not checked, and the
exports refused as busy.

    python3 tests/kernel/test_cut_summary.py
"""
import contextlib
import io
import os
import shutil
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cut_summary  # noqa: E402


class Out:
    def __init__(self):
        self.d = tempfile.mkdtemp()

    def put(self, rel, text):
        p = os.path.join(self.d, rel)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, 'w') as f:
            f.write(text)

    def summary(self):
        buf = io.StringIO()
        argv = sys.argv
        sys.argv = ['cut_summary.py', self.d, 'ubuntu-26.04', 'Cache rig (M3.1c)']
        try:
            with contextlib.redirect_stdout(buf):
                cut_summary.main()
        finally:
            sys.argv = argv
        return buf.getvalue()

    def close(self):
        shutil.rmtree(self.d)


BUSY = '1\t1\t1\t/skzcut/.zfs/snapshot/ct \t/skzcut/.zfs/snapshot/ct: root 4242 f.... cat; \tnone\n'


class Summary(unittest.TestCase):
    def setUp(self):
        self.o = Out()
        self.addCleanup(self.o.close)

    def test_a_checked_recording(self):
        self.o.put('recordings.tsv', 'cput\trecorded\t3 sessions\n')
        self.o.put('cput/results.tsv', 'cput_row_v3\tok\thead a|b\n')
        s = self.o.summary()
        self.assertIn('## Cache rig (M3.1c), ubuntu-26.04', s)
        self.assertIn('| cput | cput_row_v3 | ok | head a/b |', s)
        self.assertIn('Busy exports: none.', s)

    def test_a_recording_not_checked_shows_its_error_and_its_courses_verdicts(self):
        # D2 of #220's review: a course that recorded a verdict before
        # the rig's error ends 1; the summary says which verdict.
        self.o.put('recordings.tsv', 'cnodesc\trig error\tno cut in the row before node B\'s commit: row none\n'
                   'cnodesc\texit\t1\n')
        self.o.put('cnodesc/c/verdicts.tsv', 'nodesc_row\tC\'s row names no cut: row none\n')
        s = self.o.summary()
        self.assertIn('| cnodesc | | NOT CHECKED | no cut in the row before node B\'s commit: row none |', s)
        self.assertIn('| cnodesc | course_nodesc_row | FAILED | C\'s row names no cut: row none |', s)

    def test_a_course_verdict_is_failed_only_where_the_recording_ended_1(self):
        # D4 of #226's review: a verdict recorded by a recording that
        # then ended 2 (the rig's error) was not what ended it.
        self.o.put('recordings.tsv', 'busy\trig error\tzpool export skzcut failed (status 1)\nbusy\texit\t2\n'
                   'cold\trig error\tzpool create failed\n')
        self.o.put('busy/verdicts.tsv', 'busy_exported\tstill refused after the release\n')
        self.o.put('cold/verdicts.tsv', 'cold_row\tno row\n')
        s = self.o.summary()
        self.assertIn('| busy | course_busy_exported | NOT JUDGED | the recording ended 2: still refused after the '
                      'release |', s)
        self.assertIn('| cold | course_cold_row | NOT JUDGED | the recording\'s end is not recorded: no row |', s)
        self.assertNotIn('FAILED', s)

    def test_a_recording_not_checked_with_no_verdict(self):
        self.o.put('recordings.tsv', 'life\trig error\tzpool create failed\n')
        s = self.o.summary()
        self.assertIn('| life | | NOT CHECKED | zpool create failed |', s)
        self.assertNotIn('course_', s)

    def test_busy_exports_that_cleared(self):
        # #222's S3: the refusals are counted, by recording.
        self.o.put('recordings.tsv',
                   'clkill\trecorded\t9 sessions\nclplain\trecorded\t4 sessions\nckill\trecorded\t3 sessions\n')
        for n in ('clkill', 'clplain', 'ckill'):
            self.o.put(f'{n}/results.tsv', 'x\tok\t\n')
        self.o.put('clkill/export-busy.tsv', BUSY + BUSY.replace('1\t1\t1', '1\t2\t2'))
        self.o.put('clplain/export-busy.tsv', BUSY)
        s = self.o.summary()
        self.assertIn('Busy exports: 3 refused tries in clkill (2), clplain (1), each exported when tried again. '
                      'What held the pool: NAME/export-busy.tsv.', s)

    def test_a_busy_export_that_ended_the_recording(self):
        self.o.put('recordings.tsv',
                   'clkill\trig error\tzpool export skzcut failed (status 1, still busy after 5 refusals)\n'
                   'clkill\texit\t2\n')
        self.o.put('clkill/export-busy.tsv', BUSY * 4)
        s = self.o.summary()
        self.assertIn('Busy exports: 4 refused tries in clkill (4); still busy after every wait in '
                      'clkill (the rig\'s error).', s)

    def test_a_busy_export_that_was_a_verdict(self):
        # D4: the busy course's hook ends 1, a verdict on the retry.
        self.o.put('recordings.tsv',
                   'busy\trig error\tzpool export skzcut failed (status 1, still busy after 5 refusals)\n'
                   'busy\texit\t1\n')
        self.o.put('busy/export-busy.tsv', BUSY * 4)
        self.o.put('busy/verdicts.tsv', 'busy_exported\tzpool export skzcut failed, still refused after the '
                                        'holder let go\n')
        s = self.o.summary()
        self.assertIn('still busy after every wait in busy (a verdict on the retry).', s)
        self.assertNotIn('rig\'s error', s)

    def test_a_busy_export_in_a_recording_that_ended_1_for_another_verdict(self):
        # D5: outside busy's hook a still-busy export is the rig's error,
        # though the recording ended 1 for another verdict.
        self.o.put('recordings.tsv',
                   'clkill\trig error\tzpool export skzcut failed (status 1, still busy after 5 refusals)\n'
                   'clkill\texit\t1\n')
        self.o.put('clkill/export-busy.tsv', BUSY * 4)
        self.o.put('clkill/verdicts.tsv', 'kept_record\tthe record changed\n')
        s = self.o.summary()
        self.assertIn('still busy after every wait in clkill (the rig\'s error; the recording ended 1 for another '
                      'verdict).', s)
        self.assertNotIn('a verdict on the retry', s)

    def test_one_refused_try(self):
        # N5 of #226's review.
        self.o.put('recordings.tsv', 'clkill\trecorded\t9 sessions\n')
        self.o.put('clkill/results.tsv', 'x\tok\t\n')
        self.o.put('clkill/export-busy.tsv', BUSY)
        self.assertIn('Busy exports: 1 refused try in clkill (1), each exported', self.o.summary())

    def test_a_refusal_and_then_another_failure_is_not_still_busy(self):
        # D3 of #226's review.
        self.o.put('recordings.tsv',
                   'clkill\trig error\tzpool export skzcut failed (status 124, after one busy refusal and then '
                   'another failure)\nclkill\texit\t2\n')
        self.o.put('clkill/export-busy.tsv', BUSY)
        s = self.o.summary()
        self.assertIn('Busy exports: 1 refused try in clkill (1); refused and then failed otherwise in clkill.', s)

    def test_another_failed_export_is_not_counted_as_busy(self):
        self.o.put('recordings.tsv', 'clkill\trig error\tzpool export skzcut failed (status 1)\n')
        self.assertIn('Busy exports: none.', self.o.summary())


if __name__ == '__main__':
    unittest.main()
