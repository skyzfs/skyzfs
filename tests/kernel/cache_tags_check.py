#!/usr/bin/env python3
"""The cache rig's course chtags and its control chtagsc (M3.8;
docs/skyzfs-m3-notes.md, "M3.8: design note", item 5, "Tags or depth:
the depth", item 6, step 7 as built in #259, and the rig plan, item 7):
writes held by the bound keep their tags; with more writes outstanding
than the device's depth, do the reads of present blocks go on?

Usage: cache_tags_check.py NAME DIR LOG BASE DEV_BYTES
       cache_tags_check.py reader FILE OUT STOP STACK

Called by cache_check.py (the cache rig's CUT_CHECK) for the two. What
the course recorded is in DIR/t (cache-tags-record.sh says each file).
The lines, each `KEY VERDICT DETAIL` in DIR/results.tsv. A file the
course should have left and did not is ERROR (the rig's), never a pass;
each pin reads its own field. ERROR is the rig's (the course did not
make the case it is about), FAILED a verdict on the daemon. A pin that
reads a status key no poll has (a daemon from before the key) is
WAITING, not FAILED.

The times: the poll (poll.tsv) is a status every CT_POLL_S; a poll's t is
its ms less the status's age_ms (when the daemon wrote it). The store's
outage is store.tsv's down to its up. The hold is from hold.tsv's held_ms
(the rig's first read of cache_hold `bound`) to the hold's end: the first
poll written after the store's return with cache_writes_held 0 (the
release poll). With no release poll the figures run to the last poll and
reads_go_on is ERROR. The most writes held in the hold is read from the
hold's own polls: cache_writes_held, and cache_writes_held_max where it
rose above its value before the hold. The reads (reads.tsv, the reader's: each read's begin and end
in ms, the same clock) are judged in the hold.

- start: status s2 (serve 2, before the store went down) says
  cache_volume 1 and cache_bound the bound the volume was made with.
- depth: s2's `depth` is the depth this course serves at: for chtags the
  daemon's sizing from zfs_vdev_max_active as serve 2 found it (vdev.txt;
  the next power of two at or above it, at least 64 and at most 256, 256
  where it is not a number: #259), for chtagsc CTL_DEPTH. Missing is
  ERROR. depth_device (INFO): the device's nr_requests.
- premise: premise.tsv says the lease held, upload_state idle and
  upload_eviction not_told before the store went down (the record makes
  it its error; ERROR here where the file is missing or says otherwise).
- eviction_off: every poll of the outage says upload_eviction not_told
  (no check could read the store); ERROR otherwise: the hold would not
  have lasted. WAITING where no poll has the key.
- hold_bound: the bound held writes: hold.tsv has a held_ms and a poll of
  the outage has cache_hold `bound` with cache_writes_held 1 or more.
  ERROR otherwise (the rig did not bring the volume there), with s2's
  regions written since the last cut against the share and the most
  cache_past_bound of the outage (the fallback taken instead of the
  hold). WAITING where no poll has cache_hold.
- reads_local: no poll from the store's going down to the hold's end has
  cache_reads_waiting above 0: a read that waits for a fetch with the
  store down stalls for that and not for a tag, which is the rig's error
  (ERROR). WAITING where no poll has the key.
- reached: whether the run had more writes outstanding than the depth.
  In the hold, the most writes ZFS had active at the device (`zpool
  iostat -q`'s syncq_write and asyncq_write activ, read by the header in
  iostat-head.txt) above the depth, or cache_writes_held_max at the
  depth (every tag held by a write): ok. INFO otherwise, with the
  figures (the lead's ruling on #260: runs 48954246662 and 48969033425
  never had more than a few tens outstanding at 256, even with the
  allocation throttle off, and the course does not force more). ERROR
  only where there is no hold or no depth. Under the control a run that
  did not reach it shows nothing: ctl_small_depth is ERROR there.
- reads_go_on (the pin): in the hold, no read took READ_LIMIT_MS or more
  and no READ_LIMIT_MS passed with no read ending (M3.8a's watcher's
  2 s), the hold's start and end counted as ends. FAILED otherwise.
  ERROR where there is no hold, the reader failed (reader.rc neither
  0 nor `limit`, its reads.tsv missing), no release poll was seen, or
  the reader was stopped (reader-stop.tsv) before the release poll: the
  reads do not cover the hold, and a gap there is the rig's.
- reads (INFO): the reads in the hold: count, p50, p99 and most latency,
  the longest gap, and the first stack reader-stack.txt kept.
- figures (INFO): the writers (writers.txt: how many, buffered or
  direct, the dataset's `direct`), the depth, the most writes held in the
  hold, the most writes ZFS
  had active and pending in the hold, the device's most inflight writes,
  the hold's length, the bound, the share, the most used and since-cut.
- workload: the writers ended within their limit after the store came
  back (work.tsv ended yes), each with 0. A writer's 3 (a write failed)
  or the limit is FAILED; 5 (the rig's temporary file) ERROR.
- sync: the `zpool sync` after the writers ended 0 (sync.tsv).
- not_failed: no lost.txt, every poll from the store's going down on
  (serve 2) and every status says serving; the polls between serve 1's
  stop and serve 2's start see no server and are not judged.
- after the work (not where the course was lost): pool_clean (`zpool
  status -p` after the sync), digests (every file of files.tsv and
  writers-files.tsv read back with its digest), scrub (`zpool scrub -w`
  ended 0, repaired nothing, 0 errors), pool_clean_read (after it).
- rescue (INFO, where the course was lost): the rescue's serve.
- course_PIN: a verdict the course recorded (verdicts.tsv), FAILED.

The control (chtagsc, `serve --depth CTL_DEPTH`, with cache-tags-record.sh's
CT_CTL_WRITERS writers copying with O_DIRECT, so that every writer has a
write held once the bound holds): the same pins are
judged and each is written as INFO, but an ERROR stays ERROR, a WAITING
stays WAITING, and a FAILED of the volume, the data or the pool
(INTEGRITY, course_*) stays FAILED. The line ctl_small_depth (review of
#260, B1): ERROR where any pin is ERROR (a read that waited for a fetch,
reads that do not cover the hold), where `depth` is not ok (the daemon
did not serve at CTL_DEPTH), or where the most writes held in the hold
is under CTL_DEPTH (the held writes never took every tag); then ok
(CAUGHT) where a pin EXPECTED names is FAILED; else WAITING where one of
them is WAITING; else FAILED.

What the course does not do: postgres under tpcb. The design note's
check names tpcb with M3.8a's writer and reader; the course drives four
sequential writers and the reader, and the tpcb leg moves to G2's exit
run (M3.9), which has postgres (the lead's ruling on #260).

Exit 1: a line FAILED. Exit 2: a line ERROR, none FAILED. Exit 0
otherwise.

`reader`: the course's reader. 128 KiB at random offsets of FILE, one at
a time with READ_PAUSE_S between, until STOP exists; each read's begin
and end (ms since the epoch) as a line of OUT. Where a read has not
ended READ_LIMIT_MS after it began, the kernel's stack of the reading
thread and its wchan go to STACK once for that read.
"""
import os
import random
import re
import sys
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import cache_check as cc  # noqa: E402
import cache_under_check as uc  # noqa: E402

RigError = cc.RigError

COURSES = {'chtags': 'sized', 'chtagsc': 'forced'}
CTL = {'forced': 'ctl_small_depth'}
# The pins a control must make FAILED, any one of them.
EXPECTED = {'forced': ('reads_go_on',)}
# --- The daemon's figures (#259). Fix them here and in
# cache-tags-record.sh together. ---
CTL_DEPTH = 4
# The pins whose FAILED the control keeps (judge_control's rewrite).
INTEGRITY = ('not_failed', 'pool_clean', 'digests', 'scrub', 'pool_clean_read')
DEPTH_FLOOR, DEPTH_CAP, MAX_ACTIVE_DEFAULT = 64, 256, 1000
# The reads' limit: M3.8a's watcher's 2 s.
READ_LIMIT_MS = 2000
READ_BYTES = 128 << 10
READ_PAUSE_S = 0.01


def number(v):
    v = (v or '').strip()
    return int(v) if v.isdigit() else None


def depth_for(max_active):
    """The depth a bounded cache volume serves at with no --depth: the next power of two at or above
    zfs_vdev_max_active, at least 64 and at most 256; 1000 where it is not a number (#259)."""
    v = number(max_active)
    if v is None:
        v = MAX_ACTIVE_DEFAULT
    d = 1
    while d < v:
        d *= 2
    return min(max(d, DEPTH_FLOOR), DEPTH_CAP)


def iostat_columns(head):
    """`zpool iostat -q -p POOL`'s header -> the field indices (the pool's name at 0) of syncq_write's and
    asyncq_write's activ and pend: {'sw_activ', 'aw_activ', 'sw_pend', 'aw_pend'}."""
    lines = [ln for ln in (head or '').splitlines() if ln.strip()]
    if len(lines) < 2:
        raise RigError('iostat-head.txt has no header of `zpool iostat -q`')
    groups, names = lines[0].split(), lines[1].split()
    out = {}
    for g, key in (('syncq_write', 'sw'), ('asyncq_write', 'aw')):
        if g not in groups:
            raise RigError(f'iostat-head.txt names no {g}: {lines[0].strip()}')
        i = groups.index(g)
        pend, activ = 1 + 2 * i, 2 + 2 * i
        if activ >= len(names) or names[pend] != 'pend' or names[activ] != 'activ':
            raise RigError(f'iostat-head.txt: {g} is not over pend and activ: {lines[1].strip()}')
        out[key + '_pend'], out[key + '_activ'] = pend, activ
    return out


def percentile(vals, p):
    s = sorted(vals)
    if not s:
        return None
    return s[min(len(s) - 1, int(len(s) * p / 100))]


class Lines:
    """The pins' lines as judged, before a control reads them."""

    def __init__(self):
        self.lines = []

    def put(self, key, verdict, detail):
        self.lines.append((key, verdict, detail))


class Facts:
    """What the course left in DIR/t, each file read once; None where it is missing."""

    def __init__(self, rdir):
        self.rdir, self.cdir = rdir, os.path.join(rdir, 't')
        self._st = {}

    def text(self, fn):
        return cc.text(self.cdir, fn, must=False)

    def word(self, fn):
        return (self.text(fn) or '').strip()

    def num(self, fn):
        return number(self.text(fn))

    def table(self, fn):
        t = self.text(fn)
        if t is None:
            return None
        return dict(ln.split('\t', 1) for ln in t.splitlines() if '\t' in ln)

    def status(self, label):
        if label not in self._st:
            fn = 'end-status.txt' if label == 'end' else f'status-{label}.txt'
            t = self.text(fn)
            self._st[label] = None if t is None else cc.read_status(t)
        return self._st[label]

    def poll(self):
        """poll.tsv -> [{'ms', 't', key: value}] of the reads that found a status."""
        t = self.text('poll.tsv')
        if t is None:
            return None
        lines = t.splitlines()
        if not lines or not lines[0].startswith('ms\t'):
            raise RigError('poll.tsv has no header of its columns')
        head = lines[0].split('\t')
        out = []
        for ln in lines[1:]:
            f = ln.split('\t')
            if len(f) != len(head) or not f[0].isdigit():
                continue
            row = {k: v for k, v in zip(head, f) if v != ''}
            row['ms'] = int(f[0])
            row['t'] = row['ms'] - (number(row.get('age_ms')) or 0)
            if 'state' in row:
                out.append(row)
        return out

    def store(self):
        """store.tsv -> (down ms or None, up ms or None): the first down and the up after it."""
        down = up = None
        for ln in (self.text('store.tsv') or '').splitlines():
            f = ln.split('\t')
            if len(f) == 2 and f[1].isdigit():
                if f[0] == 'down' and down is None:
                    down = int(f[1])
                elif f[0] == 'up' and down is not None and up is None:
                    up = int(f[1])
        return down, up

    def reads(self):
        """reads.tsv -> [(begin, end)], a torn last line left out; None where the file is missing."""
        t = self.text('reads.tsv')
        if t is None:
            return None
        out = []
        for ln in t.splitlines():
            f = ln.split('\t')
            if len(f) == 2 and f[0].isdigit() and f[1].isdigit():
                out.append((int(f[0]), int(f[1])))
        return out

    def queue(self):
        """queue.tsv -> [(ms, inflight writes or None, ZFS's active writes or None, pending or None)]."""
        t = self.text('queue.tsv')
        if t is None:
            return None
        cols = None
        out = []
        for ln in t.splitlines()[1:]:
            f = ln.split('\t')
            if len(f) != 3 or not f[0].isdigit():
                continue
            inf = f[1].split()
            w = int(inf[1]) if len(inf) == 2 and inf[1].isdigit() else None
            act = pend = None
            q = f[2].split()
            if q:
                if cols is None:
                    cols = iostat_columns(self.text('iostat-head.txt'))
                vals = [number(q[cols[k]]) if cols[k] < len(q) else None
                        for k in ('sw_activ', 'aw_activ', 'sw_pend', 'aw_pend')]
                if None not in vals:
                    act, pend = vals[0] + vals[1], vals[2] + vals[3]
            out.append((int(f[0]), w, act, pend))
        return out


def absent(rows, *keys):
    return [k for k in keys if not any(k in r for r in rows)]


def waiting(key, missing):
    return key, 'WAITING', (f'this daemon\'s status has no {" ".join(missing)} (a daemon from before the key): '
                            'nothing to judge')


def outage(rows, f):
    down, up = f.store()
    if down is None:
        return None
    return [r for r in rows if r['t'] >= down and (up is None or r['t'] <= up)]


def release_poll(rows, f):
    """The t of the first poll after the store's return with cache_writes_held 0, or None."""
    h = f.table('hold.tsv') or {}
    start = number(h.get('held_ms'))
    _, up = f.store()
    if start is None or up is None:
        return None
    for r in rows:
        if r['t'] >= up and r.get('cache_writes_held') == '0':
            return max(r['t'], start)
    return None


def hold_window(rows, f):
    """(start, end) of the hold in ms, or None where no hold was seen. The end is the release poll; where
    there is none, the last poll (for the figures only: reads_go_on is the rig's ERROR then)."""
    h = f.table('hold.tsv') or {}
    start = number(h.get('held_ms'))
    if start is None:
        return None
    end = release_poll(rows, f)
    if end is not None:
        return start, end
    last = rows[-1]['t'] if rows else start
    return start, max(last, start)


def held_in_hold(rows, win):
    """The most writes held at once in the hold WIN, from its own polls: cache_writes_held, and
    cache_writes_held_max where it rose above its value before the hold (serve 1's and an earlier
    maximum are not the hold's). None where no poll of the hold has either key."""
    s, e = win
    before = [number(r.get('cache_writes_held_max')) for r in rows if r['t'] < s]
    base = next((v for v in reversed(before) if v is not None), None)
    inside = [r for r in rows if s <= r['t'] <= e]
    vals = [number(r.get('cache_writes_held')) for r in inside]
    vals += [v for v in (number(r.get('cache_writes_held_max')) for r in inside)
             if v is not None and (base is None or v > base)]
    vals = [v for v in vals if v is not None]
    return max(vals) if vals else None


def share_of(bound, state, size):
    return max(bound - uc.copies_bound(size) - state, 0)


def judge_start(f, bound):
    st = f.status('s2')
    if st is None:
        return 'start', 'ERROR', 'no status-s2.txt'
    want = {'cache_volume': '1', 'cache_bound': str(bound)}
    wrong = [f'{k} {st.get(k, "missing")}, not {v}' for k, v in want.items() if st.get(k) != v]
    if wrong:
        return 'start', 'FAILED', '; '.join(wrong)
    return 'start', 'ok', f'serve 2: a cache volume, bound {bound}'


def want_depth(f, kind):
    if kind == 'forced':
        return CTL_DEPTH, f'--depth {CTL_DEPTH}'
    v = (f.table('vdev.txt') or {}).get('max_active')
    return depth_for(v), f'zfs_vdev_max_active {v if v is not None else "unread"}'


def judge_depth(f, kind):
    st = f.status('s2')
    if st is None:
        return 'depth', 'ERROR', 'no status-s2.txt'
    want, why = want_depth(f, kind)
    got = number(st.get('depth'))
    if got is None:
        return 'depth', 'ERROR', f'status s2 has no depth ({st.get("depth", "missing")})'
    if got != want:
        return 'depth', 'FAILED', f'serve 2 serves at depth {got}, not {want} ({why})'
    return 'depth', 'ok', f'depth {got} ({why})'


def info_device(f):
    v = f.table('vdev.txt') or {}
    return 'depth_device', 'INFO', (f'{v.get("dev", "?")}: nr_requests {v.get("nr_requests", "missing")}, '
                                    f'zfs_vdev_max_active {v.get("max_active", "missing")}')


def judge_premise(f):
    p = f.table('premise.tsv')
    if p is None:
        return 'premise', 'ERROR', 'no premise.tsv'
    want = {'lease': 'held', 'upload_state': 'idle', 'upload_eviction': 'not_told'}
    wrong = [f'{k} {p.get(k) or "missing"}' for k, v in want.items() if p.get(k) != v]
    if wrong:
        return 'premise', 'ERROR', (f'before the store went down serve 2 said {", ".join(wrong)}, not the lease held, '
                                    'idle, eviction not told: the hold would not last')
    return 'premise', 'ok', f'lease held, idle, eviction not told {p.get("seconds", "?")} s after serve 2 came ready'


def judge_eviction_off(rows, f):
    out = outage(rows, f)
    if out is None:
        return 'eviction_off', 'ERROR', 'store.tsv: the store never went down'
    missing = absent(rows, 'upload_eviction')
    if missing:
        return waiting('eviction_off', missing)
    told = sorted({r['upload_eviction'] for r in out if r.get('upload_eviction', 'not_told') != 'not_told'})
    if told:
        return 'eviction_off', 'ERROR', (f'a poll of the outage said upload_eviction {" ".join(told)}: the hold '
                                         'would not have lasted')
    return 'eviction_off', 'ok', f'upload_eviction not_told in every poll of the outage ({len(out)})'


def judge_hold_bound(rows, f, bound, size):
    missing = absent(rows, 'cache_hold', 'cache_writes_held')
    if missing:
        return waiting('hold_bound', missing)
    out = outage(rows, f) or []
    held = [r for r in out if r.get('cache_hold') == 'bound' and (number(r.get('cache_writes_held')) or 0) >= 1]
    h = f.table('hold.tsv') or {}
    if held and number(h.get('held_ms')) is not None:
        return 'hold_bound', 'ok', (f'cache_hold bound with writes held in {len(held)} polls of the outage, the most '
                                    f'{max(number(r.get("cache_writes_held")) or 0 for r in held)} at once')
    st = f.status('s2') or {}
    state = number(st.get('cache_used_state')) or 0
    past = [number(r.get('cache_past_bound')) for r in out if number(r.get('cache_past_bound')) is not None]
    return 'hold_bound', 'ERROR', (
        f'the bound held no write while the store was down (hold.tsv held_ms {h.get("held_ms", "missing")}): '
        f'at s2 cache_since_cut {st.get("cache_since_cut", "missing")} against the share '
        f'{share_of(bound, state, size)}, used image {st.get("cache_used_image", "missing")} under the bound {bound}; '
        f'cache_past_bound {min(past) if past else "unread"} to {max(past) if past else "unread"} in the outage '
        '(the fallback instead of the hold)')


def judge_reads_local(rows, f):
    missing = absent(rows, 'cache_reads_waiting')
    if missing:
        return waiting('reads_local', missing)
    down, _ = f.store()
    if down is None:
        return 'reads_local', 'ERROR', 'store.tsv: the store never went down'
    win = hold_window(rows, f)
    end = win[1] if win else (f.store()[1] or (rows[-1]['t'] if rows else down))
    seen = [r for r in rows if down <= r['t'] <= end and (number(r.get('cache_reads_waiting')) or 0) > 0]
    if seen:
        r = seen[0]
        return 'reads_local', 'ERROR', (f'cache_reads_waiting {r["cache_reads_waiting"]} at {r["t"]} with the store '
                                        f'down ({len(seen)} polls): a read waited for a fetch, not for a tag')
    return 'reads_local', 'ok', 'no read waited for a fetch while the store was down'


def queue_in(f, win):
    q = f.queue()
    if q is None:
        return None
    return [x for x in q if win[0] <= x[0] <= win[1]]


def judge_reached(rows, f, depth):
    win = hold_window(rows, f)
    if win is None:
        return 'reached', 'ERROR', 'no hold: nothing outstanding to count'
    if depth is None:
        return 'reached', 'ERROR', 'no depth in status s2'
    held_max = held_in_hold(rows, win)
    q = queue_in(f, win) or []
    act = [x[2] for x in q if x[2] is not None]
    act_max = max(act) if act else None
    said = (f'depth {depth}; ZFS\'s most active writes in the hold {act_max if act_max is not None else "unread"} '
            f'({len(act)} samples); the most writes held in the hold '
            f'{held_max if held_max is not None else "unread"}')
    if (act_max is not None and act_max > depth) or (held_max is not None and held_max >= depth):
        return 'reached', 'ok', said
    return 'reached', 'INFO', f'not more writes outstanding than the depth: {said}'


def read_figures(reads, win):
    """The reads in the hold WIN -> (count, latencies of those begun in it, most latency, longest gap)."""
    s, e = win
    over = [(b, x) for b, x in reads if x >= s and b <= e]
    lat = [x - b for b, x in reads if s <= b <= e]
    most = max([x - b for b, x in over], default=0)
    points = [s] + sorted(x for _, x in reads if s < x < e) + [e]
    gap = max(b - a for a, b in zip(points, points[1:]))
    return len(over), lat, most, gap


def judge_reads(rows, f):
    win = hold_window(rows, f)
    if win is None:
        return 'reads_go_on', 'ERROR', 'no hold: the reads were not measured with writes held'
    reads = f.reads()
    rc = f.word('reader.rc')
    if reads is None or rc not in ('0', 'limit'):
        return 'reads_go_on', 'ERROR', (f'the reader: reads.tsv {"missing" if reads is None else "kept"}, reader.rc '
                                        f'{rc or "missing"}: {cc.flat(f.text("reader.err") or "")[:200]}')
    if release_poll(rows, f) is None:
        return 'reads_go_on', 'ERROR', ('no poll after the store\'s return said cache_writes_held 0: the hold\'s '
                                        'end was not seen, so the reads cannot be judged to it')
    stop = number((f.table('reader-stop.tsv') or {}).get('stop_ms'))
    if stop is None:
        return 'reads_go_on', 'ERROR', 'no reader-stop.tsv: when the reader was stopped is not known'
    if stop < win[1]:
        return 'reads_go_on', 'ERROR', (f'the reader was stopped at {stop}, {win[1] - stop} ms before the hold\'s '
                                        f'end at {win[1]}: the reads do not cover the hold')
    n, _, most, gap = read_figures(reads, win)
    said = (f'{n} reads in the hold of {(win[1] - win[0]) / 1000:.1f} s: the longest {most} ms, the longest time '
            f'with no read ending {gap} ms (limit {READ_LIMIT_MS} ms)')
    if most >= READ_LIMIT_MS or gap >= READ_LIMIT_MS:
        return 'reads_go_on', 'FAILED', f'the reads stalled with writes held: {said}'
    return 'reads_go_on', 'ok', said


def info_reads(rows, f):
    win = hold_window(rows, f)
    reads = f.reads()
    if win is None or reads is None:
        return 'reads', 'INFO', 'no hold or no reads.tsv'
    n, lat, most, gap = read_figures(reads, win)
    stack = cc.flat(f.text('reader-stack.txt') or 'none')[:300]
    return 'reads', 'INFO', (f'{n} reads; latency p50 {percentile(lat, 50)} ms, p99 {percentile(lat, 99)} ms, most '
                             f'{most} ms; the longest gap {gap} ms; the reader\'s stack in a stall: {stack}')


def figures(rows, f, bound, size, depth):
    win = hold_window(rows, f)
    q = queue_in(f, win) if win else None
    held = held_in_hold(rows, win) if win else None

    def most(i):
        v = [x[i] for x in (q or []) if x[i] is not None]
        return max(v) if v else 'unread'

    used = [sum(number(r.get(k)) or 0 for k in ('cache_used_image', 'cache_used_copies', 'cache_used_state'))
            for r in rows]
    since = [number(r.get('cache_since_cut')) for r in rows if number(r.get('cache_since_cut')) is not None]
    st = f.status('s2') or {}
    share = share_of(bound, number(st.get('cache_used_state')) or 0, size)
    w = f.table('writers.txt') or {}
    return 'figures', 'INFO', (
        f'writers {w.get("writers", "unread")} {w.get("io", "unread")} (direct {w.get("direct", "unread")}); '
        f'depth {depth}; the most writes held in the hold {"unread" if held is None else held}; in the hold '
        f'ZFS\'s writes active '
        f'{most(2)}, pending {most(3)}, the device\'s inflight writes {most(1)}; the hold '
        f'{"none" if win is None else f"{(win[1] - win[0]) / 1000:.1f} s"}; bound {bound}, share {share}, the most '
        f'used {max(used) if used else "unread"}, since-cut {max(since) if since else "unread"}')


def judge_workload(f):
    w = f.table('work.tsv')
    if w is None:
        return 'workload', 'ERROR', 'no work.tsv'
    if w.get('ended') != 'yes':
        return 'workload', 'FAILED', (f'the writers had not ended {w.get("seconds", "?")} s after the store came '
                                      'back: writes held')
    rcs = (w.get('rc') or '').split()
    if not rcs:
        return 'workload', 'ERROR', 'work.tsv names no writer\'s status'
    if '3' in rcs:
        return 'workload', 'FAILED', f'a write of a writer failed (statuses {" ".join(rcs)})'
    if any(r != '0' for r in rcs):
        return 'workload', 'ERROR', f'a writer ended {" ".join(rcs)}: the rig\'s'
    return 'workload', 'ok', (f'{len(rcs)} writers ended 0 {w.get("seconds", "?")} s after asked, '
                              f'{w.get("written", "?")} bytes')


def judge_sync(f):
    s = f.table('sync.tsv')
    if s is None:
        return 'sync', 'ERROR', 'no sync.tsv'
    if s.get('rc') != '0':
        return 'sync', 'FAILED', f'zpool sync after the writers ended {s.get("rc")} (124: not in {s.get("limit")} s)'
    return 'sync', 'ok', f'zpool sync ended 0 in {s.get("seconds")} s'


def judge_not_failed(rows, f):
    if f.text('lost.txt') is not None:
        return 'not_failed', 'FAILED', f'the course was lost: {cc.flat(f.text("lost.txt"))}'
    # From the store's going down on: serve 2 is ready then, and the polls
    # between serve 1's stop and serve 2's start see no server (dead,
    # detached, waiting for a server: run 48954246662).
    down, _ = f.store()
    if down is None:
        return 'not_failed', 'ERROR', 'store.tsv: the store never went down'
    serve2 = [r for r in rows if r['t'] >= down]
    bad = sorted({r['state'] for r in serve2 if r['state'] != 'serving'})
    if bad:
        return 'not_failed', 'FAILED', f'a poll of serve 2 said state {" ".join(bad)}'
    for x in ('s2', 'work'):
        st = f.status(x)
        if st is not None and st.get('state', 'serving') != 'serving':
            return 'not_failed', 'FAILED', f'status {x} says state {st.get("state")}'
    return 'not_failed', 'ok', f'serving in every poll of serve 2 ({len(serve2)}) and status'


def judge_digests(f):
    t = f.text('digests.tsv')
    files = (f.text('files.tsv') or '') + (f.text('writers-files.tsv') or '')
    if t is None:
        return 'digests', 'ERROR', 'no digests.tsv'
    want = {}
    for ln in files.splitlines():
        r = ln.split('\t')
        if len(r) != 2 or not re.fullmatch(r'[0-9a-f]{64}', r[1]):
            return 'digests', 'ERROR', f'a manifest line that is not NAME DIGEST: {ln[:120]}'
        want[r[0]] = r[1]
    if not want:
        return 'digests', 'ERROR', 'no file was written'
    got, bad = {}, []
    for ln in t.splitlines():
        r = ln.split('\t')
        if len(r) == 3 and r[0] in want and r[0] not in got:
            got[r[0]] = r[2]
    for name, d in want.items():
        if got.get(name) != d:
            bad.append(f'{name} {got.get(name, "not read")[:16]}')
    if bad:
        return 'digests', 'FAILED', f'{len(bad)} of {len(want)} files read back wrong: {" ".join(bad[:5])}'
    return 'digests', 'ok', f'{len(want)} files read back with their digests'


SCRUB_OK = re.compile(r'scan:\s+scrub repaired 0B? in .* with 0 errors')


def judge_scrub(f):
    rc, st = f.word('scrub.rc'), f.text('scrub-status.txt')
    if not rc or st is None:
        return 'scrub', 'ERROR', 'no scrub.rc or scrub-status.txt'
    if rc != '0':
        return 'scrub', 'FAILED', f'zpool scrub -w ended {rc}: {cc.flat(f.text("scrub.out") or "")[:200]}'
    m = re.search(r'scan:.*', st)
    if not SCRUB_OK.search(st):
        return 'scrub', 'FAILED', f'the scrub did not repair nothing with 0 errors: {m.group(0) if m else "no scan"}'
    return 'scrub', 'ok', m.group(0).strip()


def rename(line, key):
    return (key,) + tuple(line[1:])


def judge_pins(f, lines, kind):
    bound, size = f.num('bound.txt'), f.num('size.txt')
    if bound is None or size is None:
        raise RigError('no bound.txt or size.txt')
    rows = f.poll()
    if rows is None:
        raise RigError('no poll.tsv')
    lost = f.text('lost.txt') is not None
    lines.put(*judge_start(f, bound))
    lines.put(*judge_depth(f, kind))
    lines.put(*info_device(f))
    depth = number((f.status('s2') or {}).get('depth'))
    lines.put(*judge_premise(f))
    lines.put(*judge_eviction_off(rows, f))
    lines.put(*judge_hold_bound(rows, f, bound, size))
    lines.put(*judge_reads_local(rows, f))
    lines.put(*judge_reached(rows, f, depth))
    lines.put(*judge_reads(rows, f))
    lines.put(*info_reads(rows, f))
    lines.put(*figures(rows, f, bound, size, depth))
    lines.put(*judge_workload(f))
    lines.put(*judge_not_failed(rows, f))
    for pin, text in cc.read_verdicts(f.text('verdicts.tsv') or ''):
        lines.put(f'course_{pin}', 'FAILED', text)
    if lost:
        r = f.table('rescue.tsv') or {}
        lines.put('rescue', 'INFO', (f'the course lost: a serve with no option took the device over: ready '
                                     f'{r.get("ready", "missing")}, the export {r.get("export", "missing")}'))
        return
    lines.put(*judge_sync(f))
    lines.put(*rename(uc.judge_pool(f.text('pool-status.txt')), 'pool_clean'))
    lines.put(*judge_digests(f))
    lines.put(*judge_scrub(f))
    lines.put(*rename(uc.judge_pool(f.text('scrub-status.txt')), 'pool_clean_read'))


def integrity(key):
    """A pin whose FAILED stays FAILED under the control: what a small depth must never cost (the volume,
    the data, the pool), not what it is expected to (the reads, the writers' time)."""
    return key in INTEGRITY or key.startswith('course_')


def judge_control(kind, lines, rows, f):
    """The control's line. In this order: a pin that is the rig's ERROR (a read that waited for a fetch, a
    reader that did not cover the hold) means the stall may not be the tags': ERROR. Serve 2 not at
    CTL_DEPTH (the daemon ignored --depth), or the held writes in the hold never all CTL_DEPTH tags at
    once: the case the control is for was not made, ERROR. Then a pin EXPECTED names FAILED is the catch;
    WAITING where one of them is WAITING; else FAILED."""
    key = CTL[kind]
    verdicts = {k: v for k, v, _ in lines.lines}
    errors = [k for k, v, _ in lines.lines if v == 'ERROR']
    if errors:
        return key, 'ERROR', (f'--depth {CTL_DEPTH}: {" ".join(errors)} read ERROR, the stall (if any) may not be '
                              'the tags\': the control shows nothing either way')
    if verdicts.get('depth') != 'ok':
        got = (f.status('s2') or {}).get('depth', 'missing')
        return key, 'ERROR', (f'serve 2 served at depth {got}, not --depth {CTL_DEPTH}: the control\'s case was not '
                              'made')
    win = hold_window(rows, f)
    held = held_in_hold(rows, win) if win else None
    if held is None or held < CTL_DEPTH:
        return key, 'ERROR', (f'the most writes held in the hold {"unread" if held is None else held}, under '
                              f'--depth {CTL_DEPTH}: the held writes never took every tag, the control\'s case was '
                              'not made')
    caught = [k for k, v, _ in lines.lines if v == 'FAILED' and k in EXPECTED[kind]]
    if caught:
        return key, 'ok', f'--depth {CTL_DEPTH}, {held} writes held: caught by {" ".join(caught)}'
    if any(v == 'WAITING' and k in EXPECTED[kind] for k, v, _ in lines.lines):
        return key, 'WAITING', f'--depth {CTL_DEPTH}: {" ".join(EXPECTED[kind])} WAITING'
    return key, 'FAILED', (f'--depth {CTL_DEPTH}, {held} writes held: caught by none of '
                           f'{" ".join(EXPECTED[kind])}: the course does not see it')


def judge(name, rdir, rep):
    kind = COURSES[name]
    f = Facts(rdir)
    if not os.path.isdir(f.cdir):
        raise RigError('no DIR/t: the course left nothing')
    k = f.word('kind.txt')
    if k != kind:
        raise RigError(f'kind.txt says {k!r}, not {kind}')
    lines = Lines()
    judge_pins(f, lines, kind)
    if kind == 'sized':
        for line in lines.lines:
            rep.put(*line)
        return
    for key, verdict, detail in lines.lines:
        keep = verdict in ('ERROR', 'WAITING') or (verdict == 'FAILED' and integrity(key))
        rep.put(key, verdict if keep else 'INFO', f'(under --depth {CTL_DEPTH}) {verdict}: {cc.flat(detail)}')
    rep.put(*judge_control(kind, lines, f.poll() or [], f))


def now_ms():
    return int(time.time() * 1000)


def reader(path, out, stop, stack):
    """The course's reader (the module's doc)."""
    fd = os.open(path, os.O_RDONLY)
    n = os.fstat(fd).st_size // READ_BYTES
    if n < 1:
        raise SystemExit(f'reader: {path} is under {READ_BYTES} bytes')
    rnd = random.Random(1)
    cur = {'begin': None, 'dumped': False}
    tid = threading.get_native_id()
    done = threading.Event()

    def watch():
        while not done.wait(0.25):
            b = cur['begin']
            if b is None or cur['dumped'] or now_ms() - b < READ_LIMIT_MS:
                continue
            cur['dumped'] = True
            said = []
            for what in ('wchan', 'stack'):
                try:
                    with open(f'/proc/self/task/{tid}/{what}') as fh:
                        said.append(f'{what}: {fh.read().strip()}')
                except OSError as e:
                    said.append(f'{what}: unread ({e.strerror})')
            with open(stack, 'a') as fh:
                fh.write(f'{now_ms()}\tthe read begun at {b}\n' + '\n'.join(said) + '\n')

    w = threading.Thread(target=watch, daemon=True)
    w.start()
    with open(out, 'a') as fh:
        while not os.path.exists(stop):
            off = rnd.randrange(n) * READ_BYTES
            cur['dumped'] = False
            cur['begin'] = b = now_ms()
            os.pread(fd, READ_BYTES, off)
            cur['begin'] = None
            fh.write(f'{b}\t{now_ms()}\n')
            fh.flush()
            time.sleep(READ_PAUSE_S)
    done.set()
    return 0


def main():
    if len(sys.argv) == 6 and sys.argv[1] == 'reader':
        return reader(*sys.argv[2:6])
    if len(sys.argv) not in (6, 7):
        sys.exit(__doc__)
    name, rdir = sys.argv[1], os.path.abspath(sys.argv[2])
    t0 = time.monotonic()
    rep = cc.Report(name)
    try:
        if name not in COURSES:
            raise RigError(f'not a course of cache-tags-record.sh: {name}')
        judge(name, rdir, rep)
    except RigError as e:
        rep.put('rig_error', 'ERROR', str(e))
    except Exception as e:  # noqa: BLE001 -- anything else is the rig's too, not a verdict
        rep.put('rig_error', 'ERROR', f'{type(e).__name__}: {e}')
    rep.put('time', 'INFO', f'{time.monotonic() - t0:.0f} s')
    with open(os.path.join(rdir, 'results.tsv'), 'a') as fh:
        fh.write(''.join(ln + '\n' for ln in rep.lines))
    return rep.rc


if __name__ == '__main__':
    sys.exit(main())
