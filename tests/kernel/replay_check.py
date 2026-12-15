#!/usr/bin/env python3
"""Power-cut replay check: is the pool whole at every prefix of the write log?

The recording half of the rig (replay-rig.sh) ran a workload on a pool
whose data vdev sat on dm-log-writes, marked the log at each completed
`zpool sync` and after each file's fsync, and noted each file's
checksum. This half rebuilds the device as it was after N records, for
many N, and checks each one. Three promises are checked, each where it
starts to hold:

  the pool imports, and synced files are intact: every sampled prefix
      (the light check) a read-only loop device over the image; `zpool
      import -o readonly=on -N -m -f` must succeed; the dataset must
      mount; every file recorded at the last sync mark at or before the
      prefix must have its checksum.
  every block the newest uberblock reaches is on the device, in every
  copy: around each transaction group's uberblock writes
      (the every-copy check; see the comment above every_copy_verdict)
      zdb lists every reachable block, the rig checksums every copy on
      the image. Nothing is imported or written. Right after a group's
      first uberblock write, and just before the next group's.
  an fsynced file survives: at each file's fsync mark
      (the fsync check) a throwaway dm-snapshot over the image, a
      writable import and a mount, which replays the intent log; every
      file whose fsync had returned must have its checksum. Only where
      the intent log is on the device under test (--fsync-check).

  and at flush boundaries, the scrub
      on the same kind of snapshot, a writable import and `zpool scrub
      -w`; no error may be counted and nothing repaired; then the fsync
      check, where it applies.

Which prefixes get the light check: every flush boundary, every prefix
within WINDOW records of an uberblock write, and random others, as many
as the time budget allows after a short calibration. A prefix that
carries one of the other checks is always taken. One image is advanced
record by record; the checks are serial, because one kernel cannot
import the same pool twice.

Negative controls. A rig that cannot catch a wrong replay proves
nothing, so wrong replays are run through the same checks:
  drop      one data write from the middle of a transaction group is
            never applied
  reorder   the last data write before the flush that precedes a
            group's uberblocks is held back until that group is
            complete, so the uberblocks land without it
  data      the write that carries the first block of a file a sync
            mark promises is never applied
  intent    an intent-log write that a file's fsync depends on is never
            applied (only where the intent log is under test)
The victims are picked by fixed rules (see controls()), not chosen to
be caught; `drop` and `reorder` pick only among writes that change the
device (a write of the bytes it already held is no wrong replay). What each is expected to do, by the kind of write its rule
happened to pick, is the table EXPECTED; the job fails when a result
differs from it. A failure of the rig itself (a loop device, an export,
a command that timed out) is never a verdict in either direction.

Exit codes: 0 the job passes, 1 something stands against the image, 2
the rig's own error. Exit 2 is a pool left imported with nothing else
against the image: after it, every check says only that the pool is
there (exit_code()). A verdict found before a failed export stays a
verdict (after_cleanup). An export the kernel refuses as busy is tried
again first, with what can hold the pool recorded (Rig.export and
Rig.held; `export_busy` and `export_forced` in the results).

What the rig does not show: anything about the uberblock's own four
label copies beyond the import choosing one; intent-log blocks'
checksums; and, where the log device is local and not under test, the
fsync promise, which then rests on that device.

The image comes from a provider (default logwrites.py over the
dm-log-writes log; see its header for the two commands). The same checks
will run on images from skyzfsd's own log replay.

Needs root, ZFS with zdb, losetup, dmsetup with dm-snapshot.
"""
import argparse
import hashlib
import json
import math
import os
import random
import re
import shlex
import shutil
import signal
import statistics
import struct
import subprocess
import sys
import tempfile
import time

try:
    import numpy as np
except ImportError:          # the checksum then runs in plain Python, slowly
    np = None

WINDOW = 50
ZEC_MAGIC = 0x210da7ab10c7a11   # starts the embedded checksum of an intent-log block's header, 144 bytes in
HERE = os.path.dirname(os.path.abspath(__file__))


# ----------------------------------------------------------- pure logic
def parse_marks(records):
    """-> [(prefix at which the mark is in the log, sync number, files complete)], in order.

    A mark reads sync-K-C: the K-th sync, C files complete before it began."""
    marks = []
    for i, r in enumerate(records):
        text = r.get('mark', '')
        f = text.split('-')
        if len(f) == 3 and f[0] == 'sync' and f[1].isdigit() and f[2].isdigit():
            marks.append((i + 1, int(f[1]), int(f[2])))
    return marks


def fsync_marks(records):
    """-> [(prefix at which the mark is in the log, files whose fsync had returned)], in order.

    A mark reads fsync-N: the fsync of file f.N has returned, and the
    files are written one after another, so N + 1 files are safe."""
    out = []
    for i, r in enumerate(records):
        f = r.get('mark', '').split('-')
        if len(f) == 2 and f[0] == 'fsync' and f[1].isdigit():
            out.append((i + 1, int(f[1]) + 1))
    return out


def fsynced_at(fmarks, n):
    """Files whose fsync had returned by prefix n."""
    c = 0
    for pos, count in fmarks:
        if pos > n:
            break
        c = max(c, count)
    return c


def promised(recs, fsync):
    """What must be there at a prefix of `recs`, which are in the order they are applied.

    -> (files the light check asks for at prefix n, files a writable
    import must show at prefix n). A wrong replay has its own order, in
    which a mark may sit one place earlier or later than in the true
    one; its promises are read from its own order, so that a file is
    asked for exactly from the prefix that ends with its mark.
    """
    marks = parse_marks(recs)
    fm = fsync_marks(recs) if fsync else []
    return (lambda n: files_at(marks, n)), (lambda n: max(files_at(marks, n), fsynced_at(fm, n)) if fm else 0)


def files_at(marks, n):
    """Files that must verify at prefix n: those of the last mark at or before it."""
    c = 0
    for pos, _, count in marks:
        if pos > n:
            break
        c = count
    return c


def flush_points(records):
    return [i + 1 for i, r in enumerate(records) if 'flush' in r['flags']]


def ub_clusters(records, window=WINDOW):
    """Uberblock writes, grouped where their windows touch -> [(first prefix, last prefix)]."""
    total = len(records)
    out = []
    for i, r in enumerate(records):
        if not r.get('ub'):
            continue
        lo, hi = max(0, i + 1 - window), min(total, i + 1 + window)
        if out and lo <= out[-1][1] + 1:
            out[-1] = (out[-1][0], hi)
        else:
            out.append((lo, hi))
    return out


def group_points(records):
    """Where the every-copy check belongs -> [(first, last)], one pair per transaction group.

    The blocks the newest uberblock reaches change only when a new
    uberblock lands. `first` is the prefix right after a group's first
    uberblock write: the earliest moment its tree is the live one, so
    everything it reaches must already be there. `last` is the prefix
    just before the next group's first uberblock write: the latest
    moment the same tree is still the one a power cut falls back on, so
    nothing written since may have damaged it.
    """
    firsts, after_ub = [], False
    for i, r in enumerate(records):
        if not is_write(r):
            continue                    # a flush, a mark or a discard does not end a run of uberblock writes
        if r.get('ub') and not after_ub:
            firsts.append(i)
        after_ub = bool(r.get('ub'))
    return [(f + 1, firsts[k + 1] if k + 1 < len(firsts) else len(records)) for k, f in enumerate(firsts)]


def file_pattern(n):
    """The 4 KiB that start file f.<n> of the rig's workload (see replay-rig.sh)."""
    return (b'SKZ-FILE-%06d\n' % n) * 256


def writes_carrying(log_path, records, pattern):
    """Numbers of the write records whose data contains `pattern`."""
    hits = []
    with open(log_path, 'rb') as f:
        for r in records:
            if 'pos' not in r or r['bytes'] < len(pattern):
                continue
            f.seek(r['pos'])
            if pattern in f.read(r['bytes']):
                hits.append(r['i'])
    return hits


def spread(items, k):
    """k of the items, evenly spaced, keeping the first and the last."""
    items = list(items)
    if k >= len(items):
        return items
    if k <= 0:
        return []
    if k == 1:
        return [items[len(items) // 2]]
    return [items[round(j * (len(items) - 1) / (k - 1))] for j in range(k)]


def plan(records, budget_points, deep_points, seed=1, window=WINDOW):
    """Choose the prefixes to check -> (kind by prefix, deep set, what was available).

    Priority: the two ends and every flush boundary; then whole windows
    around uberblock writes, for at most 60% of what is left; then random
    prefixes. A prefix that is several things counts as the first, and a
    random pick that falls inside a window counts as the window's: when
    uberblock writes are closer together than the window, the windows
    merge and may be too large to take whole.
    """
    total = len(records)
    flush = flush_points(records)
    clusters = ub_clusters(records, window)
    in_window = set()
    for lo, hi in clusters:
        in_window.update(range(lo, hi + 1))
    # The two ends are their own kind, whatever else they are.
    avail = {'records': total, 'prefixes': total + 1, 'flush': len(set(flush) - {0, total}),
             'ub_writes': sum(1 for r in records if r.get('ub')),
             'ub_window': len(in_window - set(flush) - {0, total}),
             'other': total + 1 - len(in_window | set(flush) | {0, total})}
    kind = {0: 'end', total: 'end'}
    for n in spread(flush, max(0, budget_points - len(kind))):
        kind.setdefault(n, 'flush')
    left = budget_points - len(kind)
    quota = int(left * 0.6)
    order = spread(range(len(clusters)), len(clusters))
    # Whole windows, evenly spread over the log, while they fit.
    picked, used = [], 0
    for step in range(1, len(clusters) + 1):
        cand = spread(order, step)
        size = sum(len([n for n in range(clusters[c][0], clusters[c][1] + 1) if n not in kind]) for c in cand)
        if size > quota:
            break
        picked, used = cand, size
    for c in picked:
        for n in range(clusters[c][0], clusters[c][1] + 1):
            kind.setdefault(n, 'ub_window')
    left = budget_points - len(kind)
    rest = [n for n in range(total + 1) if n not in kind]
    rng = random.Random(seed)
    for n in rng.sample(rest, min(max(left, 0), len(rest))):
        kind[n] = 'ub_window' if n in in_window else 'random'
    deep = set(spread([n for n in sorted(kind) if kind[n] == 'flush'], deep_points))
    return kind, deep, avail


def is_write(r):
    """Whether a record is a write. Its data need not be readable: `pos` is optional in a provider's index."""
    return 'pos' in r or (r['bytes'] > 0 and 'discard' not in r['flags'] and 'mark' not in r['flags'])


def data_writes(records, lo, hi):
    """Record numbers in [lo, hi) that are writes outside the labels."""
    return [i for i in range(lo, hi) if is_write(records[i]) and not records[i].get('label')]


def intent_log_writes(log_path, records, lo, hi):
    """Numbers of the write records in [lo, hi) whose data starts as an intent-log block does."""
    magic = struct.pack('<Q', ZEC_MAGIC)
    hits = []
    with open(log_path, 'rb') as f:
        for r in records[lo:hi]:
            if 'pos' in r and r['bytes'] >= 152:
                f.seek(r['pos'] + 144)
                if f.read(8) == magic:
                    hits.append(r['i'])
    return hits


def controls(records, marks, find=None, intent=None, effect=None):
    """The wrong replays -> list of dicts with a schedule and the prefixes to check.

    `find(file number)` gives the write records that carry the first
    block of that file; without it the `data` control is not built.
    `effect(record number, prefix)` says whether leaving that write out
    changes the image of that prefix (changes_at): True, False, or None
    where the log does not say. `drop` and `reorder` take, from their
    rule's position on, the first write whose effect at A is not False:
    leaving out a write that changes nothing at A cannot be caught
    there. Without it every write counts (a provider with no data). A
    control with no such write is returned as {'name', 'not_built'}
    with the reason, and the job fails on it as on one that did not run.
    Both carry `candidates` (the data writes between the previous mark
    and A), `qualified` (those whose effect at A is True) and
    `unsettled` (None), so that how often a group has no write that
    counts is known across runs.
    `intent(lo, hi)` gives the intent-log writes among records lo..hi-1;
    without it, or without one that fits, the `intent` control is not.

    Fixed rule, on the transaction group of the middle mark:
      A      the last flush before that group's first uberblock write
      (`drop` and `reorder` pick by effect: in run 46799695294's first
      attempt `reorder` picked a write of the bytes the device already
      held, which nothing could catch; a write whose bytes a later
      write before A puts back, or overwrites, is no better, #193's
      review D3)
      drop   the median data write between the previous mark and A, or
             the first after it, else the last before it, that changes
             the image at A, is left out for good. Checked from there to
             the mark after the middle one, so that the files of the
             group are due.
      reorder  the last data write before A that changes the image at A
             is moved to just before the middle mark, after the group's
             uberblocks and flushes. Checked at every prefix from A to
             the mark.
      data   the last write before the middle mark that carries the
             first block of the last file that mark promises is left
             out for good. A file's block has one copy, and the file is
             due from the mark on: this is the control that says what
             the light check catches by itself. Checked as `drop` is.
      intent the first intent-log write of the group that is followed by
             a file's fsync mark before any uberblock write is left out
             for good. At that mark only the intent log holds the file,
             so this is the control that says whether the fsync check
             works. Checked as `drop` is.
    """
    if len(marks) < 4:
        return []
    m = len(marks) // 2
    lo, hi = marks[m - 1][0], marks[m][0] - 1          # record numbers of the group; hi is the mark
    end = marks[m + 1][0] if m + 1 < len(marks) else len(records)
    natural = list(range(len(records)))
    out = []
    ubs = [i for i in range(lo, hi) if records[i].get('ub')]
    flushes = [i for i in range(lo, ubs[0]) if 'flush' in records[i]['flags']] if ubs else []
    writes = data_writes(records, lo, flushes[-1]) if flushes else []
    if not ubs:
        why = f'the middle mark\'s group (records {lo} to {hi}) has no uberblock write'
    elif not flushes:
        why = f'no flush comes before the first uberblock write of the middle mark\'s group (record {ubs[0]})'
    elif not writes:
        why = f'no data write comes between the previous mark (record {lo}) and flush {flushes[-1]}'
    else:
        why = None
    if why:
        none = {'candidates': 0, 'qualified': 0, 'unsettled': 0}
        out += [dict(none, name='drop', not_built=why), dict(none, name='reorder', not_built=why)]
    else:
        a = flushes[-1]
        effects = {w: (None if effect is None else effect(w, a)) for w in writes}
        counts = {'candidates': len(writes), 'qualified': sum(1 for e in effects.values() if e is True),
                  'unsettled': sum(1 for e in effects.values() if e is None)}

        def pick(order):
            """-> (the first write of ORDER whose effect at A is not False,
            the writes before it that change nothing at A)."""
            aside = []
            for w in order:
                if effects[w] is not False:
                    return w, aside
                aside.append(w)
            return None, aside

        mid = len(writes) // 2
        victim, aside = pick(writes[mid:] + writes[:mid][::-1])
        if victim is None:
            out.append(dict(counts, name='drop', not_built=f'none of the {len(writes)} data writes between record {lo} '
                                                          f'and flush {a} changes the image at {a} when left out'))
        else:
            sched = [i for i in natural if i != victim]
            pts = set(range(a, hi + 1))                 # around the group's own uberblocks
            pts.update(n for n in range(victim, end) if 'flush' in records[sched[n - 1]]['flags'])
            pts.update(spread(range(victim, end), 40))
            pts.add(end - 1)
            out.append({**counts, 'name': 'drop', 'victim': victim, 'schedule': sched,
                        'points': sorted(p for p in pts if p >= victim), 'rule': writes[mid], 'set_aside': aside,
                        'what': f'record {victim} (a write of {records[victim]["bytes"]} bytes at byte '
                                f'{records[victim]["offset"]}) is never applied'})

        victim, aside = pick(writes[::-1])
        if victim is None:
            out.append(dict(counts, name='reorder', not_built=f'none of the {len(writes)} data writes between record '
                                                             f'{lo} and flush {a} changes the image at {a} when left out'))
        else:
            sched = [i for i in natural if i != victim]
            sched.insert(hi - 1, victim)                # just before the mark
            pts = sorted(range(a, hi + 1))
            last = 'the last data write' if not aside else 'the last data write that changes the image'
            out.append({**counts, 'name': 'reorder', 'victim': victim, 'schedule': sched, 'points': pts,
                        'rule': writes[-1],
                        'set_aside': aside,
                        'what': f'record {victim} (a write of {records[victim]["bytes"]} bytes at byte '
                                f'{records[victim]["offset"]}, {last} before flush {a}) is applied only after the '
                                'uberblocks of its transaction group'})

    wanted = marks[m][2] - 1                            # the last file the middle mark promises
    hits = [i for i in find(wanted) if i < hi] if find and wanted >= 0 else []
    if hits:
        victim = hits[-1]
        sched = [i for i in natural if i != victim]
        pts = set(range(max(victim, hi - 20), hi + 2))  # around the mark from which the file is due
        pts.update(n for n in range(victim, end) if 'flush' in records[sched[n - 1]]['flags'])
        pts.update(spread(range(victim, end), 40))
        pts.add(end - 1)
        out.append({'name': 'data', 'victim': victim, 'schedule': sched, 'points': sorted(p for p in pts if p >= victim),
                    'what': f'record {victim} (a write of {records[victim]["bytes"]} bytes at byte {records[victim]["offset"]}, '
                            f'the last one before the middle mark that carries the first block of file f.{wanted}) is never applied'})

    for w in (intent(lo, hi) if intent else []):
        mark = next((i for i in range(w + 1, end) if records[i].get('mark', '').startswith('fsync-')), None)
        if mark is None or any(records[i].get('ub') for i in range(w + 1, mark)):
            continue
        sched = [i for i in natural if i != w]
        pts = set(range(w, min(mark + 3, end)))          # up to and past the fsync mark that depends on it
        pts.update(n for n in range(w, end) if 'flush' in records[sched[n - 1]]['flags'])
        pts.update(spread(range(w, end), 40))
        pts.add(end - 1)
        out.append({'name': 'intent', 'victim': w, 'schedule': sched, 'points': sorted(p for p in pts if p >= w),
                    'what': f'record {w} (a write of {records[w]["bytes"]} bytes at byte {records[w]["offset"]}, the first '
                            f'intent-log write of the group that is followed by a file\'s fsync mark, record {mark}, before any '
                            f'uberblock write) is never applied'})
        break
    return out


# What each control is expected to do today, by the class of write its
# fixed rule happened to pick (see victim_class). The job fails when a
# result differs from this table, when a control did not run, and when
# a control picked a class the table does not name. Do not edit a
# control to fit the table.
#   by: 'any'     caught, by whichever check
#       a check   caught, and by that check among those that caught it:
#                 'copies' (the every-copy check), 'verify' (the files'
#                 checksums in the light check), 'fsync' (the fsynced
#                 files after the intent log is replayed), 'deep' (the
#                 scrub)
#       'either'  not judged, with the reason under 'why'
#       None      not caught. Strict in both directions: once a check
#                 catches it, the job fails until this table is changed
#                 on purpose. With 'gap' it is a hole in the rig, stated
#                 as a warning in every run; with 'harmless' it is a
#                 wrong replay that damages nothing, and the reason is
#                 given.
# History: `reorder` was not caught until the every-copy check existed:
# its victim is one copy of several of pool metadata, which the import
# and the scrub do not miss. `drop` of an intent-log block was not
# caught until the fsync check existed.
INTENT_BY_CHANCE = ('whether losing it matters depends on whether a transaction group took the file before its fsync '
                    'returned, which the log alone does not say; the `intent` control picks an intent-log block that the '
                    'promise does depend on, and that one is judged')
NEVER_REACHED = ('no uberblock ever reaches it: zdb lists no block in its place, neither at the first point of its own '
                 'transaction group nor at the end of the checked range. A block allocated in one sync pass and freed in '
                 'a later pass of the same group is such a write')
NO_DATA = ("the provider's index gives no position for a write's data (`pos`), so the rig cannot read what a "
           'write carries')
EXPECTED = {
    'drop': {
        'block': {'by': 'any'},
        # A provider whose index does not say where a write's data is.
        'unknown': {'by': 'either', 'why': NO_DATA + ' and cannot tell what kind of block the rule picked'},
        # Only where the intent log is on the device under test.
        'intent-log block': {'by': 'either', 'why': INTENT_BY_CHANCE},
        'superseded': {'by': None,
                       'harmless': 'the same place is written again, whole, before the next uberblock and before any mark: '
                                   'no uberblock ever reaches the dropped version, and from the rewrite on the image is the '
                                   'true one'},
        'never reached': {'by': None, 'harmless': NEVER_REACHED},
    },
    'reorder': {
        'block': {'by': 'copies'},
        'never reached': {'by': None, 'harmless': NEVER_REACHED},
        'unknown': {'by': 'either', 'why': NO_DATA + ' and cannot tell what kind of block the rule picked'},
        'intent-log block': {'by': 'either', 'why': INTENT_BY_CHANCE},
    },
    'data': {
        'block': {'by': 'verify'},
    },
    # Built only where the intent log is on the device under test.
    'intent': {
        'intent-log block': {'by': 'fsync'},
    },
}
CHECK_NAMES = {'deep': 'the scrub', 'copies': 'the every-copy check', 'verify': "the files' checksums",
               'fsync': 'the fsynced files after the intent log is replayed',
               'import': 'the import', 'mount': 'the mount'}

# A failed check says something about the image only when the stage that
# failed is one of these. Anything else (a loop device, the snapshot, an
# export, a command that timed out or could not start) is the rig
# failing: never a caught control, and never a pass.
JUDGING = {'import', 'mount', 'verify', 'deep: import (writable)', 'deep: scrub', 'copies: zdb', 'copies: differ',
           'fsync: files'}
RIG_RC = (124, 127)             # run(): timed out, could not start
# An export the kernel refuses as busy is tried again after each of these
# waits, with what held the pool recorded each time (run 44421456349: one
# busy export at prefix 2486 left the pool imported, and every later check
# of the job could only say so). Then `-f`, as before. Only the waits can
# clear "pool is busy": it is the export ioctl's EBUSY, which comes after
# the unmount and whatever `-f` says (OpenZFS 2.2.2, spa_export_common);
# `-f` forces only the unmount. So every busy export waits, however many
# were busy before it.
EXPORT_WAITS = (1, 2, 4, 8)
LEFT_IMPORTED = 'is still imported'
# zdb's signals, one rule for the main pass and the end of the job (the
# lead, #130): zdb aborting (SIGABRT, an assertion or any other abort of
# its own) is evidence about the pool it read, not about the rig. It is a
# catch in a control (tally_control), and against the image in the main
# pass and at the end, even with a pool left imported (exit_code). Any
# other signal (9 an out-of-memory kill, 11 or 7 the tool's own crash) is
# the rig's, as a timeout or a command that could not start is
# (zdb_rig_code); then each rig's own rule for its errors applies: here
# exit 2 with a pool left imported, else 1 (exit_code); in the daemon jobs
# exit 2 whenever nothing stands against the daemon (replay_daemon.verdict
# and its stopped path, which use this rule too). Any signal 6 counts
# because the rig never sends one: run() ends a command past its limit
# with SIGKILL (exit 124), and a job cancelled from outside sends TERM or
# KILL. A rig that ever sends zdb SIGABRT must change this rule.
ZDB_ABORT = 'rig: zdb died with signal 6'


def zdb_rig_code(rc):
    """Whether zdb's exit code is the rig's and not a verdict: it timed out,
    could not start, or was killed by a signal other than SIGABRT (ZDB_ABORT)."""
    return rc is not None and (rc in RIG_RC or (rc < 0 and rc != -6))
# The commands that can hold a reference to a pool from user space: a
# process inside a ZFS ioctl. The kernel's own holds show in no process.
ZFS_COMMANDS = ('zpool', 'zfs', 'zdb', 'zed')


def fuser_holders(text):
    """What `fuser -vm` printed -> the processes it names, as 'COMMAND (pid PID, ACCESS)'.

    fuser -v prints a header (USER PID ACCESS COMMAND), then one line
    per process, the first after the path and a colon. The file system
    itself shows as a "kernel mount" line, which holds nothing.
    """
    out = []
    for line in text.splitlines():
        w = line.split()
        if w and w[0].endswith(':'):
            w = w[1:]
        if len(w) < 4 or w[:2] == ['USER', 'PID'] or w[1] == 'kernel':
            continue
        out.append(f"{' '.join(w[3:])} (pid {w[1]}, {w[2]})")
    return out


def zfs_processes(text):
    """What `ps -eo pid=,etimes=,comm=,args=` printed -> the ZFS commands running, with their age."""
    out = []
    for line in text.splitlines():
        w = line.split(None, 3)
        if len(w) >= 3 and w[2] in ZFS_COMMANDS:
            out.append(f"pid {w[0]}, {w[1]} s: {w[3] if len(w) > 3 else w[2]}"[:200])
    return out

# The deep check must run at no less than this share of the flush
# boundaries. Half, evenly spread: the one fault the deep check has
# caught so far (the drop control) showed at 2 of the 6 to 8 flush
# boundaries after it, so a thinner sample could step over such a fault.
# In practice the budget covers every boundary, and a run in which any
# boundary goes without says so in a warning.
DEEP_FLOOR = 0.5


# ------------------------------------------------- the every-copy check
# Is every block that the newest uberblock reaches on the device, in
# every copy? Nothing is imported and nothing is written:
#   1. `zdb -e -bbbbb` walks everything reachable from the newest
#      uberblock, checks that nothing is leaked, and prints every block
#      pointer: where each copy is, its size, and its checksum.
#   2. The rig reads every copy of every block from the image and
#      computes its checksum itself. zdb cannot do this part: when it
#      verifies checksums it is content with one good copy (it reads as
#      a scrub does, and the read succeeds while any copy is good), so
#      its exit code does not see one bad copy among several.
# The list must be provably complete: pointers with addresses plus
# embedded ones must equal zdb's own count. A ganged block, a checksum
# the rig cannot compute, a line it cannot read, or a zdb that dies or
# times out stops the check as a rig error; none of them is ever a pass
# or a verdict.
# Not covered: the uberblock's own four label copies (the import
# chooses among them), and intent-log blocks, whose checksum is inside
# the block and whose chains may end early by design.
DVA_OFFSET = 0x400000           # a DVA's offset counts from the end of the two front labels
DVA_RE = re.compile(r'DVA\[(\d)\]=<(\d+):([0-9a-f]+):([0-9a-f]+)>')
SIZE_RE = re.compile(r'size=([0-9a-f]+)L/([0-9a-f]+)P')
CKSUM_RE = re.compile(r'cksum=([0-9a-f]+):([0-9a-f]+):([0-9a-f]+):([0-9a-f]+)')
KIND_RE = re.compile(r'\[L(-?\d+) ([^\]]+)\] (\S+) ')
M64 = (1 << 64) - 1


def fletcher4(data):
    """ZFS's fletcher4 over little-endian 32-bit words -> four 64-bit sums."""
    n = len(data) // 4
    if np is not None and n < (1 << 20):
        w = np.frombuffer(data, dtype='<u4', count=n).astype(np.uint64)
        k = np.arange(n, 0, -1, dtype=np.uint64)             # how many more times a word is added to the next sum
        with np.errstate(over='ignore'):
            return (int(w.sum(dtype=np.uint64)), int((w * k).sum(dtype=np.uint64)),
                    int((w * (k * (k + np.uint64(1)) // np.uint64(2))).sum(dtype=np.uint64)),
                    int((w * (k * (k + np.uint64(1)) * (k + np.uint64(2)) // np.uint64(6))).sum(dtype=np.uint64)))
    a = b = c = d = 0
    for (x,) in struct.iter_unpack('<I', data[:n * 4]):
        a += x
        b += a
        c += b
        d += c
    return a & M64, b & M64, c & M64, d & M64


def zdb_blocks(text):
    """Read `zdb -bbbbb` -> block pointers and what is needed to prove the list complete."""
    out = {'bps': [], 'embedded': 0, 'holes': 0, 'ganged': 0, 'unread': [], 'bp_count': None, 'ganged_count': None}
    for line in text.splitlines():
        m = re.match(r'\s*(bp count|ganged count):\s+(\d+)', line)
        if m:
            out['bp_count' if m.group(1) == 'bp count' else 'ganged_count'] = int(m.group(2))
            continue
        if not line.startswith('objset '):
            continue
        if ' EMBEDDED ' in line:
            out['embedded'] += 1
            continue
        if ' HOLE ' in line:
            out['holes'] += 1
            continue
        dvas, size, ck, kind = DVA_RE.findall(line), SIZE_RE.search(line), CKSUM_RE.search(line), KIND_RE.search(line)
        if not dvas or not size or not ck or not kind or [int(k) for k, _, _, _ in dvas] != list(range(len(dvas))):
            out['unread'].append(line.strip()[:300])
            continue
        if ' gang ' in line:
            out['ganged'] += 1
        out['bps'].append({'line': line.strip()[:260], 'type': kind.group(2), 'level': int(kind.group(1)),
                           'checksum': kind.group(3), 'little_endian': ' LE ' in line,
                           'dvas': [(int(v), int(off, 16), int(asize, 16)) for _, v, off, asize in dvas],
                           'psize': int(size.group(2), 16), 'cksum': tuple(int(x, 16) for x in ck.groups())})
    return out


def bad_copies(image, bps):
    """Check every copy of every block -> (counts, copies whose bytes do not pass the block's checksum)."""
    counts = {'blocks': 0, 'copies': 0, 'intent_log': 0, 'with_copies': 0}
    bad = []
    with open(image, 'rb') as f:
        for bp in bps:
            if bp['type'] == 'ZIL intent log':
                counts['intent_log'] += 1
                continue
            counts['blocks'] += 1
            counts['with_copies'] += len(bp['dvas']) > 1
            for k, (_, off, _) in enumerate(bp['dvas']):
                f.seek(off + DVA_OFFSET)
                data = f.read(bp['psize'])
                counts['copies'] += 1
                if len(data) != bp['psize'] or fletcher4(data) != bp['cksum']:
                    bad.append({'copy': k, 'of': len(bp['dvas']), 'at': off + DVA_OFFSET, 'line': bp['line']})
    return counts, bad


def every_copy_verdict(rc, text, image):
    """zdb's exit code and listing, and the image -> (stage that failed or None, detail, counts)."""
    counts = {}
    if rc in RIG_RC:
        return stage('zdb', rc), text.strip()[-300:], counts
    if rc < 0:
        said = [ln.strip() for ln in text.splitlines() if re.search(r'PANIC|ASSERT|VERIFY', ln)][:2]
        return f'rig: zdb died with signal {-rc}', ' | '.join(said)[:400], counts
    if rc:
        said = [ln.strip()[:200] for ln in text.splitlines() if re.search(r'rror|leak|cannot|failed', ln)][:3]
        return 'copies: zdb', f'zdb exit code {rc}: ' + ' | '.join(said), counts
    b = zdb_blocks(text)
    counts.update(listed=len(b['bps']), embedded=b['embedded'], bp_count=b['bp_count'])
    if b['unread']:
        return 'rig: zdb printed a block pointer the rig cannot read', b['unread'][0], counts
    if b['bp_count'] is None or b['ganged_count'] is None:
        return 'rig: zdb printed no block counts', '', counts
    if len(b['bps']) + b['embedded'] != b['bp_count']:
        return ('rig: the list of block pointers is not complete',
                f"{len(b['bps'])} with addresses + {b['embedded']} embedded, but zdb counted {b['bp_count']}", counts)
    if b['ganged'] or b['ganged_count']:
        return 'rig: ganged blocks, whose copies this check cannot read', f"{b['ganged_count']} ganged", counts
    for bp in b['bps']:
        if bp['type'] == 'ZIL intent log':
            continue                    # not judged, and where there is a log device they live on it
        if any(v != 0 for v, _, _ in bp['dvas']):
            return 'rig: a block on a device other than the image', bp['line'], counts
        if bp['checksum'] != 'fletcher4' or not bp['little_endian']:
            return 'rig: a block whose checksum the rig cannot compute', bp['line'], counts
    c, bad = bad_copies(image, b['bps'])
    counts.update(c)
    if bad:
        x = bad[0]
        # A block with one good copy left is one ZFS can still read and
        # repair; one with none is lost.
        per = {}
        for y in bad:
            per.setdefault(y['line'], []).append(y)
        lost = sum(1 for ys in per.values() if len(ys) >= ys[0]['of'])
        return ('copies: differ', f"{len(bad)} of {c['copies']} copies do not pass their block's checksum, in "
                f"{len(per)} blocks, of which {lost} have no copy that passes; the first is "
                f"copy {x['copy']} of {x['of']} at byte {x['at']}: {x['line']}", counts)
    return None, '', counts


def stage(name, rc):
    """The stage to report for a failed command: its own name, unless the command never judged anything."""
    if rc == 124:
        return f'rig: {name} timed out'
    if rc == 127:
        return f'rig: {name} could not start'
    return name


def after_cleanup(res, what, out):
    """The result of a check whose cleanup (`what`, which printed `out`) then failed -> (failure, detail).

    A failure found before the cleanup stays the prefix's result, with
    the cleanup's failure added to its detail: the check ran on the
    image before the cleanup, and a verdict must not read as the rig's
    error (exit_code). A check that passed becomes the cleanup's
    failure. Whatever the cleanup left behind reaches the next prefix
    (Rig.leftover).
    """
    detail = out.strip()[-400:]
    if res[0]:
        return res[0], f'{res[1]}; then {what} failed: {detail}'
    return what, detail


def tally_control(results):
    """Results of a control's points -> (failures by judging stage, rig errors, first judging failure)."""
    by, rig_errors, first = {}, [], None
    for r in results:
        if r['ok']:
            continue
        if r['failed'] == ZDB_ABORT:
            # zdb aborts on an assertion when the pool it reads is damaged. In a
            # control the image is damaged on purpose, so this is a catch.
            by['copies'] = by.get('copies', 0) + 1
            if first is None:
                first = {'n': r['n'], 'failed': 'copies: zdb aborted', 'detail': r['detail']}
        elif r['failed'] in JUDGING:
            key = r['failed'].split(': ')[0] if ': ' in r['failed'] else r['failed']
            by[key] = by.get(key, 0) + 1
            if first is None:
                first = {'n': r['n'], 'failed': r['failed'], 'detail': r['detail']}
        else:
            rig_errors.append({'n': r['n'], 'failed': r['failed'], 'detail': r['detail']})
    return by, rig_errors, first


def coverage(records, points, floor=DEEP_FLOOR, groups=None, fsync_points=None):
    """What the pass over `points` left out -> dict with 'errors' (fail the job) and 'warnings'.

    Every flush boundary must have been checked, and the scrub must
    have run at `floor` of them. With `groups` (see group_points), the
    every-copy check must have run at the first point of every
    transaction group; how many last points had it is reported. With
    `fsync_points`, the fsync check must have run at every one of them.
    """
    flush = set(flush_points(records))
    checked = {p['n'] for p in points}
    deep = {p['n'] for p in points if 't_deep' in p}
    missed = sorted(flush - checked)
    need = math.ceil(len(flush) * floor)
    cov = {'flush': len(flush), 'flush_unchecked': missed, 'deep': len(flush & deep), 'deep_floor': need,
           'errors': [], 'warnings': []}
    if missed:
        cov['errors'].append(f'{len(missed)} of {len(flush)} flush boundaries were not checked (first: prefix {missed[0]})')
    if len(flush & deep) < need:
        cov['errors'].append(f'the deep check ran at {len(flush & deep)} of {len(flush)} flush boundaries, '
                             f'below the floor of {need}')
    elif len(flush & deep) < len(flush):
        cov['warnings'].append(f'the deep check ran at {len(flush & deep)} of {len(flush)} flush boundaries; '
                               f'{len(flush) - len(flush & deep)} went without it')
    if groups is not None:
        copies = {p['n'] for p in points if 't_copies' in p}
        firsts, lasts = {f for f, _ in groups}, {la for _, la in groups}
        cov.update(groups=len(groups), group_firsts=len(firsts & copies), group_lasts=len(lasts & copies),
                   group_lasts_total=len(lasts))
        missed = sorted(firsts - copies)
        if not groups:
            cov['errors'].append('the log shows no transaction group: no uberblock write was recognised')
        if missed:
            cov['errors'].append(f'the every-copy check did not run at the first point of {len(missed)} of {len(firsts)} '
                                 f'transaction groups (first: prefix {missed[0]})')
        if len(lasts & copies) < len(lasts):
            cov['warnings'].append(f'the every-copy check ran at the last point of {len(lasts & copies)} of {len(lasts)} '
                                   f'transaction groups; the rest went without it for time')
    if fsync_points is not None:
        done = {p['n'] for p in points if p.get('fsynced')}
        want = set(fsync_points)
        cov.update(fsync_marks=len(want), fsync_checked=len(want & done))
        if want - done:
            cov['errors'].append(f'the fsync check did not run at {len(want - done)} of {len(want)} fsync marks '
                                 f'(first: prefix {min(want - done)})')
    return cov


def witness_verdict(witness, required):
    """-> (ok, text). No comparison at all passes only when the witness was not required."""
    if not witness:
        return (not required), 'witness not run' + (' although it is required' if required else '')
    if all(w['same'] for w in witness):
        return True, 'same image at every compared prefix'
    return False, 'DIFFERENT image'


def manifest_trouble(marks, n_files):
    """Why the marks and the manifest cannot be checked against each other, or None."""
    if not marks:
        return 'the log has no sync marks: nothing to check against'
    worst = max(c for _, _, c in marks)
    if worst > n_files:
        return f'a mark promises {worst} files but the manifest lists {n_files}'
    if marks[-1][2] == 0:
        return 'the last mark promises no files: the checks would verify nothing'
    return None


def control_sources(log, records, fsync_check):
    """How the controls find their victims -> (find, intent, absent).

    They are found in the log itself, through the positions the index
    gives, whoever builds the images. `absent` maps each control that
    cannot be built here to the reason, which the summary prints: no
    control is left out silently.
    """
    has_data = any('pos' in r for r in records)
    absent = {}
    if not fsync_check:
        absent['intent'] = 'the intent log is not on the device under test in this layout'
    if not has_data:
        absent['data'] = NO_DATA
        absent.setdefault('intent', NO_DATA + '; the fsync check itself needs no data and still runs at every fsync '
                          'mark, but nothing in such a run shows that it can fail')

    def find(n):
        return writes_carrying(log, records, file_pattern(n)) if has_data else []

    def intent(lo, hi):
        return intent_log_writes(log, records, lo, hi) if 'intent' not in absent else []
    return find, intent, absent


def judge_controls(ctl, expected=None, absent=(), unbuilt=None):
    """Compare the controls' results with the table -> (rows, gaps, all as expected).

    `absent` names controls that cannot be built here, with the reason
    when it is a dict; each gets a row that says so. Any other control
    of the table that did not run fails the job, and `unbuilt` gives
    the reason for those that this log gave no victim for (controls'
    `not_built`).
    """
    unbuilt = unbuilt or {}
    expected = EXPECTED if expected is None else expected
    seen = {c['name']: c for c in ctl}
    rows, gaps, ok = [], [], True
    for name in sorted((set(expected) - set(absent)) | set(seen)):
        c = seen.get(name)
        cls = c.get('class', 'block') if c else None
        want = expected.get(name, {}).get(cls) if c else None
        if c is None:
            got = f'not built: {unbuilt[name]}' if name in unbuilt else 'not run'
        elif c.get('rig_errors'):
            e = c['rig_errors'][0]
            got = f"the rig failed at {len(c['rig_errors'])} prefix(es), first at {e['n']}: {e['failed']}"
        elif not c['caught']:
            got = 'not caught'
        else:
            got = 'caught by ' + ', '.join(CHECK_NAMES.get(k, k) for k in sorted(c['failed_by']))
        clean = bool(c and c['caught'] and not c.get('rig_errors'))
        if c is None:
            exp, match = 'to run', False
        elif want is None:
            exp, match = f'nothing: the table does not name a {cls} for this control', False
        elif want['by'] is None:
            exp, match = 'not caught', got == 'not caught'
        elif want['by'] == 'any':
            exp, match = 'caught', clean
        elif want['by'] == 'either':
            exp, match = 'either: not judged', not c.get('rig_errors')
        else:
            exp, match = 'caught, and by ' + CHECK_NAMES.get(want['by'], want['by']), clean and want['by'] in c['failed_by']
        ok = ok and match
        rows.append({'name': name, 'class': cls, 'expected': exp, 'observed': got, 'match': match,
                     'note': (want or {}).get('harmless', '') or (want or {}).get('why', '') if match else ''})
        if want and want.get('gap') and match:
            gaps.append({'name': name, 'gap': want['gap']})
    for name in sorted(set(absent) - set(seen)):
        why = absent[name] if isinstance(absent, dict) else 'it cannot be built in this layout'
        rows.append({'name': name, 'class': None, 'expected': 'not built', 'observed': 'not built', 'match': True,
                     'note': '', 'not_built': why})
    return rows, gaps, ok


def job_verdict(failures, controls_ok, witness_ok, coverage_errors, zdb_cc_rc):
    """Whether the job passes -> (ok, what stands against it).

    Every one of these fails the job by itself: a prefix that failed a
    check, a control that differs from the table, a witness that
    disagrees or is absent where required, a pass that left out what it
    had to cover, and zdb finding fault with the final image.
    """
    against = []
    if failures:
        against.append(f'{len(failures)} prefix(es) failed a check')
    if not controls_ok:
        against.append('a control is not as the table has it')
    if not witness_ok:
        against.append('the witness did not confirm the provider')
    if coverage_errors:
        against.append(f'coverage: {"; ".join(coverage_errors)}')
    if zdb_cc_rc != 0:
        against.append(f'zdb -bcc on the final image: exit code {zdb_cc_rc}')
    return not against, against


def rig_errors_explain(c, expected=None):
    """Whether a control's rig errors can explain its differing from the table.

    They can when the prefixes the rig could not judge might have held
    what the table expects: a catch that is missing, or a catch by the
    table's check. They cannot when the control was caught although the
    table says it is not (prefixes the rig could not judge do not make a
    control caught), nor when its class is not in the table (the class
    comes from zdb on the true image, not from the checks that stopped).
    """
    expected = EXPECTED if expected is None else expected
    if not c or not c.get('rig_errors'):
        return False
    want = expected.get(c['name'], {}).get(c.get('class', 'block'))
    if want is None:
        return False
    return not (want['by'] is None and c['caught'])


def exit_code(ok, failures, controls, control_rows, witness_ok, zdb_cc_rc, expected=None):
    """The job's exit code: 0 it passes, 1 a verdict, 2 the rig's own error.

    2 when a pool was left imported (`Rig.leftover`) and nothing else
    stands against the image: no prefix failed a judging stage or had
    zdb abort on an assertion (ZDB_ABORT; a failure found before a
    failed export stays the prefix's, see after_cleanup), every control that differs from the table differs in
    a way its rig errors explain (rig_errors_explain), the witness
    agreed and zdb at the end found no fault (or ended as the rig's:
    zdb_rig_code). Every check after such a pool says
    only that it is there, and a coverage short of its floor follows
    from the pass that stopped. A job whose failures are all the rig's,
    with no pool left imported, stays 1: a rig that could not finish its
    own checks has not shown the image whole.
    """
    if ok:
        return 0
    left = (any(LEFT_IMPORTED in r['failed'] for r in failures)
            or any(LEFT_IMPORTED in e['failed'] for c in controls for e in c.get('rig_errors') or []))
    seen = {c['name']: c for c in controls}
    if (left and not any(r['failed'] in JUDGING or r['failed'] == ZDB_ABORT for r in failures)
            and all(r['match'] or rig_errors_explain(seen.get(r['name']), expected) for r in control_rows)
            and witness_ok and (zdb_cc_rc == 0 or zdb_rig_code(zdb_cc_rc))):
        return 2
    return 1


def only_intent_log(facts, nbytes, block=4096):
    """Whether a write that starts as an intent-log block is nothing but intent-log blocks.

    ZFS aggregates adjacent writes into one, so the head of a write
    does not speak for the rest of it. It does when the write is one
    block long, or when zdb, wherever it was asked, lists blocks in the
    write's range and every one of them is an intent-log block.
    """
    if not facts.get('intent_log'):
        return False
    if nbytes <= block:
        return True
    listed = (facts.get('blocks') or []) + (facts.get('blocks_in_group') or [])
    return bool(listed) and all(b['type'] == 'ZIL intent log' for b in listed)


def victim_class(records, victim, facts):
    """What kind of write a control's fixed rule picked: the table is keyed by this."""
    if not facts:
        return 'block'
    if only_intent_log(facts, records[victim]['bytes']):
        return 'intent-log block'
    later = facts.get('later')
    if later is not None:
        v, w = records[victim], records[later]
        whole = w['offset'] <= v['offset'] and v['offset'] + v['bytes'] <= w['offset'] + w['bytes']
        next_ub = next((i for i in range(victim + 1, len(records)) if records[i].get('ub')), len(records))
        # A mark between the two would be a promise made while the place held the dropped version.
        marked = any('mark' in records[i]['flags'] for i in range(victim + 1, later))
        if whole and later < next_ub and not marked:
            return 'superseded'
    # Asked at the first point of the victim's own transaction group, and
    # again at the end of the range, zdb lists no block there: no
    # uberblock ever reached this write.
    if facts.get('blocks_in_group') == [] and facts.get('blocks') == [] and not facts.get('intent_log'):
        return 'never reached'
    return 'block'


def own_group_point(records, victim):
    """The first point of the transaction group a write belongs to: right after the next uberblock write. None at the end."""
    return next((f for f, _ in group_points(records) if f > victim + 1), None)


def blocks_at(bps, lo, hi):
    """Which listed blocks have a copy in device bytes [lo, hi) -> short descriptions."""
    out = []
    for bp in bps:
        for k, (_, off, asize) in enumerate(bp['dvas']):
            if off + DVA_OFFSET < hi and lo < off + DVA_OFFSET + asize:
                obj = re.match(r'objset (\d+) object (\d+) level (-?\d+)', bp['line'])
                out.append({'copy': k, 'of': len(bp['dvas']), 'type': bp['type'], 'level': bp['level'],
                            'objset': int(obj.group(1)) if obj else None, 'object': int(obj.group(2)) if obj else None})
    return out


def image_bytes(log_path, records, among, lo, hi, base_path=None, discard='zero'):
    """Device bytes [lo, hi) after the records AMONG (record numbers, in
    the order applied) -> (bytes, known): as logwrites.advance builds
    the image, from BASE_PATH (the device before the first record) or
    unknown without it. A discard makes its range zeros under DISCARD
    'zero' and leaves it under 'skip'; a write whose data the log does
    not give (no `pos`) leaves what it covers unknown. KNOWN[k] is 1
    where byte lo + k is known. A log that ends inside a record's data
    is a ValueError, as in logwrites.advance, not bytes taken short."""
    n = hi - lo
    data, known = bytearray(n), bytearray(n)
    if base_path:
        with open(base_path, 'rb') as b:
            b.seek(lo)
            got = b.read(n)
        data[:len(got)] = got
        known[:] = b'\x01' * n
    with open(log_path, 'rb') as f:
        for i in among:
            r = records[i]
            a, z = max(lo, r['offset']), min(hi, r['offset'] + r['bytes'])
            if a >= z or 'mark' in r['flags']:
                continue
            if 'discard' in r['flags']:
                if discard == 'zero':
                    data[a - lo:z - lo] = bytes(z - a)
                    known[a - lo:z - lo] = b'\x01' * (z - a)
            elif 'pos' in r:
                f.seek(r['pos'] + a - r['offset'])
                got = f.read(z - a)
                if len(got) != z - a:
                    raise ValueError(f"log ends inside the data of record {r.get('i', i)}")
                data[a - lo:z - lo] = got
                known[a - lo:z - lo] = b'\x01' * (z - a)
            elif is_write(r):
                known[a - lo:z - lo] = bytes(z - a)
    return data, known


def compare(x, y):
    """Two (bytes, known) of one range -> True where a byte known in both
    differs, else None where a byte is unknown in either, else False."""
    if not x[1].count(0) and not y[1].count(0):
        return x[0] != y[0]
    if any(p != q for p, q, kp, kq in zip(x[0], y[0], x[1], y[1]) if kp and kq):
        return True
    return None


def changes_at(log_path, records, w, at, base_path=None, discard='zero'):
    """Whether leaving write W out changes the image of prefix AT (records
    0 to AT - 1 applied) -> True, False, or None where the log does not
    say. Compared over W's own range only: nothing else differs."""
    v = records[w]
    if 'pos' not in v or w >= at:
        return None
    lo, hi = v['offset'], v['offset'] + v['bytes']
    near = [i for i in range(at) if records[i]['offset'] < hi and lo < records[i]['offset'] + records[i]['bytes']]
    return compare(image_bytes(log_path, records, near, lo, hi, base_path, discard),
                   image_bytes(log_path, records, [i for i in near if i != w], lo, hi, base_path, discard))


def build_controls(log_path, records, marks, find, intent, base_path, discard):
    """The controls of this log, each write's effect read from the log
    over BASE_PATH with discards as DISCARD makes them -> (the controls
    built, {name: why not} for those controls() could not build,
    {name: {candidates, qualified, unsettled}} for drop and reorder)."""
    def effect(w, at):
        return changes_at(log_path, records, w, at, base_path, discard)
    built, unbuilt, counts = [], {}, {}
    for c in controls(records, marks, find, intent, effect):
        if 'candidates' in c:
            counts[c['name']] = {k: c[k] for k in ('candidates', 'qualified', 'unsettled')}
        if 'not_built' in c:
            unbuilt[c['name']] = c['not_built']
        else:
            built.append(c)
    return built, unbuilt, counts


def same_as_before(log_path, records, i, base_path=None, discard='zero'):
    """Whether write I's bytes are what the device held there just before
    it -> True, False, or None where the log does not say: a byte of its
    place that no earlier record nor BASE_PATH (the device before the
    first record) gives, or a write with no data in the log. Every
    earlier write and discard over its place counts (image_bytes)."""
    v = records[i]
    if 'pos' not in v:
        return None
    lo, hi = v['offset'], v['offset'] + v['bytes']
    near = [k for k in range(i) if records[k]['offset'] < hi and lo < records[k]['offset'] + records[k]['bytes']]
    own = image_bytes(log_path, records, [i], lo, hi)
    differs = compare(image_bytes(log_path, records, near, lo, hi, base_path, discard), own)
    return None if differs is None else not differs


def victim_facts(log_path, records, victim, base_path=None, discard='zero'):
    """What can be said from the log alone about the block a control withholds.

    A control that is not caught needs explaining, and these are the
    cheap explanations: the write changed nothing, the same block went
    to another place as well (ZFS keeps two or three copies of its
    metadata), or it was overwritten soon after.
    """
    v = records[victim]
    lo, hi = v['offset'], v['offset'] + v['bytes']
    facts = {'copies': [], 'earlier': None, 'later': None, 'same_as_before': None}
    with open(log_path, 'rb') as f:
        f.seek(v['pos'])
        data = f.read(v['bytes'])
        facts['zeros'] = not any(data)
        # An intent-log block starts with a chain header whose checksum
        # field begins, 144 bytes in, with the magic of an embedded checksum.
        facts['intent_log'] = data[144:152] == struct.pack('<Q', ZEC_MAGIC)
        for r in records:
            if 'pos' not in r:
                continue
            overlaps = r['offset'] < hi and lo < r['offset'] + r['bytes']
            if r['i'] != victim and overlaps:
                if r['i'] < victim:
                    facts['earlier'] = r['i']
                elif facts['later'] is None:
                    facts['later'] = r['i']
            if r['bytes'] < len(data):
                continue
            f.seek(r['pos'])
            payload = f.read(r['bytes'])
            at = payload.find(data)
            while at >= 0:
                if not (r['i'] == victim and at == 0) and len(facts['copies']) < 16:
                    facts['copies'].append({'record': r['i'], 'offset': r['offset'] + at})
                at = payload.find(data, at + len(data))
    facts['same_as_before'] = same_as_before(log_path, records, victim, base_path, discard)
    return facts


def facts_text(facts):
    c = facts['copies']
    parts = ['all zeros' if facts['zeros'] else None,
             'its bytes start as an intent-log block does' if facts.get('intent_log') else None,
             'the device already held the same bytes there' if facts['same_as_before'] else None,
             (f"the same bytes are also written at {len(c)} other place(s): "
              + ', '.join(f"record {x['record']} at byte {x['offset']}" for x in c[:4])) if c else 'no other write in the log carries the same bytes',
             f"that place is next written by record {facts['later']}" if facts['later'] is not None else 'that place is not written again',
             f"and was last written by record {facts['earlier']}" if facts['earlier'] is not None else 'and was not written earlier in the log']
    text = '; '.join(x for x in parts if x)
    b = facts.get('blocks')
    if b:
        text += '. By zdb, on the true image, it holds ' + '; '.join(
            f"copy {x['copy'] + 1} of {x['of']} of a level-{x['level']} `{x['type']}` block (objset {x['objset']}, object {x['object']})"
            for x in b[:6])
    elif b is not None:
        text += '. zdb lists no live block there on the true image at the end of the checked range'
    g = facts.get('blocks_in_group')
    if g:
        text += f"; at the first point of its own transaction group zdb lists {len(g)} block(s) there, so its group reached it"
    elif g is not None:
        text += '; nor at the first point of its own transaction group: no uberblock reached it'
    return text


# ------------------------------------------------------------- running
# How long run() waits for a child it has killed with SIGKILL. A child
# asleep in the kernel does not die: a read of a damaged pool's file, or
# I/O on a suspended pool or on a ublk device with no server.
# subprocess.run waits for such a child for ever after its kill (run
# 47041021840: node B on the power-cut rig's control, two hours to the
# job's limit), so run() leaves it behind, as tests/lib/lim.sh does.
KILL_WAIT_S = 10
# Each child run() left behind: (the command, what it was doing). A rig that
# finds this grown stops touching ZFS: the machine is no longer clean.
LEFT_BEHIND = []


def stuck(pid):
    """What a child that a kill did not end is doing -> one line: its state, wchan, kernel stack."""
    said = []
    for name in ('stat', 'wchan', 'stack'):
        try:
            with open(f'/proc/{pid}/{name}', errors='replace') as f:
                text = f.read()
            if name == 'stat':
                text = text.rsplit(') ', 1)[-1][:1] or '?'
        except OSError as e:
            text = f'unread ({e.strerror})'
        said.append(f"{name} {' | '.join(text.split(chr(10))[:12]).strip() or '-'}")
    return '; '.join(said)


def group_left(pgid):
    """The processes of process group PGID that are still there, zombies not counted -> [pid]."""
    left = []
    for d in os.listdir('/proc'):
        if not d.isdigit():
            continue
        try:
            with open(f'/proc/{d}/stat', errors='replace') as f:
                rest = f.read().rsplit(') ', 1)[-1].split()
        except OSError:
            continue
        # After the command's name: state, ppid, pgrp.
        if len(rest) > 2 and rest[2] == str(pgid) and rest[0] != 'Z':
            left.append(int(d))
    return left


def run(cmd, timeout=300):
    """Run a command -> (exit code, output, seconds). Never raises for a command that hangs or cannot start,
    and never waits for a child that SIGKILL does not end: after KILL_WAIT_S it is left behind, and the
    result is 124 with what the child was doing (stuck()). The output goes to a file, not a pipe, so a
    child that has ended is not waited for while something it started holds its output open.

    The child leads a process group of its own (second look at #201, D13). At the limit the whole group
    is killed, so a command a shell started is not left running when the shell is killed, and whatever
    of the group is still there KILL_WAIT_S after the kill is left behind and recorded with the child.
    A command that ends by itself is not touched: what it started in the background (a server a set-up
    command starts) is the caller's."""
    t0 = time.monotonic()
    with tempfile.TemporaryFile() as out_f:
        try:
            p = subprocess.Popen(cmd, stdout=out_f, stderr=subprocess.STDOUT, start_new_session=True)
        except OSError as e:
            return 127, f'{cmd[0]}: {e}', time.monotonic() - t0
        note = ''
        try:
            rc = p.wait(timeout)
        except subprocess.TimeoutExpired:
            rc = 124
            note = f'\nTIMEOUT after {timeout}s'
            end = time.monotonic() + KILL_WAIT_S
            try:
                os.killpg(p.pid, signal.SIGKILL)
            except OSError:
                p.kill()
            said = []
            try:
                p.wait(KILL_WAIT_S)
            except subprocess.TimeoutExpired:
                # Popen's own clean-up reaps it later, without waiting.
                said.append(stuck(p.pid))
            others = [x for x in group_left(p.pid) if x != p.pid]
            while others and time.monotonic() < end:
                time.sleep(0.2)
                others = [x for x in group_left(p.pid) if x != p.pid]
            said += [f'pid {x} of its group: {stuck(x)}' for x in others[:4]]
            if said:
                LEFT_BEHIND.append((' '.join(map(str, cmd))[:200], ' / '.join(said)))
                note += f'; still there {KILL_WAIT_S}s after SIGKILL, left behind: {" / ".join(said)}'
        out_f.seek(0)
        # As text=True read it: undecodable bytes replaced, newlines made \n.
        out = out_f.read().decode(errors='replace').replace('\r\n', '\n').replace('\r', '\n')
    return rc, out + note, time.monotonic() - t0


class Rig:
    def __init__(self, args):
        self.a = args
        self.provider = shlex.split(args.provider) if args.provider else [sys.executable, os.path.join(HERE, 'logwrites.py')]
        self.index_path = os.path.join(args.work, 'index.json')
        self.imgdir = os.path.join(args.work, 'img')
        self.image = os.path.join(self.imgdir, 'replay.img')
        self.alt = os.path.join(args.work, 'alt')
        with open(args.manifest) as f:
            self.manifest = [line.split()[:2] for line in f if line.strip()]
        self.at = 0
        self.sched_path = None
        self.busy = []                  # what held the pool at each refused export attempt
        self.exports = 0                # exports tried, so that the records of one export can be told apart
        self.forced = []                # busy exports that went to -f after every wait
        os.makedirs(self.imgdir, exist_ok=True)
        os.makedirs(self.alt, exist_ok=True)
        # zdb cannot open a pool without its log device. Where the log
        # device is not under test, its image from the time of the base
        # image stands beside every prefix: the pool opens, and its
        # intent-log chains simply end there.
        self.logdev = getattr(args, 'log_device_image', '')
        if self.logdev:
            rc, out, _ = run(['cp', '--sparse=always', self.logdev, os.path.join(self.imgdir, 'log-device.img')])
            if rc:
                sys.exit(f'copying the log device image failed: {out}')

    # image provider
    def make_index(self):
        rc, out, _ = run(self.provider + ['index', '--log', self.a.log, '--dev-bytes', str(os.path.getsize(self.a.base)),
                                          '--out', self.index_path])
        if rc:
            sys.exit(f'provider index failed: {out}')
        with open(self.index_path) as f:
            return json.load(f)

    def reset(self, schedule=None):
        """A fresh image at prefix 0: a copy of the base."""
        if os.path.exists(self.image):
            os.unlink(self.image)
        rc, out, _ = run(['cp', '--sparse=always', self.a.base, self.image])
        if rc:
            sys.exit(f'copying the base image failed: {out}')
        self.at = 0
        self.sched_path = None
        if schedule is not None:
            self.sched_path = os.path.join(self.a.work, 'schedule.json')
            with open(self.sched_path, 'w') as f:
                json.dump(schedule, f)

    def advance(self, n):
        if n < self.at:
            raise ValueError('the image only moves forward')
        if n == self.at:
            return 0.0
        cmd = self.provider + ['advance', '--log', self.a.log, '--index', self.index_path, '--image', self.image,
                               '--from', str(self.at), '--to', str(n), '--discard', getattr(self.a, 'discard', 'zero')]
        if self.sched_path:
            cmd += ['--schedule', self.sched_path]
        rc, out, t = run(cmd)
        if rc:
            sys.exit(f'provider advance {self.at}..{n} failed: {out}')
        self.at = n
        return t

    # checks
    def export(self):
        """Export the pool -> (exit code, output).

        A busy export says nothing of the image, but a pool left imported
        stops every later check. So an export the kernel calls busy is
        tried again after each of EXPORT_WAITS, and what held the pool
        is recorded at each refusal (`held`). Then `-f`, as before, which
        cannot clear a busy pool (see EXPORT_WAITS) but does no harm. Any
        other failure goes to `-f` at once.
        """
        self.exports += 1
        busy = False
        for wait in EXPORT_WAITS + (None,):
            rc, out, _ = run(['zpool', 'export', self.a.pool], 120)
            if rc == 0:
                return rc, out
            if 'busy' not in out:
                break
            busy = True
            self.held(out, wait)
            if wait is None:
                break
            time.sleep(wait)
        rc, out, _ = run(['zpool', 'export', '-f', self.a.pool], 120)
        if busy:
            self.forced.append({'export': self.exports, 'at': self.at, 'rc': rc})
        return rc, out

    def held(self, said, wait):
        """What can hold the pool at a refused export -> recorded in `self.busy` and printed.

        Its mounts under the rig's alternate root. When its file system
        is still mounted there, the processes with a file open in it
        (`fuser -vm`); on a directory that is no longer a mount point,
        fuser would name every process on the runner's own disk, so it
        is not asked. And the ZFS commands running (ZFS_COMMANDS), the
        only processes that can hold the pool once it is unmounted:
        "pool is busy" comes from the export ioctl, after the unmount.
        `wait` None means `-f` comes next.
        """
        try:
            with open('/proc/mounts') as f:
                mounts = [w[1] for w in (line.split() for line in f) if len(w) > 1 and w[1].startswith(self.alt)]
        except OSError as e:
            mounts = [f'/proc/mounts: {e}']
        mp = self.alt + self.a.mountpoint
        if mp in mounts:
            _, fu, _ = run(['fuser', '-vm', mp], 30)
            holders = fuser_holders(fu)
        else:
            fu, holders = 'not asked: not mounted', []
        _, ps, _ = run(['ps', '-eo', 'pid=,etimes=,comm=,args='], 30)
        procs = zfs_processes(ps)
        b = {'export': self.exports, 'at': self.at, 'said': said.strip()[-200:], 'retry_in_s': wait,
             'mounted': mp in mounts, 'fuser': fu.strip()[:1000], 'holders': holders, 'zfs_processes': procs,
             'mounts': mounts}
        self.busy.append(b)
        print(f"export of {self.a.pool} busy at prefix {self.at}: "
              + (f'tried again in {wait} s' if wait is not None else 'now -f') + '; '
              + held_text(b) + f"; mounts under the alternate root: {', '.join(mounts) or 'none'}", flush=True)

    def leftover(self):
        """Why an import now could not be judged, or None.

        A pool of this name that is still imported, after an export that
        failed, makes the next import fail whatever the image holds. That
        must read as the rig failing, never as a verdict on the image.
        Only "no such pool" with exit code 1 means there is none.
        """
        rc, out, _ = run(['zpool', 'list', '-H', '-o', 'name', self.a.pool], 60)
        if rc == 0:
            return f'rig: a pool named {self.a.pool} {LEFT_IMPORTED}'
        if rc == 1 and 'no such pool' in out:
            return None
        if rc in RIG_RC:
            return stage('zpool list', rc)
        return f'rig: zpool list failed with code {rc}'

    # Each check below is layered: a step that sets something up, the
    # steps inside it, and its cleanup. Cleanup that fails replaces the
    # result of what ran inside only when that passed (after_cleanup): a
    # failure found inside stays, since it was found before the cleanup.
    # What a failed cleanup left behind (a pool, a snapshot, a loop
    # device) is found by the next prefix.
    def light(self, files):
        """Read-only import, mount, verify -> (stage that failed or None, detail, seconds by stage)."""
        t = {}
        left = self.leftover()
        if left:
            return left, '', t
        rc, out, _ = run(['losetup', '-r', '--find', '--show', self.image])
        if rc:
            return 'losetup', out.strip(), t
        loop = out.strip()
        try:
            res = self.light_on(loop, files, t)
        except BaseException:
            run(['losetup', '-d', loop])
            raise
        rc, out, _ = run(['losetup', '-d', loop])
        if rc:
            res = after_cleanup(res, 'losetup -d', out)
        return res[0], res[1], t

    def light_on(self, loop, files, t):
        rc, out, t['import'] = run(['zpool', 'import', '-d', loop, '-o', 'readonly=on', '-o', 'cachefile=none',
                                    '-N', '-m', '-f', '-R', self.alt, self.a.pool], 180)
        if rc:
            return stage('import', rc), out.strip()[-400:]
        try:
            res = self.light_imported(files, t)
        except BaseException:
            self.export()
            raise
        rc, out = self.export()
        if rc:
            res = after_cleanup(res, 'export', out)
        return res

    def verify(self, files):
        """The first `files` files of the manifest, in the mounted pool -> what is wrong with the first bad one, or None."""
        root = self.alt + self.a.mountpoint
        for want, name in self.manifest[:files]:
            try:
                h = hashlib.sha256()
                with open(os.path.join(root, name), 'rb') as f:
                    for chunk in iter(lambda: f.read(1 << 20), b''):
                        h.update(chunk)
            except OSError as e:
                return f'{name}: {e}'
            if h.hexdigest() != want:
                return f'{name}: checksum differs'
        return None

    def light_imported(self, files, t):
        rc, out, t['mount'] = run(['zfs', 'mount', self.a.pool], 60)
        if rc:
            return stage('mount', rc), out.strip()[-400:]
        t0 = time.monotonic()
        bad = self.verify(files)
        if bad:
            return 'verify', bad
        t['verify'] = time.monotonic() - t0
        return None, ''

    SNAP = 'skz-replay-snap'

    def deep(self, fsynced=0, scrub=True):
        """Writable import of a throwaway snapshot, and a scrub -> (failure or None, detail, seconds).

        With `fsynced` files, also the fsync promise: mounting the
        writable pool replays the intent log, and after that every file
        whose fsync had returned must be there and whole. This is only
        asked where the intent log is on the image. Without `scrub`,
        only that: the import, the replay and the files.
        """
        self.fsynced, self.scrub = fsynced, scrub
        t0 = time.monotonic()
        left = self.leftover()
        if left:
            return left, '', time.monotonic() - t0
        cow = os.path.join(self.a.work, 'cow.img')
        with open(cow, 'wb') as f:
            f.truncate(2 << 30)
        loops = []
        try:
            res = self.deep_loops(cow, loops)
        finally:
            failed = [(lo, run(['losetup', '-d', lo])) for lo in loops]
            if os.path.exists(cow):
                os.unlink(cow)
        for lo, (rc, out, _) in failed:
            if rc:
                res = after_cleanup(res, 'losetup -d', out)
        return res[0], res[1], time.monotonic() - t0

    def deep_loops(self, cow, loops):
        for cmd in (['losetup', '-r', '--find', '--show', self.image], ['losetup', '--find', '--show', cow]):
            rc, out, _ = run(cmd)
            if rc:
                return 'losetup', out.strip()
            loops.append(out.strip())
        sectors = os.path.getsize(self.image) // 512
        rc, out, _ = run(['dmsetup', 'create', self.SNAP, '--table', f'0 {sectors} snapshot {loops[0]} {loops[1]} N 8'])
        if rc:
            return 'dm-snapshot', out.strip()
        try:
            res = self.deep_snapshot()
        except BaseException:
            run(['dmsetup', 'remove', self.SNAP])
            raise
        for _ in range(20):
            rc, out, _ = run(['dmsetup', 'remove', self.SNAP])
            if rc == 0:
                break
            time.sleep(0.25)
        if rc:
            res = after_cleanup(res, 'dm-snapshot remove', out)
        return res

    def deep_snapshot(self):
        rc, out, _ = run(['zpool', 'import', '-d', f'/dev/mapper/{self.SNAP}', '-o', 'cachefile=none', '-N', '-m', '-f',
                          '-R', self.alt, self.a.pool], 180)
        if rc:
            return stage('import (writable)', rc), out.strip()[-400:]
        try:
            res = self.deep_imported()
        except BaseException:
            self.export()
            raise
        rc, out = self.export()
        if rc:
            res = after_cleanup(res, 'export', out)
        return res

    def deep_imported(self):
        if self.scrub:
            rc, out, _ = run(['zpool', 'scrub', '-w', self.a.pool], 600)
            if rc:
                return stage('scrub', rc), out.strip()[-400:]
            rc, out, _ = run(['zpool', 'status', '-p', self.a.pool], 60)
            if rc:
                return 'status', out.strip()[-400:]
            bad = scrub_verdict(out)
            if bad:
                return 'scrub', bad
        if self.fsynced:
            rc, out, _ = run(['zfs', 'mount', self.a.pool], 120)
            if rc:
                return stage('mount (writable)', rc), out.strip()[-400:]
            bad = self.verify(self.fsynced)
            if bad:
                return 'fsync', f'of {self.fsynced} files whose fsync had returned, {bad}'
        return None, ''

    def copies(self):
        """The every-copy check on the image as it is -> (failure or None, detail, seconds, counts)."""
        t0 = time.monotonic()
        rc, out, _ = run(['zdb', '-e', '-p', self.imgdir, '-bbbbb', self.a.pool], 300)
        failed, detail, counts = every_copy_verdict(rc, out, self.image)
        return failed, detail, time.monotonic() - t0, counts

    def point(self, n, files, deep, copies=False, fsynced=0):
        """All the checks due at prefix n. A check runs only if those before it passed.

        `deep` is True for the scrub (with the fsync check, where there
        are fsynced files to ask for), 'fsync' for the fsync check
        without the scrub, False for neither.
        """
        res = {'n': n, 'files': files, 't_advance': self.advance(n)}
        t0 = time.monotonic()
        failed, detail, t = self.light(files)
        res['t_light'] = time.monotonic() - t0
        res['t'] = t
        if failed is None and deep:
            failed, detail, t = self.deep(fsynced, scrub=deep is True)
            res['t_deep' if deep is True else 't_fsync'] = t
            res['fsynced'] = fsynced
            if failed:
                failed = 'fsync: files' if failed == 'fsync' else 'deep: ' + failed
        if failed is None and copies:
            failed, detail, res['t_copies'], res['copies'] = self.copies()
        res['ok'] = failed is None
        if failed:
            res['failed'], res['detail'] = failed, detail
        return res


def scrub_verdict(status):
    """None when `zpool status -p` shows a scrub that found nothing, else what it found."""
    errors = 0
    scan = verdict = ''
    for line in status.splitlines():
        f = line.split()
        if len(f) >= 5 and all(x.isdigit() for x in f[2:5]):
            errors += sum(int(x) for x in f[2:5])
        if line.strip().startswith('scan:'):
            scan = line.strip()
        if line.startswith('errors:'):
            verdict = line.strip()
    if errors or 'with 0 errors' not in scan or 'repaired 0B' not in scan or 'No known data errors' not in verdict:
        return f'{errors} errors counted on the vdevs; {scan}; {verdict}'
    return None


def pct(xs, p):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(p * len(xs)))] if xs else float('nan')


def main():
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('--log', required=True, help='the write log the provider reads')
    ap.add_argument('--base', required=True, help='image of the device before the first record')
    ap.add_argument('--manifest', required=True, help='"sha256 name" per file, in the order the files were completed')
    ap.add_argument('--pool', required=True)
    ap.add_argument('--mountpoint', required=True, help='mountpoint property of the pool root dataset')
    ap.add_argument('--work', required=True)
    ap.add_argument('--out', required=True)
    ap.add_argument('--provider', default='', help='image provider command (default: logwrites.py)')
    ap.add_argument('--budget-s', type=float, default=840, help='seconds for the main pass')
    ap.add_argument('--deep-budget-s', type=float, default=240, help='seconds of deep checks inside the main pass')
    ap.add_argument('--seed', type=int, default=1)
    ap.add_argument('--replay-log', default='', help='path of xfstests replay-log, as a witness for the provider')
    ap.add_argument('--require-witness', action='store_true', help='fail when the witness comparison did not run')
    ap.add_argument('--copies-budget-s', type=float, default=300, help='seconds of every-copy checks in the main pass')
    ap.add_argument('--log-device-image', default='',
                    help="image of the pool's log device as it was when the base image was taken, where the pool has one")
    ap.add_argument('--fsync-check', action='store_true',
                    help='the intent log is on the image: after a writable import, files whose fsync returned must be there')
    ap.add_argument('--discard', choices=('zero', 'skip'), default='zero',
                    help='what a discarded range holds afterwards: zeros (the harsher), or what was there')
    args = ap.parse_args()
    os.makedirs(args.out, exist_ok=True)
    rig = Rig(args)
    idx = rig.make_index()
    records = idx['records']
    total = len(records)
    marks = parse_marks(records)
    res = {'records': total, 'marks': len(marks), 'files': len(rig.manifest), 'sectorsize': idx['sectorsize'],
           'write_bytes': sum(r['bytes'] for r in records if is_write(r)),
           'discards': sum(1 for r in records if 'discard' in r['flags']),
           'discard_bytes': sum(r['bytes'] for r in records if 'discard' in r['flags']), 'discard_mode': args.discard}
    groups = group_points(records)
    fmarks = fsync_marks(records) if args.fsync_check else []
    res['fsync_marks'] = len(fmarks)
    if args.fsync_check and not fmarks:
        sys.exit('the fsync check was asked for, but the log has no fsync marks')

    def due(n):
        """Files the scrub's writable import must show at prefix n: synced ones, and fsynced ones where that is asked."""
        return max(files_at(marks, n), fsynced_at(fmarks, n)) if fmarks else 0

    print(f"log: {total} records, {len(marks)} marks, {res['write_bytes'] >> 20} MiB written, {len(rig.manifest)} files", flush=True)
    trouble = manifest_trouble(marks, len(rig.manifest))
    if trouble:
        sys.exit(trouble)

    # Calibration: a few prefixes spread over the log, two with the deep check.
    rig.reset()
    cal = []
    flush = flush_points(records)
    cal_copies = {g[0] for g in spread(groups, 2)}
    cal_pts = sorted(set(spread(range(total + 1), 8)) | set(spread(flush, 2)) | cal_copies)
    for n in cal_pts:
        r = rig.point(n, files_at(marks, n), n in set(spread(flush, 2)), n in cal_copies, due(n))
        r['kind'] = 'calibration'
        cal.append(r)
        print(f"calibration {n}: {'ok' if r['ok'] else 'FAILED ' + r['failed']} light {r['t_light']:.2f}s"
              + (f" deep {r['t_deep']:.2f}s" if 't_deep' in r else '')
              + (f" every-copy {r['t_copies']:.2f}s" if 't_copies' in r else ''), flush=True)
    t_light = statistics.mean(r['t_light'] + r['t_advance'] for r in cal)
    deeps = [r['t_deep'] for r in cal if 't_deep' in r]
    t_deep = statistics.mean(deeps) if deeps else 5.0
    budget_points = max(4, int(args.budget_s * 0.9 / t_light))
    deep_points = max(1, int(args.deep_budget_s / t_deep))
    kind, deep, avail = plan(records, budget_points, deep_points, args.seed)
    # The every-copy check: the first point of every transaction group
    # and the two ends, whatever it costs; then as many last points as
    # the budget leaves, spread over the run.
    tc = [r['t_copies'] for r in cal if 't_copies' in r]
    t_copies = statistics.mean(tc) if tc else 2.0
    firsts = {f for f, _ in groups} | {0, total}
    room = int(args.copies_budget_s / t_copies) - len(firsts)
    lasts = sorted({la for _, la in groups} - firsts)
    copies_at = firsts | set(spread(lasts, max(0, room)))
    for n in copies_at:
        kind.setdefault(n, 'group')
    # The fsync promise is judged where it starts to hold: at the prefix
    # that ends with a file's fsync mark. By the next flush boundary a
    # transaction group may already hold the file, and a lost intent-log
    # block would no longer show.
    fsync_at = {pos for pos, _ in fmarks}
    for n in fsync_at:
        kind.setdefault(n, 'fsync')

    def how_deep(n, scrub_at):
        """The scrub where it is due; at a file's fsync mark the fsync check alone; else nothing."""
        return True if n in scrub_at else 'fsync' if n in fsync_at else False
    avail['groups'] = len(groups)
    res['calibration'] = {'points': len(cal), 't_light_mean': t_light, 't_deep_mean': t_deep, 't_copies_mean': t_copies,
                          'budget_points': budget_points, 'deep_points': deep_points, 'copies_points': len(copies_at)}
    res['available'] = avail
    print(f'plan: {len(kind)} prefixes of {total + 1} ({budget_points} fit the budget at {t_light:.2f}s each), '
          f'{len(deep)} deep checks at {t_deep:.2f}s each, {len(copies_at)} every-copy checks at {t_copies:.2f}s each '
          f'for {len(groups)} transaction groups', flush=True)

    # Main pass, in order, on one image.
    rig.reset()
    points, failures = list(cal), [r for r in cal if not r['ok']]
    start = time.monotonic()
    skipped = 0
    extra = 0.0                         # seconds spent in scrubs, fsync checks and every-copy checks
    required = deep | copies_at | fsync_at      # these carry a check that a coverage floor asks for
    for j, n in enumerate(sorted(kind)):
        over = time.monotonic() - start - extra
        # Out of time for light checks: random prefixes go first; a
        # flush boundary and a prefix that carries a required check never.
        if n not in required and (kind[n] == 'random' and over > args.budget_s
                                  or kind[n] == 'ub_window' and over > args.budget_s * 1.25):
            skipped += 1
            continue
        r = rig.point(n, files_at(marks, n), how_deep(n, deep), n in copies_at, due(n))
        extra += r.get('t_deep', 0) + r.get('t_fsync', 0) + r.get('t_copies', 0)
        r['kind'] = kind[n]
        points.append(r)
        if not r['ok']:
            failures.append(r)
            print(f"FAILED prefix {n} ({kind[n]}): {r['failed']}: {r['detail']}", flush=True)
            if len(failures) >= 25:
                print('25 failures: stopping the main pass', flush=True)
                break
        if j % 200 == 0:
            print(f'  {j} of {len(kind)} prefixes, {time.monotonic() - start:.0f}s', flush=True)
    res['main_pass_s'] = time.monotonic() - start
    res['coverage'] = cov = coverage(records, points, groups=groups, fsync_points=fsync_at if fmarks else None)
    for e in cov['errors']:
        print(f'::error title=replay rig, coverage::{e}', flush=True)
    for w in cov['warnings']:
        print(f'::warning title=replay rig, coverage::{w}', flush=True)
    res['skipped_for_time'] = skipped

    # The provider against xfstests replay-log. First the image the main
    # pass ended on, which was reached through thousands of small steps;
    # then a fresh image at a prefix that lies between two writes.
    witness = []
    other = os.path.join(args.work, 'witness.img')

    def replay_log_image(n):
        run(['cp', '--sparse=always', args.base, other])
        cmd = [args.replay_log, '--log', args.log, '--replay', other, '--limit', str(n)]
        # replay-log makes a discarded range zeros on a file; --no-discard leaves it.
        rc, out, _ = run(cmd + (['--no-discard'] if args.discard == 'skip' else [])) if n else (0, '', 0)
        same = rc == 0 and run(['cmp', '-s', rig.image, other])[0] == 0
        return {'n': n, 'rc': rc, 'same': same, 'tail': out.strip()[-200:]}

    if args.replay_log:
        if rig.at == total:
            witness.append(dict(replay_log_image(total), what="the main pass's final image"))
        between = [n for n in range(1, total) if is_write(records[n - 1]) and is_write(records[n])]
        for n, what in ((min(between, key=lambda n: abs(n - total // 2)) if between else total // 2, 'between two writes'),
                        (total, 'the end')):
            rig.reset()
            rig.advance(n)
            witness.append(dict(replay_log_image(n), what=what))
        for w in witness:
            print(f"replay-log at prefix {w['n']} ({w['what']}): {'same image' if w['same'] else 'DIFFERENT'} (rc {w['rc']})",
                  flush=True)
        if os.path.exists(other):
            os.unlink(other)

    # zdb's own checksum pass at the end, as a second opinion on the
    # rig's checksums: both must find the true image clean.
    rig.reset()
    rig.advance(total)
    rc, out, t = run(['zdb', '-e', '-p', rig.imgdir, '-bcc', args.pool], 300)
    said = [ln.strip() for ln in out.splitlines() if re.search(r'ASSERT|VERIFY|PANIC|rror|cannot|leak', ln)][:3]
    res['zdb_cc'] = {'n': total, 'rc': rc, 's': t, 'said': ' | '.join(said)[:500]}
    print(f'zdb -e -bcc at the end: rc {rc} in {t:.1f}s', flush=True)
    if rc:
        print(f"::error title=replay rig::zdb -bcc on the final image: exit code {rc}: {res['zdb_cc']['said']}", flush=True)
    res['witness'] = witness
    witness_ok, res['witness_verdict'] = witness_verdict(witness, args.require_witness)
    if not witness_ok:
        print(f"::error title=replay rig::provider against replay-log: {res['witness_verdict']}", flush=True)

    # Negative controls: wrong replays, judged against EXPECTED.
    ctl = []
    find, intent, absent = control_sources(args.log, records, bool(fmarks))
    for name, why in absent.items():
        print(f'control {name}: not built: {why}', flush=True)
    built, unbuilt, res['control_candidates'] = build_controls(args.log, records, marks, find, intent, args.base,
                                                               args.discard)
    for name, n in res['control_candidates'].items():
        print(f"control {name}: {n['candidates']} candidate write(s), {n['qualified']} change the image at flush A, "
              f"{n['unsettled']} unsettled", flush=True)
    for name, why in unbuilt.items():
        print(f"::error title=replay rig::control {name}: not built: {why}", flush=True)
    for c in built:
        if c.get('set_aside'):
            print(f"control {c['name']}: {len(c['set_aside'])} write(s) set aside as changing nothing at flush A "
                  f"({', '.join(map(str, c['set_aside'][:10]))}); the rule's position was record {c['rule']}", flush=True)
        rig.reset(c['schedule'])
        # The transaction-group points of the wrong replay itself, inside the range the control checks.
        lo, hi = c['points'][0], c['points'][-1]
        gp = group_points([records[i] for i in c['schedule']])
        ctl_copies = {n for pair in gp for n in pair if lo <= n <= hi}
        # And its fsync marks: where a file's promise starts to hold.
        ctl_fsync = {n for n in range(max(lo, 1), hi + 1)
                     if fmarks and records[c['schedule'][n - 1]].get('mark', '').startswith('fsync-')}
        pts = sorted(set(c['points']) | ctl_copies | ctl_fsync)
        deep_at = {n for n in pts if n and 'flush' in records[c['schedule'][n - 1]]['flags']}
        ctl_files, ctl_due = promised([records[i] for i in c['schedule']], bool(fmarks))
        results = [rig.point(n, ctl_files(n), True if n in deep_at else 'fsync' if n in ctl_fsync else False,
                             n in ctl_copies, ctl_due(n)) for n in pts]
        # What was withheld, kept whole: an uncaught control can then be explained after the run.
        v = records[c['victim']]
        if 'pos' in v:
            with open(args.log, 'rb') as f, open(os.path.join(args.out, f"victim-{c['name']}.bin"), 'wb') as o:
                f.seek(v['pos'])
                o.write(f.read(v['bytes']))
        checked = len(results)
        by, rig_errors, first = tally_control(results)
        facts = victim_facts(args.log, records, c['victim'], args.base, args.discard) if 'pos' in v else None
        # Which blocks the victim is, by the pool's own account: the
        # true image at the end of the control's range, listed by zdb.
        if facts is not None:
            rig.reset()
            rig.advance(hi)
            rc, out, _ = run(['zdb', '-e', '-p', rig.imgdir, '-bbbbb', args.pool], 300)
            v = records[c['victim']]
            facts['blocks'] = blocks_at(zdb_blocks(out)['bps'], v['offset'], v['offset'] + v['bytes']) if rc == 0 else None
            # And at the first point of the victim's own transaction
            # group: was the write ever reached by an uberblock? A block
            # freed since is not listed at the end either.
            g = own_group_point(records, c['victim'])
            facts['blocks_in_group'] = None
            if g is not None:
                rig.reset()
                rig.advance(g)
                rc, out, _ = run(['zdb', '-e', '-p', rig.imgdir, '-bbbbb', args.pool], 300)
                if rc == 0:
                    facts['blocks_in_group'] = blocks_at(zdb_blocks(out)['bps'], v['offset'], v['offset'] + v['bytes'])
        ctl.append({'name': c['name'], 'what': c['what'], 'victim': c['victim'], 'points': checked, 'facts': facts,
                    'class': victim_class(records, c['victim'], facts) if facts is not None else 'unknown',
                    'deep_points': len(deep_at), 'copies_points': len(ctl_copies), 'caught': first is not None,
                    'first': first, 'failed_by': by, 'rule': c.get('rule'), 'set_aside': c.get('set_aside', []),
                    'rig_errors': rig_errors})
        print(f"control {c['name']}: {'caught' if first else 'NOT CAUGHT'} over {checked} prefixes"
              + (f", first at {first['n']} by {first['failed']}" if first else '')
              + (f"; THE RIG FAILED at {len(rig_errors)} prefixes, first: {rig_errors[0]['failed']}" if rig_errors else ''),
              flush=True)
    res['controls'] = ctl
    res['control_rows'], res['gaps'], controls_ok = judge_controls(ctl, absent=absent, unbuilt=unbuilt)
    for g in res['gaps']:
        print(f"::warning title=replay rig, known gap::control {g['name']} is not caught: {g['gap']}", flush=True)
    for r in res['control_rows']:
        if not r['match']:
            print(f"::error title=replay rig::control {r['name']} ({r['class']}): expected {r['expected']}, "
                  f"observed {r['observed']}", flush=True)

    # The index goes with the results: a finding needs the records around it.
    run(['cp', rig.index_path, os.path.join(args.out, 'replay-index.json')])
    res['points'] = points
    res['failures'] = failures
    res['export_busy'] = rig.busy
    res['export_forced'] = rig.forced
    ok, against = job_verdict(failures, controls_ok, witness_ok, cov['errors'], res['zdb_cc']['rc'])
    res['exit_code'] = code = exit_code(ok, failures, ctl, res['control_rows'], witness_ok, res['zdb_cc']['rc'])
    with open(os.path.join(args.out, 'replay-results.json'), 'w') as f:
        json.dump(res, f, indent=1)
    with open(os.path.join(args.out, 'replay-summary.md'), 'w') as f:
        f.write(summary(res))
    print(summary(res))
    for a in against:
        print(f'the job fails: {a}', flush=True)
    if code == 2:
        print("::error title=replay rig::a pool was left imported: the rig's own error, not a verdict (exit 2)", flush=True)
    sys.exit(code)


def held_text(b):
    """One refused export's record -> what it shows held the pool, in words."""
    if b.get('mounted'):
        fs = 'its file system still mounted, held by ' + (', '.join(b['holders'][:4]) or 'no process fuser named')
    else:
        fs = 'its file systems already unmounted'
    return fs + '; ZFS commands running: ' + ('; '.join(b.get('zfs_processes', [])[:4]) or 'none')


def rig_lines(res):
    """The summary's lines on the rig's own state: an exit 2, and the busy exports."""
    out = []
    if res.get('exit_code') == 2:
        out.append("**Exit 2: a pool was left imported, the rig's own error and not a verdict.** Every check after "
                   'it says only that the pool is there. Nothing else stands against the image.\n')
    busy = res.get('export_busy') or []
    if busy:
        b = busy[0]
        exports = len({x['export'] for x in busy})
        forced = res.get('export_forced') or []
        gone = sum(1 for f in forced if f['rc'] == 0)
        out.append(f"Busy exports: {exports} ({len(busy)} refused attempts), "
                   + (f'{len(forced)} of them still busy after every wait and sent to -f, which exported {gone} '
                      f"and left {len(forced) - gone} imported (-f exit codes "
                      f"{', '.join(str(f['rc']) for f in forced[:6])})" if forced
                      else 'each exported when tried again')
                   + f". The first at prefix {b['at']}: {held_text(b)}. "
                   'What was seen at each is in `replay-results.json`, `export_busy` and `export_forced`.\n')
    return out


def candidates_text(counts):
    """build_controls' counts -> the summary's lines: for drop and
    reorder, how many data writes were candidates and how many of them
    change the image at flush A (the lead on #193: how often a group has
    none is learnt from these)."""
    return [f"`{name}` had {n['candidates']} candidate write(s): {n['qualified']} change the image at flush A, "
            f"{n['unsettled']} the log does not settle.\n" for name, n in sorted(counts.items())]


def summary(res):
    pts = [p for p in res['points'] if p.get('kind') != 'calibration']
    out = ['## Power-cut replay\n']
    av = res['available']
    out.append(f"Write log: {res['records']} records, {res['write_bytes'] >> 20} MiB written, {res['marks']} sync marks, "
               f"{res['files']} files, {av['flush']} flushes, {av['ub_writes']} uberblock writes.\n")
    verdict = 'every checked prefix imported and verified' if not res['failures'] else f"**{len(res['failures'])} prefixes FAILED**"
    out.append(f"Result: {verdict}. Main pass {res['main_pass_s']:.0f} s"
               + (f", {res['skipped_for_time']} planned prefixes skipped for time" if res['skipped_for_time'] else '') + '.\n')
    out.extend(rig_lines(res))
    out.append('| kind of prefix | in the log | checked | failed | light check s, mean / p95 |')
    out.append('|---|---|---|---|---|')
    for k, label, n_av in (('flush', 'flush boundary', av['flush']),
                           ('ub_window', f'within {WINDOW} records of an uberblock write', av['ub_window']),
                           ('random', 'any other, at random', av['other']),
                           ('group', 'taken only for the every-copy check', '–'),
                           ('fsync', 'taken only because it ends with an fsync mark', '–'), ('end', 'first and last', 2)):
        sel = [p for p in pts if p['kind'] == k]
        ts = [p['t_light'] + p['t_advance'] for p in sel]
        out.append(f"| {label} | {n_av} | {len(sel)} | {sum(1 for p in sel if not p['ok'])} | "
                   + (f"{statistics.mean(ts):.2f} / {pct(ts, 0.95):.2f} |" if ts else '– |'))
    ts = [p['t_light'] + p['t_advance'] for p in pts]
    deep = [p['t_deep'] for p in pts if 't_deep' in p]
    if ts:
        per = statistics.mean(ts)
        parts = {k: statistics.mean([p['t'].get(k, 0) for p in pts]) for k in ('import', 'mount', 'verify')}
        out.append(f"\nLight check: {per:.2f} s per prefix on average (import {parts['import']:.2f}, mount {parts['mount']:.2f}, "
                   f"verify {parts['verify']:.2f}, the rest is the loop device, the export and advancing the image). "
                   f"At that rate a 30-minute job covers about {int(1800 / per)} prefixes with no deep check.")
    if deep:
        out.append(f"\nScrub (writable import of a snapshot, then a scrub): {len(deep)} flush boundaries, "
                   f"{statistics.mean(deep):.2f} s each on average, {max(deep):.2f} s at most, "
                   f"{sum(1 for p in pts if 't_deep' in p and not p['ok'])} failed.")
    fs = [p for p in pts if p.get('fsynced')]
    if fs:
        ahead = [p['fsynced'] - p['files'] for p in fs]
        alone = [p['t_fsync'] for p in fs if 't_fsync' in p]
        cv = res.get('coverage', {})
        out.append(f"\nFsync check (in the same writable import, after the intent log is replayed: every file whose fsync had "
                   f"returned): {len(fs)} prefixes, among them {cv.get('fsync_checked', '?')} of {cv.get('fsync_marks', '?')} "
                   f"that end with a file's fsync mark (all are required), "
                   f"{sum(1 for p in fs if p.get('failed') == 'fsync: files')} failed. "
                   f"At {sum(1 for a in ahead if a > 0)} of them it covered files that no completed sync had yet promised, "
                   f"up to {max(ahead)} such files."
                   + (f" Where it ran without the scrub (at fsync marks that are not flush boundaries): {len(alone)} times, "
                      f"{statistics.mean(alone):.2f} s each on average." if alone else ''))
    cp = [p for p in pts if 't_copies' in p]
    if cp:
        tc = [p['t_copies'] for p in cp]
        last = cp[-1].get('copies', {})
        cov = res.get('coverage', {})
        out.append(f"\nEvery-copy check (zdb lists every block the newest uberblock reaches; the rig checksums every copy "
                   f"on the image; nothing is imported or written): {len(cp)} prefixes, {statistics.mean(tc):.2f} s each on "
                   f"average, {max(tc):.2f} s at most, {sum(1 for p in cp if not p['ok'])} failed. "
                   f"Transaction groups: {cov.get('groups', '?')}; checked right after the first uberblock write of "
                   f"{cov.get('group_firsts', '?')} (all are required) and just before the next group's of "
                   f"{cov.get('group_lasts', '?')} of {cov.get('group_lasts_total', '?')}. At the last one checked: "
                   f"{last.get('blocks', '?')} blocks in {last.get('copies', '?')} copies, {last.get('with_copies', '?')} "
                   f"blocks with more than one copy, {last.get('intent_log', '?')} intent-log blocks not judged.")
    z = res.get('zdb_cc')
    if z:
        out.append(f"\n`zdb -e -bcc` on the final image, as a second opinion on the rig's checksums: exit code {z['rc']} in "
                   f"{z['s']:.1f} s" + (f" — **{z['said']}**" if z['rc'] else '') + '.')
    if res.get('discards') is not None:
        out.append(f"\nDiscards in the log: {res['discards']}, covering {res.get('discard_bytes', 0) >> 10} KiB; a discarded "
                   f"range was made {'zeros' if res.get('discard_mode') == 'zero' else 'nothing new (left as it was)'} on the image.")
    cov = res.get('coverage')
    if cov:
        out.append(f"\nCoverage: {cov['flush'] - len(cov['flush_unchecked'])} of {cov['flush']} flush boundaries checked "
                   f"(all are required), the deep check at {cov['deep']} of them (at least {cov['deep_floor']} are required).")
        for e in cov['errors']:
            out.append(f'\n> [!CAUTION]\n> Coverage: {e}.')
        for w in cov['warnings']:
            out.append(f'\n> [!WARNING]\n> Coverage: {w}.')
    if not res.get('witness'):
        out.append(f"\nProvider against xfstests `replay-log`: **{res.get('witness_verdict', 'witness not run')}**.")
    if res.get('witness'):
        out.append('\nProvider against xfstests `replay-log`: '
                   + '; '.join(f"prefix {w['n']} ({w.get('what', '')}): {'same image' if w['same'] else 'DIFFERENT'}"
                               for w in res['witness']) + '.')
    out.append('\n### Negative controls\n')
    out += candidates_text(res.get('control_candidates', {}))
    if not res['controls']:
        out.append('**None could be built from this log.**')
        for r in res.get('control_rows', []):
            out.append(f"\n`{r['name']}`: expected {r['expected']}, observed {r['observed']}"
                       f"{'' if r['match'] else ' (**DIFFERS**)'}.")
    else:
        out.append('| control | what was done | prefixes checked (scrub, every-copy) | caught | first failure |')
        out.append('|---|---|---|---|---|')
        for c in res['controls']:
            first = f"prefix {c['first']['n']}: {c['first']['failed']}: {c['first']['detail'][:160]}" if c['first'] else '–'
            by = ', '.join(f'{k} {v}' for k, v in c['failed_by'].items())
            if c.get('rig_errors'):
                first += f"; **the rig failed** at {len(c['rig_errors'])} prefixes, first {c['rig_errors'][0]['failed']}"
            out.append(f"| {c['name']} | {c['what']} | {c['points']} ({c['deep_points']}, {c.get('copies_points', 0)}) | "
                       f"{'yes, ' + by if c['caught'] else 'no'} | {first.replace('|', '/')} |")
        out.append('\nAgainst what each control is expected to do today (`EXPECTED` in `replay_check.py`; '
                   'a difference fails the job):\n')
        out.append('| control | what its rule picked | expected | observed | |')
        out.append('|---|---|---|---|---|')
        for r in res.get('control_rows', []):
            out.append(f"| {r['name']} | {r.get('class') or '–'} | {r['expected']} | {r['observed']} | "
                       f"{'as expected' if r['match'] else '**DIFFERS**'} |")
        for r in res.get('control_rows', []):
            if r.get('not_built'):
                out.append(f"\n`{r['name']}` was not built: {r['not_built']}.")
        for r in res.get('control_rows', []):
            if r.get('note'):
                out.append(f"\n`{r['name']}` picked a write that is {r['class']}: not caught, and not a fault, because {r['note']}.")
        for g in res.get('gaps', []):
            out.append(f"\n> [!WARNING]\n> Known gap (`{g['name']}` is not caught): {g['gap']}")
        for c in res['controls']:
            if c.get('set_aside'):
                out.append(f"\n`{c['name']}` set aside {len(c['set_aside'])} write(s) that change nothing at flush A "
                           f"(records {', '.join(map(str, c['set_aside'][:10]))}"
                           f"{', ...' if len(c['set_aside']) > 10 else ''}); its rule's position was record {c['rule']}.")
        for c in res['controls']:
            if c.get('facts'):
                out.append(f"\nThe block withheld by `{c['name']}`: {facts_text(c['facts'])}.")
    if res['failures']:
        out.append('\n### Failures\n')
        for p in res['failures'][:25]:
            out.append(f"- prefix {p['n']} ({p.get('kind')}): {p['failed']}: {p['detail'][:300]}")
    return '\n'.join(out) + '\n'


if __name__ == '__main__':
    main()
