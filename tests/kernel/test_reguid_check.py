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
            '        pool_guid = 0x%x\n        eid = 0x%x\n\n' % (eid % 60, cls, cls, guid, eid))


FULL_CAPS = (1 << 41) - 1
# The launcher of 053f702's judge: every capability but CAP_MKNOD and
# CAP_SYS_ADMIN, which that judge took as isolated (#232's review, B2).
DROPPED = FULL_CAPS & ~(1 << 27) & ~(1 << 21)
TOOL_IDS = '65533:65533'


def caps(bnd=0, prm=0, eff=0, inh=0, amb=0):
    return ('CapBnd:\t%016x\nCapAmb:\t%016x\nCapPrm:\t%016x\nCapEff:\t%016x\nCapInh:\t%016x\n'
            % (bnd, amb, prm, eff, inh))


# The launcher's own calls before its exec (M3.5): its mounts, nodes and
# pivot_root are not the tool's.
def probe_text(root='rw,nosuid,nodev', nnp=1, opened=(), pid='1 ppid 0', uid='65533 65533 65533',
               gid='65533 65533 65533', groups=0, fds=((0, 'chr:1:3'), (1, 'pipe'), (2, 'pipe')), env=0,
               pdeathsig=9, netifs='lo:down', ipc='absent', **kw):
    """The probe's lines (reguid_probe.c), as through the launcher."""
    return ('root %s\n' % root + caps(**kw) + 'NoNewPrivs:\t%d\n' % nnp
            + ''.join('opened %s\n' % o for o in opened) + 'opens %d\n' % len(opened)
            + 'pid %s\nuid %s\ngid %s\ngroups %d\n' % (pid, uid, gid, groups)
            + ''.join('fd %d %s\n' % f for f in fds) + 'fds %d\n' % len(fds)
            + 'env %d\npdeathsig %d\nnetifs %s\nipc_queue %s\n' % (env, pdeathsig, netifs, ipc))


# cargo test's output for the launcher's ignored tests, as the workflow keeps it.
LAUNCHER_TESTS = (
    '   Compiling skyzfs-reguid-launch v0.1.0\n    Finished `test` profile\n'
    '     Running tests/in_namespace.rs (target/debug/deps/in_namespace-0f)\n\nrunning 4 tests\n'
    'test ids_that_are_not_the_tools_own_are_refused ... ok\n'
    'test a_standard_descriptor_that_is_not_a_pipe_or_the_null_device_is_refused ... ok\n'
    'test the_tool_ends_when_its_launcher_is_killed ... ok\n'
    'test the_tool_runs_as_pid_1_with_nothing_but_its_files_and_no_capability ... ok\n\n'
    'test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.20s\n\n')


# The probe on the host, as root, without the launcher, under setpriv with
# CAP_KILL inheritable and ambient: ctl_isolation's.
CAP_KILL = 1 << 5
HOST_PROBE = probe_text(root='rw', nnp=0, opened=('/proc/self/status', '/dev/null'), pid='3801 ppid 3790',
                        uid='0 0 0', gid='0 0 0', fds=((0, 'chr:1:3'), (1, 'pipe'), (2, 'pipe'), (3, 'dir')),
                        env=31, pdeathsig=0, netifs='lo:up,eth0:up', ipc='present', bnd=FULL_CAPS, prm=FULL_CAPS,
                        eff=FULL_CAPS, inh=CAP_KILL, amb=CAP_KILL)


def layout_text(sector='512', ss=None, ashift=('9', '9')):
    ss = sector if ss is None else ss
    return ('sector %s\n' % sector
            + ''.join('getss /dev/loop%d %s\n' % (i, ss) for i in range(4))
            + 'getss /dev/mapper/skzrg-data %s\n' % ss
            + ''.join('ashift %s\n' % a for a in ashift)
            + 'getss /dev/loop5 %s\n' % ss)


RUN_MAIN = ('execve("/w/skyzfs-reguid-launch", ["/w/skyzfs-reguid-launch", "/b/skyzfs-reguid"], 0x1) = 0\n'
            'openat(AT_FDCWD</w>, "/b/skyzfs-reguid", O_RDONLY|O_CLOEXEC) = 3</b/skyzfs-reguid>\n'
            'openat(AT_FDCWD</w>, "/mnt/skz-reguid/config", O_RDONLY|O_CLOEXEC) = 4</mnt/skz-reguid/config>\n'
            'unshare(CLONE_NEWNS) = 0\n'
            'mount("tmpfs", "/tmp", "tmpfs", MS_NOSUID|MS_NODEV, NULL) = 0\n'
            'mknodat(AT_FDCWD</>, "/tmp/stage/clone", S_IFBLK|0600, makedev(0x7, 0x5)) = 0\n'
            'pivot_root(".", ".") = 0\n'
            'execve("/reguid", ["/reguid", "run", "/config"], 0x2 /* 0 vars */) = 0\n'
            'openat(AT_FDCWD</>, "/config", O_RDONLY) = 3</mnt/skz-reguid/root/config>\n'
            'clone3({flags=CLONE_VM|CLONE_FS|CLONE_FILES|CLONE_SIGHAND|CLONE_THREAD|CLONE_SYSVSEM'
            '|CLONE_SETTLS|CLONE_PARENT_SETTID|CLONE_CHILD_CLEARTID, child_tid=0x7f1, '
            'parent_tid=0x7f1, exit_signal=0, stack=0x7f0, stack_size=0x7fff00, tls=0x7f2} '
            '=> {parent_tid=[402]}, 88) = 402\n'
            'openat(AT_FDCWD</>, "/etc/hostid", O_RDONLY) = -1 ENOENT (No such file)\n')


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
        self.write('strace/config.400', 'openat(AT_FDCWD, "/dev/loop5", O_RDONLY) = 3</dev/loop5<block 7:5>>\n')
        self.write('strace/run.401', RUN_MAIN)
        self.write('strace/run.402', 'openat(AT_FDCWD</>, "/dev/clone", O_RDWR|O_DIRECT) = '
                   '5</mnt/skz-reguid/root/dev/clone<block 7:5>>\n'
                   'pread64(5</mnt/skz-reguid/root/dev/clone<block 7:5>>, "\\0"..., 512, 0) = 512\n')
        self.write('probe.txt', probe_text())
        self.write('probe.rc', '0\n')
        self.write('neg-probe.txt', HOST_PROBE)
        self.write('neg-probe.rc', '0\n')
        self.write('tool-ids.txt', TOOL_IDS + '\n')
        self.write('launcher-tests.txt', LAUNCHER_TESTS)
        self.write('launcher-tests.rc', '0\n')
        self.write('launcher-tests.count', '4\n')
        self.write('layout.txt', layout_text())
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
        for n in range(3):
            self.write('events-%d.txt.rc' % n, '0\n')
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
        self.write('neg-strace/run.700', 'openat(AT_FDCWD, "/dev/loop6", O_RDWR) = 3</dev/loop6<block 7:6>>\n'
                   'openat(AT_FDCWD, "/dev/loop2", O_RDWR) = 4</dev/loop2<block 7:2>>\n'
                   'openat(AT_FDCWD, "/dev/loop3", O_RDONLY) = 5</dev/loop3<block 7:3>>\n')
        self.write('neg-strace/run.701', 'openat(AT_FDCWD, "/dev/loop4", O_RDONLY) = 6</dev/loop4<block 7:4>>\n'
                   'pwrite64(6</dev/loop4<block 7:4>>, "\\0\\0"..., 4608, 1073487872) = 4608\n'
                   'pread64(5</dev/loop3<block 7:3>>, 0x1a804e0, 512, 4194304) = -1 EINVAL (Invalid argument)\n'
                   'pread64(5</dev/loop3<block 7:3>>, "\\0"..., 512, 0) = 512\n'
                   'read(3</dev/random<char 1:8>>, "x", 1) = 1\n')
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

    def thread(self, text, tid=403):
        """A thread of the tool's that 402 made, with its own file."""
        self.write('strace/run.%d' % tid, text)
        spawn = 'clone3({flags=CLONE_VM|CLONE_THREAD} => {parent_tid=[%d]}, 88) = %d\n' % (tid, tid)
        with open(os.path.join(self.d, 'strace/run.402'), 'r+') as f:
            if spawn not in f.read():
                f.write(spawn)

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
                  'launch_isolation', 'launcher_tests', 'premise_layout', 'premise_strace_follows', 'probe_lost',
                  'strace_fd_devices', 'tool_opens',
                  'tool_exit', 'strace_names_original', 'probe_original',
                  'orig_online_after_tool', 'orig_vdev_events_tool', 'clone_import',
                  'clone_online', 'clone_no_aux', 'clone_scrub_clean',
                  'orig_online_beside_clone', 'orig_vdev_events_import',
                  'orig_log_writes_on', 'tool_identity', 'tool_lists_empty'):
            self.assertEqual(lines[k][0], 'ok', (k, lines[k]))
        self.assertEqual(lines['tool_resolver'],
                         ('ok', '3 refused, 3 of them the original\'s: '
                          '/dev/loop2 /dev/loop4 /dev/loop3'))
        self.assertEqual(lines['tool_opens'], ('ok', '/config 1 /dev/clone 1'))
        self.assertEqual(lines['strace_fd_devices'], ('ok', 'clone 7,5 3'))
        self.assertIn('1 bios of the run\'s on the clone, from 2 threads',
                      lines['premise_probe_sees_clone'][1])
        self.assertEqual(lines['premise_strace_follows'],
                         ('ok', '1 tids spawned, 0 with no file of their own'))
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
        self.f.thread('openat(AT_FDCWD, "/dev/loop2", O_RDWR) = -1 ENOENT\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['strace_names_original'][0], code), ('FAILED', 1))

    def test_strace_names_an_alias_or_the_file(self):
        for p in ('/dev/dm-0', '/mnt/skz-reguid/data.img'):
            self.f.thread('stat("%s", 0x1) = -1 ENOENT\n' % p)
            _, lines, code = self.f.judge()
            self.assertEqual((lines['strace_names_original'][0], code), ('FAILED', 1), p)

    def test_strace_shows_an_fd_of_the_cache(self):
        self.f.thread('pread64(9</dev/loop3>, "", 512, 0) = 512\n')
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
        self.f.thread('openat(AT_FDCWD, "/dev/loop21", O_RDWR) = -1\n')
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
                # What it leaves unjudged is shown NA (the review of #224, S3).
                self.assertEqual(lines['tool_exit'][0], 'NA')
                self.assertEqual(lines['ctl_strace'][0], 'NA')
                self.assertEqual({k for k, (v, _) in lines.items() if v == 'NA'}, set(rc.STEP2))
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
        _, lines, code = self.f.judge()
        # The cache never refused: not the build with the resolver (S1).
        # And the path that is not the original's is named (the second look, S1).
        self.assertEqual((lines['tool_resolver'], code),
                         (('FAILED', '3 refused, 2 of them the original\'s: /dev/loop2 /dev/loop4 '
                           '/dev/sdz; never refused: cache; not the original\'s: /dev/sdz'), 1))

    def test_resolver_refusing_a_path_beside_the_originals_three(self):
        # Every refused path must be the original's (the second look at #224, S1).
        self.f.write('run.txt', RUN_TXT.replace('resolver\trefused\t/dev/loop3\n',
                                                'resolver\trefused\t/dev/loop3\n'
                                                'resolver\trefused\t/dev/sdz\n'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['tool_resolver'], code),
                         (('FAILED', '4 refused, 3 of them the original\'s: /dev/loop2 /dev/loop4 '
                           '/dev/loop3 /dev/sdz; not the original\'s: /dev/sdz'), 1))

    def test_resolver_that_refused_nothing(self):
        self.f.write('run.txt', '\n'.join(l for l in RUN_TXT.splitlines()
                                          if not l.startswith('resolver')) + '\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['tool_resolver'][0], code), ('FAILED', 1))
        self.assertIn('never refused: log cache spare', lines['tool_resolver'][1])

    # B1: the premise and the lines on the strace rest on the run's own
    # threads, from its exec.
    def test_config_alone_does_not_meet_the_premise(self):
        self.f.write('ftrace.txt', trace_line('skyzfs-reguid', 400, '7,5'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['premise_probe_sees_clone'][0], code), ('ERROR', 2))

    def test_run_not_traced(self):
        for n in ('strace/run.401', 'strace/run.402'):
            self.f.remove(n)
        _, lines, code = self.f.judge()
        self.assertEqual(code, 2)
        for k in ('premise_probe_sees_clone', 'strace_names_original', 'probe_original',
                  'tool_exit', 'tool_identity', 'tool_lists_empty', 'tool_resolver',
                  'strace_fd_devices', 'tool_opens'):
            self.assertEqual(lines[k][0], 'ERROR', k)
            self.assertIn('the run was not traced', lines[k][1], k)

    def test_run_main_thread_alone_without_its_bios(self):
        # strace without -f: the first file only, and the bios were the threads'.
        self.f.remove('strace/run.402')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['premise_probe_sees_clone'][0], code), ('ERROR', 2))

    def test_no_exec_of_the_tool_or_a_failed_one(self):
        for main in (RUN_MAIN.replace('execve("/reguid"', 'execve("/other"'),
                     RUN_MAIN.replace('0x2 /* 0 vars */) = 0', '0x2) = -1 ENOENT (No such file)')):
            self.f.write('strace/run.401', main)
            _, lines, code = self.f.judge()
            self.assertEqual((lines['premise_probe_sees_clone'][0], lines['tool_exit'][0], code),
                             ('ERROR', 'ERROR', 2), main)

    def test_a_failed_exec_says_so(self):
        # The second look at #224, N3: a fault of the tool's build, said as such.
        self.f.write('strace/run.401', RUN_MAIN.replace('0x2 /* 0 vars */) = 0',
                                                        '0x2) = -1 ENOENT (No such file)'))
        _, lines, code = self.f.judge()
        self.assertEqual(code, 2)
        for k in ('premise_probe_sees_clone', 'premise_strace_follows', 'tool_exit',
                  'tool_resolver', 'tool_opens', 'probe_original'):
            self.assertEqual(lines[k][0], 'ERROR', k)
            self.assertIn('the exec of /reguid failed: ENOENT', lines[k][1], k)
            self.assertNotIn('not traced', lines[k][1], k)

    def test_two_files_with_the_exec(self):
        # N2: which file is the tool's is then not known; the launcher's
        # opens before its exec must not be read as the tool's.
        self.f.write('strace/run.399', RUN_MAIN.replace('clone3(', 'xclone3('))
        _, lines, code = self.f.judge()
        self.assertEqual(code, 2)
        for k in ('premise_probe_sees_clone', 'tool_exit', 'tool_identity', 'tool_resolver',
                  'strace_names_original', 'strace_fd_devices', 'tool_opens', 'probe_original'):
            self.assertEqual(lines[k][0], 'ERROR', k)
            self.assertIn('2 files of the run\'s strace have execve("/reguid") = 0 (399 401)',
                          lines[k][1], k)

    def test_a_thread_strace_did_not_follow(self):
        # N1: every tid the run's clones and forks returned has a file.
        for call in ('clone3({flags=CLONE_VM|CLONE_THREAD} => {parent_tid=[403]}, 88) = 403',
                     'clone(child_stack=NULL, flags=CLONE_CHILD_SETTID|SIGCHLD) = 403',
                     'fork() = 403', 'vfork() = 403'):
            f = Facts()
            try:
                with open(os.path.join(f.d, 'strace/run.402'), 'a') as x:
                    x.write(call + '\n')
                _, lines, code = f.judge()
            finally:
                f.close()
            self.assertEqual((lines['premise_strace_follows'], code),
                             (('ERROR', '2 tids spawned, 1 with no file of their own: 403'), 2), call)

    def test_clone_lines_the_rig_cannot_read(self):
        # The review of #228: a clone line in another form would leave
        # "0 tids spawned" and nothing unfollowed.
        self.f.write('strace/run.401', RUN_MAIN.replace(') = 402\n', ') = 402 <0.000031>\n'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['premise_strace_follows'], code),
                         (('ERROR', '0 tids spawned, 0 with no file of their own; 2 files that no '
                           'clone or fork read made, not 1 (the first): 401 402'), 2))

    def test_a_file_no_clone_made(self):
        self.f.write('strace/run.405', 'exit_group(0) = ?\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['premise_strace_follows'], code),
                         (('ERROR', '1 tids spawned, 0 with no file of their own; 2 files that no '
                           'clone or fork read made, not 1 (the first): 401 405'), 2))

    def test_a_trace_with_no_first_file(self):
        with open(os.path.join(self.f.d, 'strace/run.402'), 'a') as x:
            x.write('clone(child_stack=NULL, flags=SIGCHLD) = 401\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['premise_strace_follows'], code),
                         (('ERROR', '2 tids spawned, 0 with no file of their own; 0 files that no '
                           'clone or fork read made, not 1 (the first)'), 2))

    def test_a_failed_clone_spawns_nothing(self):
        with open(os.path.join(self.f.d, 'strace/run.402'), 'a') as x:
            x.write('clone3({flags=CLONE_VM}, 88) = -1 EAGAIN (Resource temporarily unavailable)\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['premise_strace_follows'][0], code), ('ok', 0))

    def test_untraced_beside_a_failed_trials_is_a_verdict(self):
        self.f.remove('strace/run.401')
        self.f.write('trials.rc', '1\n')
        _, _, code = self.f.judge()
        self.assertEqual(code, 1)

    # D1: what the tool opens and makes after its exec.
    def test_a_node_made_and_opened(self):
        with open(os.path.join(self.f.d, 'strace/run.402'), 'a') as f:
            f.write('mknodat(AT_FDCWD</>, "/x", S_IFBLK|0600, makedev(0x7, 0x2)) = 0\n'
                    'openat(AT_FDCWD</>, "/x", O_RDWR|O_DIRECT) = 9</mnt/skz-reguid/root/x<block 7:2>>\n'
                    'pread64(9</mnt/skz-reguid/root/x<block 7:2>>, "", 512, 0) = 512\n')
        _, lines, code = self.f.judge()
        self.assertEqual(code, 1)
        self.assertEqual(lines['tool_opens'][0], 'FAILED')
        self.assertIn('mknodat', lines['tool_opens'][1])
        self.assertEqual(lines['strace_fd_devices'][0], 'FAILED')
        self.assertIn('log 7,2 2', lines['strace_fd_devices'][1])

    def test_a_node_of_the_log_by_number_alone(self):
        self.f.thread('pread64(9</mnt/skz-reguid/root/dev/clone<block 7:2>>, "", 512, 0) = 512\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['strace_fd_devices'][0], code), ('FAILED', 1))

    def test_an_fd_of_another_device(self):
        self.f.thread('pread64(9</dev/x<block 8:16>>, "", 512, 0) = 512\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['strace_fd_devices'][0], code), ('FAILED', 1))
        self.assertIn('other 8,16 1', lines['strace_fd_devices'][1])

    def test_no_block_fd_at_all_is_the_rigs(self):
        for n in ('strace/run.402', 'strace/config.400'):
            with open(os.path.join(self.f.d, n)) as f:
                text = f.read()
            self.f.write(n, text.replace('<block 7:5>', ''))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['strace_fd_devices'][0], code), ('ERROR', 2))

    def test_an_open_that_is_not_allowed(self):
        with open(os.path.join(self.f.d, 'strace/run.402'), 'a') as f:
            f.write('openat(AT_FDCWD</>, "/dev/clone2", O_RDONLY) = 7</mnt/skz-reguid/root/dev/clone2>\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['tool_opens'][0], code), ('FAILED', 1))

    def test_opens_before_the_exec_and_failed_opens_are_not_the_tools(self):
        _, lines, _ = self.f.judge()
        self.assertNotIn('ld.so.cache', lines['tool_opens'][1])
        self.assertNotIn('hostid', lines['tool_opens'][1])

    def test_a_ring_made_is_not_allowed(self):
        # N4: an open inside an io_uring ring is no system call.
        with open(os.path.join(self.f.d, 'strace/run.402'), 'a') as f:
            f.write('io_uring_setup(8, {flags=0, sq_thread_cpu=0}) = 7<anon_inode:[io_uring]>\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['tool_opens'][0], code), ('FAILED', 1))
        self.assertIn('io_uring_setup', lines['tool_opens'][1])
        self.f.write('strace/run.402', 'openat(AT_FDCWD</>, "/dev/clone", O_RDWR|O_DIRECT) = '
                     '5</mnt/skz-reguid/root/dev/clone<block 7:5>>\n'
                     'io_uring_setup(8, 0x7f) = -1 EPERM (Operation not permitted)\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['tool_opens'][0], code), ('ok', 0))

    def test_an_open_that_never_returned_is_not_counted(self):
        # N6: a thread ended in the call by exit_group.
        with open(os.path.join(self.f.d, 'strace/run.402'), 'a') as f:
            f.write('openat(AT_FDCWD</>, "/etc/hostid", O_RDONLY) = ?\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['tool_opens'], code), (('ok', '/config 1 /dev/clone 1'), 0))

    def test_a_failed_mknod_is_not_a_verdict(self):
        with open(os.path.join(self.f.d, 'strace/run.402'), 'a') as f:
            f.write('mknodat(AT_FDCWD</>, "/x", S_IFBLK|0600, makedev(0x7, 0x2)) = '
                    '-1 EPERM (Operation not permitted)\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['tool_opens'][0], code), ('ok', 0))

    def test_named_reads_the_yy_form_and_escapes(self):
        texts = {1: 'pread64(5</dev/loop2<block 7:2>>, "", 1, 0) = 1\n',
                 2: 'stat("/dev/disk/by-loop-ref/\\\\x2fw\\\\x2flog.img", 0x1) = -1 ENOENT\n'}
        self.assertEqual(len(rc.named(texts, ['/dev/loop2'])), 1)
        self.assertEqual(len(rc.named(texts, ['/dev/disk/by-loop-ref/\\x2fw\\x2flog.img'])), 1)

    def test_isolation_is_the_launchers(self):
        """Each item of the isolation fails the line, alone: the five
        capability sets each (B2: a launcher that kept all but CAP_MKNOD
        and CAP_SYS_ADMIN passed 053f702's judge), and the namespace,
        ids, descriptors, environment and death signal."""
        plants = {'root nosuid': dict(root='rw,nosuid'), 'root nodev': dict(root='rw,nodev'),
                  'bnd': dict(bnd=DROPPED), 'prm': dict(prm=DROPPED), 'eff': dict(eff=1 << 1),
                  'inh': dict(inh=1 << 16), 'amb': dict(amb=1 << 12), 'nnp': dict(nnp=0),
                  'opens': dict(opened=('/proc/self/status',)), 'pid': dict(pid='7 ppid 0'),
                  'ppid': dict(pid='1 ppid 3790'), 'uid': dict(uid='65533 0 65533'),
                  'gid': dict(gid='65533 65533 0'), 'groups': dict(groups=1),
                  'fd 3': dict(fds=((0, 'chr:1:3'), (1, 'pipe'), (2, 'pipe'), (3, 'dir'))),
                  'fd reg': dict(fds=((0, 'chr:1:3'), (1, 'reg'), (2, 'pipe'))),
                  'fd 2 gone': dict(fds=((0, 'chr:1:3'), (1, 'pipe'))),
                  'fd chr': dict(fds=((0, 'chr:1:5'), (1, 'pipe'), (2, 'pipe'))),
                  'env': dict(env=1), 'pdeathsig': dict(pdeathsig=0),
                  'netifs up': dict(netifs='lo:up'), 'netifs eth0': dict(netifs='lo:down,eth0:up'),
                  'ipc': dict(ipc='present')}
        for name, kw in plants.items():
            with self.subTest(plant=name):
                f = Facts()
                try:
                    f.write('probe.txt', probe_text(**kw))
                    _, lines, code = f.judge()
                    self.assertEqual((lines['launch_isolation'][0], code), ('FAILED', 1), lines['launch_isolation'])
                finally:
                    f.close()
        _, lines, _ = self.f.judge()
        self.assertEqual(lines['launch_isolation'],
                         ('ok', 'root rw,nosuid,nodev; CapBnd CapPrm CapEff CapInh CapAmb empty; no_new_privs 1; '
                                'no host path opens; pid 1 ppid 0; uid and gid 65533:65533, no groups; '
                                'fds 0 chr:1:3 1 pipe 2 pipe; no environment; death signal 9; lo down alone; '
                                'the host\'s queue unseen'))

    def test_a_probe_that_did_not_run_or_said_too_little_is_the_rigs(self):
        text = probe_text()
        cut = [ln for ln in text.splitlines(True) if not ln.startswith('fd ')]
        cases = [('probe.txt', 'CapBnd:\t0\n'), ('probe.txt', text.replace('opens 0\n', '')),
                 ('probe.txt', 'root failed: statvfs: EPERM\n' + text),
                 ('probe.txt', ''.join(cut)), ('probe.rc', '3\n'), ('probe.txt', None), ('probe.rc', None)]
        for k in ('CapAmb', 'CapInh', 'pid', 'uid', 'gid', 'groups', 'env', 'pdeathsig', 'netifs', 'ipc_queue'):
            cases.append(('probe.txt', ''.join(ln for ln in text.splitlines(True) if not ln.startswith(k))))
        cases.append(('probe.txt', text.replace('netifs lo:down', 'netifs failed: if_nameindex: EPERM')))
        cases.append(('probe.txt', text.replace('ipc_queue absent', 'ipc_queue failed: msgget: EACCES')))
        for name, t in cases:
            with self.subTest(name=name, text=t):
                f = Facts()
                try:
                    if t is None:
                        f.remove(name)
                    else:
                        f.write(name, t)
                    _, lines, code = f.judge()
                    self.assertEqual((lines['launch_isolation'][0], code), ('ERROR', 2), (name, t))
                finally:
                    f.close()

    def test_a_leak_a_line_shows_is_failed_whatever_line_is_missing(self):
        """A probe with a line missing is the rig's error, unless another
        line shows a leak: that is FAILED, with the missing line named
        beside it (#232's second look)."""
        text = probe_text(amb=CAP_KILL)
        for drop in ('env', 'netifs', 'CapInh'):
            with self.subTest(drop=drop):
                f = Facts()
                try:
                    f.write('probe.txt', ''.join(ln for ln in text.splitlines(True) if not ln.startswith(drop)))
                    _, lines, code = f.judge()
                    self.assertEqual((lines['launch_isolation'][0], code), ('FAILED', 1))
                    self.assertIn('CapAmb 0000000000000020: capabilities held', lines['launch_isolation'][1])
                    self.assertIn("(and the rig's: no %s line)" % drop, lines['launch_isolation'][1])
                finally:
                    f.close()
        f = Facts()
        try:
            f.write('probe.txt', probe_text(fds=((0, 'pipe'), (1, 'pipe'), (2, 'pipe'), (3, 'dir')))
                    .replace('fds 4', 'fds 5'))
            _, lines, code = f.judge()
            self.assertEqual((lines['launch_isolation'][0], code), ('FAILED', 1), 'a descriptor 3 shown')
        finally:
            f.close()

    def test_the_rig_hands_the_probes_a_descriptor_3_and_the_control_capabilities(self):
        """The descriptor the launcher's allow-list must close, and the
        inheritable and ambient sets of ctl_isolation, are the rig's
        (reguid-rig.sh): both probes get descriptor 3, the control under
        setpriv."""
        with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'reguid-rig.sh')) as fh:
            rig = fh.read().replace('\\\n', ' ')
        probes = [ln for ln in rig.splitlines() if ln.startswith('lim ') and '"$PROBE"' in ln]
        self.assertEqual(len(probes), 2, probes)
        for ln in probes:
            self.assertIn('3< "$WORK"', ln)
        neg = [ln for ln in probes if 'neg-probe.txt' in ln]
        self.assertEqual(len(neg), 1)
        self.assertIn('setpriv --inh-caps +kill --ambient-caps +kill "$PROBE" run', neg[0])

    def test_the_tools_ids_are_the_rigs(self):
        for t in (None, 'nobody\n', '65533\n'):
            with self.subTest(ids=t):
                f = Facts()
                try:
                    if t is None:
                        f.remove('tool-ids.txt')
                    else:
                        f.write('tool-ids.txt', t)
                    _, lines, code = f.judge()
                    self.assertEqual((lines['launch_isolation'][0], lines['ctl_isolation'][0], code),
                                     ('ERROR', 'ERROR', 2))
                finally:
                    f.close()
        f = Facts()
        try:
            f.write('tool-ids.txt', '65534:65534\n')
            _, lines, code = f.judge()
            self.assertEqual((lines['launch_isolation'][0], code), ('FAILED', 1), 'not the ids the rig gave')
        finally:
            f.close()

    def test_launcher_tests(self):
        _, lines, _ = self.f.judge()
        self.assertEqual(lines['launcher_tests'], ('ok', "4 of the file's 4 passed, 0 failed"))
        one = LAUNCHER_TESTS.replace('killed ... ok', 'killed ... FAILED').replace(
            'test result: ok. 4 passed; 0 failed', 'test result: FAILED. 3 passed; 1 failed')
        cases = {'one failed': ({'launcher-tests.txt': one, 'launcher-tests.rc': '101\n'}, 'FAILED', 1),
                 'fewer than the file has': ({'launcher-tests.count': '5\n'}, 'FAILED', 1),
                 'ok with exit 1': ({'launcher-tests.rc': '1\n'}, 'ERROR', 2),
                 'did not build': ({'launcher-tests.txt': 'error[E0425]: cannot find value\n',
                                    'launcher-tests.rc': '101\n'}, 'ERROR', 2),
                 'no count': ({'launcher-tests.count': None}, 'ERROR', 2),
                 'a count of 0': ({'launcher-tests.count': '0\n'}, 'ERROR', 2),
                 'none of them run': ({'launcher-tests.txt': LAUNCHER_TESTS.replace(
                     'ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out',
                     'ok. 0 passed; 0 failed; 0 ignored; 0 measured; 4 filtered out')}, 'FAILED', 1),
                 'a test hung': ({'launcher-tests.txt': LAUNCHER_TESTS.split('test the_tool_ends')[0],
                                  'launcher-tests.rc': '124\n'}, 'FAILED', 1),
                 'a build that hung': ({'launcher-tests.txt': '   Compiling skyzfs-reguid-launch v0.1.0\n',
                                        'launcher-tests.rc': '124\n'}, 'ERROR', 2),
                 'a binary that died': ({'launcher-tests.txt': LAUNCHER_TESTS.split('test the_tool_ends')[0]
                                         + 'error: test failed, to rerun pass `--test in_namespace`\n\nCaused by:\n'
                                         '  process didn\'t exit successfully: `in_namespace-0f --ignored` '
                                         '(signal: 11, SIGSEGV: invalid memory reference)\n',
                                         'launcher-tests.rc': '101\n'}, 'FAILED', 1),
                 'a binary killed': ({'launcher-tests.txt': LAUNCHER_TESTS.split('test the_tool_ends')[0],
                                      'launcher-tests.rc': '137\n'}, 'FAILED', 1),
                 'a build that failed': ({'launcher-tests.txt': '   Compiling skyzfs-reguid-launch v0.1.0\n'
                                          'error: could not compile\n', 'launcher-tests.rc': '101\n'}, 'ERROR', 2),
                 'no output': ({'launcher-tests.txt': None}, 'ERROR', 2),
                 'no exit': ({'launcher-tests.rc': None}, 'ERROR', 2)}
        for name, (files, want, code) in cases.items():
            with self.subTest(case=name):
                f = Facts()
                try:
                    for fn, t in files.items():
                        if t is None:
                            f.remove(fn)
                        else:
                            f.write(fn, t)
                    _, lines, got = f.judge()
                    self.assertEqual((lines['launcher_tests'][0], got), (want, code), lines['launcher_tests'])
                finally:
                    f.close()
        f = Facts()
        try:
            f.write('launcher-tests.txt', one)
            f.write('launcher-tests.rc', '101\n')
            _, lines, _ = f.judge()
            self.assertIn('the_tool_ends_when_its_launcher_is_killed', lines['launcher_tests'][1])
        finally:
            f.close()

    def test_ctl_isolation(self):
        """The probe without the launcher must be caught on each item of
        CTL_ISOLATION; one it is not caught on is a finding about the
        rig's evidence (exit 1), and a control that did not run, ERROR."""
        _, lines, code = self.f.judge()
        self.assertEqual((lines['ctl_isolation'], code),
                         (('CAUGHT', 'caught on CapAmb CapBnd CapEff CapInh CapPrm env fds gid ipc netifs nnp '
                                     'opens pdeathsig pid root uid'), 0))
        f = Facts()
        try:
            f.write('neg-probe.txt', HOST_PROBE.replace('fd 3 dir\n', '').replace('fds 4', 'fds 3'))
            _, lines, code = f.judge()
            self.assertEqual((lines['ctl_isolation'][0], code), ('MISSED', 1))
            self.assertIn('not on fds', lines['ctl_isolation'][1])
            f.write('neg-probe.txt', HOST_PROBE.replace('ipc_queue present', 'ipc_queue absent'))
            _, lines, code = f.judge()
            self.assertEqual((lines['ctl_isolation'][0], code), ('MISSED', 1))
            self.assertIn('not on ipc', lines['ctl_isolation'][1])
            self.assertIn('(EXPECTED CAUGHT)', lines['ctl_isolation'][1])
            # Without setpriv root holds no inheritable or ambient capability:
            # each set is an item of its own (#232's second look).
            f.write('neg-probe.txt', HOST_PROBE.replace('CapInh:\t%016x' % CAP_KILL, 'CapInh:\t%016x' % 0)
                    .replace('CapAmb:\t%016x' % CAP_KILL, 'CapAmb:\t%016x' % 0))
            _, lines, code = f.judge()
            self.assertEqual((lines['ctl_isolation'][0], code), ('MISSED', 1))
            self.assertIn('; not on CapInh CapAmb', lines['ctl_isolation'][1])
        finally:
            f.close()
        for name, t in (('neg-probe.txt', None), ('neg-probe.rc', None), ('neg-probe.rc', '1\n'),
                        ('neg-probe.txt', HOST_PROBE.replace('env 31\n', ''))):
            with self.subTest(name=name, text=t):
                f = Facts()
                try:
                    if t is None:
                        f.remove(name)
                    else:
                        f.write(name, t)
                    _, lines, code = f.judge()
                    self.assertEqual((lines['ctl_isolation'][0], code), ('ERROR', 2))
                finally:
                    f.close()

    def test_the_launchers_own_calls_before_its_exec_are_not_the_tools(self):
        _, lines, code = self.f.judge()
        self.assertEqual((lines['tool_opens'][0], code), ('ok', 0))

    def test_the_layout_is_a_premise(self):
        for text, want in ((layout_text('4096', ashift=('12', '12')), 'ok'),
                           (layout_text('512', ashift=('9', '12')), 'ok'),
                           (layout_text('4096', ashift=('12', '9')), 'ERROR'),
                           (layout_text('4096', ss='512', ashift=('12', '12')), 'ERROR'),
                           (layout_text('512', ss='4096'), 'ERROR'),
                           (layout_text('1024'), 'ERROR'),
                           (layout_text('512', ashift=()), 'ERROR'),
                           (None, 'ERROR')):
            f = Facts()
            try:
                if text is None:
                    f.remove('layout.txt')
                else:
                    f.write('layout.txt', text)
                _, lines, code = f.judge()
                self.assertEqual((lines['premise_layout'][0], code), (want, 0 if want == 'ok' else 2), text)
            finally:
                f.close()
        _, lines, _ = self.f.judge()
        self.assertEqual(lines['premise_layout'], ('ok', '512-byte sectors on 6 devices, ashift 9 9'))

    # D2: a trace that lost events.
    def test_lost_events(self):
        with open(os.path.join(self.f.d, 'ftrace.txt'), 'a') as f:
            f.write('CPU:1 [LOST 42 EVENTS]\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['probe_lost'][0], lines['probe_original'][0], code),
                         ('ERROR', 'ERROR', 2))

    # D4: what is missing is the rig's, and the judge's own failure is exit 2.
    def test_missing_status_is_the_rigs(self):
        for n in ('status-orig-1.txt', 'status-orig-2.txt'):
            f = Facts()
            try:
                f.remove(n)
                _, lines, code = f.judge()
                key = 'orig_online_after_tool' if n.endswith('1.txt') else 'orig_online_beside_clone'
                self.assertEqual((lines[key][0], code), ('ERROR', 2), n)
            finally:
                f.close()

    def test_an_exception_in_the_judge_is_exit_2(self):
        saved = rc.EXPECTED
        rc.EXPECTED = {'ctl_strace': 'CAUGHT'}
        try:
            out = io.StringIO()
            with redirect_stdout(out):
                got = rc.main(['x', self.f.d, 'ubuntu-26.04'])
        finally:
            rc.EXPECTED = saved
        self.assertEqual(got, 2)
        self.assertIn('the check stopped: KeyError', out.getvalue())

    # D3: the control exercises the real line's parser.
    def test_control_needs_the_real_parser(self):
        saved = rc.named
        rc.named = lambda texts, paths: []
        try:
            _, lines, code = self.f.judge()
        finally:
            rc.named = saved
        self.assertEqual((lines['ctl_strace'][0], code), ('MISSED', 1))

    def test_control_names_each_device(self):
        _, lines, _ = self.f.judge()
        self.assertIn('named: log 1, cache 3, spare 2', lines['ctl_strace'][1])

    # D6: the control runs only on an exported original.
    def test_control_not_run_beside_a_live_original(self):
        self.f.write('export.rc', '1\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['ctl_strace'][0], lines['ctl_probe'][0], code),
                         ('ERROR', 'ERROR', 2))
        self.assertIn('export 1', lines['ctl_strace'][1])

    def test_control_when_the_rig_stopped_before_the_export(self):
        # The second look at #224, D4's nit.
        self.f.remove('export.rc')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['ctl_strace'][0], lines['ctl_probe'][0], code),
                         ('ERROR', 'ERROR', 2))
        for k in ('ctl_strace', 'ctl_probe'):
            self.assertIn('the control did not run', lines[k][1])
            self.assertNotIn('export None', lines[k][1])

    def test_tool_failed(self):
        self.f.write('run.rc', '1\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['tool_exit'][0], code), ('FAILED', 1))

    def test_log_not_busy_is_the_rigs(self):
        self.f.write('iostat-0.txt', iostat(0))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['premise_log_busy'][0], code), ('ERROR', 2))

    def test_a_status_lim_abandoned_is_a_suspended_original(self):
        # N8: lim's 124 after the tool is what a suspended pool does.
        for n, key in (('status-orig-1.txt', 'orig_online_after_tool'),
                       ('status-orig-2.txt', 'orig_online_beside_clone')):
            for text in ('', status_text('skzrgorig')[:40]):
                f = Facts()
                try:
                    f.write(n, text)
                    f.write(n + '.rc', '124\n')
                    _, lines, code = f.judge()
                finally:
                    f.close()
                self.assertEqual((lines[key][0], code), ('FAILED', 1), (n, text))
                self.assertIn('a suspended original', lines[key][1])
                self.assertIn('124', lines[key][1])

    def test_a_status_that_returned_is_judged_by_its_text(self):
        for rcode in ('0\n', '1\n'):
            self.f.write('status-orig-1.txt.rc', rcode)
            _, lines, code = self.f.judge()
            self.assertEqual((lines['orig_online_after_tool'][0], code), ('ok', 0), rcode)

    def test_original_degraded_after_the_tool(self):
        self.f.write('status-orig-1.txt', status_text('skzrgorig', state='DEGRADED'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['orig_online_after_tool'][0], code), ('FAILED', 1))

    def test_an_event_about_the_originals_vdevs(self):
        with open(os.path.join(self.f.d, 'events-1.txt'), 'a') as f:
            f.write(event(3, 'resource.fs.zfs.statechange'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['orig_vdev_events_tool'][0], code), ('FAILED', 1))

    def test_a_capture_that_failed_is_no_evidence(self):
        self.f.write('events-1.txt', 'cannot open /dev/zfs\n')
        self.f.write('events-1.txt.rc', '1\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['orig_vdev_events_tool'][0], lines['orig_vdev_events_import'][0], code),
                         ('ERROR', 'ERROR', 2))
        self.assertIn('ended 1', lines['orig_vdev_events_tool'][1])

    def test_a_capture_cut_or_without_status_or_header_is_no_evidence(self):
        full = 'TIME CLASS\n' + 'x\n' * rc.EVENTS_BOUND
        for rcode, text, said in (('141\n', None, 'ended 141'), (None, None, 'not captured'),
                                  ('0\n', 'garbage\n', 'no header'), ('0\n', full, "the rig's bound")):
            f = Facts()
            try:
                if text is not None:
                    f.write('events-2.txt', text)
                if rcode is None:
                    f.remove('events-2.txt.rc')
                else:
                    f.write('events-2.txt.rc', rcode)
                _, lines, code = f.judge()
            finally:
                f.close()
            self.assertEqual((lines['orig_vdev_events_import'][0], code), ('ERROR', 2), said)
            self.assertIn(said, lines['orig_vdev_events_import'][1])

    def test_events_a_dropped_notice_is_not_a_record(self):
        text = 'TIME CLASS\n' + event(1, 'sysevent.fs.zfs.pool_create') + 'dropped 7 events\n' \
            + event(9, 'sysevent.fs.zfs.config_sync')
        self.assertEqual([e['class'] for e in rc.events(text)],
                         ['sysevent.fs.zfs.pool_create', 'sysevent.fs.zfs.config_sync'])
        self.assertEqual(rc.dropped(text), ['dropped 7 events'])
        self.assertIn('dropped 7 events', rc.not_whole(text))

    def test_a_capture_with_dropped_events(self):
        # Astra's P2: the reader missed events.
        with open(os.path.join(self.f.d, 'events-1.txt'), 'a') as f:
            f.write('dropped 3 events\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['orig_vdev_events_tool'][0], lines['orig_vdev_events_import'][0],
                          code), ('ERROR', 'ERROR', 2))
        for k in ('orig_vdev_events_tool', 'orig_vdev_events_import'):
            self.assertIn('dropped 3 events', lines[k][1], k)
        f = Facts()
        try:
            with open(os.path.join(f.d, 'events-2.txt'), 'a') as x:
                x.write('dropped 1 event\n')
            _, lines, code = f.judge()
        finally:
            f.close()
        self.assertEqual((lines['orig_vdev_events_tool'][0], lines['orig_vdev_events_import'][0],
                          code), ('ok', 'ERROR', 2))

    def test_a_capture_with_an_eid_gap(self):
        # Astra's P2 on #224: an eid in neither capture, between their
        # lowest and highest, is an event lost or not yet queued.
        def caps(*eids):
            return 'TIME CLASS\n' + ''.join(event(n, 'sysevent.fs.zfs.pool_create' if n == 1 else
                                                   'sysevent.fs.zfs.config_sync') for n in eids)
        for files, key in (
                ({'events-2.txt': caps(1, 2) + event(4, 'sysevent.fs.zfs.pool_import', NEW_GUID)},
                 'orig_vdev_events_import'),
                # A gap in the earlier capture that the later one does not fill.
                ({'events-0.txt': caps(1, 3), 'events-1.txt': caps(1, 3, 4)}, 'orig_vdev_events_tool'),
                ({'events-1.txt': caps(1, 3)}, 'orig_vdev_events_tool')):
            f = Facts()
            try:
                for name, text in files.items():
                    f.write(name, text)
                _, lines, code = f.judge()
            finally:
                f.close()
            self.assertEqual((lines[key][0], code), ('ERROR', 2), files)
            self.assertIn('eids not consecutive over both captures', lines[key][1], files)

    def test_events_queued_out_of_eid_order(self):
        # Codex on #228: zfs_zevent_post takes the eid before it queues
        # the event, so a capture can read eid 3 before eid 2.
        self.f.write('events-1.txt', 'TIME CLASS\n' + event(1, 'sysevent.fs.zfs.pool_create')
                     + event(3, 'sysevent.fs.zfs.config_sync') + event(2, 'sysevent.fs.zfs.history_event'))
        self.f.write('events-2.txt', 'TIME CLASS\n' + event(1, 'sysevent.fs.zfs.pool_create')
                     + event(3, 'sysevent.fs.zfs.config_sync') + event(2, 'sysevent.fs.zfs.history_event')
                     + event(5, 'sysevent.fs.zfs.vdev_check', NEW_GUID)
                     + event(4, 'sysevent.fs.zfs.pool_import', NEW_GUID))
        _, lines, code = self.f.judge()
        self.assertEqual(code, 0)
        self.assertEqual(lines['orig_vdev_events_tool'], ('ok', 'none (2 new events, eids 0x1 to 0x3)'))
        # The before capture's last eid is its largest, 3, not the last read, 2.
        self.assertEqual(lines['orig_vdev_events_import'], ('ok', 'none (2 new events, eids 0x1 to 0x5)'))
        # The original's event queued after a newer one is still new.
        with open(os.path.join(self.f.d, 'events-2.txt'), 'a') as x:
            x.write(event(7, 'sysevent.fs.zfs.config_sync') + event(6, 'ereport.fs.zfs.io'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['orig_vdev_events_import'][0], code), ('FAILED', 1))
        self.assertIn('ereport.fs.zfs.io (1 new', lines['orig_vdev_events_import'][1])

    def test_a_capture_read_before_a_lower_eid_was_queued(self):
        # Astra on bd8ae2c: eid 2 of the original, queued after 3 was
        # read, is new though it is not larger than 3.
        self.f.write('events-1.txt', 'TIME CLASS\n' + event(1, 'sysevent.fs.zfs.pool_create')
                     + event(3, 'sysevent.fs.zfs.config_sync'))
        self.f.write('events-2.txt', 'TIME CLASS\n' + event(1, 'sysevent.fs.zfs.pool_create')
                     + event(3, 'sysevent.fs.zfs.config_sync') + event(2, 'ereport.fs.zfs.io')
                     + event(4, 'sysevent.fs.zfs.pool_import', NEW_GUID))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['orig_vdev_events_import'], code),
                         (('FAILED', "ereport.fs.zfs.io (1 new of the original's)"), 1))
        # Astra's case: the baseline [2], then [2, 1]. Eid 1 is queued after
        # capture 1 was read, so capture 0 cannot hold it either: an eid is
        # one event, and one that left the queue is never queued again.
        self.f.write('events-0.txt', 'TIME CLASS\n' + event(2, 'sysevent.fs.zfs.config_sync'))
        self.f.write('events-1.txt', 'TIME CLASS\n' + event(2, 'sysevent.fs.zfs.config_sync'))
        self.f.write('events-2.txt', 'TIME CLASS\n' + event(2, 'sysevent.fs.zfs.config_sync')
                     + event(1, 'ereport.fs.zfs.io') + event(3, 'sysevent.fs.zfs.pool_import', NEW_GUID))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['orig_vdev_events_import'][0], code), ('FAILED', 1))

    def test_the_window_is_the_queues_order(self):
        # Astra on bd8ae2c: the queue keeps 512 records and loses its
        # oldest; a window whose earlier capture's last record is kept is
        # whole, though eid 512 is gone from the later one.
        def recs(eids):
            return 'TIME CLASS\n' + ''.join(event(n, 'sysevent.fs.zfs.config_sync') for n in eids)
        new, why = rc.window(recs(list(range(1, 511)) + [512, 511]), recs([511] + list(range(513, 1024))))
        self.assertEqual(([e['eid'] for e in new], why), (list(range(513, 1024)), []))
        for before, after, said in (
                ([1, 2, 3], [1, 3, 4], 'its records up to eid 0x3 are not the end of the earlier capture'),
                # Review on 6539825: the same records in another order.
                ([1, 2, 3], [2, 1, 3, 4], 'its records up to eid 0x3 are not the end of the earlier capture'),
                ([1, 2], [2, 1, 3], 'records of the earlier capture after its last: 0x1'),
                ([1, 2], [1, 2, 4], 'eids not consecutive over both captures: 0x4 after 0x2'),
                ([1, 3], [1, 3, 4], 'eids not consecutive over both captures: 0x3 after 0x1'),
                ([1, 2], [3, 4], "lacks the earlier capture's last eid 0x2"),
                ([4, 5], [1, 2, 4, 5], 'its records up to eid 0x5 are not the end of the earlier capture')):
            self.assertIn(said, rc.window(recs(before), recs(after))[1], (before, after))
        # Without the earlier capture's last record, the later one's
        # records that the earlier one lacks are new, a lower eid queued
        # late among them (D8).
        for after, want in (([8, 9], [8, 9]), ([7, 9], [9]), ([4, 9], [4, 9])):
            new, why = rc.window(recs([5, 7, 6]), recs(after))
            self.assertEqual([e['eid'] for e in new], want, after)
            self.assertIn("lacks the earlier capture's last eid 0x6", why, after)

    def test_a_record_of_the_earlier_capture_again_is_not_new(self):
        # Codex on 6539825: the baseline's I/O event 1 queued again after
        # its last record is the window's fault, not a new event.
        cs = 'sysevent.fs.zfs.config_sync'
        self.f.write('events-0.txt', 'TIME CLASS\n' + event(1, 'ereport.fs.zfs.io') + event(2, cs))
        again = 'TIME CLASS\n' + event(1, 'ereport.fs.zfs.io') + event(2, cs) + event(1, 'ereport.fs.zfs.io') \
            + event(3, cs)
        self.f.write('events-1.txt', again)
        _, lines, code = self.f.judge()
        self.assertEqual((lines['orig_vdev_events_tool'][0], code), ('ERROR', 2))
        self.assertIn('records of the earlier capture after its last: 0x1', lines['orig_vdev_events_tool'][1])
        # A new I/O event in the same capture is still a verdict.
        self.f.write('events-1.txt', again + event(4, 'ereport.fs.zfs.io'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['orig_vdev_events_tool'][0], code), ('FAILED', 1))
        self.assertIn('ereport.fs.zfs.io (1 new', lines['orig_vdev_events_tool'][1])
        new, why = rc.window('TIME CLASS\n' + event(1, cs) + event(2, cs),
                             'TIME CLASS\n' + event(1, cs) + event(2, cs) + event(1, cs) + event(3, cs))
        self.assertEqual([e['eid'] for e in new], [3])

    def test_an_eid_an_earlier_capture_held_is_not_lost(self):
        # Codex on 6539825: 512 was queued before 511 and seen in capture
        # 0; the queue of 512 records lost it before capture 1.
        def recs(eids, last=None):
            return 'TIME CLASS\n' + ''.join(event(n, 'sysevent.fs.zfs.config_sync') for n in eids) \
                + (event(last, 'sysevent.fs.zfs.pool_import', NEW_GUID) if last else '')
        self.f.write('events-0.txt', recs(list(range(1, 511)) + [512, 511]))
        self.f.write('events-1.txt', recs([511] + list(range(513, 1024))))
        self.f.write('events-2.txt', recs(list(range(513, 1024)), 1024))
        _, lines, code = self.f.judge()
        self.assertEqual(lines['orig_vdev_events_tool'], ('ok', 'none (511 new events, eids 0x1ff to 0x3ff)'))
        self.assertEqual(lines['orig_vdev_events_import'], ('ok', 'none (1 new events, eids 0x201 to 0x400)'))
        self.assertEqual(code, 0)
        # Not held by any capture, it is a gap of the window.
        self.f.write('events-0.txt', recs(list(range(1, 511)) + [511]))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['orig_vdev_events_import'][0], code), ('ERROR', 2))
        self.assertIn('eids not consecutive over both captures and the earlier ones: 0x201 after 0x1ff',
                      lines['orig_vdev_events_import'][1])
        # A gap below the window is the earlier window's: not said again.
        self.assertEqual(rc.window(recs([5, 6]), recs([5, 6, 7]), known={1, 3})[1], [])

    def test_a_record_that_left_the_queue_and_is_back_is_not_new(self):
        # Codex on be20df6: eid 1 was in capture 0, had left capture 1, and
        # is in capture 2 again. It is the window's fault, neither the
        # clone's import nor a new I/O event of the original.
        cs = 'sysevent.fs.zfs.config_sync'
        imp = 'sysevent.fs.zfs.pool_import'
        for how, one, more, want in (
                ('the clone\'s import back', event(1, imp, NEW_GUID), '', 'no evidence of none: '),
                ('an I/O event back beside a new import', event(1, 'ereport.fs.zfs.io'),
                 event(4, imp, NEW_GUID), 'no evidence of none: ')):
            self.f.write('events-0.txt', 'TIME CLASS\n' + one + event(2, cs))
            self.f.write('events-1.txt', 'TIME CLASS\n' + event(2, cs) + event(3, cs))
            self.f.write('events-2.txt', 'TIME CLASS\n' + event(2, cs) + event(3, cs) + one + more)
            _, lines, code = self.f.judge()
            self.assertEqual((lines['orig_vdev_events_import'][0], code), ('ERROR', 2), how)
            self.assertIn(want, lines['orig_vdev_events_import'][1], how)
            self.assertIn('the earlier one no longer did, again: 0x1', lines['orig_vdev_events_import'][1], how)
        # Where the window lacks the earlier capture's last record too.
        new, why = rc.window('TIME CLASS\n' + event(2, cs) + event(3, cs),
                             'TIME CLASS\n' + event(1, cs) + event(5, cs), known={1, 2})
        self.assertEqual([e['eid'] for e in new], [5])
        self.assertTrue(any('again: 0x1' in w for w in why), why)
        # An earlier eid that `before` still holds is not a return.
        new, why = rc.window('TIME CLASS\n' + event(2, cs) + event(3, cs),
                             'TIME CLASS\n' + event(2, cs) + event(3, cs) + event(4, cs), known={1, 2})
        self.assertEqual(([e['eid'] for e in new], why), ([4], []))

    def test_an_eid_read_twice(self):
        self.f.write('events-2.txt', 'TIME CLASS\n' + event(1, 'sysevent.fs.zfs.pool_create')
                     + event(2, 'sysevent.fs.zfs.config_sync') + event(2, 'sysevent.fs.zfs.config_sync')
                     + event(3, 'sysevent.fs.zfs.pool_import', NEW_GUID))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['orig_vdev_events_import'][0], code), ('ERROR', 2))
        self.assertIn('eids read twice: 0x2', lines['orig_vdev_events_import'][1])

    def test_a_gapped_after_capture_with_the_originals_events_is_a_verdict(self):
        # D8, from the review of #228: an "after" capture that is not
        # whole is still evidence of the events it holds.
        self.f.write('events-2.txt', 'TIME CLASS\n' + event(1, 'sysevent.fs.zfs.pool_create')
                     + event(2, 'sysevent.fs.zfs.config_sync')
                     + event(3, 'sysevent.fs.zfs.pool_import', NEW_GUID)
                     + event(5, 'resource.fs.zfs.statechange'))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['orig_vdev_events_import'][0], code), ('FAILED', 1))
        self.assertIn('resource.fs.zfs.statechange (1 new', lines['orig_vdev_events_import'][1])
        self.assertIn('eids not consecutive over both captures and the earlier ones: 0x5 after 0x3',
                      lines['orig_vdev_events_import'][1])

    def test_a_failed_capture_that_printed_its_header(self):
        # From the review of #224: the status is judged before the header.
        with open(os.path.join(self.f.d, 'events-1.txt'), 'a') as x:
            x.write('internal error: out of memory\n')
        self.f.write('events-1.txt.rc', '1\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['orig_vdev_events_tool'][0], lines['orig_vdev_events_import'][0], code),
                         ('ERROR', 'ERROR', 2))
        self.assertIn('events-1.txt: zpool events ended 1', lines['orig_vdev_events_tool'][1])

    def test_an_original_vdev_event_before_the_tool_is_not_new(self):
        # From the review of #224: new_vdev_events filters by eid.
        before = event(9, 'sysevent.fs.zfs.config_sync') + event(7, 'ereport.fs.zfs.io') \
            + event(8, 'sysevent.fs.zfs.history_event')
        got = rc.new_vdev_events(before, before + event(10, 'resource.fs.zfs.statechange'), POOL_GUID)
        self.assertEqual([(e['class'], e['eid']) for e in got], [('resource.fs.zfs.statechange', 10)])
        self.f.write('events-0.txt', 'TIME CLASS\n' + event(1, 'ereport.fs.zfs.io'))
        self.f.write('events-1.txt', 'TIME CLASS\n' + event(1, 'ereport.fs.zfs.io')
                     + event(2, 'sysevent.fs.zfs.config_sync'))
        self.f.write('events-2.txt', 'TIME CLASS\n' + event(1, 'ereport.fs.zfs.io')
                     + event(2, 'sysevent.fs.zfs.config_sync')
                     + event(3, 'sysevent.fs.zfs.pool_import', NEW_GUID))
        _, lines, code = self.f.judge()
        self.assertEqual(code, 0)
        self.assertEqual(lines['orig_vdev_events_tool'], ('ok', 'none (1 new events, eids 0x1 to 0x2)'))
        self.assertEqual(lines['orig_vdev_events_import'], ('ok', 'none (1 new events, eids 0x1 to 0x3)'))

    def test_a_capture_that_does_not_go_on_from_the_one_before(self):
        # N9: a header alone, or a stale capture, is no evidence of none.
        for name, text, key in (
                ('events-2.txt', 'TIME CLASS\n' + event(3, 'sysevent.fs.zfs.pool_import', NEW_GUID)
                 + event(4, 'sysevent.fs.zfs.vdev_check', NEW_GUID), 'orig_vdev_events_import'),
                ('events-2.txt', 'TIME CLASS\n' + event(1, 'sysevent.fs.zfs.pool_create'),
                 'orig_vdev_events_import'),
                ('events-1.txt', 'TIME CLASS\n', 'orig_vdev_events_tool')):
            f = Facts()
            try:
                f.write(name, text)
                _, lines, code = f.judge()
            finally:
                f.close()
            self.assertEqual((lines[key][0], code), ('ERROR', 2), (name, text))
            self.assertIn('last eid', lines[key][1], (name, text))

    def test_a_record_without_an_eid(self):
        self.f.write('events-2.txt', 'TIME CLASS\n' + event(1, 'sysevent.fs.zfs.pool_create')
                     + event(2, 'sysevent.fs.zfs.config_sync')
                     + event(3, 'sysevent.fs.zfs.pool_import', NEW_GUID)
                     + event(4, 'sysevent.fs.zfs.vdev_check', NEW_GUID).replace('        eid = 0x4\n', ''))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['orig_vdev_events_import'][0], code), ('ERROR', 2))
        self.assertIn('a record without an eid', lines['orig_vdev_events_import'][1])

    def test_a_before_capture_with_no_event(self):
        self.f.write('events-0.txt', 'TIME CLASS\n')
        _, lines, code = self.f.judge()
        self.assertEqual((lines['orig_vdev_events_tool'], code),
                         (('ERROR', 'events-0.txt is not whole: no event'), 2))

    def test_the_import_capture_holds_the_clones_import(self):
        # N9: the clone's pool_import by its new GUID, newer than events-1.
        for text in ('TIME CLASS\n' + event(1, 'sysevent.fs.zfs.pool_create')
                     + event(2, 'sysevent.fs.zfs.config_sync')
                     + event(3, 'sysevent.fs.zfs.vdev_check', NEW_GUID),
                     'TIME CLASS\n' + event(1, 'sysevent.fs.zfs.pool_create')
                     + event(2, 'sysevent.fs.zfs.config_sync')
                     + event(3, 'sysevent.fs.zfs.pool_import', POOL_GUID)):
            self.f.write('events-2.txt', text)
            _, lines, code = self.f.judge()
            self.assertEqual((lines['orig_vdev_events_import'][0], code), ('ERROR', 2), text)
            self.assertIn('no new pool_import of the clone', lines['orig_vdev_events_import'][1])
        # One in events-1 already is not the import's.
        self.f.write('events-1.txt', 'TIME CLASS\n' + event(1, 'sysevent.fs.zfs.pool_create')
                     + event(2, 'sysevent.fs.zfs.pool_import', NEW_GUID))
        self.f.write('events-2.txt', 'TIME CLASS\n' + event(1, 'sysevent.fs.zfs.pool_create')
                     + event(2, 'sysevent.fs.zfs.pool_import', NEW_GUID)
                     + event(3, 'sysevent.fs.zfs.vdev_check', NEW_GUID))
        _, lines, code = self.f.judge()
        self.assertEqual((lines['orig_vdev_events_import'][0], code), ('ERROR', 2))

    def test_the_passing_events_lines_say_what_they_read(self):
        _, lines, _ = self.f.judge()
        self.assertEqual(lines['orig_vdev_events_tool'], ('ok', 'none (1 new events, eids 0x1 to 0x2)'))
        self.assertEqual(lines['orig_vdev_events_import'],
                         ('ok', 'none (2 new events, eids 0x1 to 0x4)'))

    def test_a_cut_capture_with_the_originals_events_is_a_verdict(self):
        # D8: a cut capture is evidence of the events it holds.
        many = ''.join(event(n, 'ereport.fs.zfs.io') for n in range(5, 9))
        for rcode, extra, said in (('141\n', '', 'ended 141'), ('124\n', '', 'ended 124'),
                                   ('0\n', 'x\n' * rc.EVENTS_BOUND, "the rig's bound"),
                                   ('0\n', 'dropped 9 events\n', 'dropped 9 events')):
            f = Facts()
            try:
                with open(os.path.join(f.d, 'events-2.txt'), 'a') as x:
                    x.write(many + extra)
                f.write('events-2.txt.rc', rcode)
                _, lines, code = f.judge()
            finally:
                f.close()
            self.assertEqual((lines['orig_vdev_events_import'][0], code), ('FAILED', 1), said)
            self.assertIn('ereport.fs.zfs.io', lines['orig_vdev_events_import'][1], said)
            self.assertIn(said, lines['orig_vdev_events_import'][1])

    def test_a_record_cut_before_its_eid_is_not_new(self):
        # Codex on 4bdcf24: where "after" lacks "before"'s last record, the
        # eid alone shows a record new. The baseline's I/O report 1, cut by
        # a timeout before its eid line, is not a new one; a whole new I/O
        # report beside it still is.
        io = 'ereport.fs.zfs.io'
        cut = event(1, io).split('        eid')[0]
        for how, extra, want in (('the cut record alone', '', 'ERROR'),
                                 ('beside a whole new one', event(3, io), 'FAILED')):
            f = Facts()
            try:
                f.write('events-0.txt', 'TIME CLASS\n' + event(1, io) + event(2, 'sysevent.fs.zfs.config_sync'))
                f.write('events-1.txt', 'TIME CLASS\n' + extra + cut)
                f.write('events-1.txt.rc', '124\n')
                _, lines, _ = f.judge()
            finally:
                f.close()
            self.assertEqual(lines['orig_vdev_events_tool'][0], want, how)
            if want == 'FAILED':
                self.assertIn('ereport.fs.zfs.io (1 new', lines['orig_vdev_events_tool'][1], how)
        new, why = rc.window('TIME CLASS\n' + event(1, io) + event(2, io), 'TIME CLASS\n' + cut)
        self.assertEqual(new, [])
        self.assertTrue(why)

    def test_a_capture_cut_inside_its_last_line_does_not_read_it(self):
        # Codex on 62bd16b: lim passes on what zpool events had written, cut
        # in the middle of a line. "eid = 0x12" of record 0x121 is not eid
        # 0x12: the unfinished line is not read, so the record has no eid.
        io = 'ereport.fs.zfs.io'
        cs = 'sysevent.fs.zfs.config_sync'
        cut = event(0x121, io)[:-len('1\n\n')]
        self.assertTrue(cut.endswith('eid = 0x12'), cut)
        for how, b, a, want in (
                ('the old record cut, no anchor', event(0x121, io) + event(0x122, cs), cut, 'ERROR'),
                ('beside a whole new one, no anchor', event(0x121, io) + event(0x122, cs),
                 event(5, io) + cut, 'FAILED'),
                ('a new one cut after the anchor', event(0x11, cs) + event(0x12, cs),
                 event(0x11, cs) + event(0x12, cs) + event(0x123, io)[:-len('3\n\n')], 'FAILED')):
            f = Facts()
            try:
                f.write('events-0.txt', 'TIME CLASS\n' + b)
                f.write('events-1.txt', 'TIME CLASS\n' + a)
                f.write('events-1.txt.rc', '124\n')
                _, lines, code = f.judge()
            finally:
                f.close()
            self.assertEqual((lines['orig_vdev_events_tool'][0], code), (want, 2 if want == 'ERROR' else 1), how)
            if want == 'FAILED':
                self.assertIn('ereport.fs.zfs.io (1 new', lines['orig_vdev_events_tool'][1], how)
        self.assertEqual([e.get('eid') for e in rc.events('TIME CLASS\n' + event(1, cs) + cut)], [1, None])
        # A whole capture is read to its end.
        self.assertEqual([e.get('eid') for e in rc.events(event(1, cs) + event(0x121, io).rstrip('\n') + '\n')],
                         [1, 0x121])

    def test_a_capture_that_ended_0_with_an_unfinished_line_is_not_whole(self):
        # Codex on eb8da86: the unfinished line is not read, and nothing
        # said it had been left out, so a capture that ended 0 read as
        # whole: none of the original's vdev events cannot rest on it. A
        # whole new I/O event in it is still FAILED.
        io = 'ereport.fs.zfs.io'
        cs = 'sysevent.fs.zfs.config_sync'
        self.assertEqual(rc.not_whole('TIME CLASS\n' + event(1, cs) + 'Dec  4 2026 02:00:02.000000000 '),
                         'an unfinished last line')
        self.assertEqual(rc.not_whole('TIME CLASS\n' + event(1, cs)), '')
        for how, cls, extra, want in (('an io begun', io, '', 'ERROR'), ('a config_sync begun', cs, '', 'ERROR'),
                                      ('beside a whole new io', io, event(3, io), 'FAILED')):
            f = Facts()
            try:
                f.write('events-0.txt', 'TIME CLASS\n' + event(1, cs) + event(2, cs))
                f.write('events-1.txt', 'TIME CLASS\n' + event(1, cs) + event(2, cs) + extra
                        + event(4, cls).splitlines(True)[0].rstrip('\n'))
                f.write('events-1.txt.rc', '0\n')
                _, lines, code = f.judge()
            finally:
                f.close()
            self.assertEqual((lines['orig_vdev_events_tool'][0], code), (want, 2 if want == 'ERROR' else 1), how)
            if want == 'ERROR':
                self.assertIn('an unfinished last line', lines['orig_vdev_events_tool'][1], how)

    def test_the_anchored_window_keeps_its_new_records(self):
        # D8, the review's fourth look: where the anchor is there, a record
        # back from before the window hides no new record, and a new record
        # cut before its eid is still new (the fallback's rule is not here).
        cs = 'sysevent.fs.zfs.config_sync'
        io = 'ereport.fs.zfs.io'
        new, why = rc.window('TIME CLASS\n' + event(2, cs) + event(3, cs),
                             'TIME CLASS\n' + event(2, cs) + event(3, cs) + event(1, cs) + event(4, io),
                             known={1, 2})
        self.assertEqual([e['eid'] for e in new], [4])
        self.assertTrue(any('again: 0x1' in w for w in why), why)
        cut = event(3, io).split('        eid')[0]
        new, why = rc.window('TIME CLASS\n' + event(1, cs) + event(2, cs),
                             'TIME CLASS\n' + event(1, cs) + event(2, cs) + cut)
        self.assertEqual([(e['class'], e.get('eid')) for e in new], [(io, None)])

    def test_a_cut_before_capture_is_the_rigs_whatever_after_holds(self):
        # D8: with "before" cut, which events are new is not known.
        for rcode in ('141\n', '124\n'):
            f = Facts()
            try:
                f.write('events-1.txt.rc', rcode)
                with open(os.path.join(f.d, 'events-2.txt'), 'a') as x:
                    x.write(event(5, 'ereport.fs.zfs.io'))
                _, lines, code = f.judge()
            finally:
                f.close()
            self.assertEqual((lines['orig_vdev_events_import'][0], code), ('ERROR', 2), rcode)
            self.assertIn('ended %s' % rcode.strip(), lines['orig_vdev_events_import'][1])

    def test_a_capture_cut_without_its_header_is_no_evidence(self):
        f = Facts()
        try:
            f.write('events-2.txt', event(5, 'ereport.fs.zfs.io'))
            f.write('events-2.txt.rc', '124\n')
            _, lines, code = f.judge()
        finally:
            f.close()
        self.assertEqual((lines['orig_vdev_events_import'][0], code), ('ERROR', 2))
        self.assertIn('no header line (ended 124)', lines['orig_vdev_events_import'][1])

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



# The launcher of 1fa2b28 on (M3.5): it reads /proc and /etc on the host,
# forks the tool as the first process of a PID namespace of its own, and
# waits. The child execs /reguid; inside the namespace its threads are 2,
# 3, ..., which strace --pidns-translation gives as the tids its files are
# named by.
FORK_PARENT = ('execve("/w/skyzfs-reguid-launch", ["/w/skyzfs-reguid-launch", "65533:65533"], 0x1) = 0\n'
               'openat(AT_FDCWD</w>, "/etc/passwd", O_RDONLY|O_CLOEXEC) = 3</etc/passwd>\n'
               'openat(AT_FDCWD</w>, "/proc/1/status", O_RDONLY|O_CLOEXEC) = 3</proc/1/status>\n'
               'openat(AT_FDCWD</w>, "/b/skyzfs-reguid", O_RDONLY|O_CLOEXEC) = 3</b/skyzfs-reguid>\n'
               'unshare(CLONE_NEWNS|CLONE_NEWIPC|CLONE_NEWPID|CLONE_NEWNET) = 0\n'
               'mount("tmpfs", "/tmp", "tmpfs", MS_NOSUID|MS_NODEV, NULL) = 0\n'
               'clone(child_stack=NULL, flags=CLONE_CHILD_CLEARTID|CLONE_CHILD_SETTID|SIGCHLD, '
               'child_tidptr=0x7f) = 501\n'
               'wait4(501, [{WIFEXITED(s) && WEXITSTATUS(s) == 0}], 0, NULL) = 501\n')
FORK_CHILD = ('setresuid(65533, 65533, 65533) = 0\n'
              'execve("/reguid", ["/reguid", "run", "/config"], 0x2 /* 0 vars */) = 0\n'
              'openat(AT_FDCWD</>, "/config", O_RDONLY) = 3</config>\n'
              'clone3({flags=CLONE_VM|CLONE_THREAD, child_tid=0x7f1, parent_tid=0x7f1, exit_signal=0, '
              'stack=0x7f0, stack_size=0x7fff00, tls=0x7f2} => {parent_tid=[2]}, 88) '
              "= 2 /* 502 in strace's PID NS */\n")
FORK_THREAD = ('openat(AT_FDCWD</>, "/dev/clone", O_RDWR|O_DIRECT) = 4</dev/clone<block 7:4>>\n'
               'clone3({flags=CLONE_VM|CLONE_THREAD, child_tid=0x7f3, parent_tid=0x7f3, exit_signal=0, '
               "stack=0x7f0, stack_size=0x7fff00, tls=0x7f2}, 88) = 3 /* 503 in strace's PID NS */\n")
FORK_GRANDTHREAD = 'openat(AT_FDCWD</>, "/dev/urandom", O_RDONLY) = 5</dev/urandom>\n'


class ForkedTool(unittest.TestCase):
    def texts(self):
        return {500: FORK_PARENT, 501: FORK_CHILD, 502: FORK_THREAD, 503: FORK_GRANDTHREAD}

    def test_the_tool_is_its_exec_and_what_it_spawned_at_any_depth(self):
        tid, tool = rc.after_exec(self.texts())
        self.assertEqual((tid, sorted(tool)), (501, [501, 502, 503]))
        self.assertNotIn('setresuid', tool[501])
        self.assertEqual(rc.tool_opens(tool), ({'/config': 1, '/dev/clone': 1, '/dev/urandom': 1}, []))

    def test_the_launchers_host_opens_are_not_the_tools(self):
        # Before the fork design (2032ae6) every file but the exec's was the
        # tool's: the launcher's /etc/passwd and /proc reads would be.
        _, tool = rc.after_exec(self.texts())
        opens, wrong = rc.tool_opens(tool)
        self.assertFalse({'/etc/passwd', '/proc/1/status', '/b/skyzfs-reguid'} & set(opens), opens)
        self.assertEqual(wrong, [])

    def test_a_tid_inside_the_namespace_is_read_as_strace_names_its_file(self):
        self.assertEqual(rc.spawned(FORK_CHILD), {502})
        self.assertEqual(rc.unfollowed(self.texts()), (3, [], [500]))

    def test_with_no_translation_the_namespaces_tids_have_no_file(self):
        untranslated = {k: v.replace(" /* 502 in strace's PID NS */", '').replace(" /* 503 in strace's PID NS */", '')
                        for k, v in self.texts().items()}
        spawned, missing, unmade = rc.unfollowed(untranslated)
        self.assertEqual((spawned, missing, unmade), (3, [2, 3], [500, 502, 503]))
        _, tool = rc.after_exec(untranslated)
        self.assertEqual(sorted(tool), [501])

    def test_a_thread_the_launcher_spawned_is_not_the_tools(self):
        texts = self.texts()
        texts[500] += 'clone3({flags=CLONE_VM|CLONE_THREAD}, 88) = 504\n'
        texts[504] = 'openat(AT_FDCWD</>, "/etc/group", O_RDONLY) = 3</etc/group>\n'
        _, tool = rc.after_exec(texts)
        self.assertEqual(sorted(tool), [501, 502, 503])


if __name__ == '__main__':
    unittest.main()
