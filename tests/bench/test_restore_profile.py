#!/usr/bin/env python3
"""Tests of restore_profile.py on made-up traces (no perf, no kernel).

Each summing rule has a planted fault it has to show: a moment booked
twice or not at all, a lost event, a trace cut before the ready line, a
request cut in two or never answered, a call that never began, a call
under way at the ready line, a run that failed. Those of
restore-profile.sh: files in its WORK, a page cache that is not dropped.
"""
import gzip
import json
import os
import re
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import restore_profile as rp  # noqa: E402

NAMES = {0: 'read', 1: 'write', 18: 'pwrite64', 60: 'exit', 75: 'fdatasync', 202: 'futex', 232: 'epoll_wait'}


def ev(ms, what, tid=10, comm='skyzfsd'):
    """A line as `perf script` prints it, MS after 100 s."""
    ns = ms * 10**6
    return f' {comm} 10/{tid} [001] {100 + ns // 10**9}.{ns % 10**9:09d}: {what}\n'


def enter(ms, n, **kw):
    return ev(ms, f'raw_syscalls:sys_enter: NR {n} (1, 7f, 3, 0, 0, 0)', **kw)


def leave(ms, n, **kw):
    return ev(ms, f'raw_syscalls:sys_exit: NR {n} = 0', **kw)


def switch(ms, how, **kw):
    return ev(ms, 'PERF_RECORD_SWITCH ' + how, **kw)


SYNC = [leave(0, 59), enter(10, 75), switch(12, 'OUT'), switch(30, 'IN'), leave(31, 75), enter(40, 231)]


class Timeline(unittest.TestCase):
    def split(self, lines, end_ms=None):
        s = rp.timeline(rp.events(lines, {**NAMES, 231: 'exit_group'}), None if end_ms is None else 100 * 10**9 + end_ms * 10**6)
        # The rule itself: the parts add up to the window, whatever they are.
        self.assertAlmostEqual(sum(s['parts'].values()), s['window_s'], 9)
        return s

    def ms(self, s):
        return {k: round(v * 1000) for k, v in s['parts'].items()}

    def test_a_sync_is_split_into_its_cpu_and_its_wait(self):
        s = self.split(SYNC)
        self.assertEqual(self.ms(s), {'main thread on its CPU, its own code': 19, 'main thread on its CPU, in fdatasync': 3,
                                      'main thread blocked in fdatasync': 18})
        self.assertEqual([round(x, 6) for x in s['calls']['fdatasync']], [1, 0.003, 0.018])

    def test_a_missed_switch_moves_the_time(self):
        # Planted: without the switch out, the wait reads as CPU time.
        s = self.split([ln for ln in SYNC if not ln.rstrip().endswith('OUT')])
        self.assertNotIn('main thread blocked in fdatasync', self.ms(s))
        # So an event perf lost is an error, and so is a trace with none.
        with self.assertRaisesRegex(rp.Bad, 'lost'):
            self.split(SYNC[:2] + [ev(11, 'PERF_RECORD_LOST lost 7')] + SYNC[2:])
        with self.assertRaisesRegex(rp.Bad, 'no switch'):
            self.split([ln for ln in SYNC if 'SWITCH' not in ln])

    def test_a_wait_is_the_other_threads_where_one_works(self):
        w = {'tid': 11, 'comm': 'skyzfsd-start'}
        lines = [leave(0, 59), enter(1, 202), switch(2, 'IN', **w), switch(2, 'OUT'), enter(5, 75, **w), switch(6, 'OUT', **w),
                 switch(9, 'IN', **w), leave(9, 75, **w), enter(10, 232, **w), switch(11, 'OUT', **w), switch(20, 'IN'), leave(20, 202),
                 enter(21, 231)]
        self.assertEqual(self.ms(self.split(lines)), {
            'main thread on its CPU, its own code': 2, 'main thread on its CPU, in futex': 1,
            'skyzfsd-start on its CPU, its own code': 4, 'skyzfsd-start on its CPU, in fdatasync': 1,
            'skyzfsd-start blocked in fdatasync': 3, 'skyzfsd-start on its CPU, in epoll_wait': 1,
            'everything waits, main thread in futex': 9})

    def test_a_thread_that_ended_is_not_blocked_for_ever(self):
        w = {'tid': 11, 'comm': 'w'}
        lines = [leave(0, 59), enter(1, 202), switch(1, 'IN', **w), switch(1, 'OUT'), enter(2, 60, **w), switch(3, 'OUT', **w),
                 switch(9, 'IN'), leave(9, 202), enter(10, 231)]
        self.assertEqual(self.ms(self.split(lines))['everything waits, main thread in futex'], 7)
        # Its last switch off is not always recorded (seen with perf 6.8).
        self.assertEqual(self.ms(self.split(lines[:5] + lines[6:]))['everything waits, main thread in futex'], 7)
        # Planted: the same thread without its exit is one blocked in a call.
        lines[4] = enter(2, 0, **w)
        self.assertEqual(self.ms(self.split(lines))['w blocked in read'], 6)

    def test_a_worker_the_kernel_ended_is_not_on_its_cpu_for_ever(self):
        w = {'tid': 12, 'comm': 'iou-wrk-10'}
        lines = [leave(0, 59), enter(1, 232), switch(1, 'IN', **w), switch(1, 'OUT'), switch(2, 'OUT', **w), switch(3, 'IN', **w),
                 switch(9, 'IN'), leave(9, 232), enter(10, 231)]
        s = self.ms(self.split(lines))
        self.assertEqual((s['iou-wrk on its CPU, its own code'], s['everything waits, main thread in epoll_wait']), (1, 7))
        # A thread of the daemon's own in the same place does work on.
        lines = [ln.replace('iou-wrk-10', 'w') for ln in lines]
        s = self.ms(self.split(lines))
        self.assertEqual((s['w on its CPU, its own code'], s['w blocked in a page fault']), (7, 1))

    def test_preempted_and_faulting_are_told_apart(self):
        s = self.split([leave(0, 59), switch(1, 'OUT preempt'), switch(4, 'IN'), switch(5, 'OUT'), switch(7, 'IN'), enter(8, 231)])
        self.assertEqual(self.ms(s), {'main thread on its CPU, its own code': 3, 'main thread ready, no CPU': 3,
                                      'main thread blocked in a page fault': 2})

    def test_the_ready_line_cuts_a_serve(self):
        self.assertEqual(self.split(SYNC, 20)['window_s'], 0.02)
        with self.assertRaisesRegex(rp.Bad, 'before the ready line'):
            self.split(SYNC, 50)
        # Cut anywhere before it, a switch off the CPU as the last event too:
        # the wait after that would be a guess.
        for n in range(1, len(SYNC)):
            with self.assertRaisesRegex(rp.Bad, 'before the ready line'):
                self.split(SYNC[:n], 50)

    def test_a_clone_ends_with_its_exit(self):
        # Planted: cut in its sync, the clone would read as one of 12 ms.
        for n in range(3, len(SYNC)):
            with self.assertRaisesRegex(rp.Bad, 'no end of the clone'):
                self.split(SYNC[:n])

    def test_the_first_event_is_the_main_threads(self):
        with self.assertRaisesRegex(rp.Bad, 'main thread'):
            rp.events([leave(0, 1, tid=11)] + SYNC, NAMES)

    def test_call_names(self):
        self.assertEqual(rp.call_names('#define __NR_read 0\n#define __NR_pwrite64 18\n#define X 1\n'), {0: 'read', 18: 'pwrite64'})


CPU = '''\
skyzfsd 10/10 99.000000001: PERF_RECORD_MMAP2 10/10: [0x5500000(0x2000) @ 0x1000 08:01 12 34]: r-xp /t/skyzfsd
skyzfsd 10/10 99.000000001: PERF_RECORD_MMAP2 10/10: [0x5600000(0x2000) @ 0x3000 08:01 12 34]: r--p /t/skyzfsd

skyzfsd 10/10 100.001000000: cpu-clock:ppp: 
\t         5500010 <skyzfs_local::inplace::present::Slot as core::clone::Clone>::clone (/t/skyzfsd)
\t         5500100 skyzfsd::commands::clone::h0123456789abcdef (/t/skyzfsd)

skyzfsd 10/10 100.002000000: cpu-clock:ppp: 
\tffffffff81000010 clear_page_erms ([kernel.kallsyms])
\tffffffff81000020 asm_exc_page_fault ([kernel.kallsyms])
\t         5500020 core::ptr::drop_in_place::<skyzfs_local::Buf> (/t/skyzfsd)
\t         5500100 skyzfsd::commands::clone::h0123456789abcdef (/t/skyzfsd)

skyzfsd 10/10 100.003000000: cpu-clock:ppp: 
\tffffffff81000030 ext4_da_write_begin ([kernel.kallsyms])
\tffffffff81000040 __x64_sys_pwrite64 ([kernel.kallsyms])
\t    7f0000000040 __pwrite64 (/usr/lib/x86_64-linux-gnu/libc.so.6)
\t         5500100 skyzfsd::commands::clone::h0123456789abcdef (/t/skyzfsd)

worker 10/12 100.004000000: cpu-clock:ppp: 
\t    7f0000000050 memcpy (/usr/lib/x86_64-linux-gnu/libc.so.6)

skyzfsd 10/10 100.900000000: cpu-clock:ppp: 
\t         5500010 late (/t/skyzfsd)
'''.splitlines(keepends=True)
READELF = '''\
  Type           Offset   VirtAddr           PhysAddr           FileSiz  MemSiz   Flg Align
  LOAD           0x000000 0x0000000000000000 0x0000000000000000 0x000900 0x000900 R   0x1000
  LOAD           0x001000 0x0000000000002000 0x0000000000002000 0x002000 0x002000 R E 0x1000
'''


class Functions(unittest.TestCase):
    def test_the_samples_are_summed_once_each(self):
        sams, maps = rp.samples(CPU)
        self.assertEqual(maps, [(10, 0x5500000, 0x2000, 0x1000, '/t/skyzfsd')])
        s = rp.functions(sams, 10, 100 * 10**9, 100 * 10**9 + 10**8, lambda ip, leaf: None)
        # The last sample is past the end and is not counted.
        self.assertEqual(s['samples'], 4)
        self.assertEqual({(w, f): n for w, f, n in s['parts']}, {
            ('its own code', '<skyzfs_local::inplace::present::Slot as core::clone::Clone>::clone'): 1,
            ('in a page fault', 'skyzfsd::commands::clone'): 1, ('in pwrite64', 'skyzfsd::commands::clone'): 1,
            ('worker: its own code', '(none of ours on the chain)'): 1})
        self.assertEqual(sum(n for *_, n in s['parts']), s['samples'])
        self.assertEqual(sum(n for *_, n in s['leaves']), s['samples'])
        self.assertIn(['in pwrite64', 'ext4_da_write_begin', 1], s['leaves'])

    def test_lost_samples_are_an_error(self):
        with self.assertRaisesRegex(rp.Bad, 'lost'):
            rp.samples(CPU + ['skyzfsd 10/10 100.5: PERF_RECORD_LOST lost 3\n'])

    def test_a_symbol_loses_its_hashes(self):
        self.assertEqual(rp.clean('skyzfsd[5a11f59f1be42c43]::commands::clone'), 'skyzfsd::commands::clone')
        self.assertEqual(rp.clean('a::<[u8]>::f::h0123456789abcdef'), 'a::f')
        self.assertEqual(rp.clean('<x::A as y::B<u8>>::f::<fn() -> z::C<u8>, d>::{closure#0}'), '<x::A as y::B<u8>>::f::{closure#0}')

    def test_an_inlined_function_is_put_back(self):
        sams, maps = rp.samples(CPU)
        segs = rp.segments(READELF)
        x = rp.address(0x5500010, 10, maps, segs)
        # File offset 0x1010 is address 0x2010 there: the two differ.
        self.assertEqual(x, 0x2010)
        self.assertIsNone(rp.address(0x5600010, 10, maps, segs))
        self.assertIsNone(rp.address(0x5500010, 11, maps, segs))
        got = rp.parse_addr2line('0x0000000000002010\nskyzfs_local::seal\ncrc.rs:1\nskyzfsd::commands::clone::h0123456789abcdef\nc.rs:2\n'
                                 '0x0000000000002020\n??\n??:0\n')
        self.assertEqual(got, {0x2010: ['skyzfs_local::seal', 'skyzfsd::commands::clone'], 0x2020: []})
        s = rp.functions(sams[:1], 10, 0, 1 << 62, lambda ip, leaf: got.get(x) if leaf else None)
        self.assertEqual(s['parts'], [['its own code', 'skyzfs_local::seal', 1]])


A, B = '127.0.0.1:41000->127.0.0.1:9000', '127.0.0.1:41002->127.0.0.1:9000'
STRACE = f'''\
10 100.000000 execve("/t/skyzfsd", ["skyzfsd", "clone"], 0x7f) = 0 <0.001000>
10 100.010000 connect(9<TCP:[77]>, {{sa_family=AF_INET, sin_port=htons(9000), sin_addr=inet_addr("127.0.0.1")}}, 16) = -1 EINPROGRESS (Operation now in progress) <0.000100>
10 100.020000 sendto(9<TCP:[{A}]>, "GET /b/v/refs/snap HTTP/1.1\\r\\n"..., 200, 0, NULL, 0) = 200 <0.000100>
11 100.021000 writev(10<TCP:[{B}]>, [{{iov_base="PUT /b/v/sb/0 HTTP/1.1\\r\\n"..., iov_len=300}}, {{iov_base="xx", iov_len=50}}], 2) = 350 <0.000100>
10 100.030000 recvfrom(9<TCP:[{A}]>, 0x7f, 8192, 0, NULL, NULL) = -1 EAGAIN (Resource temporarily unavailable) <0.000010>
10 100.040000 recvfrom(9<TCP:[{A}]>,  <unfinished ...>
11 100.045000 recvfrom(10<TCP:[{B}]>, "HTTP/1.1 200 OK\\r\\n"..., 8192, 0, NULL, NULL) = 100 <0.001000>
10 100.041000 <... recvfrom resumed>"HTTP/1.1 200 OK\\r\\n"..., 8192, 0, NULL, NULL) = 1000 <0.001000>
10 100.050000 recvfrom(9<TCP:[{A}]>, "more", 8192, 0, NULL, NULL) = 24 <0.000000>
10 100.060000 sendto(9<TCP:[{A}]>, "HEAD /b/v/sb/0 HTTP/1.1\\r\\n"..., 100, 0, NULL, 0) = 100 <0.000100>
10 100.070000 recvfrom(9<TCP:[{A}]>, "HTTP/1.1 404 Not Found\\r\\n"..., 8192, 0, NULL, NULL) = 80 <0.000000>
10 100.080000 openat(AT_FDCWD</>, "/w/vol/present.map", O_RDWR|O_CREAT|O_EXCL|O_CLOEXEC, 0666) = 8</w/vol/present.map> <0.000100>
10 100.200000 fdatasync(8</w/vol/present.map>) = 0 <0.300000>
10 100.500000 fsync(8</w/vol>) = 0 <0.010000>
10 100.600000 exit_group(0) = ?
10 100.600100 +++ exited with 0 +++
'''.splitlines(keepends=True)


class Calls(unittest.TestCase):
    def test_requests_syncs_and_phases(self):
        s = rp.of_calls(rp.calls(STRACE), False)
        self.assertEqual((s['requests'], s['unanswered'], s['sent'], s['got'], s['connects']), (3, 0, 650, 1204, 1))
        # 20 to 50 ms (two at once, counted once) and 60 to 70 ms.
        self.assertAlmostEqual(s['under_way_s'], 0.040, 6)
        self.assertEqual(s['syncs'], {'fdatasync present.map': [1, 0.3], 'fsync vol': [1, 0.01]})
        p = dict(s['phases'])
        self.assertAlmostEqual(p['present.map made -> present.map sync begins'], 0.12, 6)
        self.assertAlmostEqual(p['present.map sync begins -> present.map sync ends'], 0.3, 6)
        self.assertAlmostEqual(sum(p.values()), s['window_s'], 3)

    def test_a_send_that_sent_nothing_is_no_request(self):
        failed = (f'10 100.019000 sendto(9<TCP:[{A}]>, "GET /b/v/refs/snap HTTP/1.1\\r\\n"..., 200, 0, NULL, 0) = -1 EAGAIN '
                  '(Resource temporarily unavailable) <0.000010>\n')
        s = rp.of_calls(rp.calls(STRACE[:2] + [failed] + STRACE[2:]), False)
        self.assertEqual((s['requests'], s['unanswered'], s['sent']), (3, 0, 650))

    def test_two_requests_at_once_are_not_added(self):
        self.assertEqual(rp.union([(0, 3), (1, 2), (2, 5), (7, 8)]), 6)
        self.assertEqual(rp.union([]), 0)

    def test_a_request_with_no_answer_is_said(self):
        cut = [ln for ln in STRACE if ' 404 ' not in ln]
        s = rp.of_calls(rp.calls(cut), False)
        self.assertEqual((s['requests'], s['unanswered']), (2, 1))

    def test_what_cannot_be_read_is_an_error(self):
        with self.assertRaisesRegex(rp.Bad, 'never began'):
            rp.calls([ln for ln in STRACE if 'unfinished' not in ln])
        with self.assertRaisesRegex(rp.Bad, 'before any request'):
            rp.of_calls(rp.calls([ln.replace('"GET /b', '"/b') for ln in STRACE]), False)
        with self.assertRaisesRegex(rp.Bad, 'no end'):
            rp.of_calls(rp.calls(STRACE[:-2]), False)
        with self.assertRaisesRegex(rp.Bad, 'no ready line'):
            rp.of_calls(rp.calls(STRACE), True)

    def test_a_serve_ends_at_its_ready_line(self):
        ready = '10 100.300000 write(1<pipe:[5]>, "ready /dev/ublkb0\\n", 18) = 18 <0.000100>\n'
        s = rp.of_calls(rp.calls(STRACE[:12] + [ready] + STRACE[13:]), True)
        self.assertAlmostEqual(s['window_s'], 0.3001, 6)
        self.assertEqual(s['syncs'], {})

    def crossing(self, *lines):
        """A serve whose ready line comes at 0.3001 s, LINES put before it."""
        ready = '10 100.300000 write(1<pipe:[5]>, "ready /dev/ublkb0\\n", 18) = 18 <0.000100>\n'
        s = rp.of_calls(rp.calls([*STRACE[:12], *(ln + '\n' for ln in lines), ready, *STRACE[13:]]), True)
        self.assertAlmostEqual(sum(t for _, t in s['phases']), s['window_s'], 6)
        self.assertEqual(s['marks'][-1], ['end', 0.3001])
        return s

    def test_a_sync_under_way_at_the_ready_line_counts_up_to_it(self):
        whole = '11 100.200000 fdatasync(8</w/vol/present.map>) = 0 <0.300000>'
        # Its end is after the ready line, or the trace has none.
        for ln in (whole, '11 100.200000 fdatasync(8</w/vol/present.map> <unfinished ...>'):
            s = self.crossing(ln)
            self.assertEqual({k: [n, round(t, 6)] for k, (n, t) in s['syncs'].items()}, {'fdatasync present.map': [1, 0.1001]})
            self.assertIn('present.map sync begins -> end', dict(s['phases']))
            self.assertNotIn('present.map sync ends', dict(s['marks']))
        s = self.crossing(whole.replace('0.300000', '0.050000'))
        self.assertAlmostEqual(dict(s['phases'])['present.map sync ends -> end'], 0.0501, 6)

    def test_reads_under_way_at_the_ready_line_have_not_ended(self):
        read = '11 100.{} pread64(8</w/vol/present.map>, "x"..., 4096, 0) = 4096 <{}>'
        s = self.crossing(read.format('200000', '0.300000'), read.format('210000', '0.010000'))
        self.assertIn('present.map read begins -> end', dict(s['phases']))
        s = self.crossing(read.format('200000', '0.050000'), read.format('210000', '0.010000'))
        self.assertAlmostEqual(dict(s['phases'])['present.map read ends -> end'], 0.0501, 6)

    def test_a_request_under_way_at_the_ready_line_has_no_answer(self):
        send = f'11 100.200000 sendto(10<TCP:[{B}]>, "GET /b/v/x HTTP/1.1\\r\\n"..., 90, 0, NULL, 0) = 90 <0.000100>'
        head = f'11 100.226000 recvfrom(10<TCP:[{B}]>, "HTTP/1.1 200 OK\\r\\n"..., 8192, 0, NULL, NULL) = 80 <0.000100>'
        body = f'11 100.{{}} recvfrom(10<TCP:[{B}]>, "x"..., 8192, 0, NULL, NULL) = 100 <0.050000>'
        # The one read crosses; the body's does, its head was read before;
        # the body's begins after the ready line only.
        for lines in ([send, body.format('290000')], [send, head, body.format('290000')], [send, head, body.format('310000')]):
            s = self.crossing(*lines)
            self.assertEqual((s['requests'], s['unanswered'], s['got']), (3, 1, 1204))
            self.assertAlmostEqual(s['under_way_s'], 0.040, 6)
            self.assertEqual(dict(s['marks'])['last answer'], 0.07)
        # Read whole before it: an answer.
        s = self.crossing(send, head, body.format('240000'))
        self.assertEqual((s['requests'], s['unanswered'], s['got']), (4, 0, 1384))


class Script(unittest.TestCase):
    """restore-profile.sh with the tools made up."""

    SH = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'restore-profile.sh')

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.top = tmp.name
        with open(self.SH, encoding='utf-8') as f:
            self.sh = f.read()

    def start(self):
        """The script up to its checks' end: its status and words."""
        env = dict(os.environ, RS_BUCKET='b', RP_CALLS_H='/dev/null', **{k: '/bin/true' for k in ('SKYZFSD', 'SKYZFSD_SYM', 'PERF')})
        sh = self.sh[:self.sh.index('ENDPOINT=')].replace('"$(id -u)" = 0', '0 = 0').replace('$(dirname "$0")', os.path.dirname(self.SH))
        sh = sh.replace('[ -f "$CALLS_H" ]', '[ -e "$CALLS_H" ]')
        r = subprocess.run(['bash', '-c', sh, 'x', self.top + '/out', self.top + '/work'], env=env, capture_output=True, text=True, check=False)
        return r.returncode, r.stderr

    def test_a_work_with_files_in_it_is_refused_and_kept(self):
        self.assertEqual(self.start(), (0, ''))
        os.makedirs(self.top + '/work')
        self.assertEqual(self.start(), (0, ''))
        # What the script removes before its first clone.
        os.makedirs(self.top + '/work/clone')
        with open(self.top + '/work/clone/mine', 'w', encoding='utf-8'):
            pass
        rc, err = self.start()
        self.assertEqual(rc, 64)
        self.assertIn('is not empty', err)
        self.assertTrue(os.path.exists(self.top + '/work/clone/mine'))

    def one(self, kind, sync='return 0', drop='/dev/null'):
        """one() of KIND: what was run, errors.tsv and the count of failed
        runs. SYNC is the body of sync, N its count of calls."""
        parts = [re.search(rf'^{n}\(\) (\{{ .*? \}}\n|\{{\n(.*\n)*?\}}\n)', self.sh, re.M).group(0) for n in ('failed', 'drop_caches', 'cold', 'one')]
        for n in ('out/runs', 'work'):
            os.makedirs(os.path.join(self.top, n), exist_ok=True)
        r = subprocess.run(['bash', '-c', f"""set -uo pipefail
. {os.path.dirname(self.SH)}/../lib/lim.sh
OUT={self.top}/out WORK={self.top}/work SKYZFSD=d SKYZFSD_SYM=s PERF=p ENDPOINT=e RS_BUCKET=b BAD=0 MOST_BAD=6
DROP_CACHES={drop} COLD_LIMIT_S=1
declare -A NAME=([base]=n)
log() {{ :; }}; stat() {{ :; }}
run_one() {{ echo "ran $2"; }}
sync() {{ echo x >> {self.top}/syncs; local N; N=$(wc -l < {self.top}/syncs); {sync}; }}
""" + ''.join(parts) + f'one base 1 plain {kind}; echo "bad $BAD"'], capture_output=True, text=True, check=False)
        self.assertIn('bad ', r.stdout, r.stderr)
        with open(self.top + '/out/errors.tsv', 'a+', encoding='utf-8') as f:
            f.seek(0)
            return r.stdout.split('\n')[:-1], f.read()

    def test_a_dropped_cache_and_its_runs(self):
        self.assertEqual(self.one('cold'), (['ran clone', 'ran serve-cold', 'bad 0'], ''))
        self.assertEqual(self.one('warm'), (['ran clone', 'ran serve-warm', 'bad 0'], ''))

    def test_a_cache_that_is_not_dropped_gives_no_run(self):
        # A write that fails, and a file that cannot be opened to write.
        for n, drop in enumerate(('/dev/full', '/proc/version/none'), 1):
            for kind in ('warm', 'cold'):
                ran, errors = self.one(kind, drop=drop)
                self.assertEqual(ran, ['bad 1'], (drop, kind))
            self.assertEqual(errors.count('the page cache was not dropped: the write to'), 2 * n)
        ran, errors = self.one('cold', sync='return 5')
        self.assertEqual(ran, ['bad 1'])
        self.assertIn('sync ended 5', errors)

    def test_a_serve_after_a_cache_that_stayed_is_not_made(self):
        # The clone's drop works and the one between the two does not.
        ran, errors = self.one('cold', sync='[ "$N" = 1 ]')
        self.assertEqual(ran, ['ran clone', 'bad 1'])
        self.assertTrue(errors.startswith('base-1-plain-cold serve\tnot run'), errors)
        # And the summary says it and does not end 0.
        text, rc = rp.summary(self.top + '/out')
        self.assertEqual(rc, 2)
        self.assertIn('base-1-plain-cold serve: not run', text)

    def test_a_sync_that_does_not_end_is_given_up(self):
        ran, errors = self.one('warm', sync='exec sleep 60')
        self.assertEqual(ran, ['bad 1'])
        self.assertIn('sync ended 124', errors)


class Summary(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.out = tmp.name

    def put(self, name, wall, split=None, why=''):
        d = os.path.join(self.out, 'runs', name)
        os.makedirs(d)
        with open(os.path.join(d, 'run.json'), 'w', encoding='utf-8') as f:
            json.dump({'ok': not why, 'why': why, 'wall_s': wall, 'user_s': 1, 'sys_s': 0.5}, f)
        if split:
            with open(os.path.join(d, 'split.json'), 'w', encoding='utf-8') as f:
                json.dump(split, f)

    def test_medians_cell_beside_cell(self):
        for i, (b, v) in enumerate([(1, 10), (2, 20), (9, 90)]):
            self.put(f'base.{i}.plain.clone', b)
            self.put(f'v4t.{i}.plain.clone', v)
        self.put('base.0.events.clone', 2.5, {'window_s': 2, 'before_s': 0.4, 'after_s': 0.1, 'parts': {'x': 1.5, 'y': 0.5}, 'calls': {'futex': [1, 0, 1], 'fsync': [2, 0, 0.25]}})
        text, rc = rp.summary(self.out)
        self.assertEqual(rc, 0, text)
        self.assertIn('| plain | 1.00 2.00 9.00 **2.00** | 10.00 20.00 90.00 **20.00** |', text)
        self.assertIn('| sum | 2.500 | NA |', text)
        self.assertIn('| wall, the same runs | 2.500 | NA |', text)
        self.assertIn('| fsync | 0.250 | 2 | NA | 0 |', text)

    def test_a_part_of_one_run_alone_is_not_lost(self):
        # Planted: with medians the thread's 0.3 s would be 0 and the
        # parts would not add up to the wall time.
        for i, parts in enumerate(({'x': 1.0}, {'x': 1.0}, {'x': 0.7, 'y': 0.3})):
            self.put(f'base.{i}.events.clone', 1.0, {'parts': parts, 'calls': {}, 'before_s': 0, 'after_s': 0})
        text = rp.summary(self.out)[0]
        self.assertIn('| y | 0.100 |', text)
        self.assertIn('| sum | 1.000 |', text)

    def test_the_disk_is_the_one_asked_for(self):
        t = '   8  0 sda 1 0 16 0 2 0 32 0 0 0 0\n   8  1 sda1 10 0 160 0 20 5 320 0 0 0 0\n'
        self.assertEqual(rp.parse_diskstats(t, 8, 1), (20, 320 * 512, 10, 160 * 512))
        self.assertIsNone(rp.parse_diskstats(t, 9, 1))

    def test_what_is_not_shown_is_said(self):
        rows = rp.grouped(['a'], {'a': {'x': 3, 'y': 2, 'z': 1}}, 1)
        self.assertEqual(rows, [['x', '3.000'], ['2 smaller', '3.000']])

    def test_failed_and_missing_runs_end_2(self):
        self.assertEqual(rp.summary(self.out)[1], 2)
        self.put('base.0.plain.clone', None, why='ended 1: no space')
        text, rc = rp.summary(self.out)
        self.assertEqual(rc, 2)
        self.assertIn('ended 1: no space', text)

    def test_a_trace_not_split_ends_2(self):
        self.put('base.0.cpu.clone', 1)
        self.assertEqual(rp.summary(self.out)[1], 2)

    def test_the_trace_is_read_from_its_file(self):
        p = os.path.join(self.out, 's.gz')
        with gzip.open(p, 'wt') as f:
            f.writelines(SYNC)
        self.assertEqual(len(rp.events(rp.zlines(p), NAMES)), len(SYNC))


class Run(unittest.TestCase):
    def one(self, what, code):
        with tempfile.TemporaryDirectory() as d:
            rc = rp.main(['run', '--what', what, '--mode', 'plain', '--dir', d, '--', sys.executable, '-c', code])
            with open(os.path.join(d, 'run.json'), encoding='utf-8') as f:
                return rc, json.load(f)

    def test_a_clone_is_timed_to_its_end(self):
        rc, r = self.one('clone', 'import time; time.sleep(0.3)')
        self.assertEqual((rc, r['ok']), (0, True))
        self.assertGreater(r['wall_s'], 0.3)

    def test_a_serve_is_timed_to_its_ready_line(self):
        rc, r = self.one('serve-warm', 'import signal, sys, time; signal.signal(15, lambda *_: sys.exit(0)); '
                         'print("ready /dev/x", flush=True); time.sleep(60)')
        self.assertEqual((rc, r['ok']), (0, True), r)
        self.assertLess(r['wall_s'], 30)

    def test_a_failure_is_one(self):
        self.assertEqual(self.one('clone', 'raise SystemExit(3)')[0], 2)
        rc, r = self.one('serve-cold', 'print("not yet")')
        self.assertEqual((rc, r['why']), (2, 'no ready line'))

    def test_a_run_that_does_not_end_is_given_up(self):
        was, rp.END_LIMIT_S = rp.END_LIMIT_S, 1
        self.addCleanup(setattr, rp, 'END_LIMIT_S', was)
        # Its child holds the pipe and does not end either.
        rc, r = self.one('serve-warm', 'import signal, subprocess, time; signal.signal(15, signal.SIG_IGN); '
                         'subprocess.Popen(["sleep", "60"]); print("ready /dev/x", flush=True); time.sleep(60)')
        self.assertEqual((rc, r['why']), (2, 'did not end in 1 s'))


if __name__ == '__main__':
    unittest.main()
