#!/usr/bin/env python3
"""What check g.5 of the daemon rig (daemon-rig.sh) reads of a killed
daemon whose write sleeps in the kernel on a suspended disk.

    suspended_write.py write PID PATH OFFSET LEN   the threads of PID that are inside pwrite64 on the file PATH,
                                                   on any byte of the range: `tid T state S: pwrite64 of N bytes at O`,
                                                   one after another, or `none`
    suspended_write.py state PID                   the state letter of the process's leader and how many of its
                                                   threads are not dead: `Z, 1 thread alive`; `gone` without PID
    suspended_write.py lock PATH                   the processes that hold a flock on the file PATH names now, by
                                                   /proc/locks: `pid P`, one after another, or `none`

Every command prints one line and exits 0 when it could look; 2 when it
could not (bad arguments, a kernel or a machine that does not say). A
look that could not be made is never `none`.

/proc/PID/task/TID/syscall gives the number of the system call a
sleeping thread is in, and its arguments: for pwrite64 the descriptor,
the buffer, the count and the offset. It is there after a SIGKILL for as
long as the thread sleeps uninterruptibly. The look touches the file
system only for the names (readlink, stat), which need no I/O of its
disk while the inodes are cached.
"""
import os
import platform
import re
import sys

# pwrite64's number, by machine (the two the project supports).
PWRITE64 = {'x86_64': 18, 'aarch64': 68}
PROC = os.environ.get('SW_PROC', '/proc')   # the tests' own tree


class CannotLook(Exception):
    pass


def text(path):
    with open(path, encoding='utf-8', errors='replace') as f:
        return f.read()


def stat_state(path):
    """The state letter of a /proc stat file: the field after the name in brackets."""
    return text(path).rpartition(') ')[2][:1]


def threads(pid):
    try:
        return sorted(int(t) for t in os.listdir(f'{PROC}/{pid}/task'))
    except FileNotFoundError:
        return []


def write(pid, path, off, n, machine=None):
    machine = machine or platform.machine()
    if machine not in PWRITE64:
        raise CannotLook(f"pwrite64's number on {machine} is not known here")
    path = os.path.realpath(path)
    found = []
    for tid in threads(pid):
        task = f'{PROC}/{pid}/task/{tid}'
        try:
            state, words = stat_state(f'{task}/stat'), text(f'{task}/syscall').split()
            # "running", or "-1 SP PC" outside a system call.
            if len(words) < 7 or int(words[0]) != PWRITE64[machine]:
                continue
            fd, _, count, at = (int(w, 16) for w in words[1:5])
            if os.readlink(f'{task}/fd/{fd}') != path or at >= off + n or at + count <= off:
                continue
        except (FileNotFoundError, ProcessLookupError):
            continue   # the thread ended, or was past its files, while it was looked at
        found.append(f'tid {tid} state {state}: pwrite64 of {count} bytes at {at}')
    return '; '.join(found) or 'none'


def state(pid):
    alive = 0
    for tid in threads(pid):
        try:
            alive += stat_state(f'{PROC}/{pid}/task/{tid}/stat') not in ('Z', 'X', '')
        except (FileNotFoundError, ProcessLookupError):
            pass
    try:
        leader = stat_state(f'{PROC}/{pid}/stat')
    except (FileNotFoundError, ProcessLookupError):
        return 'gone'
    return f"{leader}, {alive} thread{'' if alive == 1 else 's'} alive"


def lock(path):
    st = os.stat(path)
    want = f'{os.major(st.st_dev):02x}:{os.minor(st.st_dev):02x}:{st.st_ino}'
    held = []
    for line in text(f'{PROC}/locks').splitlines():
        # "1: FLOCK  ADVISORY  WRITE 1234 fc:00:131 0 EOF"; a waiter has "->" after the number.
        m = re.match(r'\d+: FLOCK\s+\S+\s+\S+\s+(-?\d+)\s+(\S+)\s', line)
        if m and m.group(2) == want:
            held.append(f'pid {m.group(1)}')
    return '; '.join(held) or 'none'


def main(argv):
    try:
        cmd, args = argv[1], argv[2:]
        if cmd == 'write' and len(args) == 4:
            out = write(int(args[0]), args[1], int(args[2], 0), int(args[3], 0))
        elif cmd == 'state' and len(args) == 1:
            out = state(int(args[0]))
        elif cmd == 'lock' and len(args) == 1:
            out = lock(args[0])
        else:
            raise ValueError(f'no such command: {" ".join(argv[1:])}')
    except (IndexError, ValueError) as e:
        print(f'{e}\n{__doc__}', file=sys.stderr)
        return 2
    except (OSError, CannotLook) as e:
        print(f'could not look: {e}', file=sys.stderr)
        return 2
    print(out)
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
