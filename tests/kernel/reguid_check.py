#!/usr/bin/env python3
"""The check of the reguid rig (M3.4, M3 notes N4): what skyzfs-reguid
does to an original pool that is imported and writing when it opens a
point-in-time copy of the pool's data device, on a real kernel.

Usage:
  reguid_check.py DIR IMAGE     judge DIR (tests/kernel/reguid-rig.sh's
                                output); a summary in Markdown on stdout
  reguid_check.py logvdev FILE  print the id and GUID of the one log
                                vdev of `zdb -C POOL`'s output in FILE

tests/kernel/reguid-rig.sh says what DIR holds. Each line is a key, a
verdict (ok, FAILED, ERROR, INFO, CAUGHT, MISSED) and the detail.

Step 1 (no kernel):
- trials_exit: contrib/skyzfs-reguid/trials.sh, the tool's userland
  trials with their own negative controls, ended 0.

Step 2, the tool run through the agent's launcher
(skyzfs-reguid-launch: a private mount namespace, a tmpfs root with the
tool, its configuration and the clone as /dev/clone) while the original
is imported under a sync-write load, on loop devices of 512-byte or
4096-byte logical sectors (layout.txt):
- premise_layout (rig): every loop device has the asked sector size,
  and on 4096-byte sectors ZFS chose ashift 12 for every vdev (M3.5's
  S5: the agent runs the tool on a ublk device of 4096-byte sectors).
- premise_log_busy (rig): before the copy, the original's log took
  writes over a 3 s interval (`zpool iostat -y POOL 3 1`: the
  interval's rates, not averages since the import) and the load had
  made fsyncs.
- premise_probe_sees_clone (rig): the run was traced from its exec
  (`execve("/reguid", ...) = 0` in exactly one file of the run's strace)
  and the block probe saw bios on the clone from the run's own threads,
  config's not counted (the review of #224, B1). A probe that sees
  nothing of the tool shows nothing. With no such exec, no line that
  rests on the run's strace is judged: each is ERROR (D4). The same
  holds when two or more files have the exec, since which of them is
  the tool's is then not known (the second look at #224, N2), and when
  the exec's line is there and failed, which the lines say with its
  errno (N3): a fault of the tool's build, which the job shows red.
- premise_strace_follows (rig): every tid that a clone, clone3, fork or
  vfork of the run's returned has a strace file of its own, so strace
  followed every thread and process the run made (N1). One without is
  ERROR. So is a file that no such line made, other than the run's
  first (the process strace started): then the rig did not read every
  line that made a thread, for one that strace wrote in another form
  would leave "0 tids spawned" and nothing unfollowed (the review of
  #228).
- launch_isolation: the launcher gave the tool design §5.4's
  isolation, as the probe (reguid_probe.c, run by the launcher in the
  tool's place with the run's arguments, and handed a descriptor 3 on a
  directory of the host's) saw it from inside: the root mounted nodev
  and nosuid; the bounding, permitted, effective, inheritable and
  ambient capability sets all empty (#232's review, B2); no_new_privs
  set; none of the probe's host paths (/proc, /sys, /dev/null, /etc,
  /bin/sh, /tmp) opens; PID 1 with its parent outside its namespace
  (getppid 0); the tool's user and group ids (tool-ids.txt, as the rig
  gave them), real, effective and saved, and no supplementary group;
  descriptors 0, 1 and 2 alone, each a pipe or the null device (the
  launcher's allow-list closed 3); an empty environment; SIGKILL as its
  parent-death signal; the loopback device alone, down (a network
  namespace of its own); a System V message queue that the rig made on
  the host (`reguid-probe ipc-make`) not seen (an IPC namespace of its
  own). A verdict on the launcher. Each item whose line the probe
  printed is judged: a leak one line shows is FAILED even where another
  line is missing or a call failed, which is named beside it (#232's
  second look); with no leak shown, a probe that did not run or printed
  no line of one of these is ERROR. Not shown here: the launcher's
  refusals (launcher_tests). Before
  M3.5 the rig made this isolation itself (a chroot), and the line was
  its premise.
- launcher_tests: the launcher's own tests, run as root by the workflow
  (bins/skyzfs-reguid-launch/tests/in_namespace.rs, ignored tests): the
  ids that are not the tool's and a standard descriptor that is not a
  pipe or the null device refused, the tool ended with a killed
  launcher, what the tool sees inside. Every ignored test the file has
  (launcher-tests.count) passed: FAILED when one failed or fewer
  passed, or when the binary ended non-zero after its tests began with
  no result line (a test that hung past the workflow's limit, exit 124,
  or a binary that died); ERROR when they did not build or did not run
  (#232's review, D6, and third look).
- ctl_isolation: the same probe run on the host as root, without the
  launcher, with the same descriptor 3 and the queue, and under setpriv
  with CAP_KILL in its inheritable and ambient sets: the judge of
  launch_isolation must find it wrong on each of CTL_ISOLATION (CAUGHT),
  each capability set an item of its own. It shows only that the probe
  and the judge can see each item go wrong, not that the launcher could
  fail on it (#232's second look). Not among them: groups (root on the
  host may have none).
- probe_lost (rig): no `[LOST N EVENTS]` line in the trace (D2); with
  one, the probe's lines are ERROR.
- tool_args (rig): no output of config or run, the control's included,
  begins with the tool's usage. One that does is the rig's own error,
  and the lines of step 2 are not judged.
- tool_exit: `config` (skyzfs-reguid-trials) and `run` (skyzfs-reguid,
  the production build) ended 0.
- tool_identity: run's own line `identity ok device=M:N` names the
  clone's device number, as the rig read it with stat(2)
  (clone-devno.txt) before the run.
- tool_lists_empty: run's line `lists ok log=0 cache=0 spare=0`, the
  entries the clone's lists hold after the tool's last sync, before
  the kernel's import (design §5.4: the agent refuses a kernel load
  unless each is zero). Missing, not ok, or any count other than 0 is
  FAILED.
- tool_resolver: run's resolver refused each of the original's log,
  cache and spare by its path in the configuration at least once, and
  every path it refused is one of the original's: what shows that the
  production build, the one with the resolver, ran (the review of #224,
  S1). A refused path that is not the original's is FAILED.
- strace_names_original: no system call of the tool's (config and run,
  every thread) names a path of the original's devices, under any of
  their names, either as an argument ("PATH") or as the path strace -yy
  gives an fd (<PATH> or <PATH<block M:N>>).
- strace_fd_devices: every block device an fd of the tool's referred to
  (strace -yy's <block M:N>) is the clone: a node of the original made
  under any name shows here by its number. No <block M:N> of the clone
  at all is ERROR: the check then shows nothing. strace prints an fd on
  a node deleted since as </path>(deleted), without the device number;
  the open, made while the node existed, carries it, so only an fd
  inherited on a deleted node would go unseen, and the rig passes the
  run none (N5).
- tool_opens: after its exec, every open the run made with success is
  one of ALLOWED_OPENS, and no call of MAKES (mknod, mount, link,
  io_uring_setup and the like) succeeded (D1: inside the namespace every
  open shows a path under the tmpfs root, which names no device of the
  original; N4: an open inside an io_uring ring is no system call, so
  making a ring at all fails the line). An open that never returned
  (`= ?`, its thread ended in the call) is not counted (N6).
- probe_original: no bio was queued on any of the original's devices
  (the data device, the loop device under it, log, cache, spare) from a
  thread of the tool's. The page cache is dropped before each run, so a
  read the tool made would be queued from its own thread.
- orig_online_after_tool: the original is ONLINE, every device ONLINE
  (the spare AVAIL) with no error counted, and no known data errors. A
  status that `lim` abandoned at its 30 s (status-orig-N.txt.rc 124) is
  FAILED: that is what a suspended original does (the second look at
  #224, N8).
- orig_vdev_events_tool: no new event about the original (its pool
  GUID) of the classes ereport.*, resource.* or sysevent.fs.zfs.vdev_*
  from the tool's start to after its end. Which events are new is
  decided by the queue's order, not by eid: `zfs_zevent_post` takes an
  event's eid before it queues it, so two events posted at once can be
  queued in the other order (Codex and Astra on #228), and the queue
  only ever gains records at its head and loses them at its tail
  (`zfs_zevent_insert`, 512 records). So the new events are the "after"
  capture's records after the "before" one's last record, and the
  "after" capture's records up to that one must be the end of the
  "before" capture, record for record; a record of the "before"
  capture after that one is not new, and the window is not whole. The
  "before" capture must be
  whole: `zpool events` ended 0 under the rig's bound, with its header,
  no "dropped N events" notice, at least one event, and every record
  with an eid that no other record has; else ERROR. A new vdev event of
  the original is FAILED even when the "after" capture was cut (lim's
  124, head's 141, the bound) or is not whole, since a cut capture is
  evidence of the events it holds (D8); where the "after" capture lacks
  the "before" one's last record, its records that the "before" one
  lacks are taken as new (that one held the whole queue when it was
  read). With none, "none" also needs the
  "after" capture whole, holding that last record with the end of the
  "before" one up to it and nothing of it after, and no eid missing
  from both captures between their lowest and highest (an event lost,
  or not yet queued when the "after" capture was read); else ERROR. An
  eid that an earlier capture held is not missing (Codex on 6539825:
  it was queued, and the queue's 512 records can have lost it since).

Step 2, the kernel's import beside the original:
- clone_import: `zpool import -d DIR -f -N NEW_GUID NEW_NAME`, with
  only the clone's node in DIR, ended 0 and the pool has NEW_GUID.
- clone_online, clone_no_aux: the clone is ONLINE and has no log, cache
  or spare.
- clone_scrub_clean: a scrub of the clone repaired nothing and found no
  error.
- orig_online_beside_clone, orig_vdev_events_import: as above, with
  the clone imported and scrubbed. orig_vdev_events_import's "none" also
  needs the clone's sysevent.fs.zfs.pool_import, by NEW_GUID, among the
  new events: what shows that the capture sees events made after the
  one before (N9). Nothing in the rig shows that an event of the
  original's vdevs would reach it; that would take a fault on the
  original.
- orig_log_writes_on: with the clone imported and scrubbed, the
  original's log took writes over a 3 s interval, and the load made
  fsyncs from the tool's end to then.

The negative control, the build without the resolver, on the host,
with placeholders only, once the original is exported (the unguarded
build would otherwise open the live pool's devices):
- ctl_strace: the strace shows successful opens of the original's log,
  cache and spare, and the real line's parser (named) finds each of
  them in the control's strace (CAUGHT), as trials.sh's case A does.
  The control runs only when the original was exported (export.rc 0);
  otherwise both controls are ERROR (D6), and with no export.rc at all
  they say that the control did not run.
- ctl_probe: the probe saw bios from the control's threads on the
  original's log, cache or spare (CAUGHT).
- ctl_io (INFO): the control's reads and writes on an fd of each of the
  original's devices, from strace -y.
Each control must come out as EXPECTED says; either way round is a
finding about the rig's evidence.

A missing status, events or iostat file is ERROR, not a verdict (D4).
When the tool answered with its usage, the lines of step 2 are NA.

Exit 1 when a line is FAILED or a control differs from EXPECTED, even
beside the rig's own error; else 2 for the rig's own error (an ERROR
line, or DIR/rig-error.txt, or an exception in this judge); else 0.
"""

import os
import re
import sys

EXPECTED = {'ctl_strace': 'CAUGHT', 'ctl_probe': 'CAUGHT', 'ctl_isolation': 'CAUGHT'}
# The controls of the build without the resolver, run once the original
# is exported.
NEG_CONTROLS = ('ctl_strace', 'ctl_probe')

AUX = ('log', 'cache', 'spare')
ORIG_DEVICES = ('data', 'data-loop') + AUX
VDEV_CLASS = re.compile(r'^(ereport\.|resource\.|sysevent\.fs\.zfs\.vdev_)')
# What the run opens after its exec, inside its namespace: on every image
# of runs 47281975636 and 47288008520 exactly these (the review of #224,
# D1).
ALLOWED_OPENS = ('/config', '/dev/clone', '/dev/random', '/dev/urandom')
# Calls that make a name for a device, or a mount, or a link: none may
# succeed after the run's exec.
MAKES = re.compile(r'^(mknodat?|mount|mount_setattr|open_tree|move_mount|fsmount|fsopen|'
                   r'symlinkat?|linkat?|renameat2?|rename|pivot_root|chroot|'
                   r'name_to_handle_at|open_by_handle_at|io_uring_setup)\(.*\)\s*=\s*(-?\d+)')
EXEC = re.compile(r'^execve\("/reguid", .*\)\s*=\s*0$')
EXEC_FAILED = re.compile(r'^execve\("/reguid", .*\)\s*=\s*-1 (\w+)')
# A clone, clone3, fork or vfork that returned a tid (in the parent).
# A tid that a clone, clone3, fork or vfork returned. Inside the tool's PID
# namespace the call returns the namespace's own tid, and strace
# --pidns-translation gives the one its files are named by after it:
# `= 2 /* 31868 in strace's PID NS */`, which is the one taken.
SPAWN = re.compile(r'^(?:clone3?|v?fork)\(.*\)\s*=\s*(\d+)(?:\s*/\* (\d+) in strace\'s PID NS \*/)?$')
LOST = re.compile(r'\[LOST \d+ EVENTS\]')
FD_BLOCK = re.compile(r'<block (\d+):(\d+)>')
SECTORS = ('512', '4096')
# Lines of step 2, shown NA when the rig called the tool wrongly (S3).
STEP2 = ('premise_layout', 'premise_log_busy', 'premise_probe_sees_clone', 'premise_strace_follows',
         'launch_isolation', 'probe_lost',
         'tool_exit', 'tool_identity', 'tool_lists_empty', 'tool_resolver',
         'strace_names_original', 'strace_fd_devices', 'tool_opens', 'probe_original',
         'orig_online_after_tool', 'orig_vdev_events_tool', 'clone_import', 'clone_online',
         'clone_no_aux', 'clone_scrub_clean', 'orig_online_beside_clone',
         'orig_vdev_events_import', 'orig_log_writes_on', 'ctl_strace', 'ctl_probe')


def read(path, default=None):
    try:
        with open(path, encoding='utf-8', errors='replace') as f:
            return f.read()
    except OSError:
        return default


def read_int(path):
    text = read(path)
    if text is None:
        return None
    try:
        return int(text.strip())
    except ValueError:
        return None


def read_env(path):
    out = {}
    for line in (read(path) or '').splitlines():
        if '=' in line:
            k, v = line.split('=', 1)
            out[k.strip()] = v.strip()
    return out


def log_vdev(text):
    """(id, guid) of the one top-level vdev with is_log: 1 in `zdb -C`'s
    output, or None when there is not exactly one."""
    found = []
    top = None
    block = None
    for line in text.splitlines():
        m = re.match(r'^(\s*)children\[(\d+)\]:\s*$', line)
        if m:
            indent = len(m.group(1))
            if top is None:
                top = indent
            if indent == top:
                block = {}
                found.append(block)
                continue
        if block is None or top is None:
            continue
        m = re.match(r'^(\s*)(\w+):\s*(.*)$', line)
        if not m:
            continue
        indent = len(m.group(1))
        if indent <= top:
            block = None
            continue
        if indent == top + 4 and m.group(2) not in block:
            block[m.group(2)] = m.group(3).strip().strip("'")
    logs = [b for b in found if b.get('is_log') == '1']
    if len(logs) != 1:
        return None
    try:
        return int(logs[0]['id']), int(logs[0]['guid'])
    except (KeyError, ValueError):
        return None


def devices(path):
    """Rows of devices.tsv: (side, role, path, dev) with dev 'MAJ,MIN'
    or '-' for a path that is not a device node."""
    rows = []
    for line in (read(path) or '').splitlines():
        f = line.split('\t')
        if len(f) == 4:
            rows.append(tuple(f))
    return rows


def role_of(role):
    """The device a row names: 'log-alias' and 'log-file' are the log."""
    for suffix in ('-alias', '-file'):
        if role.endswith(suffix):
            return role[:-len(suffix)]
    return role


def strace_files(d, prefix=''):
    """{tid: text} of strace -ff's files under d whose names start with
    prefix (strace -ff -o d/PREFIX writes d/PREFIX.TID)."""
    out = {}
    try:
        names = os.listdir(d)
    except OSError:
        return out
    for n in names:
        if not n.startswith(prefix):
            continue
        m = re.match(r'^.*\.(\d+)$', n)
        if m:
            out[int(m.group(1))] = read(os.path.join(d, n), '')
    return out


def strace_forms(path):
    """The path as strace prints it: a backslash doubled (udev's \\x2f in
    the by-loop-ref names; the review of #224, S5)."""
    return {path, path.replace('\\', '\\\\')}


def named(texts, paths):
    """Lines of the strace that name one of paths, exactly: in quotes, as
    an argument, or in angle brackets, as strace -y gives an fd's path
    (<PATH>) and -yy a device's (<PATH<block M:N>>)."""
    hits = []
    forms = set()
    for p in paths:
        forms |= strace_forms(p)
    quoted = [f % p for p in forms for f in ('"%s"', '<%s>', '<%s<')]
    for tid, text in sorted(texts.items()):
        for line in text.splitlines():
            if any(q in line for q in quoted):
                hits.append('%d: %s' % (tid, line))
    return hits


OPEN = re.compile(r'^(?:openat2?|open|creat)\((?:[^,]*, )?"([^"]*)".*\)\s*=\s*(-?\d+)')


def opened(texts):
    """Paths the strace shows opened with success."""
    paths = set()
    for text in texts.values():
        for line in text.splitlines():
            m = OPEN.match(line)
            if m and int(m.group(2)) >= 0:
                paths.add(m.group(1))
    return paths


def execs(texts):
    """The tids whose file has a successful execve("/reguid"), in order."""
    return [tid for tid, text in sorted(texts.items())
            if any(EXEC.match(line) for line in text.splitlines())]


def exec_failed(texts):
    """The errno of a failed execve("/reguid") in texts, or None."""
    for _, text in sorted(texts.items()):
        for line in text.splitlines():
            m = EXEC_FAILED.match(line)
            if m:
                return m.group(1)
    return None


def unfollowed(texts):
    """(spawned, [tids], [files]): how many tids the clones, clone3s,
    forks and vforks in texts returned, those that have no file of their
    own (strace -ff did not follow them; the second look at #224, N1),
    and the files whose tid no such line returned. A whole trace has one
    of those, the process strace started."""
    got = set()
    for text in texts.values():
        got |= spawned(text)
    return (len(got), sorted(t for t in got if t not in texts),
            sorted(t for t in texts if t not in got))


def spawned(text):
    """The tids the clones, clone3s, forks and vforks of TEXT returned, as
    strace names their files (SPAWN)."""
    out = set()
    for line in text.splitlines():
        m = SPAWN.match(line)
        if m:
            out.add(int(m.group(2) or m.group(1)))
    return out


def after_exec(texts):
    """(tid, {tid: text}) of the run's strace from execve("/reguid") on:
    the rest of the file of the process that made it, and the file of
    every thread and process made from there on, and from those, at any
    depth. The launcher forks the tool as the first process of a PID
    namespace of its own and waits for it (M3.5): its own file, and its
    calls between the fork and the exec, are not the tool's. (None, {})
    unless exactly one file has such an exec that succeeded: with none
    the run was not traced, with two or more which is the tool's is not
    known (N2)."""
    tids = execs(texts)
    if len(tids) != 1:
        return None, {}
    tid = tids[0]
    lines = texts[tid].splitlines()
    i = next(i for i, line in enumerate(lines) if EXEC.match(line))
    out = {tid: '\n'.join(lines[i + 1:])}
    todo = sorted(spawned(out[tid]))
    while todo:
        t = todo.pop()
        if t in texts and t not in out:
            out[t] = texts[t]
            todo += sorted(spawned(texts[t]))
    return tid, out


def tool_opens(texts):
    """(opens {path: count}, wrong [lines]) of the run after its exec:
    every successful open, and each call that is not allowed: an open of
    another path, an open strace shows with no path, a call of MAKES
    that succeeded. An open that never returned (`= ?`: its thread
    ended in the call) is neither (N6)."""
    opens, wrong = {}, []
    for tid, text in sorted(texts.items()):
        for line in text.splitlines():
            m = MAKES.match(line)
            if m and int(m.group(2)) >= 0:
                wrong.append('%d: %s' % (tid, line))
                continue
            if not re.match(r'^(openat2?|open|creat)\(', line):
                continue
            m = OPEN.match(line)
            if m is None:
                if not re.search(r'\)\s*=\s*(?:-1 |\?\s*$)', line):
                    wrong.append('%d: %s' % (tid, line))
                continue
            if int(m.group(2)) < 0:
                continue
            opens[m.group(1)] = opens.get(m.group(1), 0) + 1
            if m.group(1) not in ALLOWED_OPENS:
                wrong.append('%d: %s' % (tid, line))
    return opens, wrong


def fd_devices(texts):
    """The block devices strace -yy shows on an fd: {'MAJ,MIN': count}."""
    out = {}
    for text in texts.values():
        for m in FD_BLOCK.finditer(text):
            k = '%s,%s' % (m.group(1), m.group(2))
            out[k] = out.get(k, 0) + 1
    return out


def layout(text):
    """(why, sector, [(device, logical sector size)], [ashift]) of
    layout.txt; why is '' when it reads."""
    if text is None:
        return 'no layout.txt', None, [], []
    sector, getss, ashift = None, [], []
    for line in text.splitlines():
        f = line.split()
        if f[:1] == ['sector'] and len(f) == 2:
            sector = f[1]
        elif f[:1] == ['getss'] and len(f) >= 3:
            getss.append((f[1], ' '.join(f[2:])))
        elif f[:1] == ['ashift'] and len(f) == 2:
            ashift.append(f[1])
    if sector not in SECTORS:
        return 'layout.txt names no sector size of %s' % ' or '.join(SECTORS), sector, getss, ashift
    if len(getss) < 6 or not ashift:
        return ('layout.txt has %d devices and %d ashifts: the rig wrote six devices and the pool\'s'
                % (len(getss), len(ashift))), sector, getss, ashift
    return '', sector, getss, ashift


# The capability sets the probe prints, each of which must be empty
# (design §5.4: "with no capability"; #232's review, B2).
CAP_SETS = ('CapBnd', 'CapPrm', 'CapEff', 'CapInh', 'CapAmb')
# The descriptors the launcher lets through (its allow-list): 0, 1 and
# 2, each a pipe or the null device.
FDS_ALLOWED = {0, 1, 2}
FD_KINDS = ('pipe', 'chr:1:3')
# What ctl_isolation, the probe on the host without the launcher, must be
# caught on: each item the launcher makes and the host does not have. Each
# capability set is an item of its own; the rig runs that probe with a
# capability in the inheritable and ambient sets, which root on the host
# does not otherwise hold (#232's second look).
CTL_ISOLATION = CAP_SETS + ('env', 'fds', 'gid', 'ipc', 'netifs', 'nnp', 'opens', 'pdeathsig', 'pid', 'root', 'uid')


def probe(text, ids):
    """(why [the rig's], bad [(item, what) of the launcher's], seen) of
    the probe's lines, with IDS the tool's (uid, gid): why when a line is
    missing or a call failed inside it. Each item whose line was read is
    judged even where why is not empty, so that a leak a line shows is not
    hidden by another line that is missing (#232's second look). The
    items: root (nodev and nosuid), each of CAP_SETS (empty), nnp (no_new_privs 1), opens (no
    host path), pid (1, its parent outside: 0), uid and gid (the tool's,
    real, effective and saved), groups (none), fds (FDS_ALLOWED, each of
    FD_KINDS), env (empty), pdeathsig (SIGKILL, 9), netifs (lo alone,
    down), ipc (the rig's System V queue on the host not seen)."""
    why, bad = [], []
    got = {}
    opened, fds, sets = [], {}, {}
    for line in (text or '').splitlines():
        f = line.split()
        if not f:
            continue
        k = f[0].rstrip(':')
        if len(f) >= 2 and f[1].rstrip(':') == 'failed':
            why.append('the probe: ' + ' '.join(f))
        elif k in CAP_SETS and len(f) == 2:
            try:
                sets[k] = int(f[1], 16)
            except ValueError:
                why.append('the probe: %s' % line.strip())
        elif k == 'root' and len(f) == 2:
            got['root'] = f[1].split(',')
        elif k == 'NoNewPrivs' and len(f) == 2:
            got['nnp'] = f[1]
        elif k == 'opened' and len(f) == 2:
            opened.append(f[1])
        elif k == 'fd' and len(f) == 3 and f[1].isdigit():
            fds[int(f[1])] = f[2]
        elif k in ('opens', 'fds', 'env', 'groups', 'pdeathsig') and len(f) == 2 and f[1].lstrip('-').isdigit():
            got[k] = int(f[1])
        elif k == 'pid' and len(f) == 4 and f[2] == 'ppid':
            got['pid'] = (f[1], f[3])
        elif k in ('uid', 'gid') and len(f) == 4:
            got[k] = tuple(f[1:])
        elif k == 'netifs' and len(f) == 2:
            got['netifs'] = f[1].split(',')
        elif k == 'ipc_queue' and len(f) == 2 and f[1] in ('present', 'absent'):
            got['ipc_queue'] = f[1]
    for k in ('root', 'nnp', 'opens', 'pid', 'uid', 'gid', 'groups', 'fds', 'env', 'pdeathsig', 'netifs',
              'ipc_queue'):
        if k not in got:
            why.append('no %s line' % k)
    missing = [k for k in CAP_SETS if k not in sets]
    if missing:
        why.append('no %s line' % ' '.join(missing))
    if 'fds' in got and got['fds'] != len(fds):
        why.append('fds %d with %d fd lines' % (got['fds'], len(fds)))
    for flag in ('nodev', 'nosuid'):
        if 'root' in got and flag not in got['root']:
            bad.append(('root', 'root %s, without %s' % (','.join(got['root']), flag)))
    for k in CAP_SETS:
        if sets.get(k):
            bad.append((k, '%s %016x: capabilities held' % (k, sets[k])))
    if 'nnp' in got and got['nnp'] != '1':
        bad.append(('nnp', 'no_new_privs %s' % got['nnp']))
    if got.get('opens') or opened:
        bad.append(('opens', '%d host paths opened inside: %s' % (max(got.get('opens', 0), len(opened)),
                                                                 ' '.join(opened))))
    if 'pid' in got and got['pid'] != ('1', '0'):
        bad.append(('pid', 'pid %s ppid %s, not 1 and 0: not the first process of a PID namespace of its own'
                    % got['pid']))
    for k, want in (('uid', ids[0]), ('gid', ids[1])):
        if k in got and got[k] != (str(want),) * 3:
            bad.append((k, '%s %s, not %s three times' % (k, ' '.join(got[k]), want)))
    if got.get('groups'):
        bad.append(('groups', '%d supplementary groups' % got['groups']))
    odd = ['%d %s' % (n, t) for n, t in sorted(fds.items()) if n not in FDS_ALLOWED or t not in FD_KINDS]
    # A descriptor line that names one outside the allow-list is a leak
    # whatever else is missing; one of 0, 1 or 2 not named is one only where
    # every fd line the count says was read.
    if odd or (got.get('fds') == len(fds) and set(fds) != FDS_ALLOWED):
        bad.append(('fds', 'descriptors %s, want 0 1 2, each a pipe or the null device'
                    % (', '.join('%d %s' % kv for kv in sorted(fds.items())) or 'none')))
    if got.get('env'):
        bad.append(('env', '%d environment strings' % got['env']))
    if 'pdeathsig' in got and got['pdeathsig'] != 9:
        bad.append(('pdeathsig', 'death signal %d, not SIGKILL' % got['pdeathsig']))
    if 'netifs' in got and got['netifs'] != ['lo:down']:
        bad.append(('netifs', 'network devices %s, not lo alone and down' % ','.join(got['netifs'])))
    if got.get('ipc_queue') == 'present':
        bad.append(('ipc', 'the host\'s System V queue seen: not an IPC namespace of its own'))
    if why:
        return why, bad, ''
    return why, bad, ('root %s; %s empty; no_new_privs 1; no host path opens; pid 1 ppid 0; uid and gid %d:%d, '
                      'no groups; fds %s; no environment; death signal 9; lo down alone; the host\'s queue unseen'
                      % (','.join(got['root']), ' '.join(CAP_SETS), ids[0], ids[1],
                         ' '.join('%d %s' % kv for kv in sorted(fds.items()))))


def tool_ids(text):
    """(uid, gid) of tool-ids.txt (UID:GID, as the rig gave the launcher),
    or None."""
    m = re.match(r'^(\d+):(\d+)\s*$', text or '')
    return (int(m.group(1)), int(m.group(2))) if m else None


FTRACE = re.compile(r'^\s*(.*)-(\d+)\s+(?:\(\s*[\d-]+\)\s+)?\[\d+\]\s.*?\s'
                    r'(block_\w+): (\d+),(\d+) ')


def bios(path):
    """[(tid, comm, event, 'MAJ,MIN')] of the trace."""
    out = []
    for line in (read(path) or '').splitlines():
        m = FTRACE.match(line)
        if m:
            out.append((int(m.group(2)), m.group(1).strip(), m.group(3),
                        '%s,%s' % (m.group(4), m.group(5))))
    return out


# The lines reguid-rig.sh's zev keeps of `zpool events -v` at most.
EVENTS_BOUND = 200000


# What `zpool events` prints, unindented, when its reader missed events.
DROPPED = re.compile(r'^dropped (\d+) events?\s*$')


def dropped(text):
    """The "dropped N events" notices of `zpool events`."""
    return [l.strip() for l in (text or '').splitlines() if DROPPED.match(l)]


def events(text):
    """Records of `zpool events -v`: [{'class', 'eid', 'pool_guid',
    'pool'}]. A "dropped N events" notice is not a record. A last line
    with no newline was cut by the capture's limit and is not read: a cut
    `eid = 0x121` would read as 0x12."""
    recs = []
    cur = None
    lines = (text or '').splitlines()
    if text and not text.endswith('\n'):
        lines = lines[:-1]
    for line in lines:
        if not line.strip():
            continue
        if not line[0].isspace():
            if line.startswith('TIME'):
                continue
            if DROPPED.match(line):
                cur = None
                continue
            cur = {'class': line.split()[-1]}
            recs.append(cur)
            continue
        if cur is None:
            continue
        m = re.match(r'^\s+(\w+) = (.*)$', line)
        if not m:
            continue
        k, v = m.group(1), m.group(2).strip()
        if k in ('eid', 'pool_guid') and k not in cur:
            try:
                cur[k] = int(v, 0)
            except ValueError:
                pass
        elif k == 'pool' and k not in cur:
            cur[k] = v.strip('"')
    return recs


def window(before, after, known=()):
    """(new records, [why the window is not known whole]) from capture
    `before` to capture `after`, by the queue's order: the records of
    `after` after the last record of `before`. The queue gains records
    at its head and loses them at its tail, so `after`'s records up to
    that one must be the end of `before`, and none after it may be one
    of `before`'s; such a record is named in why and is not new (Codex
    on 6539825). Nor may any record of `after` be one that `known` held
    and `before` no longer does: it had left the queue's tail, and its
    return is named in why and is not new either (Codex on be20df6). An
    eid above the lowest of the two captures and below their highest
    that neither they nor `known` (the eids of captures read before
    `before`) hold is an event lost or not yet queued.
    Where `after` lacks `before`'s last record, its records that
    `before` lacks are returned, and why says so: `before` held the
    whole queue when it was read, so each of them was queued after
    that. A record without an eid is not among them: nothing else shows
    it new."""
    b, a = events(before), events(after)
    b_eids = [e.get('eid') for e in b]
    a_eids = [e.get('eid') for e in a]
    why = []
    # Eids an earlier capture held and `before` no longer holds: they left
    # the queue's tail, and none of them can be queued again.
    left = {x for x in known if x is not None} - set(b_eids)
    back = sorted({x for x in a_eids if x in left})
    if back:
        why.append('records that a capture before the earlier one held, and the earlier one no longer did, '
                   'again: %s' % ', '.join('%#x' % x for x in back[:3]))
    last = b_eids[-1] if b_eids else None
    if last is None or last not in a_eids:
        # Here the eid alone shows a record new: one without it (a capture
        # cut inside a record) is not counted (Codex on 4bdcf24).
        new = [e for e in a if e.get('eid') is not None and e.get('eid') not in b_eids
               and e.get('eid') not in left]
        why.append('lacks the earlier capture\'s last eid %s' % ('(none)' if last is None else '%#x' % last))
    else:
        i = a_eids.index(last)
        kept = a_eids[:i + 1]
        if kept != b_eids[len(b_eids) - len(kept):]:
            why.append('its records up to eid %#x are not the end of the earlier capture' % last)
        new = [e for e in a[i + 1:] if e.get('eid') not in b_eids and e.get('eid') not in left]
        again = sorted({e.get('eid') for e in a[i + 1:] if e.get('eid') in b_eids})
        if again:
            why.append('records of the earlier capture after its last: %s' % ', '.join('%#x' % x for x in again[:3]))
    here = {x for x in b_eids + a_eids if x is not None}
    # An eid that an earlier capture held was queued; it is not lost in
    # this window, though it left the queue's tail (Codex on 6539825).
    seen = sorted(here | {x for x in known if x is not None})
    lo = min(here) if here else None
    gaps = ['%#x after %#x' % (y, x) for x, y in zip(seen, seen[1:])
            if y != x + 1 and lo is not None and y > lo]
    if gaps:
        why.append('eids not consecutive over both captures%s: %s'
                   % (' and the earlier ones' if known else '', ', '.join(gaps[:3])))
    return new, why


def new_vdev_events(before, after, pool_guid):
    """The new events of the window (see window) that concern the pool
    and are of a vdev's classes."""
    return [e for e in window(before, after)[0]
            if e.get('pool_guid') == pool_guid and VDEV_CLASS.match(e['class'])]


def not_whole(text):
    """Why the records of a capture are not every event of the queue it
    read, or '': a "dropped" notice, a record without an eid, an eid
    read twice (the second look at #224, P2). Gaps in the eids are
    judged over two captures (window): an eid can be taken before a
    larger one and queued after it (Codex and Astra on #228). A last line
    with no newline, which events() does not read, is a capture cut in a
    record (Codex on eb8da86)."""
    why = dropped(text)[:1]
    if text and not text.endswith('\n'):
        why.append('an unfinished last line')
    eids = [e.get('eid') for e in events(text)]
    if None in eids:
        why.append('a record without an eid')
    else:
        twice = sorted({e for e in eids if eids.count(e) > 1})
        if twice:
            why.append('eids read twice: %s' % ', '.join('%#x' % e for e in twice[:3]))
    return '; '.join(why)


def status(text):
    """(state, rows, sections, errors line, scan line) of `zpool status`."""
    state = None
    rows = []
    sections = []
    errors = None
    scan = None
    in_config = False
    for line in (text or '').splitlines():
        s = line.strip()
        if s.startswith('state:'):
            state = s.split(':', 1)[1].strip()
        elif s.startswith('scan:'):
            scan = s.split(':', 1)[1].strip()
        elif s.startswith('config:'):
            in_config = True
        elif s.startswith('errors:'):
            errors = s.split(':', 1)[1].strip()
            in_config = False
        elif in_config and s:
            f = s.split()
            if f[0] == 'NAME':
                continue
            if len(f) == 1:
                sections.append(f[0])
            else:
                rows.append(f)
    return state, rows, sections, errors, scan


def healthy(text):
    """'' when the pool and every device are well, else why not."""
    if not text:
        return 'no status'
    state, rows, _, errors, _ = status(text)
    why = []
    if state != 'ONLINE':
        why.append('state %s' % state)
    for f in rows:
        if f[1] not in ('ONLINE', 'AVAIL'):
            why.append('%s %s' % (f[0], f[1]))
        elif len(f) >= 5 and f[2:5] != ['0', '0', '0']:
            why.append('%s errors %s' % (f[0], '/'.join(f[2:5])))
    if errors != 'No known data errors':
        why.append('errors: %s' % errors)
    return '; '.join(why)


def iostat_wops(text, path):
    """Write operations a second of the row named path in `zpool iostat
    -Hpv -P -y POOL 3 1`."""
    for line in (text or '').splitlines():
        f = line.split('\t')
        if len(f) >= 7 and f[0].strip() == path:
            try:
                return float(f[4])
            except ValueError:
                return None
    return None


IO = re.compile(r'^(p?(?:read|write)v?2?|p(?:read|write)64)\((\d+)<([^<>]*)(?:<[^<>]*>)?>')


def fd_io(texts, paths):
    """{path: [reads, writes]} of the calls strace -y shows on an fd
    whose path is one of paths."""
    out = {}
    for text in texts.values():
        for line in text.splitlines():
            m = IO.match(line)
            if m and m.group(3) in paths:
                rw = out.setdefault(m.group(3), [0, 0])
                rw[1 if 'write' in m.group(1) else 0] += 1
    return out


def tool_lines(text):
    """The tool's tab-separated lines (STEP, VERDICT, fields): step ->
    (verdict, {key: value}) for its last line of that step, and
    'resolver#all' -> the paths of every `resolver refused PATH` line."""
    out = {'resolver#all': []}
    for line in text.splitlines():
        f = line.rstrip('\n').split('\t')
        if len(f) < 2:
            continue
        if f[0] == 'resolver' and f[1] == 'refused' and len(f) >= 3:
            out['resolver#all'].append(f[2])
            continue
        kv = {}
        for x in f[2:]:
            k, sep, v = x.partition('=')
            if sep:
                kv[k] = v
        out[f[0]] = (f[1], kv)
    return out


class Judge:
    def __init__(self, d):
        self.d = d
        self.lines = []

    def p(self, *parts):
        return os.path.join(self.d, *parts)

    def add(self, key, verdict, detail=''):
        self.lines.append((key, verdict, detail))

    def pin(self, key, ok, detail=''):
        self.add(key, 'ok' if ok else 'FAILED', detail)

    def run(self):
        err = read(self.p('rig-error.txt'))
        if err is not None:
            self.add('rig_error', 'ERROR', err.strip())

        rc = read_int(self.p('trials.rc'))
        if rc is None:
            self.add('trials_exit', 'ERROR', 'trials.sh did not run')
        else:
            self.pin('trials_exit', rc == 0, 'exit %d' % rc)

        # A tool that answered with its usage was called with arguments it
        # does not take: the rig's own error, and nothing of step 2 ran as
        # meant, so no line of it is judged.
        wrong = []
        for name in ('config.txt', 'run.txt', 'neg-config.txt', 'neg-run.txt'):
            first = next((l for l in (read(self.p(name)) or '').splitlines()
                          if l.strip()), '')
            if first.startswith('usage:'):
                wrong.append('%s: %s' % (name, first.strip()))
        if wrong:
            self.add('tool_args', 'ERROR', 'the rig called the tool with '
                     'arguments it does not take; ' + '; '.join(wrong))
            for k in STEP2:
                self.add(k, 'NA', 'not judged: the rig\'s error above')
            return

        ids = read_env(self.p('ids.env'))
        devs = devices(self.p('devices.tsv'))
        try:
            pool_guid = int(ids['pool_guid'])
            new_guid = int(ids['new_guid'])
        except (KeyError, ValueError):
            self.add('ids', 'ERROR', 'ids.env lacks pool_guid or new_guid')
            return
        orig_paths = [r[2] for r in devs if r[0] == 'orig']
        orig_devs = {r[3]: role_of(r[1]) for r in devs
                     if r[0] == 'orig' and r[3] != '-'}
        clone_devs = {r[3] for r in devs if r[0] == 'clone' and r[3] != '-'}
        log_path = next((r[2] for r in devs if r[0] == 'orig' and r[1] == 'log'), None)
        if not orig_paths or not clone_devs or log_path is None \
                or set(orig_devs.values()) != set(ORIG_DEVICES):
            self.add('devices', 'ERROR', 'devices.tsv does not name the '
                     'original\'s five devices, the log and the clone')
            return

        # The premises.
        self.layout()
        w0 = iostat_wops(read(self.p('iostat-0.txt')), log_path)
        l0 = read_int(self.p('load-0.txt'))
        if w0 is None or l0 is None:
            self.add('premise_log_busy', 'ERROR', 'no iostat or load count before the copy')
        else:
            self.add('premise_log_busy', 'ok' if w0 > 0 and l0 > 0 else 'ERROR',
                     'log %g write ops/s over 3 s, fsyncs %d' % (w0, l0))
        config_texts = strace_files(self.p('strace'), 'config.')
        run_texts = strace_files(self.p('strace'), 'run.')
        texts = dict(config_texts)
        texts.update(run_texts)
        exec_tid, tool = after_exec(run_texts)
        traced = exec_tid is not None
        n_exec = len(execs(run_texts))
        failed_errno = exec_failed(run_texts)
        if n_exec > 1:
            untraced = ('not judged: %d files of the run\'s strace have execve("/reguid") = 0 '
                        '(%s): which is the tool\'s is not known'
                        % (n_exec, ' '.join(map(str, execs(run_texts)))))
        elif failed_errno is not None:
            untraced = ('not judged: the exec of /reguid failed: %s (%d files): the tool '
                        'did not run' % (failed_errno, len(run_texts)))
        else:
            untraced = ('not judged: no execve("/reguid") = 0 in the run\'s strace '
                        '(%d files): the run was not traced' % len(run_texts))
        tids = set(texts)
        trace = bios(self.p('ftrace.txt'))
        lost = [l for l in (read(self.p('ftrace.txt')) or '').splitlines() if LOST.search(l)]
        mine = [b for b in trace if b[0] in tids and b[2] == 'block_bio_queue']
        on_clone = sum(1 for b in trace if b[0] in set(run_texts)
                       and b[2] == 'block_bio_queue' and b[3] in clone_devs)
        if not traced:
            self.add('premise_probe_sees_clone', 'ERROR', untraced)
        else:
            self.add('premise_probe_sees_clone', 'ok' if on_clone else 'ERROR',
                     '%d bios of the run\'s on the clone, from %d threads; %d trace lines'
                     % (on_clone, len(run_texts), len(trace)))
        if not traced:
            self.add('premise_strace_follows', 'ERROR', untraced)
        else:
            spawned, missing, unmade = unfollowed(run_texts)
            said = '%d tids spawned, %d with no file of their own' % (spawned, len(missing)) \
                + (': ' + ' '.join(map(str, missing[:5])) if missing else '')
            if len(unmade) != 1:
                said += ('; %d files that no clone or fork read made, not 1 (the first)'
                         % len(unmade) + (': ' + ' '.join(map(str, unmade[:5])) if unmade else ''))
            self.add('premise_strace_follows', 'ERROR' if missing or len(unmade) != 1 else 'ok', said)
        self.add('probe_lost', 'ERROR' if lost else 'ok',
                 '; '.join(lost[:3]) if lost else 'no lost events')
        self.isolation()
        self.launcher_tests()

        # The tool, alone.
        crc = read_int(self.p('config.rc'))
        rrc = read_int(self.p('run.rc'))
        if crc is None or rrc is None:
            self.add('tool_exit', 'ERROR', 'the tool did not run')
        elif not traced:
            self.add('tool_exit', 'ERROR', untraced + ' (config %d, run %d)' % (crc, rrc))
        else:
            self.pin('tool_exit', crc == 0 and rrc == 0,
                     'config %d, run %d' % (crc, rrc))
        if not traced:
            for k in ('tool_identity', 'tool_lists_empty', 'tool_resolver'):
                self.add(k, 'ERROR', untraced)
        elif rrc is not None:
            self.tool_said(devs)
        hits = named(texts, orig_paths)
        if not traced:
            for k in ('strace_names_original', 'strace_fd_devices', 'tool_opens'):
                self.add(k, 'ERROR', untraced)
        else:
            self.pin('strace_names_original', not hits,
                     '%d calls in %d threads' % (len(hits), len(texts)) +
                     (': ' + ' | '.join(hits[:3]) if hits else ''))
            self.fd_devices(texts, orig_devs, clone_devs)
            opens, wrong = tool_opens(tool)
            self.pin('tool_opens', not wrong,
                     ' '.join('%s %d' % kv for kv in sorted(opens.items())) +
                     ('; not allowed: ' + ' | '.join(wrong[:3]) if wrong else ''))
        self.add('opened', 'INFO', ' '.join(sorted(opened(texts))) or 'none')
        on_orig = {}
        for b in mine:
            if b[3] in orig_devs:
                on_orig[orig_devs[b[3]]] = on_orig.get(orig_devs[b[3]], 0) + 1
        if not traced:
            self.add('probe_original', 'ERROR', untraced)
        elif lost:
            self.add('probe_original', 'ERROR', 'the trace lost events: a bio may be missing')
        elif trace:
            self.pin('probe_original', not on_orig,
                     ', '.join('%s %d' % kv for kv in sorted(on_orig.items()))
                     or 'no bio of the tool\'s on the original\'s devices')
        else:
            self.add('probe_original', 'ERROR', 'no block trace')
        self.healthy('orig_online_after_tool', 'status-orig-1.txt')
        self.events('orig_vdev_events_tool', 'events-0.txt', 'events-1.txt', pool_guid)

        # The kernel's import beside the original.
        irc = read_int(self.p('import.rc'))
        cg = read_int(self.p('clone-guid.txt'))
        if irc is None:
            self.add('clone_import', 'ERROR', 'the import did not run')
        else:
            self.pin('clone_import', irc == 0 and cg == new_guid,
                     'exit %d, guid %s (want %d)' % (irc, cg, new_guid))
        st = read(self.p('status-clone-import.txt'))
        if st is None:
            self.add('clone_online', 'ERROR', 'no status of the clone')
        else:
            state, _, sections, _, _ = status(st)
            self.pin('clone_online', state == 'ONLINE', 'state %s' % state)
            aux = [s for s in sections if s in ('logs', 'cache', 'spares')]
            self.pin('clone_no_aux', not aux, ' '.join(aux) or 'no log, cache or spare')
        sc = read(self.p('status-clone-scrub.txt'))
        if sc is None:
            self.add('clone_scrub_clean', 'ERROR', 'no status after the scrub')
        else:
            _, _, _, errors, scan = status(sc)
            ok = bool(scan) and scan.startswith('scrub repaired 0B') \
                and ' with 0 errors' in scan and errors == 'No known data errors' \
                and not healthy(sc)
            self.pin('clone_scrub_clean', ok, '%s; errors: %s' % (scan, errors))
        self.healthy('orig_online_beside_clone', 'status-orig-2.txt')
        self.events('orig_vdev_events_import', 'events-1.txt', 'events-2.txt', pool_guid,
                    import_guid=new_guid, earlier=('events-0.txt',))
        w1 = iostat_wops(read(self.p('iostat-1.txt')), log_path)
        w2 = iostat_wops(read(self.p('iostat-2.txt')), log_path)
        l1 = read_int(self.p('load-1.txt'))
        l2 = read_int(self.p('load-2.txt'))
        if None in (w2, l1, l2):
            self.add('orig_log_writes_on', 'ERROR', 'no iostat or load count')
        else:
            self.pin('orig_log_writes_on', w2 > 0 and l2 > l1,
                     'log %g write ops/s over 3 s (after the tool: %s), fsyncs %d -> %d'
                     % (w2, '-' if w1 is None else '%g' % w1, l1, l2))
        sus = read(self.p('suspend-ms.txt'))
        if sus is not None:
            self.add('copy_suspended_ms', 'INFO', sus.strip())

        self.control(orig_devs, devs)

    def healthy(self, key, name):
        # lim's status beside it, where the rig kept it: 124 is a status
        # that did not return within its limit, which is what a suspended
        # pool does (the second look at #224, N8).
        if read_int(self.p(name + '.rc')) == 124:
            self.pin(key, False, 'zpool status did not return within its limit (lim '
                     'abandoned it, 124): a suspended original (%s)' % name)
            return
        text = read(self.p(name))
        if not text:
            self.add(key, 'ERROR', 'no status (%s)' % name)
            return
        why = healthy(text)
        self.pin(key, not why, why or 'ONLINE, no errors')

    def layout(self):
        """premise_layout: every loop of the asked sector size, ashift 12
        on 4096-byte sectors (S5)."""
        why, sector, getss, ashift = layout(read(self.p('layout.txt')))
        if why:
            self.add('premise_layout', 'ERROR', why)
            return
        bad = ['%s %s' % (d, v) for d, v in getss if v != sector]
        if bad:
            why = 'a loop not of %s-byte sectors: %s' % (sector, ', '.join(bad))
        elif sector == '4096' and any(a != '12' for a in ashift):
            why = 'ashift %s on 4096-byte sectors, not 12' % ' '.join(ashift)
        self.add('premise_layout', 'ERROR' if why else 'ok', why or '%s-byte sectors on %d devices, ashift %s'
                 % (sector, len(getss), ' '.join(ashift)))

    def launcher_tests(self):
        """launcher_tests: the launcher's own tests as root
        (in_namespace.rs, run by the workflow): every ignored test of the
        file passed. A run that ended non-zero after its tests began
        (`running N tests`) with no result line is FAILED, as the control
        rig reads its kernel tests (#232's third look): exit 124, timeout(1)
        ended a test that hung; any other, the test binary died (a signal,
        a panic that aborted)."""
        rc = read_int(self.p('launcher-tests.rc'))
        want = read_int(self.p('launcher-tests.count'))
        text = read(self.p('launcher-tests.txt'))
        if rc is None or want is None or text is None or want < 1:
            self.add('launcher_tests', 'ERROR', 'the launcher\'s tests did not run (launcher-tests.rc, .count, .txt)')
            return
        results = re.findall(r'^test result: (ok|FAILED)\. (\d+) passed; (\d+) failed;', text, re.M)
        failed = re.findall(r'^test (\S+) \.\.\. FAILED$', text, re.M)
        if not results and rc != 0 and re.search(r'^running \d+ tests?$', text, re.M):
            # The tests began and the binary did not end them: a verdict on
            # the launcher, as control-rig.sh reads its kernel tests.
            how = ('a test had not ended when the workflow\'s 900 s limit (the build\'s time and the tests\') '
                   'ran out (exit 124)' if rc == 124 else
                   'the test binary ended %d after its tests began, with no result line' % rc)
            self.add('launcher_tests', 'FAILED', '%s: %s' % (how, ' '.join(text.split()[-30:])))
            return
        if len(results) != 1:
            self.add('launcher_tests', 'ERROR', 'ended %d with %d result lines: %s'
                     % (rc, len(results), ' '.join(text.split()[-30:])))
            return
        word, passed, nfail = results[0][0], int(results[0][1]), int(results[0][2])
        said = '%d of the file\'s %d passed, %d failed%s' % (passed, want, nfail,
                                                             ': ' + ' '.join(failed) if failed else '')
        if word == 'ok' and rc == 0 and passed == want and nfail == 0:
            self.add('launcher_tests', 'ok', said)
        elif word == 'FAILED' or nfail or passed < want:
            self.add('launcher_tests', 'FAILED', said + ' (exit %d)' % rc)
        else:
            self.add('launcher_tests', 'ERROR', said + ' (exit %d)' % rc)

    def isolation(self):
        """launch_isolation: the probe's lines through the launcher;
        ctl_isolation: the same probe on the host, without the launcher,
        must be caught on each item of CTL_ISOLATION."""
        ids = tool_ids(read(self.p('tool-ids.txt')))
        if ids is None:
            for k in ('launch_isolation', 'ctl_isolation'):
                self.add(k, 'ERROR', 'no tool-ids.txt of UID:GID: the tool\'s ids are not known')
            return
        rc = read_int(self.p('probe.rc'))
        text = read(self.p('probe.txt'))
        if rc is None or text is None:
            self.add('launch_isolation', 'ERROR', 'the probe did not run (no probe.rc or probe.txt)')
        else:
            why, bad, seen = probe(text, ids)
            if rc != 0:
                why.append('the probe through the launcher ended %d: %s' % (rc, ' '.join(text.split())[:200]))
            if bad:
                # A leak a line shows is a verdict, whatever else is missing.
                also = ' (and the rig\'s: %s)' % '; '.join(why) if why else ''
                self.pin('launch_isolation', False, '; '.join(m for _k, m in bad) + also)
            elif why:
                self.add('launch_isolation', 'ERROR', '; '.join(why))
            else:
                self.pin('launch_isolation', not bad, '; '.join(m for _k, m in bad) or seen)
        rc = read_int(self.p('neg-probe.rc'))
        text = read(self.p('neg-probe.txt'))
        if rc is None or text is None:
            self.add('ctl_isolation', 'ERROR', 'the probe without the launcher did not run (no neg-probe.rc '
                     'or neg-probe.txt)')
            return
        why, bad, _seen = probe(text, ids)
        if rc != 0:
            why.append('the probe without the launcher ended %d: %s' % (rc, ' '.join(text.split())[:200]))
        if why:
            self.add('ctl_isolation', 'ERROR', '; '.join(why))
            return
        caught = sorted({k for k, _m in bad})
        missed = [k for k in CTL_ISOLATION if k not in caught]
        self.verdict('ctl_isolation', not missed, 'caught on %s%s' % (
            ' '.join(caught) or 'nothing', '; not on %s' % ' '.join(missed) if missed else ''))

    def fd_devices(self, texts, orig_devs, clone_devs):
        got = fd_devices(texts)
        bad = {k: v for k, v in got.items() if k in orig_devs}
        others = {k: v for k, v in got.items() if k not in orig_devs and k not in clone_devs}
        detail = ', '.join('%s %s %d' % (orig_devs.get(k, 'clone' if k in clone_devs else 'other'),
                                         k, v) for k, v in sorted(got.items())) or 'none'
        if bad or others:
            self.pin('strace_fd_devices', False, detail)
        elif not any(k in clone_devs for k in got):
            self.add('strace_fd_devices', 'ERROR', 'no fd of the clone\'s in the strace: '
                     'strace -yy named no block device, so the line shows nothing')
        else:
            self.pin('strace_fd_devices', True, detail)

    def tool_said(self, devs):
        """The production run's own lines (run.txt): the device number it
        checked, the lists it left, the paths its resolver refused."""
        orig_paths = [r[2] for r in devs if r[0] == 'orig']
        said = tool_lines(read(self.p('run.txt')) or '')
        want = None
        for line in (read(self.p('clone-devno.txt')) or '').splitlines():
            f = line.split()
            if len(f) >= 3 and f[0] == 'clone':
                want = f[2]
        if want is None:
            self.add('tool_identity', 'ERROR', 'clone-devno.txt does not give '
                     'the clone\'s device number')
        else:
            got = said.get('identity')
            dev = got[1].get('device') if got else None
            self.pin('tool_identity', bool(got) and got[0] == 'ok' and dev == want,
                     'device %s (want %s)' % (dev, want) if got
                     else 'no identity line')
        got = said.get('lists')
        if got is None:
            self.pin('tool_lists_empty', False, 'no lists line')
        else:
            counts = {k: got[1].get(k) for k in AUX}
            self.pin('tool_lists_empty', got[0] == 'ok' and
                     all(v == '0' for v in counts.values()),
                     ' '.join('%s=%s' % kv for kv in sorted(counts.items())))
        refused = said.get('resolver#all', [])
        ours = [r for r in refused if r in orig_paths]
        others = [r for r in refused if r not in orig_paths]
        missing = [role for role in AUX
                   if not any(r[0] == 'orig' and r[1] == role and r[2] in refused for r in devs)]
        self.pin('tool_resolver', not missing and not others,
                 '%d refused, %d of them the original\'s: %s' %
                 (len(refused), len(ours), ' '.join(refused) or 'none') +
                 ('; never refused: ' + ' '.join(missing) if missing else '') +
                 ('; not the original\'s: ' + ' '.join(others) if others else ''))

    def capture(self, fn):
        """events-N.txt -> (text, cut, why). (None, None, why) where it
        was not captured, `zpool events` failed or the text has no
        header: no evidence of anything. (text, cut, None) where it was
        cut, by lim (124), by head (141) or at the rig's bound: evidence
        of the events it holds, not of none (Codex on #224, P2; the
        second look, D8). (text, None, None) where it ended 0 whole."""
        text = read(self.p(fn))
        rc = read_int(self.p(fn + '.rc'))
        if text is None or rc is None:
            return None, None, '%s: not captured' % fn
        if rc not in (0, 124, 141):
            return None, None, '%s: zpool events ended %d: %s' % (
                fn, rc, ' '.join(text.split())[:200])
        lines = text.splitlines()
        if not lines or not lines[0].startswith('TIME'):
            return None, None, '%s: no header line (ended %d): %s' % (
                fn, rc, ' '.join(text.split())[:200])
        if rc == 124:
            return text, '%s: zpool events ended 124: lim abandoned it, the capture is cut' % fn, None
        if rc == 141:
            return text, '%s: zpool events ended 141: head cut it at the rig\'s bound' % fn, None
        if len(lines) >= EVENTS_BOUND:
            return text, '%s: %d lines, the rig\'s bound: the capture is cut' % (fn, len(lines)), None
        return text, None, None

    def events(self, key, before, after, pool_guid, import_guid=None, earlier=()):
        """The original's new vdev events from capture before to capture
        after (D8, N9): see the docstring's orig_vdev_events_*. The eids
        of the captures named in earlier were queued: none of them is a
        gap of this window."""
        b, b_cut, why_b = self.capture(before)
        a, a_cut, why_a = self.capture(after)
        if b is None or b_cut:
            self.add(key, 'ERROR', why_b or b_cut)
            return
        b_recs = events(b)
        bad = not_whole(b) or ('' if b_recs else 'no event')
        if bad:
            self.add(key, 'ERROR', '%s is not whole: %s' % (before, bad))
            return
        if a is None:
            self.add(key, 'ERROR', why_a)
            return
        known = set()
        for fn in earlier:
            text = self.capture(fn)[0]
            known |= {e.get('eid') for e in events(text)} if text is not None else set()
        fresh, gone = window(b, a, known)
        new = [e for e in fresh if e.get('pool_guid') == pool_guid and VDEV_CLASS.match(e['class'])]
        a_recs = events(a)
        why = [a_cut] if a_cut else []
        bad = not_whole(a)
        if bad:
            why.append('%s is not whole: %s' % (after, bad))
        why += ['%s %s' % (after, w) for w in gone]
        if new:
            self.pin(key, False, ' '.join(e['class'] for e in new[:5]) +
                     ' (%d new of the original\'s)' % len(new) +
                     ('; read from a capture that %s' % '; '.join(why) if why else ''))
            return
        if import_guid is not None and not any(
                e['class'] == 'sysevent.fs.zfs.pool_import' and e.get('pool_guid') == import_guid
                for e in fresh):
            why.append('%s has no new pool_import of the clone (pool_guid %#x)'
                       % (after, import_guid))
        if why:
            self.add(key, 'ERROR', 'no evidence of none: ' + '; '.join(why))
            return
        self.pin(key, True, 'none (%d new events, eids %#x to %#x)'
                 % (len(fresh), min(e['eid'] for e in a_recs), max(e['eid'] for e in a_recs)))

    def control(self, orig_devs, devs):
        rc = read_int(self.p('neg-run.rc'))
        erc = read_int(self.p('export.rc'))
        if erc is None:
            for k in NEG_CONTROLS:
                self.add(k, 'ERROR', 'the control did not run (no export.rc: the rig '
                         'stopped before it)')
            return
        if erc != 0:
            for k in NEG_CONTROLS:
                self.add(k, 'ERROR', 'the original was not exported (export %s): the control '
                         'would open the live pool\'s devices and was not run' % erc)
            return
        if rc is None:
            for k in NEG_CONTROLS:
                self.add(k, 'ERROR', 'the control did not run')
            return
        self.add('ctl_exit', 'INFO', 'export %s, config %s, run %d' % (
            read_int(self.p('export.rc')), read_int(self.p('neg-config.rc')), rc))
        texts = strace_files(self.p('neg-strace'))
        got = opened(texts)
        seen = []
        hits = {}
        for role in AUX:
            paths = {r[2] for r in devs if r[0] == 'orig' and role_of(r[1]) == role}
            hits[role] = len(named(texts, paths))
            if paths & got and hits[role]:
                seen.append(role)
        all_opened = [role_of(r[1]) for r in devs if r[0] == 'orig' and r[2] in got]
        self.verdict('ctl_strace', len(seen) == len(AUX),
                     'opened: %s; named: %s' % (
                         ' '.join(sorted(set(all_opened))) or 'none',
                         ', '.join('%s %d' % (r, hits[r]) for r in AUX)))
        tids = set(texts)
        counts = {}
        for b in bios(self.p('neg-ftrace.txt')):
            if b[0] in tids and b[2] == 'block_bio_queue' and b[3] in orig_devs:
                role = orig_devs[b[3]]
                counts[role] = counts.get(role, 0) + 1
        self.verdict('ctl_probe', any(counts.get(r) for r in AUX),
                     ', '.join('%s %d' % kv for kv in sorted(counts.items())) or 'no bio')
        paths = {r[2]: role_of(r[1]) for r in devs if r[0] == 'orig'}
        io = {}
        for path, (rd, wr) in fd_io(texts, set(paths)).items():
            rw = io.setdefault(paths[path], [0, 0])
            rw[0] += rd
            rw[1] += wr
        self.add('ctl_io', 'INFO', ', '.join('%s %d reads %d writes' % (k, v[0], v[1])
                                             for k, v in sorted(io.items())) or 'none')
        s0 = read(self.p('neg-sums-0.txt'))
        s1 = read(self.p('neg-sums-1.txt'))
        if s0 is not None and s1 is not None:
            a = dict(reversed(l.split(None, 1)) for l in s0.splitlines() if ' ' in l)
            b = dict(reversed(l.split(None, 1)) for l in s1.splitlines() if ' ' in l)
            changed = sorted(os.path.basename(k.strip()) for k in a if a[k] != b.get(k))
            self.add('ctl_changed', 'INFO', ' '.join(changed) or 'none')

    def verdict(self, key, caught, detail):
        got = 'CAUGHT' if caught else 'MISSED'
        self.add(key, got, detail + ('' if got == EXPECTED[key]
                                     else ' (EXPECTED %s)' % EXPECTED[key]))

    def exit_code(self):
        failed = any(v == 'FAILED' for _, v, _ in self.lines) or any(
            k in EXPECTED and v in ('CAUGHT', 'MISSED') and v != EXPECTED[k]
            for k, v, _ in self.lines)
        if failed:
            return 1
        if any(v == 'ERROR' for _, v, _ in self.lines):
            return 2
        return 0


def summary(j, image, rc):
    word = {0: 'every line holds', 1: 'a verdict', 2: 'the rig\'s own error'}[rc]
    out = ['## skyzfs-reguid on %s: %s (exit %d)' % (image, word, rc), '',
           '| line | verdict | detail |', '|---|---|---|']
    for k, v, d in j.lines:
        out.append('| `%s` | %s | %s |' % (k, v, d.replace('|', '\\|')))
    trials = read(os.path.join(j.d, 'trials.txt'))
    if trials is not None:
        out += ['', 'trials.sh (step 1):', '', '```', trials.rstrip(), '```']
    return '\n'.join(out) + '\n'


def main(argv):
    if len(argv) == 3 and argv[1] == 'logvdev':
        got = log_vdev(read(argv[2], ''))
        if got is None:
            print('reguid_check: no single log vdev in %s' % argv[2], file=sys.stderr)
            return 2
        print('%d %d' % got)
        return 0
    if len(argv) != 3:
        print(__doc__, file=sys.stderr)
        return 2
    j = Judge(argv[1])
    try:
        j.run()
    except Exception as e:  # the judge's own error: exit 2, with a line (D4)
        j.add('judge', 'ERROR', 'the check stopped: %s: %s' % (type(e).__name__, e))
    rc = j.exit_code()
    sys.stdout.write(summary(j, argv[2], rc))
    return rc


if __name__ == '__main__':
    sys.exit(main(sys.argv))
