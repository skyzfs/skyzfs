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
        self.o.put('recordings.tsv', 'cnodesc\trig error\tno cut in the row before node B\'s commit: row none\n')
        self.o.put('cnodesc/c/verdicts.tsv', 'nodesc_row\tC\'s row names no cut: row none\n')
        s = self.o.summary()
        self.assertIn('| cnodesc | | NOT CHECKED | no cut in the row before node B\'s commit: row none |', s)
        self.assertIn('| cnodesc | course_nodesc_row | FAILED | C\'s row names no cut: row none |', s)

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
                   'clkill\trig error\tzpool export skzcut failed (status 1, after 4 busy refusals)\n')
        self.o.put('clkill/export-busy.tsv', BUSY * 4)
        s = self.o.summary()
        self.assertIn('Busy exports: 4 refused tries in clkill (4); still busy after every wait, the rig\'s error, in '
                      'clkill.', s)

    def test_another_failed_export_is_not_counted_as_busy(self):
        self.o.put('recordings.tsv', 'clkill\trig error\tzpool export skzcut failed (status 1)\n')
        self.assertIn('Busy exports: none.', self.o.summary())


if __name__ == '__main__':
    unittest.main()
