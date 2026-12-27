#!/usr/bin/env python3
"""Unit tests for suspended_write.py: no kernel feature needed.

    python3 tests/kernel/test_suspended_write.py
"""
import fcntl
import os
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import suspended_write as sw  # noqa: E402

AT, LEN = 96 << 20, 65536


class Tree(unittest.TestCase):
    """A made-up /proc of one process, 40, whose threads each test says."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.d = os.path.realpath(self.tmp.name)
        self.addCleanup(setattr, sw, 'PROC', sw.PROC)
        sw.PROC = os.path.join(self.d, 'proc')
        self.img = os.path.join(self.d, 'home.img')
        self.other = os.path.join(self.d, 'copies.img')

    def leader(self, state):
        os.makedirs(f'{sw.PROC}/40/task', exist_ok=True)
        self.put(f'{sw.PROC}/40/stat', f'40 (skyzfsd) {state} 1 1 1\n')

    @staticmethod
    def put(path, text):
        with open(path, 'w', encoding='utf-8') as f:
            f.write(text)

    def thread(self, tid, state, syscall, target=None):
        task = f'{sw.PROC}/40/task/{tid}'
        os.makedirs(f'{task}/fd')
        self.put(f'{task}/stat', f'{tid} (a name) with) {state} 1 1 1\n')
        self.put(f'{task}/syscall', syscall + '\n')
        if target:
            os.symlink(target, f'{task}/fd/9')

    @staticmethod
    def call(nr=18, count=LEN, at=AT):
        return f'{nr} 0x9 0x7f00 {count:#x} {at:#x} 0x0 0x0 0x7ffe 0x7f74'

    def look(self, machine='x86_64'):
        return sw.write(40, self.img, AT, LEN, machine)

    def test_a_write_in_flight_after_the_kill(self):
        self.leader('Z')
        self.thread(40, 'Z', '')
        self.thread(43, 'D', self.call(), self.img)
        self.assertEqual(self.look(), f'tid 43 state D: pwrite64 of {LEN} bytes at {AT}')
        self.assertEqual(sw.state(40), 'Z, 1 thread alive')

    def test_arm64_has_its_own_number(self):
        self.leader('S')
        self.thread(43, 'D', self.call(68), self.img)
        self.assertEqual(self.look(), 'none')
        self.assertIn('tid 43 state D', self.look('aarch64'))

    def test_what_is_not_the_write(self):
        self.leader('S')
        self.thread(41, 'D', self.call(17), self.img)                  # pread64
        self.thread(42, 'D', self.call(), self.other)                  # another file
        self.thread(43, 'D', self.call(at=AT + LEN), self.img)         # past the range
        self.thread(44, 'D', self.call(at=AT - LEN), self.img)         # before it, up to its first byte
        self.thread(45, 'R', 'running', self.img)
        self.thread(46, 'S', '-1 0x7ffe 0x7f74', self.img)
        self.assertEqual(self.look(), 'none')
        self.assertEqual(sw.state(40), 'S, 6 threads alive')

    def test_a_write_that_only_overlaps_the_range(self):
        # Begun before the range and into it; begun in it and past its end.
        self.leader('Z')
        self.thread(43, 'D', self.call(at=AT - 4096), self.img)
        self.thread(44, 'D', self.call(at=AT + LEN - 4096), self.img)
        self.assertEqual(self.look(), f'tid 43 state D: pwrite64 of {LEN} bytes at {AT - 4096}; '
                                      f'tid 44 state D: pwrite64 of {LEN} bytes at {AT + LEN - 4096}')

    def test_the_path_may_be_a_link(self):
        self.leader('S')
        self.thread(43, 'D', self.call(), self.img)
        self.put(self.img, '')
        link = os.path.join(self.d, 'link')
        os.symlink(self.img, link)
        self.assertIn('tid 43', sw.write(40, link, AT, LEN, 'x86_64'))

    def test_a_process_that_is_gone(self):
        self.assertEqual(self.look(), 'none')
        self.assertEqual(sw.state(40), 'gone')

    def test_a_machine_it_does_not_know_is_no_look(self):
        with self.assertRaises(sw.CannotLook):
            self.look('riscv64')

    def test_the_lock_of_another_file_or_kind_is_not_the_files(self):
        self.put(self.img, '')
        st = os.stat(self.img)
        dev = f'{os.major(st.st_dev):02x}:{os.minor(st.st_dev):02x}'
        os.makedirs(sw.PROC)
        self.put(f'{sw.PROC}/locks',
                 f'1: POSIX  ADVISORY  WRITE 11 {dev}:{st.st_ino} 0 EOF\n'
                 f'2: FLOCK  ADVISORY  WRITE 12 {dev}:{st.st_ino}1 0 EOF\n'
                 f'3: FLOCK  ADVISORY  WRITE 13 {dev}:{st.st_ino} 0 EOF\n'
                 f'3: -> FLOCK  ADVISORY  WRITE 14 {dev}:{st.st_ino} 0 EOF\n')
        self.assertEqual(sw.lock(self.img), 'pid 13')


class Real(unittest.TestCase):
    """The machine's own /proc."""

    def test_state_of_a_process(self):
        p = subprocess.Popen(['sleep', '30'])
        try:
            self.assertRegex(sw.state(p.pid), '^[RSD], 1 thread alive$')
        finally:
            p.kill()
            p.wait()
        self.assertEqual(sw.state(p.pid), 'gone')

    def test_the_commands(self):
        tool = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'suspended_write.py')
        for args, rc in ((['state', '1'], 0), (['lock', '/nowhere/lock'], 2), (['write', '1'], 2), ([], 2)):
            self.assertEqual(subprocess.run([sys.executable, '-I', tool, *args], capture_output=True).returncode, rc, args)

    def test_a_flock_names_its_holder(self):
        with tempfile.NamedTemporaryFile() as f:
            if not os.path.exists('/proc/locks'):
                self.skipTest('no /proc/locks')
            self.assertEqual(sw.lock(f.name), 'none')
            fcntl.flock(f, fcntl.LOCK_EX)
            self.assertEqual(sw.lock(f.name), f'pid {os.getpid()}')


if __name__ == '__main__':
    unittest.main()
