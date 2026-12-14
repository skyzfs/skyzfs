#!/usr/bin/env python3
"""M3.9's exit course "wonly" (tests/kernel/m39-course-wonly.sh): held
writes under a writer that never reads. The writer, and the judge.

    python3 -I m39_course_wonly.py prep --dir D [--mode files|over] --rand-mb N [--over-mb M]
    python3 -I m39_course_wonly.py warm --dir D
    python3 -I m39_course_wonly.py writer --dir D --out FILE --stop FILE [--mode files|over]
        [--rand-mb N] [--keep-gb N] [--file-mb N] [--over-mb M]

`prep` writes D/rand, N MiB in order, and syncs it. `writer` then writes,
beside each other and until the file --stop is there: new files
D/seq-NNNNNN of --file-mb MiB in order (the oldest unlinked once those
kept pass --keep-gb), and 128 KiB at random 128 KiB places of D/rand.
With --mode over it writes D/over instead, which prep wrote (M MiB), in
place from its start to its end and again, 4 MiB at a time at 4 MiB
places (whole records of 1M), never truncating it. `warm` reads the
metadata of D/over and nothing of its data: a stat, and a walk of its
block tree by lseek SEEK_DATA and SEEK_HOLE.
The writer opens nothing for reading and reads nothing back. Every second it
appends a line to --out: ms since the epoch, bytes written in order,
bytes overwritten, files written, files unlinked, write errors, the last
error. A write that fails is counted and tried again a second later.

The judge is read by m39_pilot.py (`judge OUT --course wonly`). One run a
directory OUT/wonly-DEPTH: leg.tsv, polls.jsonl, writer.tsv. The rules,
in order (each has its test in test_m39_course_wonly.py):
- ERROR (the rig's own): a serve at another depth than asked; the rig's
  own error (rig_error); the store down under 600 s; no status read; no
  writer counts; a writer that ended other than 0 or met ENOSPC of the
  pool (the pool too small: the rig's sizing); the runner disk under
  the guard at the leg's end (free_end under guard_bytes); a leg not
  built as the others were (the lead's ruling on #281: every leg a fresh
  volume of its own in object storage, cloned from one snapshot): no
  remote_volume or from_snapshot recorded, a remote_volume another leg
  of OUT has too, or a from_snapshot other than another leg's.
- FAILED (against the daemon): held_max at or above the depth (every tag
  taken: the pin held_max < depth); the pool not ONLINE and healthy
  after a scrub; not resumed: the `zpool sync` begun when the store
  answered again did not return 0 within resume_limit_s, or the writer
  wrote nothing after the store's return, or did not stop within 600 s
  when told, or the final `zpool sync` failed; a write error other than
  ENOSPC; serve not ending 0 at its SIGTERM.
- ERROR "case not reached", at every depth: no write held, or no entry
  into the fallback, while the store was down. The window runs from the
  last status read at or before down_ms to the last at or before up_ms.
  A write held is cache_writes_held_max growing there, or a status in
  (down_ms, up_ms] with cache_writes_held above 0 (the peak is since
  serving began, and a higher one with the store up would hide later
  holds); the fallback is cache_past_bound growing there. A run that held
  no write past the bound with the store down shows nothing of the
  course, never a pass, even where it held writes after the store came
  back; the reads that waited for the store then are said in its words.
  After an ERROR or FAILED it is said too.
- PASS otherwise.
"""
import argparse
import os
import random
import sys
import threading
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import m39_pilot as mp  # noqa: E402

COURSE = 'wonly'
TITLE = 'a writer that never reads, at the least bound (wonly), one row a run'
COLS = ('run', 'bound / file system', 'depth asked / status', 'held_max', 'writes_held_max', 'past_bound',
        'held / past bound with the store down', 'reads waiting (max, store down)', 'holds seen', 'oldest hold ms (seen / longest)', 'fetching_bytes_max', 'past the bound (max)',
        'write MiB/s (up / down / back)', 'first hold after the stop', 'resumed', 'pool', 'verdict')
CHUNK = 4 << 20
RAND_IO = 128 << 10


# -------------------------------------------------------------- writer

def write_all(fd, buf, off=None):
    view = memoryview(buf)
    done = 0
    while done < len(view):
        if off is None:
            n = os.write(fd, view[done:])
        else:
            n = os.pwrite(fd, view[done:], off + done)
        done += n
    return done


def prep(a):
    os.makedirs(a.dir, exist_ok=True)
    buf = os.urandom(CHUNK)
    name, mb = ('over', a.over_mb) if a.mode == 'over' else ('rand', a.rand_mb)
    fd = os.open(os.path.join(a.dir, name), os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o644)
    try:
        for _ in range(mb * (1 << 20) // CHUNK):
            write_all(fd, buf)
        os.fsync(fd)
    finally:
        os.close(fd)
    print(f'{name} {mb} MiB')
    return 0


class Counts:
    def __init__(self):
        self.lock = threading.Lock()
        self.seq = self.rand = self.files = self.unlinked = self.errors = 0
        self.last = ''

    def add(self, **kw):
        with self.lock:
            for k, v in kw.items():
                setattr(self, k, getattr(self, k) + v)

    def error(self, e):
        with self.lock:
            self.errors += 1
            self.last = f'{type(e).__name__} {getattr(e, "errno", "")} {e}'.replace('\t', ' ')[:200]

    def line(self):
        with self.lock:
            return (f'{int(time.time() * 1000)}\t{self.seq}\t{self.rand}\t{self.files}\t{self.unlinked}\t'
                    f'{self.errors}\t{self.last}\n')


def seq_writer(a, c, stop, buf):
    kept = []
    n = 0
    while not stop.is_set():
        path = os.path.join(a.dir, f'seq-{n:06d}')
        try:
            fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o644)
            try:
                for _ in range(a.file_mb * (1 << 20) // CHUNK):
                    if stop.is_set():
                        break
                    c.add(seq=write_all(fd, buf))
            finally:
                os.close(fd)
            c.add(files=1)
            kept.append(path)
            n += 1
            while len(kept) * a.file_mb > a.keep_gb * 1024:
                os.unlink(kept.pop(0))
                c.add(unlinked=1)
        except OSError as e:
            c.error(e)
            time.sleep(1)


def rand_writer(a, c, stop, buf):
    rng = random.Random(0x5EED)
    slots = a.rand_mb * (1 << 20) // RAND_IO
    try:
        fd = os.open(os.path.join(a.dir, 'rand'), os.O_WRONLY)
    except OSError as e:
        c.error(e)
        return
    try:
        while not stop.is_set():
            slot = rng.randrange(slots)
            at = (slot * RAND_IO) % (len(buf) - RAND_IO)
            try:
                c.add(rand=write_all(fd, buf[at:at + RAND_IO], slot * RAND_IO))
            except OSError as e:
                c.error(e)
                time.sleep(1)
    finally:
        os.close(fd)


def over_writer(a, c, stop, buf):
    """D/over overwritten in place, round and round; a pass counts as a
    file."""
    size = a.over_mb * (1 << 20) // CHUNK * CHUNK
    try:
        fd = os.open(os.path.join(a.dir, 'over'), os.O_WRONLY)
    except OSError as e:
        c.error(e)
        return
    try:
        off = 0
        while not stop.is_set():
            try:
                c.add(seq=write_all(fd, buf, off))
            except OSError as e:
                c.error(e)
                time.sleep(1)
                continue
            off += CHUNK
            if off >= size:
                off = 0
                c.add(files=1)
    finally:
        os.close(fd)


def writer(a):
    os.makedirs(a.dir, exist_ok=True)
    buf = os.urandom(CHUNK)
    c = Counts()
    stop = threading.Event()
    if a.mode == 'over':
        ts = [threading.Thread(target=over_writer, args=(a, c, stop, buf), daemon=True)]
    else:
        ts = [threading.Thread(target=seq_writer, args=(a, c, stop, buf), daemon=True)]
    if a.mode != 'over' and a.rand_mb:
        ts.append(threading.Thread(target=rand_writer, args=(a, c, stop, buf), daemon=True))
    with open(a.out, 'a', encoding='utf-8') as out:
        out.write(c.line())
        out.flush()
        for t in ts:
            t.start()
        while not os.path.exists(a.stop):
            time.sleep(1)
            out.write(c.line())
            out.flush()
        stop.set()
        while any(t.is_alive() for t in ts):
            for t in ts:
                t.join(1)
            out.write(c.line())
            out.flush()
        out.write(c.line())
    return 0


# ---------------------------------------------------------------- warm

def warm(a):
    """D/over's metadata into the ARC: a stat, and its block tree walked
    by SEEK_DATA and SEEK_HOLE (which read indirect blocks, not data)."""
    path = os.path.join(a.dir, 'over')
    st = os.stat(path)
    fd = os.open(path, os.O_RDONLY)
    extents = 0
    try:
        off = 0
        while off < st.st_size:
            try:
                start = os.lseek(fd, off, os.SEEK_DATA)
            except OSError:
                break
            end = os.lseek(fd, start, os.SEEK_HOLE)
            extents += 1
            off = end
    finally:
        os.close(fd)
    print(f'over {st.st_size} bytes, {st.st_blocks * 512} allocated, {extents} data extents')
    return 0


# --------------------------------------------------------------- judge

def read_writer(path):
    """writer.tsv's lines as (ms, bytes written, files, errors, last)."""
    rows = []
    for ln in mp.read_lines(path) or []:
        p = ln.split('\t')
        if len(p) < 6:
            continue
        try:
            ms, seq, rnd, files, _unl, errs = (int(x) for x in p[:6])
        except ValueError:
            continue
        rows.append((ms, seq + rnd, files, errs, p[6] if len(p) > 6 else ''))
    return rows


def at(rows, ms):
    """Bytes written by ms (the last line at or before it; the first
    line where ms comes before it, as the writer's start does)."""
    if not rows:
        return None
    v = rows[0][1]
    for r in rows:
        if r[0] <= ms:
            v = r[1]
    return v


def grew(polls, key, lo, hi):
    """How much KEY grew from the last status at or before lo to the
    last at or before hi; None where either is missing."""
    if lo is None or hi is None:
        return None
    a = b = None
    for r in polls:
        v = mp.num(r.get('s', {}).get(key))
        if v is None:
            continue
        if r.get('ms', 0) <= lo:
            a = v
        if r.get('ms', 0) <= hi:
            b = v
    if b is None:
        return None
    return b - (a or 0)


def rate(rows, lo, hi):
    """MiB/s written from lo to hi (ms), or None."""
    if lo is None or hi is None or hi <= lo:
        return None
    a, b = at(rows, lo), at(rows, hi)
    if a is None or b is None:
        return None
    return (b - a) / mp.MIB / ((hi - lo) / 1000)


def built_same(legs):
    """{run: the rig's error or None}: every leg a volume of its own in
    object storage (remote_volume), all cloned from one snapshot
    (from_snapshot)."""
    out = {}
    for name, leg in legs.items():
        vol, snap = leg.get('remote_volume'), leg.get('from_snapshot')
        if not vol or not snap:
            out[name] = 'the leg recorded no fresh volume (remote_volume, from_snapshot)'
            continue
        same = sorted(o for o, other in legs.items() if o != name and other.get('remote_volume') == vol)
        other_snaps = sorted({other.get('from_snapshot') for o, other in legs.items()
                              if o != name and other.get('from_snapshot') not in (None, snap)})
        if same:
            out[name] = f"the leg shares its volume {vol} with {', '.join(same)}"
        elif other_snaps:
            out[name] = f"the leg was cloned from {snap}, another from {', '.join(other_snaps)}"
        else:
            out[name] = None
    return out


def facts(leg, polls, rows, built=None):
    down, back = mp.num(leg.get('down_ms')), mp.num(leg.get('back_ms'))
    up = mp.num(leg.get('up_ms'))
    end = mp.num(leg.get('writer_end_ms'))
    last = rows[-1] if rows else None
    after = None
    if rows and back is not None:
        b0 = at(rows, back)
        after = (rows[-1][1] - b0) if b0 is not None else None
    return {
        'depth': mp.num(leg.get('depth')),
        'depth_ok': leg.get('depth_ok'),
        'rig_error': leg.get('rig_error'),
        'outage': mp.outage_short(leg),
        'wh': mp.last_num(polls, 'cache_writes_held_max'),
        'pb': mp.last_num(polls, 'cache_past_bound'),
        'hm': mp.last_num(polls, 'held_max'),
        'rw_down': mp.max_num([r for r in polls if down is not None and up is not None
                               and down < r.get('ms', 0) <= up], 'cache_reads_waiting'),
        'wh_down': grew(polls, 'cache_writes_held_max', down, up),
        'held_polls': sum(1 for r in polls if down is not None and up is not None and down < r.get('ms', 0) <= up
                          and (mp.num(r.get('s', {}).get('cache_writes_held')) or 0) > 0),
        'disk': mp.disk_short(leg),
        'built': built,
        'pb_down': grew(polls, 'cache_past_bound', down, up),
        'writer': bool(rows),
        'writer_rc': leg.get('writer_rc'),
        'errors': last[3] if last else 0,
        'last_error': last[4] if last else '',
        'after_back': after,
        'back': back,
        'end': end,
        'sync_rc': leg.get('sync_rc'),
        'sync_ms': mp.num(leg.get('sync_ms')),
        'resume_limit_ms': (mp.num(leg.get('resume_limit_s')) or 0) * 1000,
        'final_sync_rc': leg.get('final_sync_rc'),
        'pool': mp.pool_problem(leg),
        'serve_rc': leg.get('serve_rc'),
        'down': down,
    }


def rules(f):
    """(errors, failures, reached) of a run's facts."""
    errors, failures = [], []
    if f['depth_ok'] != '1':
        errors.append('wrong depth')
    if f['rig_error']:
        errors.append(f['rig_error'])
    if f['outage']:
        errors.append(f['outage'])
    if f['disk']:
        errors.append(f['disk'])
    if f['built']:
        errors.append(f['built'])
    if f['wh'] is None or f['pb'] is None or f['hm'] is None:
        errors.append('no status read')
    if not f['writer']:
        errors.append('no writer counts')
    enospc = 'ENOSPC' in f['last_error'] or 'No space left' in f['last_error']
    if f['writer_rc'] not in ('0', 'stuck', None):
        errors.append(f"the writer ended {f['writer_rc']}")
    if f['errors'] and enospc:
        errors.append(f"the pool was full ({f['errors']} write errors, last: {f['last_error']})")
    if f['hm'] is not None and f['depth'] is not None and f['hm'] >= f['depth']:
        failures.append(f"held_max reached the depth ({f['hm']} of {f['depth']})")
    if f['pool']:
        failures.append(f['pool'])
    if f['back'] is not None:
        if f['sync_rc'] != '0':
            failures.append(f"the zpool sync begun at the store's return ended {f['sync_rc'] or 'n/a'}"
                            f" (124: not returned in {f['resume_limit_ms'] // 1000} s)")
        elif f['sync_ms'] is None or f['sync_ms'] > f['resume_limit_ms']:
            failures.append(f"the zpool sync begun at the store's return took {mp.fmt(f['sync_ms'])} ms, over "
                            f"{f['resume_limit_ms'] // 1000} s")
        if f['writer'] and not f['after_back']:
            failures.append('the writer wrote nothing after the store came back')
    if f['writer_rc'] == 'stuck':
        failures.append('the writer had not stopped 600 s after it was told')
    if f['final_sync_rc'] != '0':
        failures.append(f"the final zpool sync ended {f['final_sync_rc'] or 'n/a'}")
    if f['errors'] and not enospc:
        failures.append(f"{f['errors']} write errors (last: {f['last_error']})")
    if f['serve_rc'] != '0':
        failures.append(f"serve ended {f['serve_rc'] or 'n/a'} at its SIGTERM")
    reached = bool(f['wh_down'] or f['held_polls']) and bool(f['pb_down'])
    return errors, failures, reached


def verdict(f):
    errors, failures, reached = rules(f)
    missed = (f"case not reached (with the store down writes_held_max grew {mp.fmt(f['wh_down'])}, "
              f"{f['held_polls']} statuses with a write held, past_bound grew {mp.fmt(f['pb_down'])}; at the end "
              f"{mp.fmt(f['wh'])} and {mp.fmt(f['pb'])}; reads waiting for the store, at most "
              f"{mp.fmt(f['rw_down'])})")
    if reached:
        return mp.verdict_words(errors, failures)
    if errors or failures:
        return mp.verdict_words(errors, failures) + '; and ' + missed
    return 'ERROR ' + missed


def first_hold_s(polls, down):
    if down is None:
        return None
    for r in polls:
        if r.get('ms', 0) > down and (mp.num(r.get('s', {}).get('cache_writes_held')) or 0) > 0:
            return (r['ms'] - down) / 1000
    return None


def used(r):
    s = r.get('s', {})
    vals = [mp.num(s.get(k)) for k in ('cache_used_image', 'cache_used_copies', 'cache_used_state')]
    return sum(vals) if None not in vals else None


def runs(out):
    found = []
    names = sorted(x for x in os.listdir(out) if x.startswith('wonly-')) if os.path.isdir(out) else []
    legs = {n: mp.read_tsv(os.path.join(out, n, 'leg.tsv')) for n in names}
    legs = {n: leg for n, leg in legs.items() if leg}
    built = built_same(legs)
    # In the order the legs ran.
    names = sorted(legs, key=lambda n: (mp.num(legs[n].get('leg_index')) or 0, n))
    for name in names:
        d = os.path.join(out, name)
        leg = legs[name]
        polls = mp.read_polls(os.path.join(d, 'polls.jsonl'))
        rows = read_writer(os.path.join(d, 'writer.tsv'))
        f = facts(leg, polls, rows, built.get(name))
        bound, fs = mp.num(leg.get('bound')), mp.num(leg.get('fs_bytes'))
        start, down, up, back = (mp.num(leg.get(k)) for k in ('writer_ms', 'down_ms', 'up_ms', 'back_ms'))
        # cache_hold as the status prints it (`none`, `enospc`, ...).
        holds = sorted({str(r.get('s', {}).get('cache_hold')) for r in polls} - {'None', 'none', '0'})
        us = [u for u in (used(r) for r in polls) if u is not None]
        frees = [r['free'] for r in polls if isinstance(r.get('free'), int)]
        fh = first_hold_s(polls, down)
        found.append({
            'run': name[len('wonly-'):],
            'bound / file system': (f'{bound / mp.GIB:.2f} / {fs / mp.GIB:.2f} GiB' if bound and fs else 'n/a'),
            'depth asked / status': f"{leg.get('depth')} / {leg.get('depth_status', 'n/a')}",
            'held_max': mp.fmt(f['hm']),
            'writes_held_max': mp.fmt(f['wh']),
            'past_bound': mp.fmt(f['pb']),
            'held / past bound with the store down': (f"+{mp.fmt(f['wh_down'])} ({f['held_polls']} s held) / "
                                                      f"+{mp.fmt(f['pb_down'])}"),
            'reads waiting (max, store down)': mp.fmt(f['rw_down']),
            'holds seen': ','.join(holds) or 'none',
            'oldest hold ms (seen / longest)': f"{mp.fmt(mp.max_num(polls, 'cache_held_oldest_ms'))} / "
                                               f"{mp.fmt(mp.last_num(polls, 'cache_held_longest_ms'))}",
            'fetching_bytes_max': mp.fmt(mp.last_num(polls, 'cache_fetching_bytes_max')),
            'past the bound (max)': (f"{(max(us) - bound) / mp.GIB:.2f} GiB used over; overshoot_max "
                                     f"{mp.fmt(mp.last_num(polls, 'cache_overshoot_max'))}"
                                     if us and bound else 'n/a'),
            'write MiB/s (up / down / back)': ' / '.join(mp.fmt(rate(rows, lo, hi), 1) for lo, hi in
                                                         ((start, down), (down, up), (back, f['end']))),
            'first hold after the stop': f'{fh:.0f} s' if fh is not None else 'none',
            'resumed': (f"sync {mp.fmt(f['sync_ms'])} ms (rc {f['sync_rc']}); "
                        f"{mp.fmt(f['after_back'] / mp.MIB if f['after_back'] is not None else None, 0)} MiB after"),
            'pool': f"{leg.get('pool_health', 'n/a')}; {leg.get('pool_scan', 'n/a')}",
            'verdict': verdict(f),
            'notes': f"leg {leg.get('leg_index', '?')}, volume {leg.get('remote_volume', 'n/a')} cloned from "
                     f"{leg.get('from_snapshot', 'n/a')}; writer {leg.get('writer', 'files')} rc {leg.get('writer_rc', '?')}, freeing at the start "
                     f"{leg.get('freeing_start', 'n/a')} and at the stop {leg.get('freeing_down', 'n/a')}, "
                     f"{f['errors']} write errors"
                     f"{' (last: ' + f['last_error'] + ')' if f['last_error'] else ''}; least free of the "
                     f"small file system {mp.fmt(min(frees) / mp.MIB if frees else None, 0)} MiB; since-cut max "
                     f"{mp.fmt(mp.max_num(polls, 'cache_since_cut'))}; serve {leg.get('serve_rc', '?')}, "
                     f"detach {leg.get('detach_rc', '?')}, export {leg.get('export_rc', '?')}",
        })
    return found


def main(argv=None):
    p = argparse.ArgumentParser()
    sub = p.add_subparsers(dest='cmd', required=True)
    q = sub.add_parser('prep')
    q.add_argument('--dir', required=True)
    q.add_argument('--rand-mb', type=int, required=True)
    q.add_argument('--mode', choices=('files', 'over'), default='files')
    q.add_argument('--over-mb', type=int, default=4096)
    m = sub.add_parser('warm')
    m.add_argument('--dir', required=True)
    w = sub.add_parser('writer')
    w.add_argument('--dir', required=True)
    w.add_argument('--out', required=True)
    w.add_argument('--stop', required=True)
    w.add_argument('--rand-mb', type=int, default=1024)
    w.add_argument('--keep-gb', type=int, default=24)
    w.add_argument('--file-mb', type=int, default=64)
    w.add_argument('--mode', choices=('files', 'over'), default='files')
    w.add_argument('--over-mb', type=int, default=4096)
    a = p.parse_args(argv)
    if a.cmd == 'prep':
        return prep(a)
    if a.cmd == 'warm':
        return warm(a)
    return writer(a)


if __name__ == '__main__':
    sys.exit(main())
