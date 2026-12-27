#!/usr/bin/env python3
"""Where the time of `skyzfsd clone` and of a clone's serve start goes:
what restore-profile.sh needs in Python.

    restore_profile.py run --what clone|serve --mode MODE --dir D [--perf P] -- SKYZFSD ...
    restore_profile.py split OUT --binary SKYZFSD_SYM --calls unistd_64.h
    restore_profile.py summary OUT [--summary FILE]

`run` runs one command once and writes D/run.json: the wall time (a
clone's from its launch to its end, a serve's from its launch to its
`ready` line; then it is stopped), and its CPU time as the kernel counts
it. The modes:

  plain   the release build, nothing beside it: the times to believe
  sym     the build the traces use (the same release profile, with debug
          information and frame pointers), nothing beside it: what that build
          changes
  events  `perf record` of every system call's begin and end and of every
          switch of a thread on and off its CPU: the timeline
  cpu     `perf record -g` of the CPU clock at 997 Hz: the functions
  calls   strace of the calls on sockets and of the calls that open, sync,
          size or rename a file, not of pwrite64: the requests and the
          syncs by file

`split` reads the traces and writes D/split.json beside each run.json:

  events (timeline()): each moment from the process's first event to its
      end, or the ready line, is one part and one only, so that the parts
      add up to it. The main thread decides: on its CPU (its own code, or
      in a system call), taken off its CPU, or blocked in a call. Where it
      only waits for another thread or an event (WAITS), the moment is
      another thread's that is on a CPU, else another's that is blocked in
      a call that is not such a wait, else nobody's: everything waits (for
      the store, the driver, a timer). `outside` is the run's wall time
      less that window: the tracer's launch, and after a clone its end.
  cpu (functions()): the samples by the call they were taken in (a system
      call, a page fault, or none: its own code), by the innermost function
      of this repository on the call chain, and by the function itself.
      Inlined functions are put back with addr2line. A sample stands for
      1/997 s.
  calls (requests(), syncs(), marks()): each HTTP request on a connection
      to the store, from its first byte sent to its answer's last byte
      read; the time with at least one under way; each sync by file; and the
      moments that divide the run. What is still under way at the run's
      end (a call of another thread) counts up to it and has no end.

Every table of the summary says which mode its figures come from. Only
`plain` is untraced with the build that ships.
"""
import argparse
import collections
import gzip
import json
import os
import re
import select
import shutil
import signal
import subprocess
import sys
import time

HZ = 997
MODES = ('plain', 'sym', 'events', 'cpu', 'calls')
WHATS = ('clone', 'serve-warm', 'serve-cold')
READY_LIMIT_S = 120
END_LIMIT_S = 90
SCRIPT_LIMIT_S = 600
# Calls in which a thread only waits for another thread or an event.
WAITS = {'futex', 'epoll_wait', 'epoll_pwait', 'epoll_pwait2', 'poll', 'ppoll', 'select', 'pselect6', 'nanosleep',
         'clock_nanosleep', 'io_uring_enter', 'rt_sigtimedwait', 'signalfd', 'pause', 'wait4', 'waitid', 'futex_wait',
         'futex_waitv', 'restart_syscall'}
STRACE = ('execve,exit_group,openat,rename,renameat,renameat2,unlink,unlinkat,fsync,fdatasync,sync_file_range,fallocate,'
          'ftruncate,pread64,write,writev,read,readv,sendto,sendmsg,recvfrom,recvmsg,connect')


class Bad(Exception):
    """A trace that cannot be read as what it should be."""


def slurp(path):
    try:
        with open(path, encoding='utf-8', errors='replace') as f:
            return f.read()
    except OSError:
        return ''


def zlines(path):
    with gzip.open(path, 'rt', encoding='utf-8', errors='replace') as f:
        yield from f


def median(vals):
    v = sorted(x for x in vals if x is not None)
    if not v:
        return None
    n = len(v)
    return v[n // 2] if n % 2 else (v[n // 2 - 1] + v[n // 2]) / 2


# --------------------------------------------------------------------- run

def cpu_of(pid):
    """(user, system) seconds of a process that runs, its ended threads
    included, from /proc/PID/stat: in ticks of 10 ms."""
    w = slurp(f'/proc/{pid}/stat').rpartition(')')[2].split()
    t = os.sysconf('SC_CLK_TCK')
    return (int(w[11]) / t, int(w[12]) / t) if len(w) > 12 else (None, None)


def child_of(pid):
    w = slurp(f'/proc/{pid}/task/{pid}/children').split()
    return int(w[0]) if w else None


def settle():
    try:
        subprocess.run(['udevadm', 'settle', '--timeout=30'], check=False, timeout=60, capture_output=True)
    except (OSError, subprocess.SubprocessError):
        pass


def family(pid):
    out = [pid]
    for t in os.listdir(f'/proc/{pid}/task') if os.path.isdir(f'/proc/{pid}/task') else []:
        for c in slurp(f'/proc/{pid}/task/{t}/children').split():
            out += family(int(c))
    return out


def give_up(p, d):
    """A run that does not end: where each of its threads stands
    (stuck.txt), then SIGKILL, and at most 30 s for it to work: a process
    in the kernel for good is left behind and not waited for."""
    pids = family(p.pid)
    with open(os.path.join(d, 'stuck.txt'), 'w', encoding='utf-8') as f:
        for pid in pids:
            for t in sorted(os.listdir(f'/proc/{pid}/task')) if os.path.isdir(f'/proc/{pid}/task') else []:
                at = f'/proc/{pid}/task/{t}/'
                f.write(f'== {pid}/{t} {slurp(at + "stat")[:120].strip()}\n{slurp(at + "syscall")}{slurp(at + "stack")}')
    for pid in reversed(pids):
        try:
            os.kill(pid, signal.SIGKILL)
        except OSError:
            pass
    try:
        p.wait(timeout=30)
    except subprocess.TimeoutExpired:
        pass


def wrapped(mode, perf, d, command):
    data = os.path.join(d, 'perf.data')
    if mode == 'events':
        return [perf, 'record', '-q', '-k', 'CLOCK_MONOTONIC', '-m', '16M', '--switch-events', '-c', '1',
                '-e', 'raw_syscalls:sys_enter,raw_syscalls:sys_exit', '-o', data, '--', *command]
    if mode == 'cpu':
        return [perf, 'record', '-q', '-k', 'CLOCK_MONOTONIC', '-m', '4M', '-F', str(HZ), '-e', 'cpu-clock', '-g',
                '-o', data, '--', *command]
    if mode == 'calls':
        return ['strace', '-f', '--seccomp-bpf', '-ttt', '-T', '-yy', '-s', '300', '-e', 'trace=' + STRACE,
                '-o', os.path.join(d, 'strace.txt'), '--', *command]
    return list(command)


def run(a):
    d, serve = a.dir, a.what != 'clone'
    os.makedirs(d, exist_ok=True)
    r = {'what': a.what, 'mode': a.mode, 'ok': False, 'why': ''}
    before, disk = os.times(), disk_of(d)
    with open(os.path.join(d, 'stderr.txt'), 'wb') as err:
        t0 = time.monotonic_ns()
        p = subprocess.Popen(wrapped(a.mode, a.perf, d, a.command), stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=err)
        out, end = b'', None
        if serve:
            while time.monotonic_ns() - t0 < READY_LIMIT_S * 10**9:
                if not select.select([p.stdout], [], [], 1)[0]:
                    continue
                got = os.read(p.stdout.fileno(), 65536)
                now = time.monotonic_ns()
                out += got
                if re.search(rb'^ready \S+\n', out, re.M):
                    end = now
                    break
                if not got:
                    break
            pid = p.pid if a.mode in ('plain', 'sym') else child_of(p.pid)
            if end is None:
                r['why'] = 'no ready line'
            elif pid:
                r['user_s'], r['sys_s'] = cpu_of(pid)
                r['disk'] = disk and [y - x for x, y in zip(disk, disk_of(d))]
                m = re.search(r'^read_bytes: (\d+)$', slurp(f'/proc/{pid}/io'), re.M)
                r['read_bytes'] = int(m.group(1)) if m else None
            if pid:
                # Not while udev still reads the new device.
                settle()
                os.kill(pid, signal.SIGTERM)
        try:
            rest, _ = p.communicate(timeout=END_LIMIT_S)
            out += rest
        except subprocess.TimeoutExpired:
            r['why'] = r['why'] or f'did not end in {END_LIMIT_S} s'
            give_up(p, d)
        if not serve:
            end = time.monotonic_ns()
            after = os.times()
            r['disk'] = disk and [y - x for x, y in zip(disk, disk_of(d))]
            if a.mode in ('plain', 'sym'):
                r['user_s'] = after.children_user - before.children_user
                r['sys_s'] = after.children_system - before.children_system
    if p.returncode != 0:
        r['why'] = r['why'] or f'ended {p.returncode}: {" ".join(slurp(os.path.join(d, "stderr.txt")).split())[-400:]}'
    r.update(rc=p.returncode, t0_ns=t0, end_ns=end, wall_s=(end - t0) / 1e9 if end else None, ok=not r['why'],
             stdout=out.decode('utf-8', 'replace')[-400:])
    if a.mode in ('events', 'cpu'):
        try:
            script(a.perf, d, a.mode)
        except (OSError, subprocess.CalledProcessError, Bad) as e:
            r.update(ok=False, why=r['why'] or f'perf script: {e}')
    elif a.mode == 'calls' and os.path.exists(os.path.join(d, 'strace.txt')):
        subprocess.run(['gzip', '-f', os.path.join(d, 'strace.txt')], check=True)
    with open(os.path.join(d, 'run.json'), 'w', encoding='utf-8') as f:
        json.dump(r, f, indent=1)
    print(f'{time.strftime("%T")} {a.what} {a.mode}: {r["wall_s"]} s {r["why"]}')
    return 0 if r['ok'] else 2


def script(perf, d, mode):
    """perf.data as text (script.txt.gz), and the data removed."""
    data = os.path.join(d, 'perf.data')
    if mode == 'events':
        args = ['--show-switch-events', '--show-lost-events', '--ns', '-F', 'comm,pid,tid,cpu,time,event,trace']
    else:
        args = ['--show-mmap-events', '--show-lost-events', '--ns', '--no-inline', '-F', 'comm,pid,tid,time,event,ip,sym,dso']
    with open(os.path.join(d, 'script.err'), 'wb') as err, gzip.open(os.path.join(d, 'script.txt.gz'), 'wb', 4) as out:
        with subprocess.Popen(['timeout', '-k', '5', str(SCRIPT_LIMIT_S), perf, 'script', '-i', data, *args], stdout=subprocess.PIPE, stderr=err) as p:
            while True:
                b = p.stdout.read(1 << 20)
                if not b:
                    break
                out.write(b)
    if p.returncode != 0:
        raise Bad(f'ended {p.returncode}: {slurp(os.path.join(d, "script.err"))[-300:]}')
    os.remove(data)


# ---------------------------------------------------------------- timeline

LINE = re.compile(r'^\s*(.+?)\s+(\d+)/(\d+)\s+(?:\[\d+\]\s+)?(\d+)\.(\d{9}):\s+(.*?)\s*$')
ENTER = re.compile(r'^raw_syscalls:sys_enter:\s+NR (-?\d+)')
EXIT = re.compile(r'^raw_syscalls:sys_exit:\s+NR (-?\d+)')


def call_names(text):
    """{number: name} of a unistd_64.h."""
    return {int(n): name for name, n in re.findall(r'^#define __NR_(\w+)\s+(\d+)$', text, re.M)}


def events(lines, names):
    """`perf script` of the mode events -> [(ns, tid, comm, kind, what)],
    kind enter, exit, in, out or preempted. An event perf lost makes the
    whole unreadable: a missed switch would book hours to the wrong part."""
    out = []
    for ln in lines:
        if 'PERF_RECORD_LOST' in ln:
            raise Bad('perf lost events: ' + ln.strip()[:200])
        m = LINE.match(ln)
        if not m:
            continue
        comm, pid, tid, s, ns, rest = m.groups()
        t = int(s) * 10**9 + int(ns)
        if not out and pid != tid:
            raise Bad('the first event is not the main thread\'s')
        e = ENTER.match(rest)
        x = None if e else EXIT.match(rest)
        if e or x:
            n = int((e or x).group(1))
            out.append((t, int(tid), comm, 'enter' if e else 'exit', names.get(n, f'call {n}')))
        elif rest.startswith('PERF_RECORD_SWITCH'):
            w = rest.split()
            out.append((t, int(tid), comm, 'in' if w[1] == 'IN' else 'preempted' if 'preempt' in w[2:] else 'out', ''))
    out.sort(key=lambda e: e[0])
    return out


def kind_of_thread(comm):
    """A thread's name without its number: iou-wrk-40565 -> iou-wrk."""
    return re.sub(r'-\d+$', '', comm)


class Thread:
    def __init__(self, comm):
        self.comm = kind_of_thread(comm)
        self.on = True
        self.preempted = False
        self.call = None

    def step(self, kind, what):
        if kind == 'enter':
            self.on, self.call = True, what
        elif kind == 'exit':
            self.on, self.call = True, None
        elif kind == 'in':
            self.on = True
        else:
            self.on, self.preempted = False, kind == 'preempted'

    def where(self):
        return f'in {self.call}' if self.call else 'its own code'


def part(main, others):
    """The part a moment belongs to, from the threads' states."""
    if main.on:
        return 'main thread on its CPU, ' + main.where()
    if main.preempted:
        return 'main thread ready, no CPU'
    if main.call is None:
        return 'main thread blocked in a page fault'
    if main.call not in WAITS:
        return f'main thread blocked in {main.call}'
    for t in others:
        if t.on:
            return f'{t.comm} on its CPU, {t.where()}'
    for t in others:
        if t.preempted:
            return f'{t.comm} ready, no CPU'
    for t in others:
        # A worker of io_uring is in no call: off its CPU it waits.
        if t.call not in WAITS and t.comm != 'iou-wrk':
            return f'{t.comm} blocked in {t.call or "a page fault"}'
    return f'everything waits, main thread in {main.call}'


def timeline(evs, end_ns=None):
    """The parts of the window from the first event to the main thread's
    last, or to END_NS: {'window_s', 'parts': {part: s}, 'calls': {name:
    [count, s on a CPU, s off it]}} (calls over all threads; the time in
    calls of several threads can overlap)."""
    if not evs:
        raise Bad('no events')
    pid = evs[0][1]
    if end_ns is not None:
        # The serve is stopped after its ready line: its whole trace has
        # events past it, and one without them was cut, whatever its last is.
        if evs[-1][0] < end_ns:
            raise Bad('the trace ends before the ready line')
        evs = [e for e in evs if e[0] <= end_ns]
    else:
        if not any(e[1] == pid and e[3:] == ('enter', 'exit_group') for e in evs):
            raise Bad('no end of the clone in the trace')
        end_ns = max(e[0] for e in evs if e[1] == pid)
        evs = [e for e in evs if e[0] <= end_ns]
    if not any(e[3] in ('in', 'out', 'preempted') for e in evs):
        raise Bad('no switch of a thread was recorded')
    # A thread is there from its first event; one that ends is gone at its
    # call `exit`: the switch that takes it off its CPU for good is not
    # always recorded. A worker of io_uring, which the kernel ends, makes no
    # such call: it is gone where its last event puts it on a CPU.
    last = {e[1]: i for i, e in enumerate(evs)}
    threads, parts, calls = {}, collections.Counter(), {}
    leaving = set()
    prev = evs[0][0]
    for i in range(len(evs) + 1):
        t = evs[i][0] if i < len(evs) else end_ns
        dt = t - prev
        if dt > 0:
            main = threads[pid]
            parts[part(main, [th for tid, th in sorted(threads.items()) if tid != pid])] += dt
            for th in threads.values():
                if th.call:
                    calls.setdefault(th.call, [0, 0, 0])[1 if th.on else 2] += dt
        prev = t
        if i == len(evs):
            break
        _, tid, comm, kind, what = evs[i]
        th = threads.get(tid)
        if th is None:
            if tid in leaving:
                continue
            th = threads[tid] = Thread(comm)
        th.comm = kind_of_thread(comm)
        th.step(kind, what)
        if kind == 'enter':
            calls.setdefault(what, [0, 0, 0])[0] += 1
            if what == 'exit' and tid != pid:
                leaving.add(tid)
                del threads[tid]
        elif kind == 'in' and th.comm == 'iou-wrk' and last[tid] == i:
            del threads[tid]
    return {'window_s': (end_ns - evs[0][0]) / 1e9, 'first_ns': evs[0][0], 'end_ns': end_ns,
            'parts': {k: v / 1e9 for k, v in parts.items()},
            'calls': {k: [v[0], v[1] / 1e9, v[2] / 1e9] for k, v in calls.items()}}


# --------------------------------------------------------------- functions

FRAME = re.compile(r'^\s+([0-9a-f]+)\s+(.*?)\s+\(([^()]*(?:\([^()]*\))?)\)\s*$')
SAMPLE = re.compile(r'^\s*(.+?)\s+(\d+)/(\d+)\s+(\d+)\.(\d{9}):\s+(?:\d+\s+)?cpu-clock\S*:?\s*$')
MMAP = re.compile(r'PERF_RECORD_MMAP2? (-?\d+)/\d+: \[0x([0-9a-f]+)\(0x([0-9a-f]+)\) @ (0x[0-9a-f]+|0) .*?\]: (\S+) (.*?)\s*$')
KERNEL = 0xffff800000000000
# Named first: `drop_in_place::<skyzfs_local::...>` is not this repository's.
OURS = re.compile(r'<?&?(skyzfs\w*|skynbd\w*)::')


def clean(sym):
    """A symbol without its hash, its crates' (`core[1a2b..]::`) and what it
    is made for (`::<...>`)."""
    sym = re.sub(r'::h[0-9a-f]{16}$|\[[0-9a-f]{10,16}\](?=::)', '', sym)
    # And what it is made for (`f::<...>`), which can be a page long.
    out, depth, i = [], 0, 0
    while i < len(sym):
        if depth == 0 and sym.startswith('::<', i):
            depth, i = 1, i + 3
            continue
        if depth:
            depth += {'<': 1, '>': 0 if sym[i - 1] == '-' else -1}.get(sym[i], 0)
        else:
            out.append(sym[i])
        i += 1
    return ''.join(out)


def samples(lines):
    """`perf script` of the mode cpu -> (samples, maps): a sample is (ns,
    pid, tid, comm, [(ip, symbol, file)]), leaf first; a map (pid, start,
    length, file offset, path), executable ones only."""
    out, maps, cur = [], [], None
    for ln in lines:
        if 'PERF_RECORD_LOST' in ln:
            raise Bad('perf lost samples: ' + ln.strip()[:200])
        if not ln.strip():
            cur = None
            continue
        m = MMAP.search(ln)
        if m:
            if 'x' in m.group(5):
                maps.append((int(m.group(1)), int(m.group(2), 16), int(m.group(3), 16), int(m.group(4), 16), m.group(6)))
            continue
        m = SAMPLE.match(ln)
        if m:
            cur = []
            out.append((int(m.group(4)) * 10**9 + int(m.group(5)), int(m.group(2)), int(m.group(3)), m.group(1), cur))
            continue
        m = FRAME.match(ln)
        if m and cur is not None:
            cur.append((int(m.group(1), 16), clean(m.group(2)), m.group(3)))
    return out, maps


def segments(text):
    """The LOAD segments of `readelf -lW`: [(offset, address, size)]."""
    return [(int(o, 16), int(v, 16), int(s, 16)) for o, v, s in
            re.findall(r'^\s*LOAD\s+(0x\w+)\s+(0x\w+)\s+0x\w+\s+(0x\w+)\s', text, re.M)]


def address(ip, pid, maps, segs):
    """The address in the program's file of IP, through the map that holds
    it; None where no map of the program does."""
    for p, start, size, off, _ in maps:
        if p == pid and start <= ip < start + size:
            at = ip - start + off
            for o, v, s in segs:
                if o <= at < o + s:
                    return at - o + v
    return None


def inlined(binary, addrs):
    """{address: [function, ...]} innermost first, by addr2line -i."""
    if not addrs:
        return {}
    tool = shutil.which('llvm-addr2line') or 'addr2line'
    p = subprocess.run([tool, '-e', binary, '-a', '-f', '-i', '-C'], input=''.join(f'{x:#x}\n' for x in addrs),
                       capture_output=True, text=True, check=True, timeout=1800)
    return parse_addr2line(p.stdout)


def parse_addr2line(text):
    out, cur, odd = {}, None, False
    for ln in text.splitlines():
        if re.fullmatch(r'0x[0-9a-f]{1,16}', ln) and not odd:
            cur = out.setdefault(int(ln, 16), [])
        elif cur is not None:
            odd = not odd
            if odd and ln != '??':
                cur.append(clean(ln))
    return out


def taken_in(chain):
    """What a sample was taken in, from its functions, leaf first."""
    for f in chain:
        m = re.match(r'__(?:x64|arm64)_sys_(\w+)', f)
        if m:
            return f'in {m.group(1)}'
    if any(re.match(r'(asm_)?exc_page_fault|do_user_addr_fault|do_mem_abort|el0_da', f) for f in chain):
        return 'in a page fault'
    return 'in the kernel, no call'


def functions(sams, pid, begin_ns, end_ns, names):
    """The samples of [begin, end] summed: {'samples', 'parts': {(where,
    function of ours): n}, 'leaves': {(where, function): n}}. NAMES gives
    (ip, leaf) -> functions innermost first, or None."""
    n, parts, leaves = 0, collections.Counter(), collections.Counter()
    for t, p, tid, comm, frames in sams:
        if p != pid or not begin_ns <= t <= end_ns:
            continue
        n += 1
        chain, kernel = [], bool(frames) and frames[0][0] >= KERNEL
        for i, (ip, sym, _) in enumerate(frames):
            chain.extend((names(ip, i == 0 or frames[i - 1][0] >= KERNEL) if ip < KERNEL else None) or [sym])
        where = taken_in(chain) if kernel else 'its own code'
        if tid != pid:
            where = f'{comm}: {where}'
        parts[where, next((f for f in chain if OURS.match(f)), '(none of ours on the chain)')] += 1
        leaves[where, chain[0] if chain else '(no symbol)'] += 1
    return {'samples': n, 'parts': [[*k, v] for k, v in parts.most_common()], 'leaves': [[*k, v] for k, v in leaves.most_common(60)]}


# ------------------------------------------------------------------- calls

CALL = re.compile(r'^(\d+)\s+(\d+\.\d+) (\w+)\((.*)$')
RESUMED = re.compile(r'^(\d+)\s+(\d+\.\d+) <\.\.\. (\w+) resumed>(.*)$')
DONE = re.compile(r'^(.*)\)\s+= (-?\d+|\?|0x[0-9a-f]+)(.*?)(?: <(\d+\.\d+)>)?$')
REQUEST = re.compile(r'"(GET|PUT|POST|HEAD|DELETE) (\S+) HTTP/1\.1')
SENDS = {'sendto', 'sendmsg', 'write', 'writev'}
RECVS = {'recvfrom', 'recvmsg', 'read', 'readv'}
SYNCS = ('fsync', 'fdatasync', 'sync_file_range', 'fallocate', 'ftruncate')


def calls(lines):
    """strace -f -ttt -T -yy -> [{'pid','t','name','args','ret','took'}],
    in the order they began; a call cut in two lines is put together, one
    that never ended has ret None and took None."""
    out, open_ = [], {}
    for ln in lines:
        ln = ln.rstrip('\n')
        m = RESUMED.match(ln)
        if m:
            c = open_.pop((m.group(1), m.group(3)), None)
            if c is None:
                raise Bad('a call resumed that never began: ' + ln[:200])
            rest = c['args'] + m.group(4)
        else:
            m = CALL.match(ln)
            if not m:
                continue
            c = {'pid': int(m.group(1)), 't': float(m.group(2)), 'name': m.group(3), 'args': m.group(4), 'ret': None, 'took': None}
            out.append(c)
            rest = m.group(4)
            if rest.endswith('<unfinished ...>'):
                c['args'] = rest[:-len('<unfinished ...>')]
                open_[m.group(1), m.group(3)] = c
                continue
        d = DONE.match(rest)
        if d:
            c['args'] = d.group(1)
            c['ret'] = int(d.group(2), 0) if d.group(2) != '?' else None
            c['took'] = float(d.group(4)) if d.group(4) else None
    return out


def window(cs, end):
    """The calls that began by END. One still under way there (it ended
    later, or never) is given the time up to END and no result."""
    return [c if c['took'] is not None and c['t'] + c['took'] <= end else {**c, 'ret': None, 'took': end - c['t'], 'cut': True}
            for c in cs if c['t'] <= end]


def connection(args, port):
    m = re.match(r'\d+<TCP(?:v6)?:\[(\S+->\S+:%d)\]>' % port, args)
    return m.group(1) if m else None


def requests(cs, port=9000):
    """Each HTTP request of the calls: {'method','path','begin','end',
    'sent','got','answered'}. A request goes from the send that carries its
    first line to the last bytes read on its connection before the next."""
    out, now = [], {}
    for c in cs:
        conn = connection(c['args'], port)
        if conn is None or c['name'] not in SENDS | RECVS:
            continue
        # A send that sent nothing (EAGAIN) is tried again: its line names
        # the request, which is not yet on the wire. One still under way has
        # no result and counts.
        if c['name'] in SENDS and c['ret'] is not None and c['ret'] <= 0:
            continue
        n = max(c['ret'] or 0, 0)
        if c['name'] in SENDS:
            m = REQUEST.search(c['args'])
            if m:
                now[conn] = {'method': m.group(1), 'path': m.group(2), 'begin': c['t'], 'end': None, 'sent': 0, 'got': 0,
                             'answered': False}
                out.append(now[conn])
            elif conn not in now:
                raise Bad('bytes sent to the store before any request')
            now[conn]['sent'] += n
        elif n and conn in now:
            r = now[conn]
            r.update(got=r['got'] + n, end=c['t'] + (c['took'] or 0), answered=True)
    return out


def union(spans):
    """The time covered by at least one of the spans."""
    total, last = 0.0, None
    for a, b in sorted(spans):
        if last is None or a > last:
            total += b - a
            last = b
        elif b > last:
            total += b - last
            last = b
    return total


def path_of(args):
    """The file a call is on: `9</a/b/present.map>` -> present.map."""
    m = re.match(r'\d+<([^>]*)>', args)
    return os.path.basename(m.group(1)) if m else '?'


def marks(cs, reqs, end):
    """The moments that divide the run, in order: [(name, t)], from the
    calls of window(): one that is cut there has a begin and no end."""
    first = {}

    def at(name, t):
        first.setdefault(name, t)

    at('launch', cs[0]['t'])
    answered = [r for r in reqs if r['answered']]
    if answered:
        at('first request', min(r['begin'] for r in answered))
    reads = {}
    for c in cs:
        t, name = c['t'], c['name']
        if name == 'openat' and c['ret'] is not None and c['ret'] >= 0:
            m = re.search(r'"([^"]*)"', c['args'])
            f = os.path.basename(m.group(1)) if m else ''
            if f in ('present.map', 'home.img', 'home.img.new'):
                at(f'{f} {"made" if "O_CREAT" in c["args"] else "opened"}', t)
        elif name in ('fdatasync', 'fsync') and path_of(c['args']) == 'present.map':
            at('present.map sync begins', t)
            if not c.get('cut'):
                at('present.map sync ends', t + c['took'])
        elif name == 'pread64' and path_of(c['args']) == 'present.map':
            reads.setdefault('first', t)
            reads['last'] = max(reads.get('last', 0), t + c['took'])
            reads['cut'] = reads.get('cut') or c.get('cut')
    if reads:
        at('present.map read begins', reads['first'])
        if not reads['cut']:
            at('present.map read ends', reads['last'])
    if answered:
        at('last answer', max(r['end'] for r in answered))
    at('end', end)
    return sorted(first.items(), key=lambda kv: kv[1])


def of_calls(cs, serve):
    """What the mode calls gives, up to the ready line of a serve or the
    end of a clone."""
    if not cs:
        raise Bad('no calls')
    if serve:
        ends = [c['t'] + (c['took'] or 0) for c in cs if c['name'] == 'write' and re.match(r'1<[^>]*>, "ready ', c['args'])]
        if not ends:
            raise Bad('no ready line in the trace')
    else:
        ends = [c['t'] for c in cs if c['name'] == 'exit_group']
        if not ends:
            raise Bad('no end of the clone in the trace')
    end = ends[0]
    # A request is answered in the window when the last read of its answer
    # ended there: the reads past END are looked at for that.
    reqs = [r if r['end'] is None or r['end'] <= end else {**r, 'answered': False} for r in requests(cs) if r['begin'] <= end]
    cs = window(cs, end)
    done = [r for r in reqs if r['answered']]
    syncs = {}
    for c in cs:
        if c['name'] in SYNCS:
            s = syncs.setdefault(f'{c["name"]} {path_of(c["args"])}', [0, 0.0])
            s[0] += 1
            s[1] += c['took']
    ms = marks(cs, reqs, end)
    return {'window_s': end - cs[0]['t'],
            'requests': len(done), 'unanswered': len(reqs) - len(done),
            'sent': sum(r['sent'] for r in done), 'got': sum(r['got'] for r in done),
            'under_way_s': union([(r['begin'], r['end']) for r in done]),
            'each': [[r['method'], r['path'][:160], round(r['begin'] - cs[0]['t'], 4), round(r['end'] - r['begin'], 4), r['sent'],
                      r['got']] for r in done],
            'connects': sum(1 for c in cs if c['name'] == 'connect' and 'htons(9000)' in c['args']),
            'syncs': syncs, 'marks': [[n, round(t - cs[0]['t'], 4)] for n, t in ms],
            'phases': [[f'{a[0]} -> {b[0]}', b[1] - a[1]] for a, b in zip(ms, ms[1:])]}


# ------------------------------------------------------------------- split

def runs(out):
    """[(cell, round, mode, what, directory, run.json)], in order."""
    found = []
    top = os.path.join(out, 'runs')
    for name in sorted(os.listdir(top)) if os.path.isdir(top) else []:
        w = name.split('.')
        if len(w) != 4:
            continue
        d = os.path.join(top, name)
        try:
            with open(os.path.join(d, 'run.json'), encoding='utf-8') as f:
                r = json.load(f)
        except (OSError, ValueError):
            r = {'ok': False, 'why': 'no result'}
        found.append((w[0], w[1], w[2], w[3], d, r))
    return found


def split(a):
    names = call_names(slurp(a.calls))
    if names.get(1) != 'write':
        raise Bad(f'{a.calls} gives no call numbers')
    segs = segments(subprocess.run(['readelf', '-lW', a.binary], capture_output=True, text=True, check=True).stdout)
    bad, cpu = 0, []
    for cell, rnd, mode, what, d, r in runs(a.out):
        if not r['ok'] or mode in ('plain', 'sym'):
            continue
        end = r['end_ns'] if what != 'clone' else None
        try:
            if mode == 'events':
                s = timeline(events(zlines(os.path.join(d, 'script.txt.gz')), names), end)
                s['before_s'] = (s['first_ns'] - r['t0_ns']) / 1e9
                s['after_s'] = (r['end_ns'] - s['end_ns']) / 1e9
            elif mode == 'calls':
                s = of_calls(calls(zlines(os.path.join(d, 'strace.txt.gz'))), what != 'clone')
            else:
                sams, maps = samples(zlines(os.path.join(d, 'script.txt.gz')))
                if not sams:
                    raise Bad('no samples')
                pid = sams[0][1]
                maps = [m for m in maps if m[4] == os.path.realpath(a.binary)]
                if not maps:
                    raise Bad('no map of the program in the recording')
                cpu.append((d, r, sams, pid, maps))
                continue
        except (OSError, Bad) as e:
            s, bad = {'error': str(e)}, bad + 1
            print(f'{cell} {rnd} {mode} {what}: {e}', file=sys.stderr)
        save(d, s)
    want = {}
    for d, _, sams, pid, maps in cpu:
        for _, p, _, _, frames in sams:
            for i, (ip, _, _) in enumerate(frames):
                if ip < KERNEL:
                    x = address(ip, p, maps, segs)
                    if x is not None:
                        leaf = i == 0 or frames[i - 1][0] >= KERNEL
                        want[d, ip, leaf] = x if leaf else x - 1
    found = {}
    if not a.no_inline:
        try:
            found = inlined(a.binary, sorted(set(want.values())))
        except (OSError, subprocess.SubprocessError) as e:
            print(f'addr2line: {e}: inlined functions are not told apart', file=sys.stderr)
    for d, r, sams, pid, _ in cpu:
        s = functions(sams, pid, r['t0_ns'], r['end_ns'], lambda ip, leaf, d=d: found.get(want.get((d, ip, leaf))))
        save(d, s)
    return 2 if bad else 0


def save(d, s):
    with open(os.path.join(d, 'split.json'), 'w', encoding='utf-8') as f:
        json.dump(s, f, indent=1)


# ----------------------------------------------------------------- summary

def sec(v):
    return 'NA' if v is None else f'{v:.3f}'


def table(head, body):
    return ['', '| ' + ' | '.join(head) + ' |', '|' + '---|' * len(head)] + ['| ' + ' | '.join(str(c) for c in r) + ' |' for r in body]


def medians(dicts):
    """{key: median over the runs}, a run without the key counted as 0."""
    keys = {k for d in dicts for k in d}
    return {k: median([d.get(k, 0) for d in dicts]) for k in keys}


def means(dicts):
    """{key: mean over the runs}, a run without the key counted as 0: the
    means of parts that add up in each run add up too, medians do not (a
    part that one run of three has has the median 0)."""
    return {k: sum(d.get(k, 0) for d in dicts) / len(dicts) for k in {k for d in dicts for k in d}}


def disk_of(path):
    """What the disk under PATH has done: (writes, bytes written, reads,
    bytes read) from /proc/diskstats, or None."""
    dev = os.stat(path).st_dev
    return parse_diskstats(slurp('/proc/diskstats'), os.major(dev), os.minor(dev))


def parse_diskstats(text, major, minor):
    for ln in text.splitlines():
        w = ln.split()
        if len(w) >= 10 and (w[0], w[1]) == (str(major), str(minor)):
            return int(w[7]), int(w[9]) * 512, int(w[3]), int(w[5]) * 512
    return None


def grouped(cells, per_cell, limit, floor=0.0005):
    """Rows of key and one value a cell, the largest first; what is past
    LIMIT or under FLOOR is one row, so that nothing drops out unsaid."""
    keys = {k for c in cells for k in per_cell.get(c, {})}
    keys = sorted(keys, key=lambda k: -max(per_cell.get(c, {}).get(k, 0) for c in cells))
    shown = [k for k in keys[:limit] if max(per_cell.get(c, {}).get(k, 0) for c in cells) >= floor]
    body = [[k] + [sec(per_cell[c].get(k, 0)) if c in per_cell else 'NA' for c in cells] for k in shown]
    rest = [k for k in keys if k not in set(shown)]
    if rest:
        body.append([f'{len(rest)} smaller'] + [sec(sum(per_cell[c].get(k, 0) for k in rest)) if c in per_cell else 'NA' for c in cells])
    return body


def load(d):
    try:
        with open(os.path.join(d, 'split.json'), encoding='utf-8') as f:
            return json.load(f)
    except (OSError, ValueError):
        return {'error': 'no split'}


def summary(out):
    """(markdown, exit): 2 where a run failed or its trace could not be
    read, else 0. No time is judged."""
    rs = runs(out)
    cells = list(dict.fromkeys(c for c, *_ in rs))
    text, errors = ['# Where a clone and its serve start spend their time'], []
    got = collections.defaultdict(list)
    for cell, rnd, mode, what, d, r in rs:
        s = load(d) if r['ok'] and mode not in ('plain', 'sym') else {}
        if not r['ok'] or 'error' in s:
            errors.append(f'{cell} round {rnd} {mode} {what}: {r["why"] or s.get("error")}')
            continue
        got[cell, mode, what].append((r, s))
    for ln in slurp(os.path.join(out, 'errors.tsv')).splitlines():
        errors.append(ln.replace('\t', ': '))
    if not rs:
        errors.append('no run was made')
    for what in WHATS:
        text += ['', f'## {what}', '', 'Wall time (s): each run, then the median. Only `plain` is untraced with the release build.']
        body = []
        for mode in MODES:
            row = [mode]
            for c in cells:
                v = [r['wall_s'] for r, _ in got[c, mode, what]]
                row.append(' '.join(f'{x:.2f}' for x in v) + f' **{median(v):.2f}**' if v else 'NA')
            body.append(row)
        text += table(['mode', *cells], body)
        body = []
        for mode in ('plain', 'sym'):
            for name, key in (('user', 'user_s'), ('system', 'sys_s')):
                body.append([f'{mode}, {name} CPU'] + [sec(median([r.get(key) for r, _ in got[c, mode, what]])) for c in cells])
        text += ['', 'CPU time as the kernel counts it, untraced (s, medians).'] + table(['', *cells], body)

        body = []
        for i, name in enumerate(('writes', 'MiB written', 'reads', 'MiB read')):
            v = [median([r['disk'][i] for r, _ in got[c, 'plain', what] if r.get('disk')]) for c in cells]
            body.append([name] + ['NA' if x is None else f'{x / (1 << 20):.1f}' if i % 2 else f'{x:g}' for x in v])
        text += ['', 'What the disk did in that time, untraced (mode plain, medians; whoever asked for it).'] + table(['', *cells], body)

        ev = {c: [s for _, s in got[c, 'events', what]] for c in cells if got[c, 'events', what]}
        if ev:
            per = {c: means([{**s['parts'], 'outside: before the first event (launch)': s['before_s'],
                               'outside: after the last event (the tracer ends)': s['after_s']} for s in v]) for c, v in ev.items()}
            body = grouped(cells, per, 24)
            body.append(['sum'] + [sec(sum(per[c].values())) if c in per else 'NA' for c in cells])
            body.append(['wall, the same runs'] + [sec(means([{'w': r['wall_s']} for r, _ in got[c, 'events', what]])['w'] if c in per else None) for c in cells])
            text += ['', 'The timeline (mode events, traced; s, means): the parts add up to the wall time.'] + table(['part', *cells], body)
            per = {c: medians([{k: v2[1] + v2[2] for k, v2 in s['calls'].items() if k not in WAITS} for s in v]) for c, v in ev.items()}
            cnt = {c: medians([{k: v2[0] for k, v2 in s['calls'].items()} for s in v]) for c, v in ev.items()}
            body = []
            for row in grouped(cells, per, 12):
                body.append([row[0]] + [x for i, c in enumerate(cells) for x in (row[i + 1], f'{cnt.get(c, {}).get(row[0], 0):g}' if ' smaller' not in row[0] else '')])
            text += ['', 'System calls of all threads but the waits (mode events, traced; s in the call, count).'] + table(
                ['call', *[x for c in cells for x in (c, 'count')]], body)

        cp = {c: [s for _, s in got[c, 'cpu', what]] for c in cells if got[c, 'cpu', what]}
        if cp:
            for key, title in (('parts', 'CPU by what it was spent in and the innermost function of this repository on the chain'),
                               ('leaves', 'CPU by the function itself')):
                per = {c: medians([{f'{w} / `{f}`': n / HZ for w, f, n in s[key]} for s in v]) for c, v in cp.items()}
                text += ['', f'{title} (mode cpu, traced; s, medians of samples / {HZ}).'] + table(['', *cells], grouped(cells, per, 25))
            text += ['', 'All samples (s): ' + ', '.join(f'{c} {sec(median([s["samples"] / HZ for s in v]))}' for c, v in cp.items())]

        ca = {c: [s for _, s in got[c, 'calls', what]] for c in cells if got[c, 'calls', what]}
        if ca:
            per = {c: medians([dict(s['phases']) for s in v]) for c, v in ca.items()}
            order = list(dict.fromkeys(n for v in ca.values() for s in v for n, _ in s['phases']))
            text += ['', 'From one moment to the next (mode calls, traced; s, medians).'] + table(
                ['from -> to', *cells], [[n] + [sec(per[c].get(n)) if c in per else 'NA' for c in cells] for n in order])
            body = []
            for name, key in (('requests', 'requests'), ('without an answer', 'unanswered'), ('connections made', 'connects'), ('bytes sent', 'sent'),
                              ('bytes got', 'got')):
                body.append([name] + [f'{median([s[key] for s in ca[c]]):g}' if c in ca else 'NA' for c in cells])
            body.append(['time with a request under way (s)'] + [sec(median([s['under_way_s'] for s in ca[c]])) if c in ca else 'NA' for c in cells])
            text += ['', 'The object store (mode calls, traced).'] + table(['', *cells], body)
            per = {c: medians([{k: x[1] for k, x in s['syncs'].items()} for s in v]) for c, v in ca.items()}
            text += ['', 'Syncs and sizing by file (mode calls, traced; s).'] + table(['call and file', *cells], grouped(cells, per, 20, 0))
    if errors:
        text += ['', '## Failed', ''] + [f'- {e}' for e in errors]
    text += ['', f'**Exit {2 if errors else 0}**']
    return '\n'.join(text) + '\n', 2 if errors else 0


def main(argv=None):
    p = argparse.ArgumentParser()
    sub = p.add_subparsers(dest='cmd', required=True)
    q = sub.add_parser('run')
    q.add_argument('--what', required=True, choices=WHATS)
    q.add_argument('--mode', required=True, choices=MODES)
    q.add_argument('--dir', required=True)
    q.add_argument('--perf', default='perf')
    q.add_argument('command', nargs='+')
    q = sub.add_parser('split')
    q.add_argument('out')
    q.add_argument('--binary', required=True)
    q.add_argument('--calls', required=True)
    q.add_argument('--no-inline', action='store_true')
    q = sub.add_parser('summary')
    q.add_argument('out')
    q.add_argument('--summary')
    a = p.parse_args(argv)
    if a.cmd == 'run':
        return run(a)
    if a.cmd == 'split':
        return split(a)
    text, rc = summary(a.out)
    print(text)
    if a.summary:
        with open(a.summary, 'a', encoding='utf-8') as f:
            f.write(text)
    return rc


if __name__ == '__main__':
    sys.exit(main())
