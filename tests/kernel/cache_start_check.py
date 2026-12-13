#!/usr/bin/env python3
"""The cache rig's course cstart and its control cstartc (M3.8;
docs/skyzfs-m3-notes.md, "M3.8: design note", item 9 and its entry "5.
The start check", as built in #267): a bounded `cache` volume restarted
with a recorded base and no cut held, three times, on the real daemon.

Usage: cache_start_check.py NAME DIR LOG BASE DEV_BYTES

Called by cache_check.py (the cache rig's CUT_CHECK) for cstart and
cstartc. What the course recorded is in DIR/s (cache-start-record.sh
says each file). The lines, each `KEY VERDICT DETAIL` in DIR/results.tsv.
A file the course should have left and did not is ERROR (the rig's),
never a pass.

The premises (ERROR where they do not hold: the case was not reached):
- drained: serve 1 came to rest before its stop (drain-1.txt
  `upload_state idle`, `cuts_held 0`): the restarts hold no cut.
- planted: in cstart no serve's standard error (serve-K.log, K 2 to 4)
  has the plant's line (PLANT_LINE); in cstartc each has it.
- a_start: serve 2's status once ready (status-start-2.txt) says
  cuts_held 0 and the lease held.
- b_start: serve 3's says cuts_held 0 and the lease not held (the store
  was down at its start).
- c_moved: node B's commit onto head went in (c-moved.rc 0).

The pins:
- a_allowed: serve 2, the store up, said upload_eviction allowed within
  its wait (a-wait.tsv): the start check found head the base and allowed
  eviction. FAILED where it did not (the detail gives the last status's
  upload_eviction, upload_state and upload_why).
- a_read: the whole read of serve 2 (a-read.tsv) was whole; FAILED where
  it stopped on the device's error (cache_kevict_check.py's reader).
- a_evicts: after that read, serve 2's cache_evicted and cache_passes
  are above 0 (status-a-after.txt): the reads' fills took the image past
  its share and passes evicted. FAILED where nothing was evicted with the
  image above 95 % of its share; ERROR where the read was not whole, the
  status lacks the keys, or the image never passed 95 % (nothing to
  evict: the case was not reached).
- b_down: every read of serve 3's status while the store was down
  (b-polls.tsv) says upload_eviction not_told: no check could be made.
  FAILED on any other word; ERROR where fewer than MIN_POLLS reads have
  the key, or a read says the lease held (the store was not down).
- b_after: once the store was back serve 3 said upload_eviction allowed
  within its wait (b-wait.tsv): the check is made again at a later step.
- c_no_descent: serve 4, after node B's commit, said upload_state
  no_descent within its wait (c-wait.tsv), with upload_eviction stopped
  and upload_why beginning NO_CUT_WHY: the start check's words, not a
  cut's. FAILED otherwise.
- course_PIN: a verdict the course recorded (verdicts.tsv), FAILED.

Recorded, not judged (the lead's ruling on #269):
- w_no_lease (INFO, in the course and the control alike, never FAILED or
  ERROR, whatever its files say or lack): serve 5, started with the
  store down, wrote twice its share (w.tsv). With no lease there is no
  driver and no check to come, so #257's rule sends writes over the
  bound into the fallback and the reserve by design; the line says what
  the daemon did (W_SAID of status-w-after.txt, beside the lease and
  eviction at serve 5's start) and promises nothing more.

The control (cstartc, `--plant no-start-check` on serves 2 to 4): its
pins are written INFO with their verdict under the plant, and
ctl_start_check reads them: ERROR where a line is ERROR (the rig failed,
the plant may not have been exercised), CAUGHT where every pin of
EXPECTED is FAILED (each catches the plant), FAILED where one of them is
not (that pin does not see the start check skipped). WAITING where the
daemon's help offers no such plant (plant.txt `missing ...`), and then no
other line. b_down has no control of the daemon's: no plant allows
eviction with no check; its test plants the fault in the status.

Exit 1: a line FAILED. Exit 2: a line ERROR, none FAILED. Exit 0
otherwise.
"""
import os
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import cache_check as cc  # noqa: E402
import cache_kevict_check as kc  # noqa: E402
import cache_under_check as uc  # noqa: E402

RigError = cc.RigError

COURSES = {'cstart': 'plain', 'cstartc': 'planted'}
# --- The daemon's words (#267). Fix them here and in cache-record.sh
# (CACHE_START_PLANT) together. ---
PLANT = 'no-start-check'
# serve.rs: `skyzfsd: test hook --plant no-start-check: planted, the
# uploader breaks this rule on purpose`.
PLANT_LINE = f'skyzfsd: test hook --plant {PLANT}: planted'
# uploader.rs's no_descent_why at the start check, with no cut held.
NO_CUT_WHY = 'no cut held'
SERVES = (2, 3, 4)
MIN_POLLS = 5
CTL_KEY = 'ctl_start_check'
# What w_no_lease says of serve 5 after its writes.
W_SAID = ('lease', 'upload_eviction', 'cache_past_bound', 'cache_overshoot_max', 'cache_used_image', 'cache_bound',
          'cache_reserve', 'cache_writes_held', 'cache_writes_held_max', 'cache_hold')
# The pins that must each catch the plant.
EXPECTED = ('a_allowed', 'a_evicts', 'b_after', 'c_no_descent')


def number(v):
    v = (v or '').strip()
    return int(v) if v.isdigit() else None


class Facts:
    """What the course left in DIR/s, each file read once; None where it is missing."""

    def __init__(self, rdir):
        self.cdir = os.path.join(rdir, 's')

    def text(self, fn):
        return cc.text(self.cdir, fn, must=False)

    def status(self, fn):
        t = self.text(fn)
        return None if t is None else cc.read_status(t)

    def table(self, fn):
        t = self.text(fn)
        if t is None:
            return None
        return dict((p + [''])[:2] for p in (ln.split('\t', 1) for ln in t.splitlines()) if p[0])

    def read(self, label):
        t = self.text(f'{label}.tsv')
        return None if t is None else kc.Read(t, f'{label}.tsv')


def said(st, *keys):
    return ', '.join(f'{k} {st.get(k, "missing")}' for k in keys)


# --- The premises. ---

def judge_drained(f):
    st = f.status('drain-1.txt')
    if st is None:
        return 'drained', 'ERROR', 'no drain-1.txt'
    if st.get('upload_state') != 'idle' or st.get('cuts_held') != '0':
        rest = said(st, 'upload_state', 'cuts_held')
        return 'drained', 'ERROR', (f'serve 1 was not at rest before its stop ({rest}): '
                                    'its restarts could hold a cut, and a cut\'s check is not the start check')
    return 'drained', 'ok', 'serve 1 at rest, no cut held, before its stop'


def judge_planted(f, kind):
    wrong = []
    for k in SERVES:
        log = f.text(f'serve-{k}.log')
        if log is None:
            wrong.append(f'no serve-{k}.log')
            continue
        has = kc.said(log, PLANT_LINE)
        if has != (kind == 'planted'):
            wrong.append(f'serve {k} {"said" if has else "did not say"} `{PLANT_LINE}...`')
    if wrong:
        return 'planted', 'ERROR', '; '.join(wrong)
    return 'planted', 'ok', ('serves 2 to 4 under --plant no-start-check' if kind == 'planted'
                             else 'serves 2 to 4 with no plant')


def judge_start(f, label, k, lease_held):
    st = f.status(f'status-start-{k}.txt')
    if st is None:
        return label, 'ERROR', f'no status-start-{k}.txt'
    wrong = []
    if st.get('cuts_held') != '0':
        wrong.append(f'cuts_held {st.get("cuts_held", "missing")}, not 0')
    if (st.get('lease') == 'held') != lease_held:
        how = 'not held' if lease_held else 'held with the store down'
        wrong.append(f'lease {st.get("lease", "missing")}, {how}')
    if wrong:
        return label, 'ERROR', f'serve {k} once ready: {"; ".join(wrong)}: the case was not reached'
    return label, 'ok', f'serve {k} once ready: no cut held, lease {st.get("lease")}'


def judge_moved(f):
    rc = (f.text('c-moved.rc') or '').strip()
    if rc != '0':
        return 'c_moved', 'ERROR', f'node B\'s commit onto head ended {rc or "missing"}: head was not moved'
    return 'c_moved', 'ok', 'node B committed onto head, guarded by the row it read'


# --- The pins. ---

def waited(f, label):
    """LABEL-wait.tsv -> (seconds or None, limit, the last status) or None where missing."""
    w = f.table(f'{label}-wait.tsv')
    if w is None or 'seconds' not in w:
        return None
    return number(w.get('seconds')), w.get('limit', '?'), f.status(f'{label}-status.txt') or {}


def judge_allowed(f, label, pin, serve, what):
    w = waited(f, label)
    if w is None:
        return pin, 'ERROR', f'no {label}-wait.tsv'
    s, limit, st = w
    if s is None:
        return pin, 'FAILED', (f'serve {serve} {what} did not say upload_eviction allowed in {limit} s: '
                               f'{said(st, "upload_eviction", "upload_state", "upload_why")}')
    return pin, 'ok', f'serve {serve} {what} said upload_eviction allowed {s} s on'


def judge_evicts(f, size, read_ok):
    pin = 'a_evicts'
    if not read_ok:
        return pin, 'ERROR', ('serve 2\'s whole read was not whole: its fills may not have taken the image past its '
                              'share')
    st = f.status('status-a-after.txt')
    if st is None:
        return pin, 'ERROR', 'no status-a-after.txt'
    ev, passes = number(st.get('cache_evicted')), number(st.get('cache_passes'))
    if ev is None or passes is None:
        return pin, 'ERROR', f'serve 2\'s status after the read: {said(st, "cache_evicted", "cache_passes")}'
    if ev > 0 and passes > 0:
        return pin, 'ok', (f'serve 2 evicted after its whole read: cache_evicted {ev}, cache_passes {passes}, '
                           f'{said(st, "cache_used_image")}')
    bound, state, image = (number(st.get(k)) for k in ('cache_bound', 'cache_used_state', 'cache_used_image'))
    if None in (bound, state, image):
        return pin, 'ERROR', (f'cache_evicted {ev}, and the share cannot be worked out: '
                              f'{said(st, "cache_bound", "cache_used_state", "cache_used_image")}')
    share = max(bound - uc.copies_bound(size) - state, 0)
    if image * 100 <= share * 95:
        return pin, 'ERROR', (f'cache_used_image {image} is not above 95 % of the share {share} after the whole read: '
                              'nothing to evict, the case was not reached')
    return pin, 'FAILED', (f'nothing evicted (cache_evicted {ev}, cache_passes {passes}) with the image {image} above '
                           f'95 % of its share {share} after the whole read: a restart with no cut held that never '
                           f'allows eviction ({said(st, "upload_eviction")})')


def judge_down(f):
    pin = 'b_down'
    t = f.text('b-polls.tsv')
    if t is None:
        return pin, 'ERROR', 'no b-polls.tsv'
    lines = t.splitlines()
    if not lines or not lines[0].startswith('ms\t'):
        raise RigError('b-polls.tsv has no header of its columns')
    head = lines[0].split('\t')
    rows = [dict(zip(head, ln.split('\t'))) for ln in lines[1:]]
    read = [r for r in rows if r.get('upload_eviction')]
    if len(read) < MIN_POLLS:
        return pin, 'ERROR', f'{len(read)} reads of the status with the store down, fewer than {MIN_POLLS}'
    held = [r for r in read if r.get('lease') == 'held']
    if held:
        return pin, 'ERROR', f'{len(held)} reads with the store down say the lease held: the store was not down'
    wrong = [r for r in read if r['upload_eviction'] != 'not_told']
    if wrong:
        r = wrong[0]
        return pin, 'FAILED', (f'{len(wrong)} of {len(read)} reads with the store down say upload_eviction '
                               f'{r["upload_eviction"]} (upload_state {r.get("upload_state", "-")}): eviction allowed '
                               'or stopped with no check that could reach the store')
    return pin, 'ok', f'{len(read)} reads with the store down, each upload_eviction not_told'


def judge_no_descent(f):
    pin = 'c_no_descent'
    w = waited(f, 'c')
    if w is None:
        return pin, 'ERROR', 'no c-wait.tsv'
    s, limit, st = w
    what = said(st, 'upload_state', 'upload_eviction', 'upload_why')
    if s is None:
        return pin, 'FAILED', (f'serve 4, head moved by another writer, did not say upload_state no_descent in '
                               f'{limit} s: {what}')
    wrong = []
    if st.get('upload_eviction') != 'stopped':
        wrong.append('eviction not stopped')
    if not (st.get('upload_why') or '').startswith(NO_CUT_WHY):
        wrong.append(f'the reason does not begin `{NO_CUT_WHY}`')
    if wrong:
        return pin, 'FAILED', f'serve 4 said no_descent {s} s on, but {" and ".join(wrong)}: {what}'
    return pin, 'ok', f'serve 4 said no_descent {s} s on: {what}'


def no_lease_writes(f):
    """w_no_lease: INFO only, whatever the files say or lack (the lead's ruling on #269)."""
    try:
        w = f.table('w.tsv')
        start = f.status('status-w-start.txt')
        after = f.status('status-w-after.txt')
        parts = []
        if w is None:
            parts.append('no w.tsv: the writes were not made')
        else:
            parts.append(f'wrote {w.get("want_mb", "?")} MiB, the writer ended {w.get("rc", "?")} '
                         f'in {w.get("seconds", "?")} s')
        if start is not None:
            parts.append(f'at serve 5\'s start {said(start, "lease", "upload_eviction")}')
        if after is None:
            parts.append('no status-w-after.txt')
        else:
            parts.append('after: ' + said(after, *W_SAID))
        detail = '; '.join(parts)
    except Exception as e:  # noqa: BLE001 -- a record, never a verdict
        detail = f'not read: {type(e).__name__}: {e}'
    return 'w_no_lease', 'INFO', f'(recorded, not judged: no lease, no check to come) {detail}'


def judge_pins(f, size, verdicts):
    lines = [judge_drained(f), judge_start(f, 'a_start', 2, True)]
    lines.append(judge_allowed(f, 'a', 'a_allowed', 2, 'with the store up'))
    _, read_line = kc.judge_whole(f, 'a-read', size, 'a_read', 'serve 2\'s whole read')
    lines.append(read_line)
    lines.append(judge_evicts(f, size, read_line[1] == 'ok'))
    lines.append(judge_start(f, 'b_start', 3, False))
    lines.append(judge_down(f))
    lines.append(judge_allowed(f, 'b', 'b_after', 3, 'once the store was back'))
    lines.append(judge_moved(f))
    lines.append(judge_no_descent(f))
    lines += [(f'course_{p}', 'FAILED', what) for p, what in verdicts]
    return lines


def judge_control(lines):
    errors = [k for k, v, _ in lines if v == 'ERROR']
    if errors:
        return CTL_KEY, 'ERROR', (f'{" ".join(errors)} read ERROR under the plant: the control shows nothing either '
                                  'way')
    missed = [k for k in EXPECTED if not any(p == k and v == 'FAILED' for p, v, _ in lines)]
    if missed:
        return CTL_KEY, 'FAILED', (f'--plant {PLANT} not caught by {" ".join(missed)}: that pin does not see a '
                                   'restart with no start check')
    return CTL_KEY, 'CAUGHT', f'--plant {PLANT} caught by each of {" ".join(EXPECTED)}'


def judge(name, rdir, size, rep):
    kind = COURSES[name]
    f = Facts(rdir)
    if not os.path.isdir(f.cdir):
        raise RigError('no DIR/s: the course left nothing')
    k = (f.text('kind.txt') or '').strip()
    if k != kind:
        raise RigError(f'kind.txt says {k!r}, not {kind}')
    plant = (f.text('plant.txt') or '').strip()
    if kind == 'planted' and plant == f'missing {PLANT}':
        rep.put(CTL_KEY, 'WAITING', f'this skyzfsd\'s help offers no --plant {PLANT}: the control waits for it')
        return
    if plant != ('none' if kind == 'plain' else PLANT):
        raise RigError(f'plant.txt says {plant!r} for {name}')
    verdicts = cc.read_verdicts(f.text('verdicts.tsv') or '')
    rep.put(*judge_planted(f, kind))
    lines = judge_pins(f, size, verdicts)
    if kind == 'plain':
        for line in lines:
            rep.put(*line)
        rep.put(*no_lease_writes(f))
        return
    for key, verdict, detail in lines:
        if key.startswith('course_') or verdict == 'ERROR':
            rep.put(key, verdict, f'(under --plant {PLANT}) {detail}')
        else:
            rep.put(key, 'INFO', f'(under --plant {PLANT}) {verdict}: {cc.flat(detail)}')
    rep.put(*judge_control(lines))
    rep.put(*no_lease_writes(f))


def main():
    if len(sys.argv) not in (6, 7):
        sys.exit(__doc__)
    name, rdir = sys.argv[1], os.path.abspath(sys.argv[2])
    t0 = time.monotonic()
    rep = cc.Report(name)
    try:
        if name not in COURSES:
            raise RigError(f'not a course of cache-start-record.sh: {name}')
        if not sys.argv[5].isdigit():
            raise RigError(f'DEV_BYTES is not a number: {sys.argv[5]!r}')
        judge(name, rdir, int(sys.argv[5]), rep)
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
