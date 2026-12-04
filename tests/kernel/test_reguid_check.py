#!/usr/bin/env python3
"""Tests of reguid_check.py with no kernel: a passing run's facts, then
each way a line must fail or a premise must not hold."""

import io
import os
import shutil
import sys
import tempfile
import unittest
from contextlib import redirect_stdout

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import reguid_check as rc  # noqa: E402

POOL_GUID = 1111111111111111111
NEW_GUID = 2222222222222
NEG_GUID = 3333333333333

DEVICES = [
    ('orig', 'data', '/dev/mapper/skzrg-data', '252,0'),
    ('orig', 'data-alias', '/dev/dm-0', '-'),
    ('orig', 'data-loop', '/dev/loop1', '7,1'),
    ('orig', 'data-file', '/mnt/skz-reguid/data.img', '-'),
    ('orig', 'log', '/dev/loop2', '7,2'),
    ('orig', 'cache', '/dev/loop3', '7,3'),
    ('orig', 'spare', '/dev/loop4', '7,4'),
    ('clone', 'clone', '/dev/loop5', '7,5'),
    ('neg', 'clone-neg', '/dev/loop6', '7,6'),
]

ZDB = """skzrgorig:
    version: 5000
    name: 'skzrgorig'
    pool_guid: 1111111111111111111
    vdev_children: 2
    vdev_tree:
        type: 'root'
        id: 0
        guid: 1111111111111111111
        children[0]:
            type: 'disk'
            id: 0
            guid: 444
            path: '/dev/mapper/skzrg-data'
            is_log: 0
        children[1]:
            type: 'disk'
            id: 1
            guid: 555
            path: '/dev/loop2'
            whole_disk: 0
            is_log: 1
    features_for_read:
        com.delphix:hole_birth
"""


def status_text(name, state='ONLINE', aux=True, scan='none requested',
                errors='No known data errors', bad=None):
    rows = ['\t%s  ONLINE  0 0 0' % name,
            '\t  /dev/mapper/skzrg-data  ONLINE  0 0 0']
    if aux:
        rows += ['\tlogs', '\t  /dev/loop2  ONLINE  0 0 0',
                 '\tcache', '\t  /dev/loop3  ONLINE  0 0 0',
                 '\tspares', '\t  /dev/loop4  AVAIL']
    if bad:
        rows.append(bad)
    return ('  pool: %s\n state: %s\n  scan: %s\nconfig:\n\n'
            '\tNAME  STATE  READ WRITE CKSUM\n%s\n\nerrors: %s\n'
            % (name, state, scan, '\n'.join(rows), errors))


def iostat(wops):
    return ('skzrgorig\t1000\t2000\t5\t9\t10\t20\n'
            '/dev/mapper/skzrg-data\t1000\t2000\t5\t4\t10\t20\n'
            'logs\t-\t-\t-\t-\t-\t-\n'
            '/dev/loop2\t1\t2\t0\t%s\t0\t30\n' % wops)


def event(eid, cls, guid=POOL_GUID):
    return ('Dec  4 2026 02:00:%02d.000000000 %s\n'
            '        class = "%s"\n        pool = "skzrgorig"\n'
            '        pool_guid = 0x%x\n        eid = %d\n\n' % (eid % 60, cls, cls, guid, eid))


def trace_line(comm, tid, dev, event='block_bio_queue'):
    return ('  %s-%d  [001] .....  100.000001: %s: %s R 2048 + 8 [%s]\n'
            % (comm, tid, event, dev, comm))


RUN_TXT = ('config\tok\tpool_guid=%d\tleaf=/dev/clone\n'
           'identity\tok\tdevice=7:5\n'
           'resolver\trefused\t/dev/loop2\n'
           'resolver\trefused\t/dev/loop4\n'
           'resolver\trefused\t/dev/loop3\n'
           'import\tok\tname=skzrgclone\n'
           'aux\tok\tcache=0\tspare=0\n'
           'reguid\tok\tpool_guid=%d\n'
           'lists\tok\tlog=0\tcache=0\tspare=0\n'
           'export\tok\n' % (POOL_GUID, NEW_GUID))


class Facts:
    def __init__(self):
        self.d = tempfile.mkdtemp()
        self.write('trials.rc', '0\n')
        self.write('trials.txt', 'A exit=0 ...\nR exit=0 ...\n')
        self.write('ids.env', 'pool=skzrgorig\npool_guid=%d\nlog_id=1\nlog_guid=555\n'
                   'new_guid=%d\nnew_name=skzrgclone\nneg_guid=%d\n'
                   % (POOL_GUID, NEW_GUID, NEG_GUID))
        self.write('devices.tsv', ''.join('\t'.join(r) + '\n' for r in DEVICES))
        self.write('iostat-0.txt', iostat(100))
        self.write('iostat-1.txt', iostat(500))
        self.write('iostat-2.txt', iostat(900))
        for i, n in enumerate((50, 200, 400)):
            self.write('load-%d.txt' % i, '%d\n' % n)
        self.write('strace/config.400', 'openat(AT_FDCWD, "/dev/loop5", O_RDONLY) = 3\n')
        self.write('strace/run.401', 'execve("/usr/sbin/chroot", ...) = 0\n'
                   'chroot("/mnt/skz-reguid/root") = 0\n'
                   'openat(AT_FDCWD, "/config", O_RDONLY) = 3\n'
                   'openat(AT_FDCWD, "/dev/loop2", O_RDWR) = -1 ENOENT (No such file)\n'
                   .replace('/dev/loop2', '/dev/missing'))
        self.write('strace/run.402', 'openat(AT_FDCWD, "/dev/clone", O_RDWR|O_DIRECT) = 5\n')
        self.write('ftrace.txt', trace_line('skyzfs-reguid', 400, '7,5')
                   + trace_line('reguid', 402, '7,5')
                   + trace_line('z_wr_iss', 900, '7,2')
                   + trace_line('kworker/u8:1', 901, '7,1', 'block_rq_issue'))
        self.write('config.rc', '0\n')
        self.write('run.rc', '0\n')
        self.write('clone-devno.txt', 'clone /dev/loop5 7:5 neg /dev/loop6 7:6\n')
        self.write('run.txt', RUN_TXT)
        self.write('status-orig-1.txt', status_text('skzrgorig'))
        self.write('status-orig-2.txt', status_text('skzrgorig'))
        self.write('events-0.txt', 'TIME CLASS\n' + event(1, 'sysevent.fs.zfs.pool_create'))
        self.write('events-1.txt', 'TIME CLASS\n' + event(1, 'sysevent.fs.zfs.pool_create')
                   + event(2, 'sysevent.fs.zfs.config_sync'))
        self.write('events-2.txt', 'TIME CLASS\n' + event(1, 'sysevent.fs.zfs.pool_create')
                   + event(2, 'sysevent.fs.zfs.config_sync')
                   + event(3, 'sysevent.fs.zfs.pool_import', NEW_GUID)
                   + event(4, 'sysevent.fs.zfs.vdev_check', NEW_GUID))
        self.write('import.rc', '0\n')
        self.write('clone-guid.txt', '%d\n' % NEW_GUID)
        self.write('status-clone-import.txt', status_text('skzrgclone', aux=False))
        self.write('status-clone-scrub.txt', status_text(
            'skzrgclone', aux=False,
            scan='scrub repaired 0B in 00:00:01 with 0 errors on Fri Dec  4 02:01:00 2026'))
        self.write('suspend-ms.txt', '850\n')
        self.write('export.rc', '0\n')
        self.write('neg-config.rc', '0\n')
        self.write('neg-run.rc', '0\n')
        self.write('neg-strace/run.700', 'openat(AT_FDCWD, "/dev/loop6", O_RDWR) = 3\n'
                   'openat(AT_FDCWD, "/dev/loop2", O_RDWR) = 4\n'
                   'openat(AT_FDCWD, "/dev/loop3", O_RDONLY) = 5\n')
        self.write('neg-strace/run.701', 'openat(AT_FDCWD, "/dev/loop4", O_RDONLY) = 6\n'
                   'pwrite64(6</dev/loop4>, "\\0\\0"..., 4608, 1073487872) = 4608\n'
                   'pread64(5</dev/loop3>, 0x1a804e0, 512, 4194304) = -1 EINVAL (Invalid argument)\n'
                   'pread64(5</dev/loop3>, "\\0"..., 512, 0) = 512\n'
                   'read(3</dev/random>, "x", 1) = 1\n')
        self.write('neg-ftrace.txt', trace_line('skyzfs-reguid-u', 700, '7,2')
                   + trace_line('skyzfs-reguid-u', 701, '7,4'))
        self.write('neg-sums-0.txt', 'aa  /w/data.img\nbb  /w/log.img\n')
        self.write('neg-sums-1.txt', 'aa  /w/data.img\ncc  /w/log.img\n')

    def write(self, name, text):
        p = os.path.join(self.d, name)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, 'w') as f:
            f.write(text)

    def remove(self, name):
        os.remove(os.path.join(self.d, name))

    def judge(self):
        j = rc.Judge(self.d)
        j.run()
        return j, {k: (v, d) for k, v, d in j.lines}, j.exit_code()

    def close(self):
        shutil.rmtree(self.d)


class TestParsers(unittest.TestCase):
    def test_log_vdev_of_zdb(self):
        self.assertEqual(rc.log_vdev(ZDB), (1, 555))

    def test_no_log_vdev_or_two(self):
        self.assertIsNone(rc.log_vdev(ZDB.replace('is_log: 1', 'is_log: 0')))
        self.assertIsNone(rc.log_vdev(ZDB.replace('is_log: 0', 'is_log: 1')))

    def test_nested_children_do_not_count(self):
        text = ZDB.replace(
            "            is_log: 0\n",
            "            is_log: 0\n            children[0]:\n"
            "                type: 'disk'\n                id: 0\n"
            "                guid: 9\n                is_log: 1\n", 1)
        self.assertEqual(rc.log_vdev(text), (1, 555))

    def test_keys_after_nested_children_are_the_parents(self):
        text = ZDB.replace(
            "            whole_disk: 0\n            is_log: 1\n",
            "            children[0]:\n                type: 'disk'\n"
            "                id: 0\n                guid: 9\n"
            "            is_log: 1\n")
        self.assertEqual(rc.log_vdev(text), (1, 555))

    def test_events_by_eid_and_guid(self):
        before = event(7, 'sysevent.fs.zfs.config_sync')
        after = before + event(8, 'ereport.fs.zfs.io') \
            + event(9, 'ereport.fs.zfs.io', NEW_GUID) \
            + event(10, 'sysevent.fs.zfs.history_event') \
            + event(11, 'resource.fs.zfs.statechange')
        got = rc.new_vdev_events(before, after, POOL_GUID)
        self.assertEqual([e['class'] for e in got],
                         ['ereport.fs.zfs.io', 'resource.fs.zfs.statechange'])

    def test_iostat_row(self):
        self.assertEqual(rc.iostat_wops(iostat(42), '/dev/loop2'), 42)
        self.assertIsNone(rc.iostat_wops(iostat(42), '/dev/loop9'))

    def test_trace_lines(self):
        t = Facts()
        try:
            t.write('t.txt', trace_line('kworker/u8:1-ev', 12, '7,2')
                    + '  reguid-5 (    5) [000] d..1. 1.0: block_bio_queue: 7,3 W 8 + 8 [reguid]\n'
                    + '# comment\n')
            got = rc.bios(os.path.join(t.d, 't.txt'))
        finally:
            t.close()
        self.assertEqual(got, [(12, 'kworker/u8:1-ev', 'block_bio_queue', '7,2'),
                               (5, 'reguid', 'block_bio_queue', '7,3')])

    def test_healthy(self):
        self.assertEqual(rc.healthy(status_text('p')), '')
        self.assertIn('DEGRADED', rc.healthy(status_text('p', state='DEGRADED')))
        self.assertIn('errors 0/1/0',
                      rc.healthy(status_text('p', bad='\t  /dev/loop9  ONLINE  0 1 0')))
        self.assertIn('UNAVAIL',
                      rc.healthy(status_text('p', bad='\t  /dev/loop9  UNAVAIL  0 0 0')))


class TestJudge(unittest.TestCase):
    def setUp(self):
        self.f = Facts()

    def tearDown(self):
        self.f.close()

    def test_a_passing_run(self):
        j, lines, code = self.f.judge()
        self.assertEqual(code, 0, j.lines)
        for k in ('trials_exit', 'premise_log_busy', 'premise_probe_sees_clone',
                  'tool_exit', 'strace_names_original', 'probe_original',
                  'orig_online_after_tool', 'orig_vdev_events_tool', 'clone_import',
                  'clone_online', 'clone_no_aux', 'clone_scrub_clean',
                  'orig_online_beside_clone', 'orig_vdev_events_import',
                  'orig_log_writes_on', 'tool_identity', 'tool_lists_empty'):
            self.assertEqual(lines[k][0], 'ok', (k, lines[k]))
        self.assertEqual(lines['tool_resolver'],
                         ('INFO', '3 refused, 3 of them the original\'s: '
                          '/dev/loop2 /dev/loop4 /dev/loop3'))
        self.assertEqual(lines['ctl_strace'][0], 'CAUGHT')
        self.assertEqual(lines['ctl_probe'][0], 'CAUGHT')
        self.assertEqual(lines['ctl_changed'], ('INFO', 'log.img'))
        self.assertIn('/dev/clone', lines['opened'][1])
        out = io.StringIO()
        with redirect_stdout(out):
            self.assertEqual(rc.main(['x', self.f.d, 'ubuntu-26.04']), 0)
        self.assertIn('R exit=0', out.getvalue())

    def test_trials_failed(self):
        self.f.write('trials.rc', '1\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['trials_exit'][0], code), ('FAILED', 1))

    def test_trials_not_run_is_the_rigs(self):
        self.f.remove('trials.rc')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['trials_exit'][0], code), ('ERROR', 2))

    def test_strace_names_the_log(self):
        self.f.write('strace/run.403', 'openat(AT_FDCWD, "/dev/loop2", O_RDWR) = -1 ENOENT\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['strace_names_original'][0], code), ('FAILED', 1))

    def test_strace_names_an_alias_or_the_file(self):
        for p in ('/dev/dm-0', '/mnt/skz-reguid/data.img'):
            self.f.write('strace/run.403', 'stat("%s", 0x1) = -1 ENOENT\n' % p)
            _, lines, code = self.f.judge()
            self.assertEqual((lines['strace_names_original'][0], code), ('FAILED', 1), p)

    def test_strace_shows_an_fd_of_the_cache(self):
        self.f.write('strace/run.403', 'pread64(9</dev/loop3>, "", 512, 0) = 512\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['strace_names_original'][0], code), ('FAILED', 1))

    def test_the_rates_of_the_log(self):
        self.f.write('iostat-2.txt', iostat(12.5))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['orig_log_writes_on'][0], code), ('ok', 0))
        self.assertIn('12.5 write ops/s', lines['orig_log_writes_on'][1])
        self.f.write('iostat-0.txt', iostat('x'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['premise_log_busy'][0], code), ('ERROR', 2))

    def test_control_io_by_device(self):
        _, lines, _ = self.f.judge()
        self.assertEqual(lines['ctl_io'], ('INFO', 'cache 2 reads 0 writes, spare 0 reads 1 writes'))

    def test_a_longer_name_is_not_the_log(self):
        self.f.write('strace/run.403', 'openat(AT_FDCWD, "/dev/loop21", O_RDWR) = -1\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['strace_names_original'][0], code), ('ok', 0))

    def test_probe_bio_of_the_tool_on_the_spare(self):
        with open(os.path.join(self.f.d, 'ftrace.txt'), 'a') as f:
            f.write(trace_line('reguid', 402, '7,4'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['probe_original'][0], code), ('FAILED', 1))
        self.assertIn('spare 1', lines['probe_original'][1])

    def test_probe_bio_of_another_thread_does_not_count(self):
        with open(os.path.join(self.f.d, 'ftrace.txt'), 'a') as f:
            f.write(trace_line('reguid', 999, '7,4'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['probe_original'][0], code), ('ok', 0))

    def test_probe_that_sees_nothing_of_the_tool(self):
        self.f.write('ftrace.txt', trace_line('z_wr_iss', 900, '7,2'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['premise_probe_sees_clone'][0], code), ('ERROR', 2))

    def test_no_trace_at_all(self):
        self.f.write('ftrace.txt', '')
        _, lines, code = self.f.judge()
        self.assertEqual(lines['probe_original'][0], 'ERROR')
        self.assertEqual(code, 2)

    def test_usage_is_the_rigs_and_step_2_is_not_judged(self):
        for name in ('config.txt', 'run.txt', 'neg-config.txt', 'neg-run.txt'):
            f = Facts()
            try:
                f.write(name, '\nusage: skyzfs-reguid run CONFIG MAJOR:MINOR ...\n')
                f.write('run.rc', '2\n')
                _, lines, code = f.judge()
                self.assertEqual((lines['tool_args'][0], code), ('ERROR', 2), name)
                self.assertIn(name, lines['tool_args'][1])
                self.assertNotIn('tool_exit', lines)
                self.assertNotIn('ctl_strace', lines)
            finally:
                f.close()

    def test_usage_beside_a_trials_verdict(self):
        self.f.write('run.txt', 'usage: skyzfs-reguid run ...\n')
        self.f.write('trials.rc', '1\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['trials_exit'][0], lines['tool_args'][0], code),
                         ('FAILED', 'ERROR', 1))

    def test_usage_later_in_the_output_is_not_the_rigs(self):
        self.f.write('run.txt', RUN_TXT + 'usage: of the pool 12%\n')
        _, lines, code = self.f.judge()
        self.assertNotIn('tool_args', lines)
        self.assertEqual(code, 0)

    def test_identity_of_another_device(self):
        self.f.write('run.txt', RUN_TXT.replace('device=7:5', 'device=7:6'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['tool_identity'], code),
                         (('FAILED', 'device 7:6 (want 7:5)'), 1))

    def test_identity_not_said_or_refused(self):
        for text in (RUN_TXT.replace('identity\tok\tdevice=7:5\n', ''),
                     RUN_TXT.replace('identity\tok', 'identity\trefused')):
            self.f.write('run.txt', text)
            _, lines, code = self.f.judge()
            self.assertEqual((lines['tool_identity'][0], code), ('FAILED', 1), text)

    def test_identity_with_no_device_number_is_the_rigs(self):
        self.f.remove('clone-devno.txt')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['tool_identity'][0], code), ('ERROR', 2))

    def test_lists_not_empty_or_not_said(self):
        for text, detail in ((RUN_TXT.replace('spare=0\nexport', 'spare=1\nexport'),
                              'cache=0 log=0 spare=1'),
                             (RUN_TXT.replace('lists\tok', 'lists\tfailed'),
                              'cache=0 log=0 spare=0'),
                             (RUN_TXT.replace('lists\tok\tlog=0\tcache=0\tspare=0\n', ''),
                              'no lists line')):
            self.f.write('run.txt', text)
            _, lines, code = self.f.judge()
            self.assertEqual((lines['tool_lists_empty'], code), (('FAILED', detail), 1))

    def test_resolver_refusing_another_path_is_counted_apart(self):
        self.f.write('run.txt', RUN_TXT.replace('refused\t/dev/loop3', 'refused\t/dev/sdz'))
        _, lines, _ = self.f.judge()
        self.assertEqual(lines['tool_resolver'][1],
                         '3 refused, 2 of them the original\'s: /dev/loop2 /dev/loop4 /dev/sdz')

    def test_tool_failed(self):
        self.f.write('run.rc', '1\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['tool_exit'][0], code), ('FAILED', 1))

    def test_log_not_busy_is_the_rigs(self):
        self.f.write('iostat-0.txt', iostat(0))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['premise_log_busy'][0], code), ('ERROR', 2))

    def test_original_degraded_after_the_tool(self):
        self.f.write('status-orig-1.txt', status_text('skzrgorig', state='DEGRADED'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['orig_online_after_tool'][0], code), ('FAILED', 1))

    def test_an_event_about_the_originals_vdevs(self):
        with open(os.path.join(self.f.d, 'events-1.txt'), 'a') as f:
            f.write(event(3, 'resource.fs.zfs.statechange'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['orig_vdev_events_tool'][0], code), ('FAILED', 1))

    def test_an_event_in_the_import_window(self):
        with open(os.path.join(self.f.d, 'events-2.txt'), 'a') as f:
            f.write(event(5, 'sysevent.fs.zfs.vdev_spare'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['orig_vdev_events_import'][0], code), ('FAILED', 1))

    def test_import_with_the_wrong_guid(self):
        self.f.write('clone-guid.txt', '%d\n' % POOL_GUID)
        _, lines, code = self.f.judge()
        self.assertEqual((lines['clone_import'][0], code), ('FAILED', 1))

    def test_clone_keeps_a_log(self):
        self.f.write('status-clone-import.txt', status_text('skzrgclone'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['clone_no_aux'][0], code), ('FAILED', 1))
        self.assertIn('logs cache spares', lines['clone_no_aux'][1])

    def test_scrub_with_errors(self):
        self.f.write('status-clone-scrub.txt', status_text(
            'skzrgclone', aux=False, errors='1 data errors, use -v for a list',
            scan='scrub repaired 0B in 00:00:01 with 1 errors on Fri Dec  4 2026'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['clone_scrub_clean'][0], code), ('FAILED', 1))

    def test_scrub_with_errors_found_and_none_known(self):
        self.f.write('status-clone-scrub.txt', status_text(
            'skzrgclone', aux=False,
            scan='scrub repaired 0B in 00:00:01 with 2 errors on Fri Dec  4 2026'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['clone_scrub_clean'][0], code), ('FAILED', 1))

    def test_scrub_that_repaired(self):
        self.f.write('status-clone-scrub.txt', status_text(
            'skzrgclone', aux=False,
            scan='scrub repaired 4K in 00:00:01 with 0 errors on Fri Dec  4 2026'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['clone_scrub_clean'][0], code), ('FAILED', 1))

    def test_log_stopped_taking_writes(self):
        self.f.write('iostat-2.txt', iostat(0))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['orig_log_writes_on'][0], code), ('FAILED', 1))

    def test_load_stopped(self):
        self.f.write('load-2.txt', '200\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['orig_log_writes_on'][0], code), ('FAILED', 1))

    def test_control_strace_missed_one(self):
        self.f.remove('neg-strace/run.701')
        _, lines, code = self.f.judge()
        self.assertEqual(lines['ctl_strace'][0], 'MISSED')
        self.assertIn('EXPECTED CAUGHT', lines['ctl_strace'][1])
        self.assertEqual(code, 1)

    def test_control_failed_opens_do_not_count(self):
        self.f.write('neg-strace/run.701',
                     'openat(AT_FDCWD, "/dev/loop4", O_RDONLY) = -1 EBUSY\n')
        _, lines, _ = self.f.judge()
        self.assertEqual(lines['ctl_strace'][0], 'MISSED')

    def test_control_probe_missed(self):
        self.f.write('neg-ftrace.txt', trace_line('skyzfs-reguid-u', 700, '7,6'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['ctl_probe'][0], code), ('MISSED', 1))

    def test_control_probe_counts_the_controls_threads_only(self):
        self.f.write('neg-ftrace.txt', trace_line('skyzfs-reguid-u', 700, '7,6')
                     + trace_line('z_wr_iss', 900, '7,2'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['ctl_probe'][0], code), ('MISSED', 1))

    def test_control_not_run(self):
        self.f.remove('neg-run.rc')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['ctl_strace'][0], lines['ctl_probe'][0], code),
                         ('ERROR', 'ERROR', 2))

    def test_rig_error_alone_and_beside_a_verdict(self):
        self.f.write('rig-error.txt', 'losetup failed\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['rig_error'][0], code), ('ERROR', 2))
        self.f.write('run.rc', '1\n')
        _, _, code = self.f.judge()
        self.assertEqual(code, 1)

    def test_devices_missing_a_role(self):
        self.f.write('devices.tsv', ''.join('\t'.join(r) + '\n' for r in DEVICES
                                            if r[1] != 'spare'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['devices'][0], code), ('ERROR', 2))

    def test_logvdev_command(self):
        self.f.write('zdb.txt', ZDB)
        out = io.StringIO()
        with redirect_stdout(out):
            self.assertEqual(rc.main(['x', 'logvdev', os.path.join(self.f.d, 'zdb.txt')]), 0)
        self.assertEqual(out.getvalue(), '1 555\n')


if __name__ == '__main__':
    unittest.main()
